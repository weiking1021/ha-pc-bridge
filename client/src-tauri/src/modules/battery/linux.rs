use super::BatterySnapshot;
use std::fs;
use std::path::Path;

pub fn read_battery() -> Option<BatterySnapshot> {
    let base = Path::new("/sys/class/power_supply");
    let entries = fs::read_dir(base).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let ty = fs::read_to_string(path.join("type")).unwrap_or_default();
        if ty.trim() != "Battery" {
            continue;
        }
        let cap = fs::read_to_string(path.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(0)
            .min(100);
        let status = fs::read_to_string(path.join("status")).unwrap_or_default();
        let charging = status.trim().eq_ignore_ascii_case("Charging");
        return Some(BatterySnapshot {
            has_battery: true,
            level: cap,
            charging,
        });
    }
    None
}
