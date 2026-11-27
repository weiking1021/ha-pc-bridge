#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use crate::module_api::{EntityDecl, EntityState, ModuleContext, PcModule};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

pub struct ScreenLockModule {
    task: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl ScreenLockModule {
    pub fn new() -> Self {
        Self {
            task: Arc::new(Mutex::new(None)),
        }
    }

    fn is_locked() -> bool {
        #[cfg(target_os = "windows")]
        {
            windows::is_locked()
        }
        #[cfg(target_os = "linux")]
        {
            linux::is_locked()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            false
        }
    }

    fn lock_state() -> EntityState {
        let locked = Self::is_locked();
        EntityState {
            key: "screen_locked".to_string(),
            state: json!(if locked { "on" } else { "off" }),
            attributes: None,
        }
    }
}

#[async_trait]
impl PcModule for ScreenLockModule {
    fn id(&self) -> &'static str {
        "screen_lock"
    }

    fn name(&self) -> &'static str {
        "Screen Lock"
    }

    fn description(&self) -> &'static str {
        "Monitor screen lock status and lock the workstation remotely."
    }

    fn is_supported(&self) -> bool {
        cfg!(any(target_os = "windows", target_os = "linux"))
    }

    fn manifest(&self) -> Vec<EntityDecl> {
        vec![
            EntityDecl {
                key: "screen_locked".to_string(),
                platform: "binary_sensor".to_string(),
                name: None,
                device_class: Some("lock".to_string()),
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
                key: "lock_screen".to_string(),
                platform: "button".to_string(),
                name: None,
                device_class: None,
                entity_category: None,
                unit_of_measurement: None,
                state_class: None,
                icon: Some("mdi:lock".to_string()),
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
            let mut last: Option<bool> = None;
            loop {
                let locked = Self::is_locked();
                if last != Some(locked) {
                    ctx.emit_state(EntityState {
                        key: "screen_locked".to_string(),
                        state: json!(if locked { "on" } else { "off" }),
                        attributes: None,
                    })
                    .await;
                    last = Some(locked);
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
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
        vec![Self::lock_state()]
    }

    async fn handle_command(&self, key: &str, action: &str, _data: Value) -> anyhow::Result<()> {
        if key == "lock_screen" && action == "press" {
            #[cfg(target_os = "windows")]
            windows::lock_screen()?;
            #[cfg(target_os = "linux")]
            linux::lock_screen().await?;
            return Ok(());
        }
        anyhow::bail!("Unsupported screen_lock command: {key}/{action}");
    }
}
