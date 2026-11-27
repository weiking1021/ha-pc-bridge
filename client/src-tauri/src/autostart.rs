use std::path::Path;

pub const BACKGROUND_FLAG: &str = "--background";

#[cfg(target_os = "windows")]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const RUN_VALUE: &str = "ha-pc-bridge";

#[cfg(target_os = "linux")]
const DESKTOP_FILE_NAME: &str = "ha-pc-bridge.desktop";

pub fn is_background_launch(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a == BACKGROUND_FLAG)
}

pub fn apply(wanted: bool) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    apply_with_exe(wanted, &exe)
}

fn apply_with_exe(wanted: bool, exe: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::io;
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

        if !wanted {
            let key = match RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)
            {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                other => other?,
            };
            return match key.delete_value(RUN_VALUE) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                other => Ok(other?),
            };
        }

        let cmd = format!("\"{}\" {BACKGROUND_FLAG}", exe.display());
        if let Ok(existing) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_READ)
            .and_then(|k| k.get_value::<String, _>(RUN_VALUE))
        {
            if existing == cmd {
                return Ok(());
            }
        }
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
        key.set_value(RUN_VALUE, &cmd)?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let folder = linux_autostart_dir()?;
        let path = folder.join(DESKTOP_FILE_NAME);
        if !wanted {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                other => return Ok(other?),
            }
        }
        std::fs::create_dir_all(&folder)?;
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=HA PC Bridge\nExec=\"{}\" {}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display(),
            BACKGROUND_FLAG
        );
        if std::fs::read_to_string(&path).ok().as_deref() == Some(content.as_str()) {
            return Ok(());
        }
        std::fs::write(&path, content)?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (wanted, exe);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn linux_autostart_dir() -> anyhow::Result<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| Path::new(v).has_root())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| Path::new(v).has_root())
                .map(|h| Path::new(&h).join(".config"))
        })
        .ok_or_else(|| anyhow::anyhow!("Cannot resolve XDG_CONFIG_HOME or HOME"))?;
    Ok(base.join("autostart"))
}
