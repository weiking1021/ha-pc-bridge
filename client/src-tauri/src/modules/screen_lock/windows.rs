use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_SWITCHDESKTOP, OpenInputDesktop,
};

pub fn is_locked() -> bool {
    unsafe {
        let desk = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if desk.is_null() {
            true
        } else {
            CloseDesktop(desk);
            false
        }
    }
}

pub fn lock_screen() -> anyhow::Result<()> {
    let ok = unsafe { LockWorkStation() };
    if ok == 0 {
        anyhow::bail!("LockWorkStation failed");
    }
    Ok(())
}
