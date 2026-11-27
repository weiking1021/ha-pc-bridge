#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use crate::module_api::{EntityDecl, PcModule};
use async_trait::async_trait;
use base64::Engine;
use serde_json::Value;
use std::path::PathBuf;

pub struct NotifyModule;

impl NotifyModule {
    pub fn new() -> Self {
        Self
    }
}

fn write_temp_image(data: &Value) -> Option<PathBuf> {
    let b64 = data.get("image_base64").and_then(|v| v.as_str())?;
    let ext = data
        .get("image_ext")
        .and_then(|v| v.as_str())
        .filter(|s| matches!(*s, "png" | "jpg" | "jpeg" | "webp" | "gif"))
        .unwrap_or("png");
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ha-pc-bridge-toast-{ts}.{ext}"));
    std::fs::write(&path, bytes).ok()?;
    Some(path)
}

#[async_trait]
impl PcModule for NotifyModule {
    fn id(&self) -> &'static str {
        "notify"
    }

    fn name(&self) -> &'static str {
        "Notifications"
    }

    fn description(&self) -> &'static str {
        "Display Home Assistant notifications as desktop toasts."
    }

    fn is_supported(&self) -> bool {
        cfg!(any(target_os = "windows", target_os = "linux"))
    }

    fn manifest(&self) -> Vec<EntityDecl> {
        vec![EntityDecl {
            key: "notify".to_string(),
            platform: "notify".to_string(),
            name: None,
            device_class: None,
            entity_category: None,
            unit_of_measurement: None,
            state_class: None,
            icon: Some("mdi:bell-ring".to_string()),
            features: None,
            min: None,
            max: None,
            step: None,
        }]
    }

    async fn handle_command(&self, key: &str, action: &str, data: Value) -> anyhow::Result<()> {
        if key != "notify" {
            anyhow::bail!("Unknown notify key: {key}");
        }
        if action != "notify" && action != "send" && action != "send_message" {
            anyhow::bail!("Unsupported notify action: {action}");
        }
        let title = data
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Home Assistant")
            .to_string();
        let message = data
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let image_path = write_temp_image(&data);

        #[cfg(target_os = "windows")]
        windows::show_toast(&title, &message, image_path.as_deref()).await?;
        #[cfg(target_os = "linux")]
        linux::show_toast(&title, &message, image_path.as_deref()).await?;
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            let _ = image_path;
            tracing::info!("Notification [{title}]: {message}");
        }
        Ok(())
    }
}
