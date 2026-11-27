use std::process::Command as StdCommand;
use tokio::process::Command;

pub fn is_locked() -> bool {
    let out = StdCommand::new("loginctl")
        .args(["show-session", "self", "-p", "LockedHint", "--value"])
        .output();
    if let Ok(o) = out {
        if o.status.success() {
            return String::from_utf8_lossy(&o.stdout).trim() == "yes";
        }
    }
    false
}

pub async fn lock_screen() -> anyhow::Result<()> {
    let status = Command::new("loginctl").arg("lock-session").status().await?;
    if !status.success() {
        anyhow::bail!("loginctl lock-session failed");
    }
    Ok(())
}
