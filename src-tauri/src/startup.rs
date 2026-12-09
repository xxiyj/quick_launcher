//! Register the launcher by stable item ID, using UTF-16 and per-user settings.
use crate::TargetType;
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
