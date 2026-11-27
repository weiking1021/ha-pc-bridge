use std::path::Path;
use tokio::process::Command;

pub async fn show_toast(title: &str, message: &str, image_path: Option<&Path>) -> anyhow::Result<()> {
    let mut cmd = Command::new("notify-send");
    cmd.arg("--app-name=HA PC Bridge");
    if let Some(img) = image_path {
        cmd.arg("-i").arg(img);
    }
    let status = cmd.arg(title).arg(message).status().await?;

    if !status.success() {
        tracing::warn!("notify-send exited with status {status}");
    }
    Ok(())
}
