use tokio::process::Command;

pub async fn sleep() -> anyhow::Result<()> {
    Command::new("systemctl").arg("suspend").status().await?;
    Ok(())
}

pub async fn reboot() -> anyhow::Result<()> {
    Command::new("systemctl").arg("reboot").status().await?;
    Ok(())
}

pub async fn shutdown() -> anyhow::Result<()> {
    Command::new("systemctl").arg("poweroff").status().await?;
    Ok(())
}
