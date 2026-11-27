pub mod battery;
pub mod idle;
pub mod media_player;
pub mod notify;
pub mod power;
pub mod screen_lock;

use crate::config::AppConfig;
use crate::module_api::ModuleRegistry;
use std::sync::Arc;

pub struct RegisteredHandles {
    pub media_player: Arc<media_player::MediaPlayerModule>,
    pub idle: Arc<idle::IdleModule>,
}

pub async fn register_all_modules(
    registry: &ModuleRegistry,
    config: &AppConfig,
) -> RegisteredHandles {
    let is_enabled = |id: &str| *config.enabled_modules.get(id).unwrap_or(&true);
    let media_mod = Arc::new(media_player::MediaPlayerModule::new(
        config.media_player.clone(),
    ));
    let idle_mod = Arc::new(idle::IdleModule::new(
        config.idle_threshold_secs,
        config.idle_report_interval_secs,
    ));

    registry
        .register(Arc::new(notify::NotifyModule::new()), is_enabled("notify"))
        .await;
    registry
        .register(media_mod.clone(), is_enabled("media_player"))
        .await;
    registry
        .register(idle_mod.clone(), is_enabled("idle"))
        .await;
    registry
        .register(
            Arc::new(screen_lock::ScreenLockModule::new()),
            is_enabled("screen_lock"),
        )
        .await;
    registry
        .register(
            Arc::new(battery::BatteryModule::new()),
            is_enabled("battery"),
        )
        .await;
    registry
        .register(Arc::new(power::PowerModule::new()), is_enabled("power"))
        .await;

    RegisteredHandles {
        media_player: media_mod,
        idle: idle_mod,
    }
}
