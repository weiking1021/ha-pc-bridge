#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use crate::module_api::{EntityDecl, PcModule};
use async_trait::async_trait;
use serde_json::Value;

pub struct PowerModule;

impl PowerModule {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PcModule for PowerModule {
    fn id(&self) -> &'static str {
        "power"
    }

    fn name(&self) -> &'static str {
        "Power Controls"
    }

    fn description(&self) -> &'static str {
        "Sleep, reboot, or shut down the PC from Home Assistant."
    }

    fn is_supported(&self) -> bool {
        cfg!(any(target_os = "windows", target_os = "linux"))
    }

    fn manifest(&self) -> Vec<EntityDecl> {
        vec![
            EntityDecl {
                key: "sleep".to_string(),
                platform: "button".to_string(),
                name: None,
                device_class: None,
                entity_category: None,
                unit_of_measurement: None,
                state_class: None,
                icon: Some("mdi:power-sleep".to_string()),
                features: None,
                min: None,
                max: None,
                step: None,
            },
            EntityDecl {
                key: "reboot".to_string(),
                platform: "button".to_string(),
                name: None,
                device_class: Some("restart".to_string()),
                entity_category: None,
                unit_of_measurement: None,
                state_class: None,
                icon: None,
                features: None,
                min: None,
                max: None,
                step: None,
            },
            EntityDecl {
                key: "shutdown".to_string(),
                platform: "button".to_string(),
                name: None,
                device_class: None,
                entity_category: None,
                unit_of_measurement: None,
                state_class: None,
                icon: Some("mdi:power".to_string()),
                features: None,
                min: None,
                max: None,
                step: None,
            },
        ]
    }

    async fn handle_command(&self, key: &str, action: &str, _data: Value) -> anyhow::Result<()> {
        if action != "press" {
            anyhow::bail!("Unsupported power action: {action}");
        }
        match key {
            "sleep" => {
                #[cfg(target_os = "windows")]
                windows::sleep().await?;
                #[cfg(target_os = "linux")]
                linux::sleep().await?;
            }
            "reboot" => {
                #[cfg(target_os = "windows")]
                windows::reboot().await?;
                #[cfg(target_os = "linux")]
                linux::reboot().await?;
            }
            "shutdown" => {
                #[cfg(target_os = "windows")]
                windows::shutdown().await?;
                #[cfg(target_os = "linux")]
                linux::shutdown().await?;
            }
            other => anyhow::bail!("Unknown power entity key: {other}"),
        }
        Ok(())
    }
}
