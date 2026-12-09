use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaPlayerConfig {
    pub mode: String, // "built_in" | "custom"
    pub custom_command: String,
    #[serde(default = "default_true")]
    pub auto_resume_on_disconnect: bool,
    #[serde(default)]
    pub output_device: Option<String>,
}

impl Default for MediaPlayerConfig {
    fn default() -> Self {
        Self {
            mode: "built_in".to_string(),
            custom_command: String::new(),
            auto_resume_on_disconnect: true,
            output_device: None,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_idle_threshold() -> u64 {
    300
}

fn default_idle_report_interval() -> u64 {
    5
}

pub fn detect_system_language() -> String {
    #[cfg(target_os = "windows")]
    {
        let lang_id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        if (lang_id & 0x03FF) == 0x04 {
            return "zh-TW".to_string();
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(val) = std::env::var(key) {
            let lower = val.trim().to_lowercase();
            if lower.starts_with("zh") {
                return "zh-TW".to_string();
            }
            if !lower.is_empty() && lower != "c" && lower != "posix" {
                return "en".to_string();
            }
        }
    }
    "en".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub device_id: String,
    pub device_name: String,
    pub language: String,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    #[serde(default)]
    pub launch_at_login: bool,
    #[serde(default = "default_idle_threshold")]
    pub idle_threshold_secs: u64,
    #[serde(default = "default_idle_report_interval")]
    pub idle_report_interval_secs: u64,
    pub enabled_modules: HashMap<String, bool>,
    #[serde(default)]
    pub media_player: MediaPlayerConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        let host = hostname::get()
            .ok()
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "My-PC".to_string());

        let mut enabled_modules = HashMap::new();
        for (id, default_on) in [
            ("notify", true),
            ("media_player", true),
            ("idle", true),
            ("battery", true),
            ("screen_lock", false),
            ("power", false),
        ] {
            enabled_modules.insert(id.to_string(), default_on);
        }

        Self {
            device_id: Uuid::new_v4().to_string(),
            device_name: host,
            language: detect_system_language(),
            close_to_tray: true,
            launch_at_login: false,
            idle_threshold_secs: default_idle_threshold(),
            idle_report_interval_secs: default_idle_report_interval(),
            enabled_modules,
            media_player: MediaPlayerConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingEntry {
    pub ha_uuid: String,
    pub ha_name: String,
    pub ws_url: String,
    pub device_token: String,
    pub paired_at: u64,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("create app data dir {}", dir.display()))?;
        Ok(Self { dir })
    }

    pub fn config_path(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    pub fn pairings_path(&self) -> PathBuf {
        self.dir.join("pairings.json")
    }

    pub fn load_config(&self) -> AppConfig {
        let path = self.config_path();
        match std::fs::read_to_string(&path) {
            Ok(raw) => match serde_json::from_str::<AppConfig>(&raw) {
                Ok(mut cfg) => {
                    for (id, default_on) in [
                        ("notify", true),
                        ("media_player", true),
                        ("idle", true),
                        ("battery", true),
                        ("screen_lock", false),
                        ("power", false),
                    ] {
                        cfg.enabled_modules.entry(id.to_string()).or_insert(default_on);
                    }
                    cfg
                }
                Err(err) => {
                    tracing::warn!("Invalid config.json, using default: {err}");
                    let cfg = AppConfig::default();
                    let _ = self.save_config(&cfg);
                    cfg
                }
            },
            Err(_) => {
                let cfg = AppConfig::default();
                let _ = self.save_config(&cfg);
                cfg
            }
        }
    }

    pub fn save_config(&self, cfg: &AppConfig) -> anyhow::Result<()> {
        write_json_atomic(&self.config_path(), cfg)
    }

    pub fn load_pairings(&self) -> Vec<PairingEntry> {
        let path = self.pairings_path();
        match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<Vec<PairingEntry>>(&raw).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    pub fn save_pairings(&self, pairings: &[PairingEntry]) -> anyhow::Result<()> {
        write_json_atomic(&self.pairings_path(), pairings)
    }
}

fn write_json_atomic<T: Serialize + ?Sized>(path: &Path, value: &T) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(value)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
