use std::path::Path;
use std::sync::OnceLock;
use tokio::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const AUMID: &str = "io.github.weiking1021.HaPcBridge";
const ICON_BYTES: &[u8] = include_bytes!("../../../icons/128x128.png");

static AUMID_READY: OnceLock<()> = OnceLock::new();

fn ensure_aumid_registered_script() -> String {
    let icon_path = std::env::temp_dir().join("ha-pc-bridge-icon.png");
    if !icon_path.exists() {
        let _ = std::fs::write(&icon_path, ICON_BYTES);
    }
    let icon_esc = escape_ps(&icon_path.to_string_lossy());
    format!(
        r#"
$reg = 'HKCU:\Software\Classes\AppUserModelId\{AUMID}'
if (-not (Test-Path $reg)) {{ New-Item -Path $reg -Force | Out-Null }}
Set-ItemProperty -Path $reg -Name 'DisplayName' -Value 'HA PC Bridge' -Force
Set-ItemProperty -Path $reg -Name 'IconUri' -Value '{icon_esc}' -Force
"#
    )
}

pub async fn show_toast(title: &str, message: &str, image_path: Option<&Path>) -> anyhow::Result<()> {
    let title_esc = escape_ps(title);
    let msg_esc = escape_ps(message);

    let reg_block = if AUMID_READY.get().is_none() {
        let _ = AUMID_READY.set(());
        ensure_aumid_registered_script()
    } else {
        String::new()
    };

    let xml_body = if let Some(img) = image_path {
        let img_str = img.to_string_lossy().replace('\\', "/");
        let img_uri = escape_ps(&format!("file:///{img_str}"));
        format!(
            "<toast><visual><binding template=\"ToastGeneric\"><text>{title_esc}</text><text>{msg_esc}</text><image placement=\"hero\" src=\"{img_uri}\"/></binding></visual></toast>"
        )
    } else {
        format!(
            "<toast><visual><binding template=\"ToastGeneric\"><text>{title_esc}</text><text>{msg_esc}</text></binding></visual></toast>"
        )
    };

    let script = format!(
        r#"
{reg_block}
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('{xml_body}')
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{AUMID}').Show($toast)
"#
    );

    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .await?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        tracing::warn!("Toast PowerShell failed: {err}");
    }
    Ok(())
}

fn escape_ps(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
