//! Register the launcher by stable item ID, using UTF-16 and per-user settings.
use crate::TargetType;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum StartupRequest {
    RunItem(String),
    ShowWindow,
}

/// The single-instance listener is installed before the application's setup.
/// Windows can forward another Run entry while WebView/COM setup pumps messages.
#[derive(Default)]
pub(super) struct StartupRequests {
    ready: bool,
    pending: Vec<StartupRequest>,
}

impl StartupRequests {
    pub(super) fn submit(&mut self, args: &[String]) -> Option<StartupRequest> {
        let request = if let Some(index) = args.iter().position(|arg| arg == "--run-item") {
            StartupRequest::RunItem(args.get(index + 1)?.clone())
        } else if args.iter().any(|arg| arg == "--start-minimized") {
            return None;
        } else {
            StartupRequest::ShowWindow
        };
        if self.ready {
            Some(request)
        } else {
            self.pending.push(request);
            None
        }
    }

    pub(super) fn finish_setup(&mut self) -> Vec<StartupRequest> {
        self.ready = true;
        std::mem::take(&mut self.pending)
    }
}

#[cfg(windows)]
fn write_value(name: &str, command: Option<String>) -> Result<(), String> {
    use windows::{
        core::PCWSTR,
        Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        },
    };
    let subkey = crate::wide_path("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let value_name = crate::wide_path(name);
    let command = command.map(|value| crate::wide_path(&value));
    if command.as_ref().is_some_and(|value| value.len() > 260) {
        return Err("自启动命令超过 Windows Run 长度限制，请缩短程序路径".into());
    }
    let removing = command.is_none();
    let mut key = HKEY::default();
    unsafe {
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if status.0 != 0 {
            return Err(format!("无法打开自启动注册表：{}", status.0));
        }
        let result = if let Some(command) = command {
            let bytes =
                std::slice::from_raw_parts(command.as_ptr().cast::<u8>(), command.len() * 2);
            RegSetValueExW(key, PCWSTR(value_name.as_ptr()), None, REG_SZ, Some(bytes))
        } else {
            RegDeleteValueW(key, PCWSTR(value_name.as_ptr()))
        };
        let _ = RegCloseKey(key);
        if result.0 == 0 || (removing && result.0 == 2) {
            Ok(())
        } else {
            Err(format!("无法更新自启动注册表：{}", result.0))
        }
    }
}
#[cfg(windows)]
pub(super) fn set_startup_enabled(
    enabled: bool,
    start_minimized_to_tray: bool,
) -> Result<(), String> {
    let command = if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Some(format!(
            "\"{}\"{}",
            exe.to_string_lossy(),
            if start_minimized_to_tray {
                " --start-minimized"
            } else {
                ""
            }
        ))
    } else {
        None
    };
    write_value("Quick Launcher", command)
}
#[cfg(windows)]
pub(super) fn set_launcher_item_startup(
    item_id: &str,
    enabled: bool,
    _path: &str,
    _args: &str,
    _target_type: &TargetType,
    _shortcut_path: Option<&str>,
) -> Result<(), String> {
    if item_id.is_empty()
        || !item_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("启动项 ID 无效".into());
    }
    let command = if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Some(format!(
            "\"{}\" --run-item {}",
            exe.to_string_lossy(),
            item_id
        ))
    } else {
        None
    };
    write_value(&format!("Quick Launcher Item {item_id}"), command)
}
#[cfg(not(windows))]
pub(super) fn set_startup_enabled(
    _enabled: bool,
    _start_minimized_to_tray: bool,
) -> Result<(), String> {
    Err("自启动仅支持 Windows".into())
}
#[cfg(not(windows))]
pub(super) fn set_launcher_item_startup(
    _item_id: &str,
    _enabled: bool,
    _path: &str,
    _args: &str,
    _target_type: &TargetType,
    _shortcut_path: Option<&str>,
) -> Result<(), String> {
    Err("自启动仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }

    #[test]
    fn concurrent_logon_requests_wait_for_setup_and_keep_their_order() {
        let mut queue = StartupRequests::default();
        for values in [
            vec!["launcher.exe", "--run-item", "first"],
            vec!["launcher.exe", "--start-minimized"],
            vec!["launcher.exe", "--run-item", "second"],
            vec!["launcher.exe"],
        ] {
            assert_eq!(queue.submit(&args(&values)), None);
        }
        assert_eq!(
            queue.finish_setup(),
            vec![
                StartupRequest::RunItem("first".into()),
                StartupRequest::RunItem("second".into()),
                StartupRequest::ShowWindow,
            ]
        );
        assert!(queue.finish_setup().is_empty());
        assert_eq!(
            queue.submit(&args(&["launcher.exe", "--run-item", "later"])),
            Some(StartupRequest::RunItem("later".into()))
        );
        assert_eq!(
            queue.submit(&args(&["launcher.exe"])),
            Some(StartupRequest::ShowWindow)
        );
        assert_eq!(
            queue.submit(&args(&["launcher.exe", "--start-minimized"])),
            None
        );
    }

    #[test]
    fn incomplete_item_request_never_opens_window_or_launches_an_item() {
        let mut queue = StartupRequests::default();
        assert_eq!(queue.submit(&args(&["launcher.exe", "--run-item"])), None);
        assert!(queue.finish_setup().is_empty());
        assert_eq!(queue.submit(&args(&["launcher.exe", "--run-item"])), None);
    }
}
