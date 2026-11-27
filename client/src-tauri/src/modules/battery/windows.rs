use super::BatterySnapshot;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

pub fn read_battery() -> Option<BatterySnapshot> {
    let mut status = SYSTEM_POWER_STATUS {
        ACLineStatus: 0,
        BatteryFlag: 0,
        BatteryLifePercent: 255,
        SystemStatusFlag: 0,
        BatteryLifeTime: 0,
        BatteryFullLifeTime: 0,
    };

    let ok = unsafe { GetSystemPowerStatus(&mut status) };
    if ok == 0 {
        return None;
    }

    // BatteryFlag 128 = No system battery
    let no_battery = (status.BatteryFlag & 128) != 0 || status.BatteryLifePercent == 255;
    if no_battery {
        return Some(BatterySnapshot {
            has_battery: false,
            level: 0,
            charging: false,
        });
    }

    let charging = status.ACLineStatus == 1 || (status.BatteryFlag & 8) != 0;
    Some(BatterySnapshot {
        has_battery: true,
        level: status.BatteryLifePercent.min(100),
        charging,
    })
}
