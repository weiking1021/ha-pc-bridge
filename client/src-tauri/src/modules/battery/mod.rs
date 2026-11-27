#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use crate::module_api::{EntityDecl, EntityState, ModuleContext, PcModule};
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq)]
pub struct BatterySnapshot {
    pub has_battery: bool,
    pub level: u8,
    pub charging: bool,
}

pub struct BatteryModule {
    task: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl BatteryModule {
    pub fn new() -> Self {
        Self {
            task: Arc::new(Mutex::new(None)),
        }
    }

    fn read_snapshot() -> Option<BatterySnapshot> {
        #[cfg(target_os = "windows")]
        {
            windows::read_battery()
        }
        #[cfg(target_os = "linux")]
        {
            linux::read_battery()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            None
        }
    }

    fn to_states(snap: &BatterySnapshot) -> Vec<EntityState> {
        if !snap.has_battery {
            return Vec::new();
        }
        vec![
            EntityState {
                key: "battery_level".to_string(),
                state: json!(snap.level),
                attributes: None,
            },
            EntityState {
                key: "battery_charging".to_string(),
                state: json!(if snap.charging { "on" } else { "off" }),
                attributes: None,
            },
        ]
    }
}

#[async_trait]
impl PcModule for BatteryModule {
    fn id(&self) -> &'static str {
        "battery"
    }

    fn name(&self) -> &'static str {
        "Battery"
    }

    fn description(&self) -> &'static str {
        "Report laptop/UPS battery level and charging status."
    }

    fn is_supported(&self) -> bool {
        Self::read_snapshot().is_some_and(|s| s.has_battery)
    }

    fn manifest(&self) -> Vec<EntityDecl> {
        vec![
            EntityDecl {
                key: "battery_level".to_string(),
                platform: "sensor".to_string(),
                name: None,
                device_class: Some("battery".to_string()),
                entity_category: Some("diagnostic".to_string()),
                unit_of_measurement: Some("%".to_string()),
                state_class: Some("measurement".to_string()),
                icon: None,
                features: None,
                min: None,
                max: None,
                step: None,
            },
            EntityDecl {
                key: "battery_charging".to_string(),
                platform: "binary_sensor".to_string(),
                name: None,
                device_class: Some("battery_charging".to_string()),
                entity_category: Some("diagnostic".to_string()),
                unit_of_measurement: None,
                state_class: None,
                icon: None,
                features: None,
                min: None,
                max: None,
                step: None,
            },
        ]
    }

    async fn start(&self, ctx: ModuleContext) {
        let mut guard = self.task.lock().await;
        if guard.is_some() {
            return;
        }
        let handle = tokio::spawn(async move {
            let mut last: Option<BatterySnapshot> = None;
            loop {
                if let Some(snap) = Self::read_snapshot() {
                    if last.as_ref() != Some(&snap) {
                        for st in Self::to_states(&snap) {
                            ctx.emit_state(st).await;
                        }
                        last = Some(snap);
                    }
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
        *guard = Some(handle);
    }

    async fn stop(&self) {
        if let Some(handle) = self.task.lock().await.take() {
            handle.abort();
        }
    }

    async fn poll_states(&self) -> Vec<EntityState> {
        Self::read_snapshot()
            .as_ref()
            .map(Self::to_states)
            .unwrap_or_default()
    }
}
