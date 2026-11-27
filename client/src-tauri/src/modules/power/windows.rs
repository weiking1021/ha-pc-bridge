use tokio::process::Command;
use windows_sys::Win32::System::Power::SetSuspendState;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub async fn sleep() -> anyhow::Result<()> {
    let ok = unsafe { SetSuspendState(false, false, false) };
    if !ok {
        anyhow::bail!("SetSuspendState failed");
    }
    Ok(())
}

pub async fn reboot() -> anyhow::Result<()> {
    Command::new("shutdown")
        .args(["/r", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .await?;
    Ok(())
}

pub async fn shutdown() -> anyhow::Result<()> {
    Command::new("shutdown")
        .args(["/s", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .await?;
    Ok(())
}
