#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use crate::config::MediaPlayerConfig;
use crate::module_api::{EntityDecl, EntityState, ModuleContext, PcModule};
use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    extract::{Path as AxumPath, State as AxumState},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
    routing::get,
};
use futures_util::stream;
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use serde_json::{Value, json};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex as StdMutex, mpsc as std_mpsc};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, RwLock};

const PREFIX_CACHE_BYTES: usize = 256 * 1024;
const MAX_BUFFER_BYTES: usize = 2 * 1024 * 1024;

fn current_default_audio_device_id() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        return windows::get_default_audio_device_id();
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

pub fn list_output_devices() -> Vec<String> {
    let host = rodio::cpal::default_host();
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let mut names: Vec<String> = devices
        .filter_map(|d| d.name().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn open_default_output() -> Option<(OutputStream, OutputStreamHandle)> {
    match OutputStream::try_default() {
        Ok(pair) => Some(pair),
        Err(e) => {
            tracing::warn!("No audio output device available for built-in media player: {e}");
            None
        }
    }
}

fn open_output_for(preferred: Option<&str>) -> Option<(OutputStream, OutputStreamHandle)> {
    let Some(name) = preferred.map(str::trim).filter(|s| !s.is_empty()) else {
        return open_default_output();
    };
    let host = rodio::cpal::default_host();
    let Ok(mut devices) = host.output_devices() else {
        tracing::warn!("Failed to enumerate audio output devices for '{name}'");
        return None;
    };
    let Some(dev) = devices.find(|d| d.name().ok().as_deref() == Some(name)) else {
        tracing::warn!("Selected audio output device '{name}' not found");
        return None;
    };
    match OutputStream::try_from_device(&dev) {
        Ok(pair) => Some(pair),
        Err(e) => {
            tracing::warn!("Failed to open audio output device '{name}': {e}");
            None
        }
    }
}

struct SharedSourceSlot {
    source: StdMutex<Option<Box<dyn Source<Item = i16> + Send>>>,
    finished: AtomicBool,
}

struct SwitchableSource {
    slot: Arc<SharedSourceSlot>,
    active: Arc<AtomicBool>,
    channels: u16,
    sample_rate: u32,
}

impl Iterator for SwitchableSource {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if !self.active.load(Ordering::Acquire) {
            return None;
        }
        let mut guard = self.slot.source.lock().unwrap();
        let Some(ref mut src) = *guard else {
            return None;
        };
        match src.next() {
            Some(sample) => Some(sample),
            None => {
                self.slot.finished.store(true, Ordering::Release);
                *guard = None;
                None
            }
        }
    }
}

impl Source for SwitchableSource {
    fn current_frame_len(&self) -> Option<usize> {
        if !self.active.load(Ordering::Acquire) {
            return Some(0);
        }
        let guard = self.slot.source.lock().unwrap();
        guard.as_ref().and_then(|s| s.current_frame_len())
    }

    fn channels(&self) -> u16 {
        let guard = self.slot.source.lock().unwrap();
        guard.as_ref().map(|s| s.channels()).unwrap_or(self.channels)
    }

    fn sample_rate(&self) -> u32 {
        let guard = self.slot.source.lock().unwrap();
        guard
            .as_ref()
            .map(|s| s.sample_rate())
            .unwrap_or(self.sample_rate)
    }

    fn total_duration(&self) -> Option<Duration> {
        let guard = self.slot.source.lock().unwrap();
        guard.as_ref().and_then(|s| s.total_duration())
    }
}

fn current_os_volume() -> Option<(f64, bool)> {
    #[cfg(target_os = "windows")]
    {
        return windows::get_volume_state();
    }
    #[cfg(target_os = "linux")]
    {
        return linux::get_volume_state();
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

struct StreamInner {
    buf_start: u64,
    buf: VecDeque<u8>,
    prefix: Vec<u8>,
    total_pushed: u64,
    expected_len: Option<u64>,
    content_type: Option<String>,
    meta_ready: bool,
    pos: u64,
    eof: bool,
    closed: bool,
    error: Option<String>,
}

#[derive(Clone)]
struct StreamShared {
    lock: Arc<StdMutex<StreamInner>>,
    cvar: Arc<Condvar>,
}

impl StreamShared {
    fn new() -> Self {
        Self {
            lock: Arc::new(StdMutex::new(StreamInner {
                buf_start: 0,
                buf: VecDeque::with_capacity(64 * 1024),
                prefix: Vec::new(),
                total_pushed: 0,
                expected_len: None,
                content_type: None,
                meta_ready: false,
                pos: 0,
                eof: false,
                closed: false,
                error: None,
            })),
            cvar: Arc::new(Condvar::new()),
        }
    }

    fn set_meta(&self, len: Option<u64>, content_type: Option<String>) {
        let mut inner = self.lock.lock().unwrap();
        inner.expected_len = len;
        inner.content_type = content_type;
        inner.meta_ready = true;
        self.cvar.notify_all();
    }

    fn wait_meta(&self, timeout: Duration) -> (Option<u64>, Option<String>, bool) {
        let mut inner = self.lock.lock().unwrap();
        let deadline = std::time::Instant::now() + timeout;
        while !inner.meta_ready && !inner.closed && !inner.eof {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            if rem.is_zero() {
                break;
            }
            let (guard, res) = self.cvar.wait_timeout(inner, rem).unwrap();
            inner = guard;
            if res.timed_out() {
                break;
            }
        }
        (inner.expected_len, inner.content_type.clone(), inner.error.is_some())
    }

    fn read_chunk_at(&self, offset: u64, max_len: usize) -> io::Result<Vec<u8>> {
        let mut inner = self.lock.lock().unwrap();
        loop {
            if inner.closed {
                return Ok(Vec::new());
            }
            if offset < inner.buf_start {
                let p = offset as usize;
                if p < inner.prefix.len() {
                    let avail = inner.prefix.len() - p;
                    let n = avail.min(max_len);
                    return Ok(inner.prefix[p..p + n].to_vec());
                }
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "proxy reader offset behind discarded buffer",
                ));
            }
            let rel = (offset - inner.buf_start) as usize;
            if rel < inner.buf.len() {
                let avail = inner.buf.len() - rel;
                let n = avail.min(max_len);
                let out: Vec<u8> = inner.buf.iter().skip(rel).take(n).copied().collect();
                let next_offset = offset + n as u64;
                const KEEP_BEHIND_BYTES: u64 = 64 * 1024;
                if next_offset >= PREFIX_CACHE_BYTES as u64
                    && next_offset > inner.buf_start.saturating_add(KEEP_BEHIND_BYTES)
                {
                    let drop_count =
                        (next_offset - inner.buf_start - KEEP_BEHIND_BYTES) as usize;
                    let actual_drop = drop_count.min(inner.buf.len());
                    inner.buf.drain(..actual_drop);
                    inner.buf_start += actual_drop as u64;
                    self.cvar.notify_all();
                }
                return Ok(out);
            }
            if inner.eof {
                if let Some(ref err) = inner.error {
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, err.clone()));
                }
                return Ok(Vec::new());
            }
            inner = self.cvar.wait(inner).unwrap();
        }
    }

    fn push_chunk(&self, chunk: &[u8]) -> bool {
        let mut inner = self.lock.lock().unwrap();
        while !inner.closed && inner.buf.len() >= MAX_BUFFER_BYTES {
            inner = self.cvar.wait(inner).unwrap();
        }
        if inner.closed {
            return false;
        }
        if inner.prefix.len() < PREFIX_CACHE_BYTES {
            let need = PREFIX_CACHE_BYTES - inner.prefix.len();
            let take = need.min(chunk.len());
            inner.prefix.extend_from_slice(&chunk[..take]);
        }
        inner.buf.extend(chunk);
        inner.total_pushed += chunk.len() as u64;
        self.cvar.notify_all();
        true
    }

    fn finish(&self) {
        let mut inner = self.lock.lock().unwrap();
        inner.eof = true;
        self.cvar.notify_all();
    }

    fn fail(&self, reason: String) {
        let mut inner = self.lock.lock().unwrap();
        inner.error = Some(reason);
        inner.eof = true;
        self.cvar.notify_all();
    }

    fn snapshot_status(&self) -> (u64, Option<u64>, Option<String>) {
        let inner = self.lock.lock().unwrap();
        (inner.total_pushed, inner.expected_len, inner.error.clone())
    }

    fn close(&self) {
        let mut inner = self.lock.lock().unwrap();
        inner.closed = true;
        self.cvar.notify_all();
    }
}

struct StreamingAudioReader {
    shared: StreamShared,
}

impl Read for StreamingAudioReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut inner = self.shared.lock.lock().unwrap();
        loop {
            if inner.closed {
                return Ok(0);
            }
            if inner.pos < inner.buf_start {
                let p = inner.pos as usize;
                if p < inner.prefix.len() {
                    let avail = inner.prefix.len() - p;
                    let n = avail.min(out.len());
                    out[..n].copy_from_slice(&inner.prefix[p..p + n]);
                    inner.pos += n as u64;
                    return Ok(n);
                }
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "seeked past discarded stream prefix",
                ));
            }

            let rel = (inner.pos - inner.buf_start) as usize;
            if rel < inner.buf.len() {
                let avail = inner.buf.len() - rel;
                let n = avail.min(out.len());
                for (i, dst) in out[..n].iter_mut().enumerate() {
                    *dst = inner.buf[rel + i];
                }
                inner.pos += n as u64;

                const KEEP_BEHIND_BYTES: u64 = 64 * 1024;
                if inner.pos >= PREFIX_CACHE_BYTES as u64
                    && inner.pos > inner.buf_start.saturating_add(KEEP_BEHIND_BYTES)
                {
                    let drop_count =
                        (inner.pos - inner.buf_start - KEEP_BEHIND_BYTES) as usize;
                    let actual_drop = drop_count.min(inner.buf.len());
                    inner.buf.drain(..actual_drop);
                    inner.buf_start += actual_drop as u64;
                    self.shared.cvar.notify_all();
                }
                return Ok(n);
            }

            if inner.eof {
                return Ok(0);
            }

            inner = self.shared.cvar.wait(inner).unwrap();
        }
    }
}

impl Seek for StreamingAudioReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let mut inner = self.shared.lock.lock().unwrap();
        let max_pos = inner.buf_start + inner.buf.len() as u64;
        let target: i64 = match pos {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(delta) => (inner.pos as i64).saturating_add(delta),
            SeekFrom::End(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "cannot seek from end of live stream",
                ));
            }
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative seek position",
            ));
        }
        let target_u64 = target as u64;
        let in_buf = target_u64 >= inner.buf_start && target_u64 <= max_pos;
        let in_prefix = (target_u64 as usize) < inner.prefix.len();
        if target_u64 <= max_pos && (in_buf || in_prefix) {
            inner.pos = target_u64;
            Ok(target_u64)
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "cannot seek outside buffered stream range",
            ))
        }
    }
}

enum AudioCmd {
    InitOsControls { hwnd: Option<isize> },
    PlayStream {
        shared: StreamShared,
        title: Option<String>,
        artist: Option<String>,
        cover_url: Option<String>,
    },
    UpdateOsMeta {
        state: String,
        title: Option<String>,
        artist: Option<String>,
        cover_url: Option<String>,
    },
    Pause,
    Resume,
    Stop,
    SetVolume(f32),
    SetMute(bool),
    SetOutputDevice(Option<String>),
}

#[derive(Debug, Clone)]
struct RuntimeStatus {
    state: String, // "idle" | "playing" | "paused"
    media_title: Option<String>,
    media_artist: Option<String>,
    media_image_url: Option<String>,
    os_cover_url: Option<String>,
    volume_level: f64,
    is_volume_muted: bool,
}

impl Default for RuntimeStatus {
    fn default() -> Self {
        Self {
            state: "idle".to_string(),
            media_title: None,
            media_artist: None,
            media_image_url: None,
            os_cover_url: None,
            volume_level: 1.0,
            is_volume_muted: false,
        }
    }
}

fn build_entity_state(rt: &RuntimeStatus) -> EntityState {
    let mut attrs = serde_json::Map::new();
    if let Some(ref t) = rt.media_title {
        attrs.insert("media_title".to_string(), json!(t));
    }
    if let Some(ref a) = rt.media_artist {
        attrs.insert("media_artist".to_string(), json!(a));
    }
    if let Some(ref img) = rt.media_image_url {
        attrs.insert("entity_picture".to_string(), json!(img));
    }
    attrs.insert("volume_level".to_string(), json!(rt.volume_level));
    attrs.insert("is_volume_muted".to_string(), json!(rt.is_volume_muted));
    EntityState {
        key: "media".to_string(),
        state: json!(rt.state),
        attributes: Some(Value::Object(attrs)),
    }
}

pub struct MediaPlayerModule {
    config: Arc<RwLock<MediaPlayerConfig>>,
    ctx: Arc<RwLock<Option<ModuleContext>>>,
    runtime: Arc<RwLock<RuntimeStatus>>,
    audio_tx: std_mpsc::Sender<AudioCmd>,
    active_stream: Arc<Mutex<Option<StreamShared>>>,
    custom_child: Arc<Mutex<Option<Child>>>,
    proxy_port: Arc<tokio::sync::OnceCell<u16>>,
    proxy_streams: Arc<RwLock<std::collections::HashMap<u64, StreamShared>>>,
    play_gen: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
}

impl MediaPlayerModule {
    pub fn new(initial_config: MediaPlayerConfig) -> Self {
        let runtime = Arc::new(RwLock::new(RuntimeStatus::default()));
        let ctx: Arc<RwLock<Option<ModuleContext>>> = Arc::new(RwLock::new(None));
        let (audio_tx, audio_rx) = std_mpsc::channel::<AudioCmd>();

        let rt_clone = Arc::clone(&runtime);
        let ctx_clone = Arc::clone(&ctx);
        let tx_clone = audio_tx.clone();
        let init_device = initial_config
            .output_device
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        std::thread::Builder::new()
            .name("ha-pc-bridge-audio".to_string())
            .spawn(move || run_audio_thread(audio_rx, tx_clone, rt_clone, ctx_clone, init_device))
            .expect("failed to spawn audio playback thread");

        Self {
            config: Arc::new(RwLock::new(initial_config)),
            ctx,
            runtime,
            audio_tx,
            active_stream: Arc::new(Mutex::new(None)),
            custom_child: Arc::new(Mutex::new(None)),
            proxy_port: Arc::new(tokio::sync::OnceCell::new()),
            proxy_streams: Arc::new(RwLock::new(std::collections::HashMap::new())),
            play_gen: Arc::new(AtomicU64::new(0)),
            running: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_window_handle(&self, hwnd: isize) {
        let _ = self
            .audio_tx
            .send(AudioCmd::InitOsControls { hwnd: Some(hwnd) });
    }

    pub fn init_os_controls(&self, hwnd: Option<isize>) {
        let _ = self.audio_tx.send(AudioCmd::InitOsControls { hwnd });
    }

    pub async fn update_config(&self, cfg: MediaPlayerConfig) {
        let next_dev = cfg
            .output_device
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        *self.config.write().await = cfg;
        let _ = self.audio_tx.send(AudioCmd::SetOutputDevice(next_dev));
    }

    async fn emit_runtime(
        &self,
        state: &str,
        title: Option<String>,
        artist: Option<String>,
        cover_url: Option<String>,
        os_cover_url: Option<String>,
    ) {
        let snapshot_rt = {
            let mut rt = self.runtime.write().await;
            rt.state = state.to_string();
            rt.media_title = title.clone();
            rt.media_artist = artist.clone();
            rt.media_image_url = cover_url;
            rt.os_cover_url = os_cover_url.clone();
            rt.clone()
        };
        let _ = self.audio_tx.send(AudioCmd::UpdateOsMeta {
            state: state.to_string(),
            title,
            artist,
            cover_url: os_cover_url,
        });
        if let Some(c) = self.ctx.read().await.as_ref() {
            c.emit_state(build_entity_state(&snapshot_rt)).await;
        }
    }

    async fn ensure_stream_proxy(&self) -> anyhow::Result<u16> {
        let streams = Arc::clone(&self.proxy_streams);
        let port = self
            .proxy_port
            .get_or_try_init(|| async move {
                let app = Router::new()
                    .route("/stream/{id}/{filename}", get(handle_proxy_get).head(handle_proxy_head))
                    .with_state(streams);
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
                let port = listener.local_addr()?.port();
                tracing::info!("Media stream proxy listening on 127.0.0.1:{port}");
                tokio::spawn(async move {
                    if let Err(e) = axum::serve(listener, app).await {
                        tracing::error!("Media stream proxy exited: {e}");
                    }
                });
                Ok::<u16, anyhow::Error>(port)
            })
            .await?;
        Ok(*port)
    }

    async fn kill_custom_child(&self) {
        let mut guard = self.custom_child.lock().await;
        if let Some(mut child) = guard.take() {
            let _ = child.kill().await;
        }
    }

    async fn close_active_stream(&self) {
        let mut guard = self.active_stream.lock().await;
        if let Some(stream) = guard.take() {
            stream.close();
        }
    }

    async fn stop_all_players(&self) {
        self.play_gen.fetch_add(1, Ordering::SeqCst);
        self.close_active_stream().await;
        self.proxy_streams.write().await.clear();
        let _ = self.audio_tx.send(AudioCmd::Stop);
        self.kill_custom_child().await;
        self.emit_runtime("idle", None, None, None, None).await;
    }

    async fn play_media(&self, data: &Value) -> anyhow::Result<()> {
        let url = data
            .get("media_id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing media_id"))?
            .to_string();

        let extra = data.get("extra");
        let title = extra
            .and_then(|e| e.get("title"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| infer_title_from_url(&url));

        let artist = extra
            .and_then(|e| e.get("artist"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let cover_url = extra
            .and_then(|e| e.get("thumb").or_else(|| e.get("thumbnail")))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let cfg = self.config.read().await.clone();
        let play_id = self.play_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.close_active_stream().await;
        self.proxy_streams.write().await.clear();
        let _ = self.audio_tx.send(AudioCmd::Stop);
        self.kill_custom_child().await;

        let shared = StreamShared::new();
        *self.active_stream.lock().await = Some(shared.clone());

        let auto_resume = cfg.auto_resume_on_disconnect;

        if cfg.mode == "custom" && !cfg.custom_command.trim().is_empty() {
            let proxy_port = self.ensure_stream_proxy().await?;
            self.proxy_streams
                .write()
                .await
                .insert(play_id, shared.clone());
            let filename = infer_title_from_url(&url).unwrap_or_else(|| "stream.mp3".to_string());
            let proxy_url = format!("http://127.0.0.1:{proxy_port}/stream/{play_id}/{filename}");

            spawn_upstream_stream(
                url.clone(),
                shared.clone(),
                play_id,
                Arc::clone(&self.play_gen),
                auto_resume,
                None,
            );

            return self
                .launch_custom_player(
                    &cfg.custom_command,
                    &proxy_url,
                    title,
                    artist,
                    cover_url,
                    shared,
                    play_id,
                )
                .await;
        }

        // Built-in simple audio player: stream HTTP chunks into rodio via shared upstream engine.
        let audio_tx = self.audio_tx.clone();
        let play_gen = Arc::clone(&self.play_gen);
        let ctx = Arc::clone(&self.ctx);
        let runtime = Arc::clone(&self.runtime);

        {
            let mut rt = runtime.write().await;
            rt.state = "playing".to_string();
            rt.media_title = title.clone();
            rt.media_artist = artist.clone();
            rt.media_image_url = cover_url.clone();
            rt.os_cover_url = cover_url.clone();
            let snap = rt.clone();
            drop(rt);
            if let Some(c) = ctx.read().await.as_ref() {
                c.emit_state(build_entity_state(&snap)).await;
            }
        }

        if let Some(ref u) = cover_url {
            let u = u.clone();
            let play_gen_cov = Arc::clone(&play_gen);
            let runtime_cov = Arc::clone(&runtime);
            let audio_tx_cov = audio_tx.clone();
            tokio::spawn(async move {
                let Ok(client) = reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(5))
                    .build()
                else {
                    return;
                };
                if let Some(local_path) = download_cover_to_temp(&client, &u).await {
                    if play_gen_cov.load(Ordering::SeqCst) != play_id {
                        return;
                    }
                    let (st, t, a) = {
                        let mut rt = runtime_cov.write().await;
                        rt.os_cover_url = Some(local_path.clone());
                        (rt.state.clone(), rt.media_title.clone(), rt.media_artist.clone())
                    };
                    let _ = audio_tx_cov.send(AudioCmd::UpdateOsMeta {
                        state: st,
                        title: t,
                        artist: a,
                        cover_url: Some(local_path),
                    });
                }
            });
        }

        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<()>();
        spawn_upstream_stream(
            url,
            shared.clone(),
            play_id,
            Arc::clone(&play_gen),
            auto_resume,
            Some(ready_tx),
        );

        let shared_for_audio = shared.clone();
        tokio::spawn(async move {
            if ready_rx.await.is_ok() && play_gen.load(Ordering::SeqCst) == play_id {
                let os_cover = runtime.read().await.os_cover_url.clone();
                let _ = audio_tx.send(AudioCmd::PlayStream {
                    shared: shared_for_audio,
                    title,
                    artist,
                    cover_url: os_cover,
                });
            } else if play_gen.load(Ordering::SeqCst) == play_id {
                let snap = {
                    let mut rt = runtime.write().await;
                    rt.state = "idle".to_string();
                    rt.media_title = None;
                    rt.media_artist = None;
                    rt.media_image_url = None;
                    rt.os_cover_url = None;
                    rt.clone()
                };
                let _ = audio_tx.send(AudioCmd::UpdateOsMeta {
                    state: "idle".to_string(),
                    title: None,
                    artist: None,
                    cover_url: None,
                });
                if let Some(c) = ctx.read().await.as_ref() {
                    c.emit_state(build_entity_state(&snap)).await;
                }
            }
        });

        Ok(())
    }

    async fn launch_custom_player(
        &self,
        template: &str,
        url: &str,
        title: Option<String>,
        artist: Option<String>,
        cover_url: Option<String>,
        shared: StreamShared,
        play_id: u64,
    ) -> anyhow::Result<()> {
        let local_cover = match cover_url {
            Some(ref u) => {
                let c = reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(5))
                    .build()
                    .ok();
                if let Some(ref client) = c {
                    download_cover_to_temp(client, u)
                        .await
                        .or_else(|| Some(u.clone()))
                } else {
                    Some(u.clone())
                }
            }
            None => None,
        };

        let parts = build_custom_command_args(template, url);
        let Some((program, args)) = parts.split_first() else {
            anyhow::bail!("Custom player command is empty");
        };

        let mut cmd = Command::new(program);
        cmd.args(args);
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        tracing::info!("Launching custom player '{program}' with proxy URL {url}");
        let child = cmd
            .spawn()
            .map_err(|e| anyhow::anyhow!("Failed to launch custom player '{program}': {e}"))?;

        *self.custom_child.lock().await = Some(child);
        self.emit_runtime("playing", title, artist, cover_url, local_cover)
            .await;

        let custom_child = Arc::clone(&self.custom_child);
        let play_gen = Arc::clone(&self.play_gen);
        let runtime = Arc::clone(&self.runtime);
        let ctx = Arc::clone(&self.ctx);
        let audio_tx = self.audio_tx.clone();
        let proxy_streams = Arc::clone(&self.proxy_streams);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(400)).await;
                if play_gen.load(Ordering::SeqCst) != play_id {
                    break;
                }
                let exit_status = {
                    let mut guard = custom_child.lock().await;
                    match guard.as_mut() {
                        Some(child) => match child.try_wait() {
                            Ok(Some(st)) => {
                                *guard = None;
                                Some(Ok(st))
                            }
                            Err(e) => {
                                *guard = None;
                                Some(Err(e))
                            }
                            Ok(None) => None,
                        },
                        None => Some(Err(io::Error::new(io::ErrorKind::Other, "child missing"))),
                    }
                };
                if let Some(exit_res) = exit_status {
                    proxy_streams.write().await.remove(&play_id);
                    let (pushed, expected, stream_err) = shared.snapshot_status();
                    if stream_err.is_some()
                        || expected.is_some_and(|e| pushed < e)
                        || matches!(exit_res, Ok(ref s) if !s.success())
                    {
                        tracing::warn!(
                            "Custom player exited abnormally (exit={exit_res:?}, pushed={pushed}, expected={expected:?}, stream_error={stream_err:?})"
                        );
                    } else {
                        tracing::info!(
                            "Custom player completed normally (pushed={pushed} bytes)"
                        );
                    }
                    shared.close();
                    if play_gen.load(Ordering::SeqCst) == play_id {
                        let snapshot_rt = {
                            let mut rt = runtime.write().await;
                            rt.state = "idle".to_string();
                            rt.media_title = None;
                            rt.media_artist = None;
                            rt.media_image_url = None;
                            rt.os_cover_url = None;
                            rt.clone()
                        };
                        let _ = audio_tx.send(AudioCmd::UpdateOsMeta {
                            state: "idle".to_string(),
                            title: None,
                            artist: None,
                            cover_url: None,
                        });
                        if let Some(c) = ctx.read().await.as_ref() {
                            c.emit_state(build_entity_state(&snapshot_rt)).await;
                        }
                    }
                    break;
                }
            }
        });

        Ok(())
    }
}

fn spawn_upstream_stream(
    url: String,
    shared: StreamShared,
    play_id: u64,
    play_gen: Arc<AtomicU64>,
    auto_resume: bool,
    mut ready_tx: Option<tokio::sync::oneshot::Sender<()>>,
) {
    tokio::spawn(async move {
        tracing::info!("Upstream media stream starting: {url} (auto_resume={auto_resume})");
        let client = match reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("Failed to build HTTP client: {e}");
                tracing::error!("{msg}");
                shared.fail(msg);
                return;
            }
        };

        const MAX_STREAM_RETRIES: u32 = 5;
        let max_init_attempts = if auto_resume { MAX_STREAM_RETRIES + 1 } else { 1 };
        let mut resp_opt: Option<reqwest::Response> = None;
        let mut last_err = String::new();

        for attempt in 1..=max_init_attempts {
            if play_gen.load(Ordering::SeqCst) != play_id {
                shared.close();
                return;
            }
            match client.get(&url).send().await {
                Ok(r) if r.status().is_success() => {
                    resp_opt = Some(r);
                    break;
                }
                Ok(r) => {
                    last_err = format!("HTTP {}", r.status());
                    tracing::warn!(
                        "Media URL '{url}' returned {last_err} (attempt {attempt}/{max_init_attempts})"
                    );
                }
                Err(e) => {
                    last_err = e.to_string();
                    tracing::warn!(
                        "Failed to connect to media URL '{url}': {last_err} (attempt {attempt}/{max_init_attempts})"
                    );
                }
            }
            if attempt < max_init_attempts {
                let backoff = Duration::from_millis(500 * (1u64 << (attempt - 1).min(3)));
                tokio::time::sleep(backoff).await;
            }
        }

        let mut resp = match resp_opt {
            Some(r) => r,
            None => {
                shared.fail(format!("initial connect failed: {last_err}"));
                return;
            }
        };

        if play_gen.load(Ordering::SeqCst) != play_id {
            shared.close();
            return;
        }

        let mut total_len: Option<u64> = resp.content_length();
        let content_type: Option<String> = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        shared.set_meta(total_len, content_type);

        const PREBUFFER_BYTES: usize = 64 * 1024;
        let mut buffered_bytes: usize = 0;
        let mut downloaded: u64 = 0;
        let mut retries: u32 = 0;

        loop {
            if play_gen.load(Ordering::SeqCst) != play_id {
                shared.close();
                break;
            }

            let interruption_reason: Option<String> = match resp.chunk().await {
                Ok(Some(chunk)) => {
                    retries = 0;
                    downloaded = downloaded.saturating_add(chunk.len() as u64);
                    buffered_bytes = buffered_bytes.saturating_add(chunk.len());
                    let shared_for_push = shared.clone();
                    let ok = tokio::task::spawn_blocking(move || {
                        shared_for_push.push_chunk(&chunk)
                    })
                    .await
                    .unwrap_or(false);
                    if !ok {
                        break;
                    }
                    if buffered_bytes >= PREBUFFER_BYTES {
                        if let Some(tx) = ready_tx.take() {
                            let _ = tx.send(());
                        }
                    }
                    continue;
                }
                Ok(None) => {
                    if downloaded == 0 {
                        Some("upstream returned empty stream (0 bytes)".to_string())
                    } else if let Some(expected) = total_len {
                        if downloaded < expected {
                            Some(format!("unexpected EOF at {downloaded}/{expected} bytes"))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                Err(e) => Some(e.to_string()),
            };

            let Some(reason) = interruption_reason else {
                tracing::info!(
                    "Upstream stream completed normally for '{url}' ({downloaded} bytes)"
                );
                shared.finish();
                if buffered_bytes > 0 {
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(());
                    }
                }
                break;
            };

            if auto_resume && retries < MAX_STREAM_RETRIES {
                retries += 1;
                let backoff = Duration::from_millis(500 * (1u64 << (retries - 1).min(3)));
                tracing::warn!(
                    "Upstream stream interrupted for '{url}' at {downloaded}/{total_len:?} ({reason}); attempting resume ({retries}/{MAX_STREAM_RETRIES}) in {backoff:?}"
                );
                tokio::time::sleep(backoff).await;
                if play_gen.load(Ordering::SeqCst) != play_id {
                    shared.close();
                    break;
                }
                if downloaded == 0 {
                    match client.get(&url).send().await {
                        Ok(r) if r.status().is_success() => {
                            total_len = r.content_length();
                            let ct = r
                                .headers()
                                .get(reqwest::header::CONTENT_TYPE)
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string);
                            shared.set_meta(total_len, ct);
                            resp = r;
                            continue;
                        }
                        Ok(r) => {
                            tracing::warn!("Retry failed for '{url}': HTTP {}", r.status());
                        }
                        Err(e) => {
                            tracing::warn!("Retry request failed for '{url}': {e}");
                        }
                    }
                } else {
                    match client
                        .get(&url)
                        .header(reqwest::header::RANGE, format!("bytes={downloaded}-"))
                        .send()
                        .await
                    {
                        Ok(r) if r.status() == reqwest::StatusCode::PARTIAL_CONTENT => {
                            resp = r;
                            continue;
                        }
                        Ok(mut r) if r.status() == reqwest::StatusCode::OK => {
                            tracing::info!(
                                "Server returned 200 OK (no Range); skipping {downloaded} already-buffered bytes to resume"
                            );
                            let mut to_skip = downloaded;
                            let mut skip_ok = true;
                            while to_skip > 0 {
                                if play_gen.load(Ordering::SeqCst) != play_id {
                                    shared.close();
                                    return;
                                }
                                match r.chunk().await {
                                    Ok(Some(c)) => {
                                        if (c.len() as u64) <= to_skip {
                                            to_skip -= c.len() as u64;
                                        } else {
                                            let tail = c.slice((to_skip as usize)..);
                                            to_skip = 0;
                                            downloaded = downloaded.saturating_add(tail.len() as u64);
                                            let shared_for_push = shared.clone();
                                            let _ = tokio::task::spawn_blocking(move || {
                                                shared_for_push.push_chunk(&tail)
                                            })
                                            .await;
                                        }
                                    }
                                    Ok(None) | Err(_) => {
                                        skip_ok = false;
                                        break;
                                    }
                                }
                            }
                            if skip_ok {
                                resp = r;
                                continue;
                            }
                        }
                        Ok(r) => {
                            tracing::warn!("Resume failed for '{url}': HTTP {}", r.status());
                        }
                        Err(e) => {
                            tracing::warn!("Resume request failed for '{url}': {e}");
                        }
                    }
                }
            }

            tracing::error!(
                "Upstream stream aborted abnormally for '{url}' at {downloaded}/{total_len:?}: {reason}"
            );
            shared.fail(reason);
            if buffered_bytes > 0 {
                if let Some(tx) = ready_tx.take() {
                    let _ = tx.send(());
                }
            }
            break;
        }
    });
}

async fn handle_proxy_head(
    AxumPath((id, _filename)): AxumPath<(u64, String)>,
    AxumState(streams): AxumState<Arc<RwLock<std::collections::HashMap<u64, StreamShared>>>>,
) -> Response {
    let shared = streams.read().await.get(&id).cloned();
    let Some(shared) = shared else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::empty())
            .unwrap();
    };
    let (expected_len, content_type, failed) =
        tokio::task::spawn_blocking(move || shared.wait_meta(Duration::from_secs(15)))
            .await
            .unwrap_or((None, None, true));
    if failed && expected_len.is_none() && content_type.is_none() {
        return Response::builder()
            .status(StatusCode::BAD_GATEWAY)
            .body(Body::empty())
            .unwrap();
    }
    let mut headers = HeaderMap::new();
    let ct = content_type.unwrap_or_else(|| "audio/mpeg".to_string());
    if let Ok(v) = HeaderValue::from_str(&ct) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    if let Some(len) = expected_len {
        if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
            headers.insert(header::CONTENT_LENGTH, v);
        }
    }
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("none"));
    let mut resp = Response::new(Body::empty());
    *resp.headers_mut() = headers;
    resp
}

async fn handle_proxy_get(
    AxumPath((id, _filename)): AxumPath<(u64, String)>,
    AxumState(streams): AxumState<Arc<RwLock<std::collections::HashMap<u64, StreamShared>>>>,
) -> Response {
    let shared = streams.read().await.get(&id).cloned();
    let Some(shared) = shared else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::empty())
            .unwrap();
    };
    let shared_meta = shared.clone();
    let (expected_len, content_type, failed) =
        tokio::task::spawn_blocking(move || shared_meta.wait_meta(Duration::from_secs(15)))
            .await
            .unwrap_or((None, None, true));
    if failed && expected_len.is_none() && content_type.is_none() {
        return Response::builder()
            .status(StatusCode::BAD_GATEWAY)
            .body(Body::empty())
            .unwrap();
    }

    let body_stream = stream::unfold((shared, 0u64, false), |(shared, offset, done)| async move {
        if done {
            return None;
        }
        let s = shared.clone();
        let res = tokio::task::spawn_blocking(move || s.read_chunk_at(offset, 32 * 1024)).await;
        match res {
            Ok(Ok(bytes)) if bytes.is_empty() => None,
            Ok(Ok(bytes)) => {
                let next_offset = offset + bytes.len() as u64;
                Some((
                    Ok::<axum::body::Bytes, io::Error>(axum::body::Bytes::from(bytes)),
                    (shared, next_offset, false),
                ))
            }
            Ok(Err(e)) => Some((Err(e), (shared, offset, true))),
            Err(e) => Some((
                Err(io::Error::new(io::ErrorKind::Other, e.to_string())),
                (shared, offset, true),
            )),
        }
    });

    let mut headers = HeaderMap::new();
    let ct = content_type.unwrap_or_else(|| "audio/mpeg".to_string());
    if let Ok(v) = HeaderValue::from_str(&ct) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    if let Some(len) = expected_len {
        if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
            headers.insert(header::CONTENT_LENGTH, v);
        }
    }
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("none"));
    let mut resp = Response::new(Body::from_stream(body_stream));
    *resp.headers_mut() = headers;
    resp
}

async fn download_cover_to_temp(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() {
        return None;
    }
    // Convert any format (including YouTube WebP) into JPEG so Windows SMTC displays it reliably.
    let path = std::env::temp_dir().join("ha_pc_bridge_cover.jpg");
    let path_clone = path.clone();
    let converted = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let img = image::load_from_memory(&bytes)?;
        img.to_rgb8()
            .save_with_format(&path_clone, image::ImageFormat::Jpeg)?;
        Ok(())
    })
    .await
    .ok()?
    .is_ok();
    if !converted {
        return None;
    }
    Some(format!("file://{}", path.display()))
}

fn infer_title_from_url(url: &str) -> Option<String> {
    let without_query = url.split('?').next().unwrap_or(url);
    let last = without_query.rsplit('/').next().unwrap_or("");
    if last.is_empty() {
        None
    } else {
        Some(last.to_string())
    }
}

fn build_custom_command_args(template: &str, url: &str) -> Vec<String> {
    let raw_parts = split_command_line(template);
    if raw_parts.is_empty() {
        return Vec::new();
    }
    let mut replaced = false;
    let mut out = Vec::with_capacity(raw_parts.len() + 1);
    for part in raw_parts {
        if part.contains("{url}") {
            replaced = true;
            out.push(part.replace("{url}", url));
        } else {
            out.push(part);
        }
    }
    if !replaced {
        out.push(url.to_string());
    }
    out
}

fn split_command_line(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for c in input.trim().chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
            }
            ch if ch.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            ch => {
                current.push(ch);
            }
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

fn update_souvlaki(
    controls: &mut Option<MediaControls>,
    state: &str,
    title: Option<&str>,
    artist: Option<&str>,
    cover_url: Option<&str>,
) {
    let Some(ctrl) = controls.as_mut() else {
        return;
    };
    let playback = match state {
        "playing" => MediaPlayback::Playing { progress: None },
        "paused" => MediaPlayback::Paused { progress: None },
        _ => MediaPlayback::Stopped,
    };
    let _ = ctrl.set_playback(playback);
    if state == "idle" {
        if let Err(e) = ctrl.set_metadata(MediaMetadata {
            title: None,
            artist: None,
            album: None,
            cover_url: None,
            ..Default::default()
        }) {
            tracing::warn!("SMTC clear metadata failed: {e:?}");
        }
    } else if let Err(e) = ctrl.set_metadata(MediaMetadata {
        title,
        artist,
        album: Some("Home Assistant"),
        cover_url,
        ..Default::default()
    }) {
        tracing::warn!("SMTC set_metadata failed: {e:?}");
    }
}

fn run_audio_thread(
    rx: std_mpsc::Receiver<AudioCmd>,
    self_tx: std_mpsc::Sender<AudioCmd>,
    runtime: Arc<RwLock<RuntimeStatus>>,
    ctx: Arc<RwLock<Option<ModuleContext>>>,
    mut preferred_device: Option<String>,
) {
    let mut audio_out: Option<(OutputStream, OutputStreamHandle)> = None;
    let mut last_device_id = current_default_audio_device_id();

    let mut controls: Option<MediaControls> = None;
    let mut sink: Option<Sink> = None;
    let mut active_shared: Option<StreamShared> = None;
    let mut active_slot: Option<Arc<SharedSourceSlot>> = None;
    let mut active_flag: Option<Arc<AtomicBool>> = None;
    let mut is_paused = false;
    let mut was_active = false;
    let mut tick_count: u64 = 0;
    let mut current_vol: f32 = 1.0;
    let mut current_muted: bool = false;
    let mut current_title: Option<String> = None;
    let mut current_artist: Option<String> = None;
    let mut current_cover: Option<String> = None;

    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(cmd) => match cmd {
                AudioCmd::InitOsControls { hwnd } => {
                    if controls.is_none() {
                        let cfg = PlatformConfig {
                            dbus_name: "ha_pc_bridge",
                            display_name: "HA PC Bridge",
                            hwnd: hwnd.map(|h| h as *mut std::ffi::c_void),
                        };
                        match MediaControls::new(cfg) {
                            Ok(mut ctrl) => {
                                let tx_ev = self_tx.clone();
                                let rt_ev = Arc::clone(&runtime);
                                let ctx_ev = Arc::clone(&ctx);
                                let _ = ctrl.attach(move |event: MediaControlEvent| match event {
                                    MediaControlEvent::Play => {
                                        let _ = tx_ev.send(AudioCmd::Resume);
                                        if let Ok(mut rt) = rt_ev.try_write() {
                                            rt.state = "playing".to_string();
                                            let _ = tx_ev.send(AudioCmd::UpdateOsMeta {
                                                state: "playing".to_string(),
                                                title: rt.media_title.clone(),
                                                artist: rt.media_artist.clone(),
                                                cover_url: rt.media_image_url.clone(),
                                            });
                                            if let Ok(g) = ctx_ev.try_read() {
                                                if let Some(c) = g.as_ref() {
                                                    c.try_emit_state(build_entity_state(&rt));
                                                }
                                            }
                                        }
                                    }
                                    MediaControlEvent::Pause => {
                                        let _ = tx_ev.send(AudioCmd::Pause);
                                        if let Ok(mut rt) = rt_ev.try_write() {
                                            rt.state = "paused".to_string();
                                            let _ = tx_ev.send(AudioCmd::UpdateOsMeta {
                                                state: "paused".to_string(),
                                                title: rt.media_title.clone(),
                                                artist: rt.media_artist.clone(),
                                                cover_url: rt.media_image_url.clone(),
                                            });
                                            if let Ok(g) = ctx_ev.try_read() {
                                                if let Some(c) = g.as_ref() {
                                                    c.try_emit_state(build_entity_state(&rt));
                                                }
                                            }
                                        }
                                    }
                                    MediaControlEvent::Toggle => {
                                        if let Ok(mut rt) = rt_ev.try_write() {
                                            let next = if rt.state == "playing" {
                                                let _ = tx_ev.send(AudioCmd::Pause);
                                                "paused"
                                            } else {
                                                let _ = tx_ev.send(AudioCmd::Resume);
                                                "playing"
                                            };
                                            rt.state = next.to_string();
                                            let _ = tx_ev.send(AudioCmd::UpdateOsMeta {
                                                state: next.to_string(),
                                                title: rt.media_title.clone(),
                                                artist: rt.media_artist.clone(),
                                                cover_url: rt.media_image_url.clone(),
                                            });
                                            if let Ok(g) = ctx_ev.try_read() {
                                                if let Some(c) = g.as_ref() {
                                                    c.try_emit_state(build_entity_state(&rt));
                                                }
                                            }
                                        }
                                    }
                                    MediaControlEvent::Stop => {
                                        let _ = tx_ev.send(AudioCmd::Stop);
                                        if let Ok(mut rt) = rt_ev.try_write() {
                                            rt.state = "idle".to_string();
                                            rt.media_title = None;
                                            rt.media_artist = None;
                                            rt.media_image_url = None;
                                            let _ = tx_ev.send(AudioCmd::UpdateOsMeta {
                                                state: "idle".to_string(),
                                                title: None,
                                                artist: None,
                                                cover_url: None,
                                            });
                                            if let Ok(g) = ctx_ev.try_read() {
                                                if let Some(c) = g.as_ref() {
                                                    c.try_emit_state(build_entity_state(&rt));
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                });
                                controls = Some(ctrl);
                            }
                            Err(e) => {
                                tracing::warn!("Failed to initialize OS MediaControls: {e:?}");
                            }
                        }
                    }
                }
                AudioCmd::PlayStream {
                    shared,
                    title,
                    artist,
                    cover_url,
                } => {
                    if let Some(old_flag) = active_flag.take() {
                        old_flag.store(false, Ordering::Release);
                    }
                    active_slot = None;
                    if let Some(old) = sink.take() {
                        old.stop();
                    }
                    is_paused = false;
                    current_title = title;
                    current_artist = artist;
                    current_cover = cover_url;
                    update_souvlaki(
                        &mut controls,
                        "playing",
                        current_title.as_deref(),
                        current_artist.as_deref(),
                        current_cover.as_deref(),
                    );
                    let dev_id = current_default_audio_device_id();
                    if audio_out.is_none()
                        || (preferred_device.is_none() && dev_id.is_some() && dev_id != last_device_id)
                    {
                        audio_out = open_output_for(preferred_device.as_deref());
                        last_device_id = dev_id;
                    }
                    if audio_out.is_some() {
                        let reader = StreamingAudioReader {
                            shared: shared.clone(),
                        };
                        match Decoder::new(reader) {
                            Ok(source) => {
                                let channels = source.channels();
                                let sample_rate = source.sample_rate();
                                let slot = Arc::new(SharedSourceSlot {
                                    source: StdMutex::new(Some(Box::new(source))),
                                    finished: AtomicBool::new(false),
                                });
                                let sink_res = audio_out
                                    .as_ref()
                                    .and_then(|(_, h)| Sink::try_new(h).ok());
                                let new_sink_res = match sink_res {
                                    Some(s) => Ok(s),
                                    None => {
                                        audio_out = open_output_for(preferred_device.as_deref());
                                        last_device_id = current_default_audio_device_id();
                                        match audio_out.as_ref() {
                                            Some((_, h)) => Sink::try_new(h)
                                                .map_err(|e| e.to_string()),
                                            None => Err("no output device".to_string()),
                                        }
                                    }
                                };
                                match new_sink_res {
                                    Ok(new_sink) => {
                                        let flag = Arc::new(AtomicBool::new(true));
                                        new_sink.set_volume(if current_muted { 0.0 } else { current_vol });
                                        new_sink.append(SwitchableSource {
                                            slot: Arc::clone(&slot),
                                            active: Arc::clone(&flag),
                                            channels,
                                            sample_rate,
                                        });
                                        new_sink.play();
                                        sink = Some(new_sink);
                                        active_slot = Some(slot);
                                        active_flag = Some(flag);
                                        active_shared = Some(shared.clone());
                                        was_active = true;
                                    }
                                    Err(e) => {
                                        tracing::warn!("Failed to create rodio sink: {e}");
                                        shared.close();
                                        was_active = true;
                                    }
                                }
                            }
                            Err(e) => {
                                tracing::warn!("Failed to decode audio stream: {e}");
                                shared.close();
                                was_active = true;
                            }
                        }
                    } else {
                        shared.close();
                        was_active = true;
                    }
                }
                AudioCmd::UpdateOsMeta {
                    state,
                    title,
                    artist,
                    cover_url,
                } => {
                    current_title = title;
                    current_artist = artist;
                    current_cover = cover_url;
                    update_souvlaki(
                        &mut controls,
                        &state,
                        current_title.as_deref(),
                        current_artist.as_deref(),
                        current_cover.as_deref(),
                    );
                }
                AudioCmd::Pause => {
                    is_paused = true;
                    if let Some(ref s) = sink {
                        s.pause();
                    }
                }
                AudioCmd::Resume => {
                    is_paused = false;
                    if let Some(ref s) = sink {
                        s.play();
                    }
                }
                AudioCmd::Stop => {
                    if let Some(old_flag) = active_flag.take() {
                        old_flag.store(false, Ordering::Release);
                    }
                    active_slot = None;
                    if let Some(old) = sink.take() {
                        old.stop();
                    }
                    audio_out = None;
                    is_paused = false;
                    active_shared = None;
                    was_active = false;
                    current_title = None;
                    current_artist = None;
                    current_cover = None;
                    update_souvlaki(&mut controls, "idle", None, None, None);
                }
                AudioCmd::SetVolume(v) => {
                    current_vol = v.clamp(0.0, 1.0);
                    if let Some(ref s) = sink {
                        s.set_volume(if current_muted { 0.0 } else { current_vol });
                    }
                }
                AudioCmd::SetMute(m) => {
                    current_muted = m;
                    if let Some(ref s) = sink {
                        s.set_volume(if current_muted { 0.0 } else { current_vol });
                    }
                }
                AudioCmd::SetOutputDevice(next_dev) => {
                    let normalized = next_dev
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    if normalized != preferred_device {
                        tracing::info!(
                            "Preferred audio output device updated: {preferred_device:?} -> {normalized:?}"
                        );
                        preferred_device = normalized;
                        last_device_id = current_default_audio_device_id();
                        if was_active {
                            if let Some(ref slot) = active_slot {
                                if !slot.finished.load(Ordering::Acquire) {
                                    if let Some(old_flag) = active_flag.take() {
                                        old_flag.store(false, Ordering::Release);
                                    }
                                    if let Some(old_sink) = sink.take() {
                                        old_sink.stop();
                                    }
                                    audio_out = open_output_for(preferred_device.as_deref());
                                    if let Some((_, ref h)) = audio_out {
                                        match Sink::try_new(h) {
                                            Ok(new_sink) => {
                                                let flag = Arc::new(AtomicBool::new(true));
                                                let guard = slot.source.lock().unwrap();
                                                let (channels, sample_rate) = guard
                                                    .as_ref()
                                                    .map(|s| (s.channels(), s.sample_rate()))
                                                    .unwrap_or((2, 44100));
                                                drop(guard);
                                                new_sink.set_volume(if current_muted { 0.0 } else { current_vol });
                                                new_sink.append(SwitchableSource {
                                                    slot: Arc::clone(slot),
                                                    active: Arc::clone(&flag),
                                                    channels,
                                                    sample_rate,
                                                });
                                                if is_paused {
                                                    new_sink.pause();
                                                } else {
                                                    new_sink.play();
                                                }
                                                sink = Some(new_sink);
                                                active_flag = Some(flag);
                                            }
                                            Err(e) => {
                                                tracing::warn!("Failed to switch rodio sink to selected device: {e}");
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            audio_out = None;
                        }
                    }
                }
            },
            Err(std_mpsc::RecvTimeoutError::Timeout) => {}
            Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
        }

        tick_count = tick_count.wrapping_add(1);
        if preferred_device.is_none() && tick_count % 4 == 0 {
            let dev_id = current_default_audio_device_id();
            if dev_id.is_some() && dev_id != last_device_id {
                tracing::info!(
                    "Default audio output device changed ({last_device_id:?} -> {dev_id:?}); switching output stream"
                );
                last_device_id = dev_id;
                if was_active {
                    if let Some(ref slot) = active_slot {
                        if !slot.finished.load(Ordering::Acquire) {
                            if let Some(old_flag) = active_flag.take() {
                                old_flag.store(false, Ordering::Release);
                            }
                            if let Some(old_sink) = sink.take() {
                                old_sink.stop();
                            }
                            audio_out = open_output_for(None);
                            if let Some((_, ref h)) = audio_out {
                                match Sink::try_new(h) {
                                    Ok(new_sink) => {
                                        let flag = Arc::new(AtomicBool::new(true));
                                        let guard = slot.source.lock().unwrap();
                                        let (channels, sample_rate) = guard
                                            .as_ref()
                                            .map(|s| (s.channels(), s.sample_rate()))
                                            .unwrap_or((2, 44100));
                                        drop(guard);
                                        new_sink.set_volume(if current_muted { 0.0 } else { current_vol });
                                        new_sink.append(SwitchableSource {
                                            slot: Arc::clone(slot),
                                            active: Arc::clone(&flag),
                                            channels,
                                            sample_rate,
                                        });
                                        if is_paused {
                                            new_sink.pause();
                                        } else {
                                            new_sink.play();
                                        }
                                        sink = Some(new_sink);
                                        active_flag = Some(flag);
                                    }
                                    Err(e) => {
                                        tracing::warn!("Failed to switch rodio sink to new device: {e}");
                                    }
                                }
                            }
                        }
                    }
                } else {
                    audio_out = None;
                }
            }
        }

        if was_active {
            let is_done = sink.as_ref().map(|s| s.empty()).unwrap_or(true);
            if is_done {
                if let Some(old_flag) = active_flag.take() {
                    old_flag.store(false, Ordering::Release);
                }
                active_slot = None;
                sink = None;
                audio_out = None;
                is_paused = false;
                was_active = false;
                if let Some(shared_stream) = active_shared.take() {
                    let (pushed, expected, err) = shared_stream.snapshot_status();
                    if err.is_some() || expected.is_some_and(|e| pushed < e) {
                        tracing::warn!(
                            "Built-in playback stopped prematurely (pushed={pushed}, expected={expected:?}, error={err:?})"
                        );
                    } else {
                        tracing::info!(
                            "Built-in playback completed normally (pushed={pushed} bytes)"
                        );
                    }
                }
                current_title = None;
                current_artist = None;
                current_cover = None;
                update_souvlaki(&mut controls, "idle", None, None, None);
                if let Ok(mut rt) = runtime.try_write() {
                    rt.state = "idle".to_string();
                    rt.media_title = None;
                    rt.media_artist = None;
                    rt.media_image_url = None;
                    if let Ok(guard) = ctx.try_read() {
                        if let Some(c) = guard.as_ref() {
                            c.try_emit_state(build_entity_state(&rt));
                        }
                    }
                }
            }
        }
    }
}

#[async_trait]
impl PcModule for MediaPlayerModule {
    fn id(&self) -> &'static str {
        "media_player"
    }

    fn name(&self) -> &'static str {
        "Media Player"
    }

    fn description(&self) -> &'static str {
        "Control media playback and system volume from Home Assistant."
    }

    fn is_supported(&self) -> bool {
        cfg!(any(target_os = "windows", target_os = "linux"))
    }

    fn manifest(&self) -> Vec<EntityDecl> {
        vec![EntityDecl {
            key: "media".to_string(),
            platform: "media_player".to_string(),
            name: None,
            device_class: None,
            entity_category: None,
            unit_of_measurement: None,
            state_class: None,
            icon: Some("mdi:play-pause".to_string()),
            features: Some(vec![
                "play".to_string(),
                "pause".to_string(),
                "stop".to_string(),
                "next".to_string(),
                "previous".to_string(),
                "volume_set".to_string(),
                "volume_mute".to_string(),
                "play_media".to_string(),
                "browse_media".to_string(),
            ]),
            min: None,
            max: None,
            step: None,
        }]
    }

    async fn start(&self, ctx: ModuleContext) {
        *self.ctx.write().await = Some(ctx.clone());
        self.running.store(true, Ordering::SeqCst);

        // Emit initial state with built-in player's own independent volume & mute state
        let init_rt = self.runtime.read().await.clone();
        let _ = self.audio_tx.send(AudioCmd::SetVolume(init_rt.volume_level as f32));
        let _ = self.audio_tx.send(AudioCmd::SetMute(init_rt.is_volume_muted));
        ctx.emit_state(build_entity_state(&init_rt)).await;
    }

    async fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.stop_all_players().await;
        *self.ctx.write().await = None;
    }

    async fn poll_states(&self) -> Vec<EntityState> {
        let rt = self.runtime.read().await.clone();
        vec![build_entity_state(&rt)]
    }

    async fn handle_command(&self, key: &str, action: &str, data: Value) -> anyhow::Result<()> {
        if key != "media" {
            anyhow::bail!("Unknown media_player key: {key}");
        }

        match action {
            "play_media" => {
                self.play_media(&data).await?;
                return Ok(());
            }
            "play" => {
                let (state, title, artist, cover, os_cover) = {
                    let rt = self.runtime.read().await;
                    (
                        rt.state.clone(),
                        rt.media_title.clone(),
                        rt.media_artist.clone(),
                        rt.media_image_url.clone(),
                        rt.os_cover_url.clone(),
                    )
                };
                if state == "paused" {
                    let is_custom = self.config.read().await.mode == "custom";
                    if !is_custom {
                        let _ = self.audio_tx.send(AudioCmd::Resume);
                    }
                    self.emit_runtime("playing", title, artist, cover, os_cover)
                        .await;
                    if !is_custom {
                        return Ok(());
                    }
                }
            }
            "pause" => {
                let (state, title, artist, cover, os_cover) = {
                    let rt = self.runtime.read().await;
                    (
                        rt.state.clone(),
                        rt.media_title.clone(),
                        rt.media_artist.clone(),
                        rt.media_image_url.clone(),
                        rt.os_cover_url.clone(),
                    )
                };
                if state == "playing" {
                    let is_custom = self.config.read().await.mode == "custom";
                    if !is_custom {
                        let _ = self.audio_tx.send(AudioCmd::Pause);
                    }
                    self.emit_runtime("paused", title, artist, cover, os_cover)
                        .await;
                    if !is_custom {
                        return Ok(());
                    }
                }
            }
            "stop" => {
                let state = self.runtime.read().await.state.clone();
                if state != "idle" {
                    self.stop_all_players().await;
                    return Ok(());
                }
            }
            "volume_set" => {
                if let Some(level) = data.get("volume_level").and_then(|v| v.as_f64()) {
                    let clamped = level.clamp(0.0, 1.0);
                    let _ = self.audio_tx.send(AudioCmd::SetVolume(clamped as f32));
                    let rt_snap = {
                        let mut rt = self.runtime.write().await;
                        rt.volume_level = clamped;
                        rt.clone()
                    };
                    if let Some(c) = self.ctx.read().await.as_ref() {
                        c.emit_state(build_entity_state(&rt_snap)).await;
                    }
                    if self.config.read().await.mode != "custom" {
                        return Ok(());
                    }
                }
            }
            "volume_mute" => {
                let next_mute = {
                    let rt = self.runtime.read().await;
                    data.get("mute")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(!rt.is_volume_muted)
                };
                let _ = self.audio_tx.send(AudioCmd::SetMute(next_mute));
                let rt_snap = {
                    let mut rt = self.runtime.write().await;
                    rt.is_volume_muted = next_mute;
                    rt.clone()
                };
                if let Some(c) = self.ctx.read().await.as_ref() {
                    c.emit_state(build_entity_state(&rt_snap)).await;
                }
                if self.config.read().await.mode != "custom" {
                    return Ok(());
                }
            }
            _ => {}
        }

        #[cfg(target_os = "windows")]
        windows::handle_action(action, &data).await?;
        #[cfg(target_os = "linux")]
        linux::handle_action(action, &data).await?;
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            tracing::info!("Media action '{action}' with data {data}");
        }

        if matches!(action, "volume_set" | "volume_mute" | "volume_up" | "volume_down") {
            let rt = self.runtime.read().await.clone();
            if let Some(c) = self.ctx.read().await.as_ref() {
                c.emit_state(build_entity_state(&rt)).await;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn wait_for_stream_end(shared: &StreamShared, timeout: Duration) {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            {
                let inner = shared.lock.lock().unwrap();
                if inner.eof || inner.closed {
                    return;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for stream completion"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn empty_stream_retries_and_recovers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicU64::new(0));
        let hits_srv = Arc::clone(&hits);
        let payload = vec![0x55u8; 80 * 1024];
        let payload_srv = payload.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let n = hits_srv.fetch_add(1, Ordering::SeqCst) + 1;
                let data = payload_srv.clone();
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 2048];
                    let _ = sock.read(&mut req_buf).await;
                    if n == 1 {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
                            )
                            .await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\n\r\n",
                            data.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&data).await;
                    }
                });
            }
        });

        let shared = StreamShared::new();
        let play_gen = Arc::new(AtomicU64::new(1));
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        spawn_upstream_stream(
            format!("http://{addr}/stream.mp3"),
            shared.clone(),
            1,
            play_gen,
            true,
            Some(ready_tx),
        );

        let ready = tokio::time::timeout(Duration::from_secs(5), ready_rx)
            .await
            .expect("ready_rx timed out");
        assert!(ready.is_ok(), "expected stream to recover and signal ready");
        wait_for_stream_end(&shared, Duration::from_secs(5)).await;

        let (pushed, _, err) = shared.snapshot_status();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(pushed, payload.len() as u64);
        assert!(err.is_none(), "unexpected stream error: {err:?}");
    }

    #[tokio::test]
    async fn empty_stream_no_resume_fails_and_resets_module_to_idle() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 2048];
                    let _ = sock.read(&mut req_buf).await;
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
                        )
                        .await;
                });
            }
        });

        let cfg = MediaPlayerConfig {
            mode: "built_in".to_string(),
            custom_command: String::new(),
            auto_resume_on_disconnect: false,
            output_device: None,
        };
        let module = MediaPlayerModule::new(cfg);
        module
            .play_media(&json!({
                "media_id": format!("http://{addr}/empty.mp3"),
                "extra": { "title": "Empty Test" }
            }))
            .await
            .unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let states = module.poll_states().await;
            if states[0].state == json!("idle") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "module stayed in {:?} instead of resetting to idle after 0-byte stream failure",
                states[0].state
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        module.stop().await;
    }

    #[tokio::test]
    async fn mid_stream_drop_resumes_via_range_and_200_skip() {
        for support_range in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let hits = Arc::new(AtomicU64::new(0));
            let hits_srv = Arc::clone(&hits);
            let payload = vec![0x33u8; 96 * 1024];
            let payload_srv = payload.clone();

            tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let n = hits_srv.fetch_add(1, Ordering::SeqCst) + 1;
                    let data = payload_srv.clone();
                    tokio::spawn(async move {
                        let mut req_buf = [0u8; 2048];
                        let read_n = sock.read(&mut req_buf).await.unwrap_or(0);
                        let req_str = String::from_utf8_lossy(&req_buf[..read_n]);
                        if n == 1 {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\n\r\n",
                                data.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&data[..40 * 1024]).await;
                            let _ = sock.shutdown().await;
                        } else if support_range && req_str.contains("Range: bytes=40960-") {
                            let rest = &data[40 * 1024..];
                            let hdr = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nContent-Range: bytes 40960-{}/{}\r\n\r\n",
                                rest.len(),
                                data.len() - 1,
                                data.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(rest).await;
                        } else {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\n\r\n",
                                data.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&data).await;
                        }
                    });
                }
            });

            let shared = StreamShared::new();
            let play_gen = Arc::new(AtomicU64::new(1));
            let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
            spawn_upstream_stream(
                format!("http://{addr}/track.mp3"),
                shared.clone(),
                1,
                play_gen,
                true,
                Some(ready_tx),
            );

            assert!(ready_rx.await.is_ok());
            wait_for_stream_end(&shared, Duration::from_secs(5)).await;
            let (pushed, _, err) = shared.snapshot_status();
            assert_eq!(hits.load(Ordering::SeqCst), 2);
            assert_eq!(pushed, payload.len() as u64);
            assert!(err.is_none(), "support_range={support_range} err={err:?}");
        }
    }

    struct VecSource {
        data: Vec<i16>,
        idx: usize,
    }

    impl Iterator for VecSource {
        type Item = i16;
        fn next(&mut self) -> Option<i16> {
            if self.idx < self.data.len() {
                let v = self.data[self.idx];
                self.idx += 1;
                Some(v)
            } else {
                None
            }
        }
    }

    impl Source for VecSource {
        fn current_frame_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> u16 {
            2
        }
        fn sample_rate(&self) -> u32 {
            44100
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    #[test]
    fn switchable_source_transfers_samples_seamlessly() {
        let samples: Vec<i16> = (0..100).collect();
        let slot = Arc::new(SharedSourceSlot {
            source: StdMutex::new(Some(Box::new(VecSource {
                data: samples.clone(),
                idx: 0,
            }))),
            finished: AtomicBool::new(false),
        });

        let flag1 = Arc::new(AtomicBool::new(true));
        let mut s1 = SwitchableSource {
            slot: Arc::clone(&slot),
            active: Arc::clone(&flag1),
            channels: 2,
            sample_rate: 44100,
        };
        let first_part: Vec<i16> = (0..37).filter_map(|_| s1.next()).collect();
        assert_eq!(first_part, samples[..37]);

        // Simulate switching audio device mid-playback
        flag1.store(false, Ordering::Release);
        assert_eq!(s1.next(), None);
        assert!(!slot.finished.load(Ordering::Acquire));

        let flag2 = Arc::new(AtomicBool::new(true));
        let mut s2 = SwitchableSource {
            slot: Arc::clone(&slot),
            active: Arc::clone(&flag2),
            channels: 2,
            sample_rate: 44100,
        };
        let second_part: Vec<i16> = s2.by_ref().collect();
        assert_eq!(second_part, samples[37..]);
        assert!(slot.finished.load(Ordering::Acquire));
    }
}
