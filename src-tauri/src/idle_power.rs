//! Checks Windows' last system input every five seconds and enables/restores the
//! temporary power-saving mode when the configured idle threshold is crossed.
use crate::{power::PowerSavingController, AppState};
use std::{sync::Mutex, time::Duration};
use tauri::{Emitter, Manager};

#[cfg(windows)]
fn idle_for() -> Result<Duration, String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        let now = unsafe { GetTickCount() };
        Ok(Duration::from_millis(now.wrapping_sub(info.dwTime) as u64))
    } else {
        Err("无法读取 Windows 最近输入时间".into())
    }
}

#[cfg(not(windows))]
fn idle_for() -> Result<Duration, String> {
    Ok(Duration::ZERO)
}

pub fn start(app: tauri::AppHandle) -> Result<(), String> {
    std::thread::Builder::new()
        .name("launcher-idle-power".into())
        .spawn(move || {
            let mut published_state = None;
            loop {
                let setting = app
                    .state::<Mutex<AppState>>()
                    .lock()
                    .ok()
                    .and_then(|state| {
                        if state.exit_authorized {
                            None
                        } else {
                            state.data.as_ref().map(|data| {
                                (
                                    data.settings.idle_power_saving_enabled,
                                    data.settings.idle_power_saving_minutes.clamp(1, 1440),
                                )
                            })
                        }
                    });

                let minutes = setting.map(|(_, minutes)| minutes).unwrap_or(10);
                let idle = if setting.is_some_and(|(enabled, _)| enabled) {
                    match idle_for() {
                        Ok(idle) => Some(idle),
                        Err(error) => {
                            eprintln!("Automatic power idle check failed: {error}");
                            std::thread::sleep(Duration::from_secs(5));
                            continue;
                        }
                    }
                } else {
                    None
                };
                // The controller owns the session state; keep no separate automatic
                // flag here, which could become stale after a manual button click.
                let status =
                    if let Ok(mut power) = app.state::<Mutex<PowerSavingController>>().lock() {
                        if let Err(error) = power.update_idle(idle, minutes) {
                            eprintln!("Automatic power saving failed: {error}");
                        }
                        power.status().ok()
                    } else {
                        None
                    };
                if let Some(status) = status {
                    if published_state.as_ref() != Some(&status)
                        && app.emit("power-saving-changed", &status).is_ok()
                    {
                        published_state = Some(status);
                    }
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        })
        .map(|_| ())
        .map_err(|error| format!("无法启动自动节能检测：{error}"))
}
