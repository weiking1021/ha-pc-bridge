use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{RwLock, mpsc};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::config::PairingEntry;

type HmacSha256 = Hmac<Sha256>;

pub const PAIRING_TTL_SECS: u64 = 180;
pub const MAX_FAILED_ATTEMPTS: u32 = 5;
const HKDF_INFO: &[u8] = b"ha-pc-bridge-pair-v1";

#[derive(Debug, Clone, Serialize)]
pub struct PairingStatus {
    pub active: bool,
    pub pin: Option<String>,
    pub remaining_secs: u64,
    pub failed_attempts: u32,
    pub max_attempts: u32,
    pub locked: bool,
    pub port: u16,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PairInitRequest {
    pub ha_pk: String,
    pub ha_uuid: String,
    pub ha_name: String,
    pub ws_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairInitResponse {
    pub pc_pk: String,
    pub challenge: String,
    pub proof: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PairCompleteRequest {
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairCompletePayload {
    pub device_token: String,
    pub ha_uuid: String,
    pub ha_name: String,
    pub ws_url: String,
}

struct ActiveSession {
    pin: String,
    pc_sk: StaticSecret,
    pc_pk: PublicKey,
    started_at: Instant,
    failed_attempts: u32,
    locked: bool,
    pending_pair_key: Option<[u8; 32]>,
}

impl ActiveSession {
    fn new() -> Self {
        let mut rng = rand::thread_rng();
        let pin_num: u16 = rng.gen_range(0..10000);
        let pin = format!("{pin_num:04}");
        let mut sk_bytes = [0u8; 32];
        rng.fill(&mut sk_bytes);
        let pc_sk = StaticSecret::from(sk_bytes);
        let pc_pk = PublicKey::from(&pc_sk);
        Self {
            pin,
            pc_sk,
            pc_pk,
            started_at: Instant::now(),
            failed_attempts: 0,
            locked: false,
            pending_pair_key: None,
        }
    }

    fn is_expired(&self) -> bool {
        self.started_at.elapsed() >= Duration::from_secs(PAIRING_TTL_SECS)
    }

    fn remaining_secs(&self) -> u64 {
        let elapsed = self.started_at.elapsed().as_secs();
        PAIRING_TTL_SECS.saturating_sub(elapsed)
    }
}

pub enum PairingEvent {
    Completed(PairingEntry),
    SessionChanged,
}

pub struct PairingManager {
    session: RwLock<Option<ActiveSession>>,
    port: RwLock<u16>,
    event_tx: mpsc::Sender<PairingEvent>,
}

impl PairingManager {
    pub fn new(event_tx: mpsc::Sender<PairingEvent>) -> Arc<Self> {
        Arc::new(Self {
            session: RwLock::new(None),
            port: RwLock::new(0),
            event_tx,
        })
    }

    pub async fn port(&self) -> u16 {
        *self.port.read().await
    }

    pub async fn start_session(self: &Arc<Self>) -> PairingStatus {
        {
            let mut guard = self.session.write().await;
            *guard = Some(ActiveSession::new());
        }
        let _ = self.event_tx.send(PairingEvent::SessionChanged).await;
        self.spawn_expiry_watcher();
        self.status().await
    }

    pub async fn cancel_session(&self) -> PairingStatus {
        {
            let mut guard = self.session.write().await;
            *guard = None;
        }
        let _ = self.event_tx.send(PairingEvent::SessionChanged).await;
        self.status().await
    }

    pub async fn is_pairing(&self) -> bool {
        let mut guard = self.session.write().await;
        if let Some(sess) = guard.as_ref() {
            if sess.is_expired() || sess.locked {
                *guard = None;
                return false;
            }
            return true;
        }
        false
    }

    pub async fn status(&self) -> PairingStatus {
        let port = *self.port.read().await;
        let mut guard = self.session.write().await;
        if let Some(sess) = guard.as_ref() {
            if sess.is_expired() {
                *guard = None;
            } else {
                return PairingStatus {
                    active: !sess.locked,
                    pin: if sess.locked {
                        None
                    } else {
                        Some(sess.pin.clone())
                    },
                    remaining_secs: sess.remaining_secs(),
                    failed_attempts: sess.failed_attempts,
                    max_attempts: MAX_FAILED_ATTEMPTS,
                    locked: sess.locked,
                    port,
                };
            }
        }
        PairingStatus {
            active: false,
            pin: None,
            remaining_secs: 0,
            failed_attempts: 0,
            max_attempts: MAX_FAILED_ATTEMPTS,
            locked: false,
            port,
        }
    }

    fn spawn_expiry_watcher(self: &Arc<Self>) {
        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(PAIRING_TTL_SECS + 1)).await;
            let expired = {
                let mut guard = mgr.session.write().await;
                if let Some(sess) = guard.as_ref() {
                    if sess.is_expired() {
                        *guard = None;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if expired {
                let _ = mgr.event_tx.send(PairingEvent::SessionChanged).await;
            }
        });
    }

    pub async fn handle_init(&self, req: PairInitRequest) -> Result<PairInitResponse, StatusCode> {
        let ha_pk_bytes = B64
            .decode(req.ha_pk.as_bytes())
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        let ha_pk_arr: [u8; 32] = ha_pk_bytes
            .try_into()
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        let ha_pk = PublicKey::from(ha_pk_arr);

        let mut guard = self.session.write().await;
        let sess = guard.as_mut().ok_or(StatusCode::FORBIDDEN)?;
        if sess.is_expired() {
            *guard = None;
            return Err(StatusCode::FORBIDDEN);
        }
        if sess.locked || sess.failed_attempts >= MAX_FAILED_ATTEMPTS {
            sess.locked = true;
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }

        let shared = sess.pc_sk.diffie_hellman(&ha_pk);
        let pair_key = derive_pair_key(shared.as_bytes(), &sess.pin);
        sess.pending_pair_key = Some(pair_key);

        let mut challenge = [0u8; 16];
        rand::thread_rng().fill(&mut challenge);
        let proof = compute_proof(&pair_key, &challenge);

        Ok(PairInitResponse {
            pc_pk: B64.encode(sess.pc_pk.as_bytes()),
            challenge: B64.encode(challenge),
            proof: B64.encode(proof),
        })
    }

    pub async fn handle_complete(&self, req: PairCompleteRequest) -> Result<PairingEntry, StatusCode> {
        let nonce_bytes = B64
            .decode(req.nonce.as_bytes())
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        let ciphertext = B64
            .decode(req.ciphertext.as_bytes())
            .map_err(|_| StatusCode::BAD_REQUEST)?;

        let result = {
            let mut guard = self.session.write().await;
            let sess = guard.as_mut().ok_or(StatusCode::FORBIDDEN)?;
            if sess.is_expired() {
                *guard = None;
                return Err(StatusCode::FORBIDDEN);
            }
            if sess.locked || sess.failed_attempts >= MAX_FAILED_ATTEMPTS {
                sess.locked = true;
                return Err(StatusCode::TOO_MANY_REQUESTS);
            }
            let pair_key = sess.pending_pair_key.ok_or(StatusCode::FORBIDDEN)?;

            match decrypt_pairing_payload(&pair_key, &nonce_bytes, &ciphertext) {
                Ok(payload) => {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let entry = PairingEntry {
                        ha_uuid: payload.ha_uuid,
                        ha_name: payload.ha_name,
                        ws_url: payload.ws_url,
                        device_token: payload.device_token,
                        paired_at: now,
                    };
                    *guard = None;
                    Ok(entry)
                }
                Err(_) => {
                    sess.failed_attempts += 1;
                    if sess.failed_attempts >= MAX_FAILED_ATTEMPTS {
                        sess.locked = true;
                        Err(StatusCode::TOO_MANY_REQUESTS)
                    } else {
                        Err(StatusCode::FORBIDDEN)
                    }
                }
            }
        };

        match &result {
            Ok(entry) => {
                let _ = self
                    .event_tx
                    .send(PairingEvent::Completed(entry.clone()))
                    .await;
                let _ = self.event_tx.send(PairingEvent::SessionChanged).await;
            }
            Err(_) => {
                let _ = self.event_tx.send(PairingEvent::SessionChanged).await;
            }
        }
        result
    }

    pub async fn start_http_server(self: &Arc<Self>) -> anyhow::Result<u16> {
        let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await?;
        let addr: SocketAddr = listener.local_addr()?;
        let port = addr.port();
        *self.port.write().await = port;

        let app = Router::new()
            .route("/pair/init", post(http_pair_init))
            .route("/pair/complete", post(http_pair_complete))
            .with_state(Arc::clone(self));

        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, app).await {
                tracing::error!("Pairing HTTP server exited: {err}");
            }
        });

        tracing::info!("Pairing HTTP server listening on 0.0.0.0:{port}");
        Ok(port)
    }
}

async fn http_pair_init(
    State(mgr): State<Arc<PairingManager>>,
    Json(req): Json<PairInitRequest>,
) -> Result<Json<PairInitResponse>, StatusCode> {
    let resp = mgr.handle_init(req).await?;
    Ok(Json(resp))
}

async fn http_pair_complete(
    State(mgr): State<Arc<PairingManager>>,
    Json(req): Json<PairCompleteRequest>,
) -> Result<StatusCode, StatusCode> {
    mgr.handle_complete(req).await?;
    Ok(StatusCode::OK)
}

pub fn derive_pair_key(shared_secret: &[u8], pin: &str) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(pin.as_bytes()), shared_secret);
    let mut okm = [0u8; 32];
    hk.expand(HKDF_INFO, &mut okm)
        .expect("32-byte HKDF output is valid");
    okm
}

pub fn compute_proof(pair_key: &[u8; 32], challenge: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(pair_key).expect("HMAC key length is valid");
    mac.update(challenge);
    mac.finalize().into_bytes().into()
}

pub fn decrypt_pairing_payload(
    pair_key: &[u8; 32],
    nonce: &[u8],
    ciphertext: &[u8],
) -> anyhow::Result<PairCompletePayload> {
    if nonce.len() != 12 {
        anyhow::bail!("invalid nonce length");
    }
    let cipher = Aes256Gcm::new_from_slice(pair_key)?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| anyhow::anyhow!("decryption failed"))?;
    let payload: PairCompletePayload = serde_json::from_slice(&plaintext)?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes_gcm::aead::Aead;

    #[tokio::test]
    async fn pairing_roundtrip_succeeds() {
        let (tx, mut rx) = mpsc::channel(8);
        let mgr = PairingManager::new(tx);
        let status = mgr.start_session().await;
        assert!(status.active);
        let pin = status.pin.unwrap();
        assert_eq!(pin.len(), 4);

        // Simulate HA side
        let mut ha_sk_bytes = [0u8; 32];
        rand::thread_rng().fill(&mut ha_sk_bytes);
        let ha_sk = StaticSecret::from(ha_sk_bytes);
        let ha_pk = PublicKey::from(&ha_sk);

        let init_resp = mgr
            .handle_init(PairInitRequest {
                ha_pk: B64.encode(ha_pk.as_bytes()),
                ha_uuid: "ha-uuid-123".into(),
                ha_name: "Home".into(),
                ws_url: "ws://192.168.1.10:8123/api/pc_bridge/ws".into(),
            })
            .await
            .unwrap();

        let pc_pk_bytes: [u8; 32] = B64
            .decode(init_resp.pc_pk)
            .unwrap()
            .try_into()
            .unwrap();
        let pc_pk = PublicKey::from(pc_pk_bytes);
        let shared = ha_sk.diffie_hellman(&pc_pk);
        let ha_pair_key = derive_pair_key(shared.as_bytes(), &pin);

        let challenge = B64.decode(init_resp.challenge).unwrap();
        let expected_proof = compute_proof(&ha_pair_key, &challenge);
        assert_eq!(B64.decode(init_resp.proof).unwrap(), expected_proof);

        let payload = serde_json::to_vec(&PairCompletePayload {
            device_token: "secret-token-xyz".into(),
            ha_uuid: "ha-uuid-123".into(),
            ha_name: "Home".into(),
            ws_url: "ws://192.168.1.10:8123/api/pc_bridge/ws".into(),
        })
        .unwrap();
        let nonce = [7u8; 12];
        let cipher = Aes256Gcm::new_from_slice(&ha_pair_key).unwrap();
        let ciphertext = cipher.encrypt(Nonce::from_slice(&nonce), payload.as_slice()).unwrap();

        let entry = mgr
            .handle_complete(PairCompleteRequest {
                nonce: B64.encode(nonce),
                ciphertext: B64.encode(ciphertext),
            })
            .await
            .unwrap();

        assert_eq!(entry.device_token, "secret-token-xyz");
        assert_eq!(entry.ha_uuid, "ha-uuid-123");
        assert!(!mgr.is_pairing().await);

        let ev = rx.recv().await.unwrap();
        assert!(matches!(ev, PairingEvent::SessionChanged));
        let ev2 = rx.recv().await.unwrap();
        assert!(matches!(ev2, PairingEvent::Completed(_)));
    }

    #[tokio::test]
    async fn pairing_wrong_pin_locks_after_5_attempts() {
        let (tx, _rx) = mpsc::channel(16);
        let mgr = PairingManager::new(tx);
        let status = mgr.start_session().await;
        let real_pin = status.pin.unwrap();
        let wrong_pin = if real_pin == "0000" { "0001" } else { "0000" };

        let mut ha_sk_bytes = [0u8; 32];
        rand::thread_rng().fill(&mut ha_sk_bytes);
        let ha_sk = StaticSecret::from(ha_sk_bytes);
        let ha_pk = PublicKey::from(&ha_sk);

        let init_resp = mgr
            .handle_init(PairInitRequest {
                ha_pk: B64.encode(ha_pk.as_bytes()),
                ha_uuid: "ha-1".into(),
                ha_name: "Home".into(),
                ws_url: "ws://127.0.0.1:8123/api/pc_bridge/ws".into(),
            })
            .await
            .unwrap();

        let pc_pk_bytes: [u8; 32] = B64.decode(init_resp.pc_pk).unwrap().try_into().unwrap();
        let shared = ha_sk.diffie_hellman(&PublicKey::from(pc_pk_bytes));
        let wrong_key = derive_pair_key(shared.as_bytes(), wrong_pin);
        let challenge = B64.decode(init_resp.challenge).unwrap();
        assert_ne!(
            B64.decode(init_resp.proof).unwrap(),
            compute_proof(&wrong_key, &challenge)
        );

        for attempt in 1..=MAX_FAILED_ATTEMPTS {
            let res = mgr
                .handle_complete(PairCompleteRequest {
                    nonce: B64.encode([1u8; 12]),
                    ciphertext: B64.encode(b"invalid"),
                })
                .await;
            if attempt < MAX_FAILED_ATTEMPTS {
                assert_eq!(res.unwrap_err(), StatusCode::FORBIDDEN);
            } else {
                assert_eq!(res.unwrap_err(), StatusCode::TOO_MANY_REQUESTS);
            }
        }

        let init_after_lock = mgr
            .handle_init(PairInitRequest {
                ha_pk: B64.encode(ha_pk.as_bytes()),
                ha_uuid: "ha-1".into(),
                ha_name: "Home".into(),
                ws_url: "ws://127.0.0.1:8123/api/pc_bridge/ws".into(),
            })
            .await;
        assert_eq!(init_after_lock.unwrap_err(), StatusCode::TOO_MANY_REQUESTS);
        assert!(mgr.status().await.locked);
    }

    #[tokio::test]
    async fn pairing_not_active_returns_forbidden() {
        let (tx, _rx) = mpsc::channel(4);
        let mgr = PairingManager::new(tx);
        let res = mgr
            .handle_init(PairInitRequest {
                ha_pk: B64.encode([2u8; 32]),
                ha_uuid: "ha".into(),
                ha_name: "Home".into(),
                ws_url: "ws://127.0.0.1:8123/api/pc_bridge/ws".into(),
            })
            .await;
        assert_eq!(res.unwrap_err(), StatusCode::FORBIDDEN);
    }
}
