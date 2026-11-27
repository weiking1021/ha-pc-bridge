use serde_json::Value;
use tokio::process::Command;

pub fn get_volume_state() -> Option<(f64, bool)> {
    let vol_out = std::process::Command::new("pactl")
        .args(["get-sink-volume", "@DEFAULT_SINK@"])
        .output()
        .ok()?;
    let vol_str = String::from_utf8_lossy(&vol_out.stdout);
    let pct = vol_str
        .split('%')
        .next()
        .and_then(|s| s.split_whitespace().last())
        .and_then(|n| n.parse::<f64>().ok())?;

    let mute_out = std::process::Command::new("pactl")
        .args(["get-sink-mute", "@DEFAULT_SINK@"])
        .output()
        .ok();
    let muted = mute_out
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("yes"))
        .unwrap_or(false);

    Some(((pct / 100.0).clamp(0.0, 1.0), muted))
}

pub async fn handle_action(action: &str, data: &Value) -> anyhow::Result<()> {
    match action {
        "play" => {
            let _ = Command::new("playerctl").arg("play").status().await;
        }
        "pause" => {
            let _ = Command::new("playerctl").arg("pause").status().await;
        }
        "play_pause" => {
            let _ = Command::new("playerctl").arg("play-pause").status().await;
        }
        "stop" => {
            let _ = Command::new("playerctl").arg("stop").status().await;
        }
        "next" | "next_track" => {
            let _ = Command::new("playerctl").arg("next").status().await;
        }
        "previous" | "previous_track" => {
            let _ = Command::new("playerctl").arg("previous").status().await;
        }
        "volume_mute" => {
            let arg = match data.get("mute").and_then(|v| v.as_bool()) {
                Some(true) => "1",
                Some(false) => "0",
                None => "toggle",
            };
            let _ = Command::new("pactl")
                .args(["set-sink-mute", "@DEFAULT_SINK@", arg])
                .status()
                .await;
        }
        "volume_set" => {
            if let Some(level) = data.get("volume_level").and_then(|v| v.as_f64()) {
                let pct = format!("{}%", (level.clamp(0.0, 1.0) * 100.0).round() as u32);
                let _ = Command::new("pactl")
                    .args(["set-sink-volume", "@DEFAULT_SINK@", &pct])
                    .status()
                    .await;
            }
        }
        other => anyhow::bail!("Unsupported media action: {other}"),
    }
    Ok(())
}
