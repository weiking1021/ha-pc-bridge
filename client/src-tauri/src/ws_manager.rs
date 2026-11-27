use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{RwLock, broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use url::Url;

use crate::config::PairingEntry;
use crate::mdns::MdnsDiscovery;
use crate::module_api::{EntityState, ModuleRegistry};

#[derive(Debug, Clone, Serialize)]
pub struct HaConnectionStatus {
    pub ha_uuid: String,
    pub ha_name: String,
    pub ws_url: String,
    pub resolved_ws_url: Option<String>,
    pub state: String, // "connected" | "connecting" | "disconnected"
    pub last_error: Option<String>,
    pub paired_at: u64,
}

#[derive(Debug, Deserialize)]
struct IncomingFrame {
    #[serde(rename = "type")]
    frame_type: String,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    data: Option<Value>,
}

struct ManagedConnection {
    entry: PairingEntry,
    status: Arc<RwLock<HaConnectionStatus>>,
    handle: JoinHandle<()>,
    refresh_tx: mpsc::Sender<()>,
}

pub struct WsManager {
    device_id: String,
    device_name: Arc<RwLock<String>>,
    registry: Arc<ModuleRegistry>,
    mdns: Arc<MdnsDiscovery>,
    connections: Arc<RwLock<HashMap<String, ManagedConnection>>>,
    state_bcast_tx: broadcast::Sender<EntityState>,
    status_notify_tx: mpsc::Sender<()>,
}

impl WsManager {
    pub fn new(
        device_id: String,
        device_name: String,
        registry: Arc<ModuleRegistry>,
        mdns: Arc<MdnsDiscovery>,
        status_notify_tx: mpsc::Sender<()>,
    ) -> Arc<Self> {
        let (state_bcast_tx, _) = broadcast::channel(128);
        Arc::new(Self {
            device_id,
            device_name: Arc::new(RwLock::new(device_name)),
            registry,
            mdns,
            connections: Arc::new(RwLock::new(HashMap::new())),
            state_bcast_tx,
            status_notify_tx,
        })
    }

    pub fn broadcast_state(&self, state: EntityState) {
        let _ = self.state_bcast_tx.send(state);
    }

    pub async fn set_device_name(&self, name: String) {
        *self.device_name.write().await = name;
        self.trigger_reregister_all().await;
    }

    pub async fn trigger_reregister_all(&self) {
        let conns = self.connections.read().await;
        for c in conns.values() {
            let _ = c.refresh_tx.try_send(());
        }
    }

    pub async fn sync_pairings(self: &Arc<Self>, pairings: &[PairingEntry]) {
        let mut desired: HashMap<String, PairingEntry> = HashMap::new();
        for p in pairings {
            desired.insert(p.ha_uuid.clone(), p.clone());
        }

        let mut conns = self.connections.write().await;

        // Remove unpaired
        let existing_keys: Vec<String> = conns.keys().cloned().collect();
        for key in existing_keys {
            if !desired.contains_key(&key) {
                if let Some(old) = conns.remove(&key) {
                    old.handle.abort();
                }
            }
        }

        // Add or update
        for (uuid, entry) in desired {
            let needs_spawn = match conns.get(&uuid) {
                Some(existing) => {
                    existing.entry.device_token != entry.device_token
                        || existing.entry.ws_url != entry.ws_url
                }
                None => true,
            };

            if needs_spawn {
                if let Some(old) = conns.remove(&uuid) {
                    old.handle.abort();
                }
                let conn = self.spawn_connection(entry);
                conns.insert(uuid, conn);
            }
        }
    }

    pub async fn list_statuses(&self) -> Vec<HaConnectionStatus> {
        let conns = self.connections.read().await;
        let mut out = Vec::with_capacity(conns.len());
        for c in conns.values() {
            out.push(c.status.read().await.clone());
        }
        out.sort_by(|a, b| a.ha_name.cmp(&b.ha_name));
        out
    }

    fn spawn_connection(self: &Arc<Self>, entry: PairingEntry) -> ManagedConnection {
        let status = Arc::new(RwLock::new(HaConnectionStatus {
            ha_uuid: entry.ha_uuid.clone(),
            ha_name: entry.ha_name.clone(),
            ws_url: entry.ws_url.clone(),
            resolved_ws_url: None,
            state: "connecting".to_string(),
            last_error: None,
            paired_at: entry.paired_at,
        }));

        let (refresh_tx, mut refresh_rx) = mpsc::channel::<()>(8);
        let mgr = Arc::clone(self);
        let st = Arc::clone(&status);
        let e = entry.clone();

        let handle = tokio::spawn(async move {
            let mut backoff_secs = 2u64;
            loop {
                let target_url = mgr.resolve_ws_url(&e).await;
                {
                    let mut s = st.write().await;
                    s.state = "connecting".to_string();
                    s.resolved_ws_url = Some(target_url.clone());
                }
                let _ = mgr.status_notify_tx.try_send(());

                match mgr.run_single_connection(&e, &target_url, &st, &mut refresh_rx).await {
                    Ok(()) => {
                        backoff_secs = 2;
                    }
                    Err(err) => {
                        let was_connected = st.read().await.state == "connected";
                        if was_connected {
                            backoff_secs = 2;
                        }
                        let mut s = st.write().await;
                        s.state = "disconnected".to_string();
                        s.last_error = Some(err.to_string());
                        tracing::warn!("WS connection to {} ({target_url}) failed: {err}", e.ha_name);
                    }
                }
                let _ = mgr.status_notify_tx.try_send(());

                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(30);
            }
        });

        ManagedConnection {
            entry,
            status,
            handle,
            refresh_tx,
        }
    }

    async fn resolve_ws_url(&self, entry: &PairingEntry) -> String {
        if let Some(ha) = self.mdns.find_ha(&entry.ha_uuid, &entry.ha_name).await {
            if let Ok(mut url) = Url::parse(&entry.ws_url) {
                if let Some(ip) = ha.ip {
                    let _ = url.set_ip_host(ip);
                    let _ = url.set_port(Some(ha.port));
                    return url.to_string();
                }
            }
        }
        entry.ws_url.clone()
    }

    async fn run_single_connection(
        &self,
        entry: &PairingEntry,
        ws_url: &str,
        status: &Arc<RwLock<HaConnectionStatus>>,
        refresh_rx: &mut mpsc::Receiver<()>,
    ) -> anyhow::Result<()> {
        let (ws_stream, _) = connect_async(ws_url).await?;
        let (mut write, mut read) = ws_stream.split();

        // 1. Auth
        let auth_frame = json!({
            "type": "auth",
            "device_id": self.device_id,
            "token": entry.device_token,
        });
        write.send(Message::Text(auth_frame.to_string().into())).await?;

        // Wait for auth_ok
        let auth_reply = tokio::time::timeout(Duration::from_secs(10), read.next())
            .await
            .map_err(|_| anyhow::anyhow!("auth timeout"))?
            .ok_or_else(|| anyhow::anyhow!("connection closed during auth"))??;

        let auth_text = auth_reply.into_text()?;
        let auth_json: IncomingFrame = serde_json::from_str(&auth_text)?;
        if auth_json.frame_type != "auth_ok" {
            anyhow::bail!("authentication failed ({})", auth_json.frame_type);
        }

        {
            let mut s = status.write().await;
            s.state = "connected".to_string();
            s.last_error = None;
        }
        let _ = self.status_notify_tx.try_send(());
        tracing::info!("Connected and authenticated to HA '{}'", entry.ha_name);

        // 2. Register entities & send initial states
        self.send_register_and_states(&mut write).await?;

        let mut bcast_rx = self.state_bcast_tx.subscribe();
        let mut ping_interval = tokio::time::interval(Duration::from_secs(10));
        ping_interval.tick().await;
        let mut last_rx = tokio::time::Instant::now();

        loop {
            tokio::select! {
                _ = ping_interval.tick() => {
                    if last_rx.elapsed() > Duration::from_secs(25) {
                        anyhow::bail!("WebSocket heartbeat timeout (no server frame for 25s)");
                    }
                    write.send(Message::Ping(Vec::new().into())).await?;
                }
                _ = refresh_rx.recv() => {
                    self.send_register_and_states(&mut write).await?;
                }
                Ok(state) = bcast_rx.recv() => {
                    let frame = json!({
                        "type": "state",
                        "key": state.key,
                        "state": state.state,
                        "attributes": state.attributes,
                    });
                    write.send(Message::Text(frame.to_string().into())).await?;
                }
                msg = read.next() => {
                    match msg {
                        Some(Ok(Message::Text(text))) => {
                            last_rx = tokio::time::Instant::now();
                            if let Ok(frame) = serde_json::from_str::<IncomingFrame>(&text) {
                                if frame.frame_type == "command" {
                                    if let (Some(key), Some(action)) = (frame.key, frame.action) {
                                        let data = frame.data.unwrap_or(Value::Null);
                                        let reg = Arc::clone(&self.registry);
                                        tokio::spawn(async move {
                                            if let Err(err) = reg.handle_command(&key, &action, data).await {
                                                tracing::warn!("Command {key}/{action} failed: {err}");
                                            }
                                        });
                                    }
                                }
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            last_rx = tokio::time::Instant::now();
                            write.send(Message::Pong(payload)).await?;
                        }
                        Some(Ok(Message::Pong(_))) => {
                            last_rx = tokio::time::Instant::now();
                        }
                        Some(Ok(Message::Close(frame))) => {
                            tracing::info!("WebSocket closed cleanly by server: {frame:?}");
                            return Ok(());
                        }
                        None => {
                            anyhow::bail!("WebSocket stream ended unexpectedly without Close frame");
                        }
                        Some(Err(err)) => {
                            return Err(err.into());
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    async fn send_register_and_states<S>(&self, write: &mut S) -> anyhow::Result<()>
    where
        S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
    {
        let device_name = self.device_name.read().await.clone();
        let entities = self.registry.enabled_entities().await;
        let model = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        let register_frame = json!({
            "type": "register",
            "device": {
                "id": self.device_id,
                "name": device_name,
                "manufacturer": "ha-pc-bridge",
                "model": model,
                "sw_version": env!("CARGO_PKG_VERSION"),
            },
            "entities": entities,
        });
        write
            .send(Message::Text(register_frame.to_string().into()))
            .await?;

        for st in self.registry.poll_all().await {
            let state_frame = json!({
                "type": "state",
                "key": st.key,
                "state": st.state,
                "attributes": st.attributes,
            });
            write
                .send(Message::Text(state_frame.to_string().into()))
                .await?;
        }
        Ok(())
    }
}
