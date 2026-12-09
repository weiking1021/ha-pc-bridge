use serde_json::Value;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_MEDIA_NEXT_TRACK,
    VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
    VK_VOLUME_UP,
};

fn send_vk(vk: u16) {
    let mut inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: 0,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    unsafe {
        SendInput(2, inputs.as_mut_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

fn with_endpoint_volume<T, F: FnOnce(&IAudioEndpointVolume) -> windows::core::Result<T>>(
    f: F,
) -> Option<T> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(err) => {
                    tracing::warn!("CoCreateInstance(MMDeviceEnumerator) failed: {err:?}");
                    return None;
                }
            };
        let device = match enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            Ok(d) => d,
            Err(err) => {
                tracing::warn!("GetDefaultAudioEndpoint failed: {err:?}");
                return None;
            }
        };
        let volume: IAudioEndpointVolume = match device.Activate(CLSCTX_ALL, None) {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!("Activate(IAudioEndpointVolume) failed: {err:?}");
                return None;
            }
        };
        match f(&volume) {
            Ok(res) => Some(res),
            Err(err) => {
                tracing::warn!("IAudioEndpointVolume operation failed: {err:?}");
                None
            }
        }
    }
}

pub fn get_volume_state() -> Option<(f64, bool)> {
    with_endpoint_volume(|vol| unsafe {
        let scalar = vol.GetMasterVolumeLevelScalar()?;
        let muted = vol.GetMute()?.as_bool();
        Ok(((scalar as f64).clamp(0.0, 1.0), muted))
    })
}

pub fn get_default_audio_device_id() -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .ok()?;
        let id = device.GetId().ok()?;
        let s = id.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(id.0 as *const _));
        s
    }
}

pub async fn handle_action(action: &str, data: &Value) -> anyhow::Result<()> {
    match action {
        "play" | "pause" | "play_pause" => send_vk(VK_MEDIA_PLAY_PAUSE),
        "stop" => send_vk(VK_MEDIA_STOP),
        "next" | "next_track" => send_vk(VK_MEDIA_NEXT_TRACK),
        "previous" | "previous_track" => send_vk(VK_MEDIA_PREV_TRACK),
        "volume_mute" => {
            if let Some(mute) = data.get("mute").and_then(|v| v.as_bool()) {
                let set_ok = with_endpoint_volume(|vol| unsafe {
                    vol.SetMute(mute, std::ptr::null())
                })
                .is_some();
                if !set_ok {
                    send_vk(VK_VOLUME_MUTE);
                }
            } else {
                send_vk(VK_VOLUME_MUTE);
            }
        }
        "volume_up" => send_vk(VK_VOLUME_UP),
        "volume_down" => send_vk(VK_VOLUME_DOWN),
        "volume_set" => {
            if let Some(level) = data.get("volume_level").and_then(|v| v.as_f64()) {
                let clamped = level.clamp(0.0, 1.0) as f32;
                let set_ok = with_endpoint_volume(|vol| unsafe {
                    vol.SetMasterVolumeLevelScalar(clamped, std::ptr::null())
                })
                .is_some();
                if !set_ok {
                    let steps = (clamped * 50.0).round() as usize;
                    for _ in 0..50 {
                        send_vk(VK_VOLUME_DOWN);
                    }
                    for _ in 0..steps {
                        send_vk(VK_VOLUME_UP);
                    }
                }
            }
        }
        other => anyhow::bail!("Unsupported media action: {other}"),
    }
    Ok(())
}
