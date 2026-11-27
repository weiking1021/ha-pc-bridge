use std::process::Command;

fn parse_first_u64(text: &str) -> Option<u64> {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
}

fn run_cmd_u64(prog: &str, args: &[&str]) -> Option<u64> {
    let out = Command::new(prog).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_first_u64(&String::from_utf8_lossy(&out.stdout))
}

pub fn idle_seconds() -> Option<u64> {
    // 1. X11 (xprintidle returns ms)
    if let Some(ms) = run_cmd_u64("xprintidle", &[]) {
        return Some(ms / 1000);
    }

    // 2. KDE Plasma (Wayland & X11): org.freedesktop.ScreenSaver at /ScreenSaver returns ms
    if let Some(ms) = run_cmd_u64(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.freedesktop.ScreenSaver",
            "--object-path",
            "/ScreenSaver",
            "--method",
            "org.freedesktop.ScreenSaver.GetSessionIdleTime",
        ],
    ) {
        return Some(ms / 1000);
    }

    for qdbus in ["qdbus6", "qdbus"] {
        if let Some(ms) = run_cmd_u64(
            qdbus,
            &[
                "org.freedesktop.ScreenSaver",
                "/ScreenSaver",
                "GetSessionIdleTime",
            ],
        ) {
            return Some(ms / 1000);
        }
    }

    // 3. GNOME Mutter IdleMonitor (returns ms)
    if let Some(ms) = run_cmd_u64(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.gnome.Mutter.IdleMonitor",
            "--object-path",
            "/org/gnome/Mutter/IdleMonitor/Core",
            "--method",
            "org.gnome.Mutter.IdleMonitor.GetIdletime",
        ],
    ) {
        return Some(ms / 1000);
    }

    // 4. Generic freedesktop ScreenSaver (returns seconds on XFCE/MATE/Cinnamon)
    if let Some(secs) = run_cmd_u64(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.freedesktop.ScreenSaver",
            "--object-path",
            "/org/freedesktop/ScreenSaver",
            "--method",
            "org.freedesktop.ScreenSaver.GetSessionIdleTime",
        ],
    ) {
        return Some(secs);
    }

    None
}
