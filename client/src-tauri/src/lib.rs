pub mod autostart;
pub mod config;
pub mod mdns;
pub mod module_api;
pub mod modules;
pub mod pairing;
pub mod ws_manager;

use config::{AppConfig, MediaPlayerConfig, PairingEntry, Store};
use mdns::MdnsDiscovery;
use module_api::{ModuleContext, ModuleInfo, ModuleRegistry};
use pairing::{PairingEvent, PairingManager, PairingStatus};
use serde::Serialize;
use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tokio::sync::{RwLock, mpsc};
use ws_manager::{HaConnectionStatus, WsManager};

#[derive(Debug, Clone, Serialize)]
pub struct AppSnapshot {
    pub device_id: String,
    pub device_name: String,
    pub language: String,
    pub close_to_tray: bool,
    pub launch_at_login: bool,
    pub idle_threshold_secs: u64,
    pub idle_report_interval_secs: u64,
    pub pairing: PairingStatus,
    pub pairings: Vec<HaConnectionStatus>,
    pub modules: Vec<ModuleInfo>,
    pub media_player: MediaPlayerConfig,
}

pub struct AppState {
    pub store: Arc<Store>,
    pub config: Arc<RwLock<AppConfig>>,
    pub pairings: Arc<RwLock<Vec<PairingEntry>>>,
    pub registry: Arc<ModuleRegistry>,
    pub media_player: Arc<modules::media_player::MediaPlayerModule>,
    pub idle: Arc<modules::idle::IdleModule>,
    pub pairing_mgr: Arc<PairingManager>,
    pub mdns: Arc<MdnsDiscovery>,
    pub ws_mgr: Arc<WsManager>,
}

impl AppState {
    pub async fn snapshot(&self) -> AppSnapshot {
        let cfg = self.config.read().await.clone();
        AppSnapshot {
            device_id: cfg.device_id,
            device_name: cfg.device_name,
            language: cfg.language,
            close_to_tray: cfg.close_to_tray,
            launch_at_login: cfg.launch_at_login,
            idle_threshold_secs: cfg.idle_threshold_secs,
            idle_report_interval_secs: cfg.idle_report_interval_secs,
            pairing: self.pairing_mgr.status().await,
            pairings: self.ws_mgr.list_statuses().await,
            modules: self.registry.list_info().await,
            media_player: cfg.media_player,
        }
    }
}

#[tauri::command]
async fn get_snapshot(state: State<'_, Arc<AppState>>) -> Result<AppSnapshot, String> {
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn start_pairing(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<PairingStatus, String> {
    let status = state.pairing_mgr.start_session().await;
    let name = state.config.read().await.device_name.clone();
    let _ = state.mdns.update_advertisement(&name, true).await;
    let _ = app.emit("state-changed", ());
    Ok(status)
}

#[tauri::command]
async fn cancel_pairing(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<PairingStatus, String> {
    let status = state.pairing_mgr.cancel_session().await;
    let name = state.config.read().await.device_name.clone();
    let _ = state.mdns.update_advertisement(&name, false).await;
    let _ = app.emit("state-changed", ());
    Ok(status)
}

#[tauri::command]
async fn remove_pairing(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ha_uuid: String,
) -> Result<AppSnapshot, String> {
    let updated = {
        let mut list = state.pairings.write().await;
        list.retain(|p| p.ha_uuid != ha_uuid);
        state
            .store
            .save_pairings(&list)
            .map_err(|e| e.to_string())?;
        list.clone()
    };
    state.ws_mgr.sync_pairings(&updated).await;
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn set_device_name(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
) -> Result<AppSnapshot, String> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        return Err("Device name cannot be empty".to_string());
    }
    {
        let mut cfg = state.config.write().await;
        cfg.device_name = trimmed.clone();
        state.store.save_config(&cfg).map_err(|e| e.to_string())?;
    }
    let is_pairing = state.pairing_mgr.is_pairing().await;
    let _ = state.mdns.update_advertisement(&trimmed, is_pairing).await;
    state.ws_mgr.set_device_name(trimmed).await;
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn set_module_enabled(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    enabled: bool,
) -> Result<AppSnapshot, String> {
    let found = state.registry.set_enabled(&id, enabled).await;
    if !found {
        return Err(format!("Unknown module: {id}"));
    }
    {
        let mut cfg = state.config.write().await;
        cfg.enabled_modules.insert(id, enabled);
        state.store.save_config(&cfg).map_err(|e| e.to_string())?;
    }
    state.ws_mgr.trigger_reregister_all().await;
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn set_language(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    language: String,
) -> Result<AppSnapshot, String> {
    update_tray_language(&app, &language);
    {
        let mut cfg = state.config.write().await;
        cfg.language = language;
        state.store.save_config(&cfg).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn set_close_to_tray(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<AppSnapshot, String> {
    {
        let mut cfg = state.config.write().await;
        cfg.close_to_tray = enabled;
        state.store.save_config(&cfg).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn set_launch_at_login(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<AppSnapshot, String> {
    autostart::apply(enabled).map_err(|e| e.to_string())?;
    {
        let mut cfg = state.config.write().await;
        cfg.launch_at_login = enabled;
        state.store.save_config(&cfg).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn set_idle_config(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    threshold_secs: u64,
    report_interval_secs: u64,
) -> Result<AppSnapshot, String> {
    let clamped_threshold = threshold_secs.clamp(5, 86400);
    let clamped_interval = report_interval_secs.clamp(1, 3600);
    {
        let mut cfg = state.config.write().await;
        cfg.idle_threshold_secs = clamped_threshold;
        cfg.idle_report_interval_secs = clamped_interval;
        state.store.save_config(&cfg).map_err(|e| e.to_string())?;
    }
    state
        .idle
        .set_config(clamped_threshold, clamped_interval);
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
fn list_audio_output_devices() -> Vec<String> {
    modules::media_player::list_output_devices()
}

#[tauri::command]
async fn set_media_player_config(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    mode: String,
    custom_command: String,
    auto_resume_on_disconnect: Option<bool>,
    output_device: Option<String>,
) -> Result<AppSnapshot, String> {
    let normalized_mode = if mode == "custom" {
        "custom".to_string()
    } else {
        "built_in".to_string()
    };
    let prev_resume = state.config.read().await.media_player.auto_resume_on_disconnect;
    let normalized_device = output_device
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let next_cfg = MediaPlayerConfig {
        mode: normalized_mode,
        custom_command: custom_command.trim().to_string(),
        auto_resume_on_disconnect: auto_resume_on_disconnect.unwrap_or(prev_resume),
        output_device: normalized_device,
    };
    {
        let mut cfg = state.config.write().await;
        cfg.media_player = next_cfg.clone();
        state.store.save_config(&cfg).map_err(|e| e.to_string())?;
    }
    state.media_player.update_config(next_cfg).await;
    let _ = app.emit("state-changed", ());
    Ok(state.snapshot().await)
}

struct TrayMenuItems {
    show: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

fn tray_labels(lang: &str) -> (&'static str, &'static str) {
    if lang == "zh-TW" {
        ("顯示 HA PC Bridge", "結束")
    } else {
        ("Show HA PC Bridge", "Quit")
    }
}

fn update_tray_language(app: &AppHandle, lang: &str) {
    if let Some(items) = app.try_state::<TrayMenuItems>() {
        let (show_txt, quit_txt) = tray_labels(lang);
        let _ = items.show.set_text(show_txt);
        let _ = items.quit.set_text(quit_txt);
    }
}

fn setup_tray(app: &AppHandle, lang: &str) -> tauri::Result<()> {
    let (show_txt, quit_txt) = tray_labels(lang);
    let show_item = MenuItem::with_id(app, "show", show_txt, true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", quit_txt, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
    app.manage(TrayMenuItems {
        show: show_item,
        quit: quit_item,
    });

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("HA PC Bridge")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

static LOG_FILE: OnceLock<Mutex<std::fs::File>> = OnceLock::new();

struct DualLogWriter;

impl Write for DualLogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Some(m) = LOG_FILE.get() {
            if let Ok(mut f) = m.lock() {
                let _ = f.write_all(buf);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stderr().flush();
        if let Some(m) = LOG_FILE.get() {
            if let Ok(mut f) = m.lock() {
                let _ = f.flush();
            }
        }
        Ok(())
    }
}

fn init_log_file(data_dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(data_dir);
    let path = data_dir.join("ha-pc-bridge.log");
    const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let _ = std::fs::write(&path, b"");
        }
    }
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = LOG_FILE.set(Mutex::new(file));
        tracing::info!("File logging initialized at {}", path.display());
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(|| DualLogWriter)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !autostart::is_background_launch(&args) {
                show_main_window(app);
            }
        }))
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let close_to_tray = window
                    .try_state::<Arc<AppState>>()
                    .map(|s| tauri::async_runtime::block_on(async { s.config.read().await.close_to_tray }))
                    .unwrap_or(true);
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");
            init_log_file(&data_dir);
            let store = Arc::new(Store::new(data_dir).expect("failed to init store"));
            let initial_cfg = store.load_config();
            let initial_pairings = store.load_pairings();
            setup_tray(app.handle(), &initial_cfg.language)?;
            if let Err(err) = autostart::apply(initial_cfg.launch_at_login) {
                tracing::warn!("Failed to sync launch_at_login entry: {err}");
            }

            let (state_tx, mut state_rx) = mpsc::channel(128);
            let (pair_ev_tx, mut pair_ev_rx) = mpsc::channel(32);
            let (ws_notify_tx, mut ws_notify_rx) = mpsc::channel(64);

            let registry = Arc::new(ModuleRegistry::new(ModuleContext::new(state_tx)));
            let pairing_mgr = PairingManager::new(pair_ev_tx);

            let (port, mdns, ws_mgr, handles) = tauri::async_runtime::block_on(async {
                let handles = modules::register_all_modules(&registry, &initial_cfg).await;
                registry.start_enabled().await;

                let port = pairing_mgr
                    .start_http_server()
                    .await
                    .expect("failed to start pairing HTTP server");
                let mdns = MdnsDiscovery::start(
                    initial_cfg.device_id.clone(),
                    initial_cfg.device_name.clone(),
                    port,
                )
                .expect("failed to start mDNS discovery");

                let ws_mgr = WsManager::new(
                    initial_cfg.device_id.clone(),
                    initial_cfg.device_name.clone(),
                    Arc::clone(&registry),
                    Arc::clone(&mdns),
                    ws_notify_tx,
                );
                ws_mgr.sync_pairings(&initial_pairings).await;
                (port, mdns, ws_mgr, handles)
            });
            let _ = port;

            let app_state = Arc::new(AppState {
                store,
                config: Arc::new(RwLock::new(initial_cfg)),
                pairings: Arc::new(RwLock::new(initial_pairings)),
                registry,
                media_player: handles.media_player,
                idle: handles.idle,
                pairing_mgr,
                mdns,
                ws_mgr,
            });

            app.manage(Arc::clone(&app_state));

            #[cfg(target_os = "windows")]
            if let Some(win) = app.get_webview_window("main") {
                if let Ok(hwnd) = win.hwnd() {
                    app_state.media_player.set_window_handle(hwnd.0 as isize);
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                app_state.media_player.init_os_controls(None);
            }

            // Forward module state updates to all connected HAs
            let ws_for_states = Arc::clone(&app_state.ws_mgr);
            tauri::async_runtime::spawn(async move {
                while let Some(st) = state_rx.recv().await {
                    ws_for_states.broadcast_state(st);
                }
            });

            // Handle pairing completion & session changes
            let app_handle_pair = app.handle().clone();
            let state_for_pair = Arc::clone(&app_state);
            tauri::async_runtime::spawn(async move {
                while let Some(ev) = pair_ev_rx.recv().await {
                    match ev {
                        PairingEvent::Completed(entry) => {
                            let updated = {
                                let mut list = state_for_pair.pairings.write().await;
                                list.retain(|p| p.ha_uuid != entry.ha_uuid);
                                list.push(entry);
                                let _ = state_for_pair.store.save_pairings(&list);
                                list.clone()
                            };
                            state_for_pair.ws_mgr.sync_pairings(&updated).await;
                            let name = state_for_pair.config.read().await.device_name.clone();
                            let _ = state_for_pair
                                .mdns
                                .update_advertisement(&name, false)
                                .await;
                        }
                        PairingEvent::SessionChanged => {
                            let name = state_for_pair.config.read().await.device_name.clone();
                            let is_pairing = state_for_pair.pairing_mgr.is_pairing().await;
                            let _ = state_for_pair
                                .mdns
                                .update_advertisement(&name, is_pairing)
                                .await;
                        }
                    }
                    let _ = app_handle_pair.emit("state-changed", ());
                }
            });

            // Forward WS connection status changes to UI
            let app_handle_ws = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while ws_notify_rx.recv().await.is_some() {
                    let _ = app_handle_ws.emit("state-changed", ());
                }
            });

            // Show main window on normal launch; keep hidden in tray when started with --background
            if let Some(icon) = app.default_window_icon() {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.set_icon(icon.clone());
                }
            }
            let args: Vec<String> = std::env::args().collect();
            if !autostart::is_background_launch(&args) {
                show_main_window(app.handle());
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            start_pairing,
            cancel_pairing,
            remove_pairing,
            set_device_name,
            set_module_enabled,
            set_language,
            set_close_to_tray,
            set_launch_at_login,
            set_idle_config,
            set_media_player_config,
            list_audio_output_devices,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
