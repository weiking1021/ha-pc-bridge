#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use crate::module_api::{EntityDecl, EntityState, ModuleContext, PcModule};
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

pub struct IdleModule {
    threshold_secs: Arc<AtomicU64>,
    report_interval_secs: Arc<AtomicU64>,
    task: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl IdleModule {
    pub fn new(initial_threshold_secs: u64, initial_report_interval_secs: u64) -> Self {
        Self {
            threshold_secs: Arc::new(AtomicU64::new(initial_threshold_secs.max(5))),
            report_interval_secs: Arc::new(AtomicU64::new(initial_report_interval_secs.max(1))),
            task: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_config(&self, threshold_secs: u64, report_interval_secs: u64) {
        self.threshold_secs
            .store(threshold_secs.max(5), Ordering::SeqCst);
        self.report_interval_secs
            .store(report_interval_secs.max(1), Ordering::SeqCst);
    }

    fn read_idle_secs() -> Option<u64> {
        #[cfg(target_os = "windows")]
        {
            windows::idle_seconds()
        }
        #[cfg(target_os = "linux")]
        {
            linux::idle_seconds()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            None
        }
    }
}

#[async_trait]
impl PcModule for IdleModule {
    fn id(&self) -> &'static str {
        "idle"
    }

    fn name(&self) -> &'static str {
        "Activity & Idle"
    }

    fn description(&self) -> &'static str {
        "Report whether the PC is actively in use or idle."
    }

    fn is_supported(&self) -> bool {
        Self::read_idle_secs().is_some()
    }

    fn manifest(&self) -> Vec<EntityDecl> {
        vec![
            EntityDecl {
                key: "active".to_string(),
                platform: "binary_sensor".to_string(),
                name: None,
                device_class: None,
                entity_category: None,
                unit_of_measurement: None,
                state_class: None,
                icon: Some("mdi:account-check".to_string()),
                features: None,
                min: None,
                max: None,
                step: None,
            },
            EntityDecl {
                key: "idle_time".to_string(),
                platform: "sensor".to_string(),
                name: None,
                device_class: Some("duration".to_string()),
                entity_category: Some("diagnostic".to_string()),
                unit_of_measurement: Some("s".to_string()),
                state_class: Some("measurement".to_string()),
                icon: Some("mdi:timer-sand".to_string()),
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
        let threshold_ref = Arc::clone(&self.threshold_secs);
        let interval_ref = Arc::clone(&self.report_interval_secs);
        let handle = tokio::spawn(async move {
            let mut last_active: Option<bool> = None;
            let mut secs_since_idle_emit: u64 = 0;

            loop {
                if let Some(secs) = Self::read_idle_secs() {
                    let threshold = threshold_ref.load(Ordering::SeqCst);
                    let report_interval = interval_ref.load(Ordering::SeqCst);
                    let active = secs < threshold;

                    if last_active != Some(active) {
                        last_active = Some(active);
                        ctx.emit_state(EntityState {
                            key: "active".to_string(),
                            state: json!(if active { "on" } else { "off" }),
                            attributes: None,
                        })
                        .await;
                        ctx.emit_state(EntityState {
                            key: "idle_time".to_string(),
                            state: json!(secs),
                            attributes: None,
                        })
                        .await;
                        secs_since_idle_emit = 0;
                    } else if secs_since_idle_emit >= report_interval {
                        ctx.emit_state(EntityState {
                            key: "idle_time".to_string(),
                            state: json!(secs),
                            attributes: None,
                        })
                        .await;
                        secs_since_idle_emit = 0;
                    }
                    secs_since_idle_emit += 1;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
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
        let Some(secs) = Self::read_idle_secs() else {
            return Vec::new();
        };
        let active = secs < self.threshold_secs.load(Ordering::SeqCst);
        vec![
            EntityState {
                key: "active".to_string(),
                state: json!(if active { "on" } else { "off" }),
                attributes: None,
            },
            EntityState {
                key: "idle_time".to_string(),
                state: json!(secs),
                attributes: None,
            },
        ]
    }
}
