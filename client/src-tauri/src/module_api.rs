use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{RwLock, mpsc};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityDecl {
    pub key: String,
    pub platform: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_of_measurement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub features: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityState {
    pub key: String,
    pub state: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Value>,
}

#[derive(Clone)]
pub struct ModuleContext {
    state_tx: mpsc::Sender<EntityState>,
}

impl ModuleContext {
    pub fn new(state_tx: mpsc::Sender<EntityState>) -> Self {
        Self { state_tx }
    }

    pub async fn emit_state(&self, state: EntityState) {
        let _ = self.state_tx.send(state).await;
    }

    pub fn try_emit_state(&self, state: EntityState) {
        let _ = self.state_tx.try_send(state);
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub supported: bool,
    pub entities: Vec<String>,
}

#[async_trait]
pub trait PcModule: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn is_supported(&self) -> bool {
        true
    }
    fn manifest(&self) -> Vec<EntityDecl>;

    async fn start(&self, _ctx: ModuleContext) {}
    async fn stop(&self) {}
    async fn poll_states(&self) -> Vec<EntityState> {
        Vec::new()
    }
    async fn handle_command(&self, _key: &str, _action: &str, _data: Value) -> anyhow::Result<()> {
        Ok(())
    }
}

struct RegisteredModule {
    module: Arc<dyn PcModule>,
    enabled: bool,
    supported: bool,
    running: bool,
}

pub struct ModuleRegistry {
    modules: RwLock<Vec<RegisteredModule>>,
    key_index: RwLock<HashMap<String, usize>>,
    ctx: ModuleContext,
}

impl ModuleRegistry {
    pub fn new(ctx: ModuleContext) -> Self {
        Self {
            modules: RwLock::new(Vec::new()),
            key_index: RwLock::new(HashMap::new()),
            ctx,
        }
    }

    pub async fn register(&self, module: Arc<dyn PcModule>, enabled: bool) {
        let mut mods = self.modules.write().await;
        let idx = mods.len();
        let supported = module.is_supported();
        let effective_enabled = supported && enabled;
        let decls = module.manifest();
        {
            let mut keys = self.key_index.write().await;
            for d in decls {
                keys.insert(d.key, idx);
            }
        }
        mods.push(RegisteredModule {
            module,
            enabled: effective_enabled,
            supported,
            running: false,
        });
    }

    pub async fn start_enabled(&self) {
        let to_start: Vec<Arc<dyn PcModule>> = {
            let mut mods = self.modules.write().await;
            let mut list = Vec::new();
            for entry in mods.iter_mut() {
                if entry.enabled && !entry.running {
                    entry.running = true;
                    list.push(entry.module.clone());
                }
            }
            list
        };
        for m in to_start {
            m.start(self.ctx.clone()).await;
        }
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> bool {
        let action: Option<(Arc<dyn PcModule>, bool)> = {
            let mut mods = self.modules.write().await;
            let mut result = None;
            for entry in mods.iter_mut() {
                if entry.module.id() == id {
                    if !entry.supported {
                        entry.enabled = false;
                        return false;
                    }
                    entry.enabled = enabled;
                    if enabled && !entry.running {
                        entry.running = true;
                        result = Some((entry.module.clone(), true));
                    } else if !enabled && entry.running {
                        entry.running = false;
                        result = Some((entry.module.clone(), false));
                    }
                    break;
                }
            }
            result
        };

        if let Some((module, should_start)) = action {
            if should_start {
                module.start(self.ctx.clone()).await;
            } else {
                module.stop().await;
            }
            true
        } else {
            let mods = self.modules.read().await;
            mods.iter().any(|m| m.module.id() == id)
        }
    }

    pub async fn list_info(&self) -> Vec<ModuleInfo> {
        let mods = self.modules.read().await;
        mods.iter()
            .map(|entry| ModuleInfo {
                id: entry.module.id().to_string(),
                name: entry.module.name().to_string(),
                description: entry.module.description().to_string(),
                enabled: entry.enabled,
                supported: entry.supported,
                entities: entry
                    .module
                    .manifest()
                    .into_iter()
                    .map(|e| e.key)
                    .collect(),
            })
            .collect()
    }

    pub async fn enabled_entities(&self) -> Vec<EntityDecl> {
        let mods = self.modules.read().await;
        let mut out = vec![EntityDecl {
            key: "online".to_string(),
            platform: "binary_sensor".to_string(),
            name: None,
            device_class: Some("connectivity".to_string()),
            entity_category: Some("diagnostic".to_string()),
            unit_of_measurement: None,
            state_class: None,
            icon: None,
            features: None,
            min: None,
            max: None,
            step: None,
        }];
        for entry in mods.iter() {
            if entry.enabled {
                out.extend(entry.module.manifest());
            }
        }
        out
    }

    pub async fn poll_all(&self) -> Vec<EntityState> {
        let enabled_mods: Vec<Arc<dyn PcModule>> = {
            let mods = self.modules.read().await;
            mods.iter()
                .filter(|m| m.enabled)
                .map(|m| m.module.clone())
                .collect()
        };
        let mut states = vec![EntityState {
            key: "online".to_string(),
            state: Value::String("on".to_string()),
            attributes: None,
        }];
        for m in enabled_mods {
            states.extend(m.poll_states().await);
        }
        states
    }

    pub async fn handle_command(&self, key: &str, action: &str, data: Value) -> anyhow::Result<()> {
        let module = {
            let keys = self.key_index.read().await;
            let idx = *keys
                .get(key)
                .ok_or_else(|| anyhow::anyhow!("Unknown entity key: {key}"))?;
            let mods = self.modules.read().await;
            let entry = mods
                .get(idx)
                .ok_or_else(|| anyhow::anyhow!("Module index out of range"))?;
            if !entry.enabled {
                anyhow::bail!("Module '{}' is disabled", entry.module.id());
            }
            entry.module.clone()
        };
        module.handle_command(key, action, data).await
    }
}
