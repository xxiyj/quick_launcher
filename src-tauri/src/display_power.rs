//! Temporary refresh-rate changes, with a separate write-ahead recovery journal.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mode {
    width: u32,
    height: u32,
    bits: u32,
    orientation: u32,
    fixed_output: u32,
    flags: u32,
    x: i32,
    y: i32,
    hz: u32,
}

impl Mode {
    fn same_layout(&self, other: &Self) -> bool {
        let mut mode = other.clone();
        mode.hz = self.hz;
        *self == mode
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Screen {
    device: String,
    identity: String,
    current: Mode,
    modes: Vec<Mode>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Change {
    device: String,
    identity: String,
    original: Mode,
    applied: Mode,
    #[serde(default)]
    confirmed: bool,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    boot_time: u64,
    changes: Vec<Change>,
}

pub(crate) trait DisplayApi {
    fn screens(&self) -> Result<Vec<Screen>, String>;
    fn apply(&self, screen: &Screen, mode: &Mode) -> Result<(), String>;
    fn boot_time(&self) -> u64;
}

#[derive(Default)]
pub struct NativeDisplay;

pub struct RefreshController<A = NativeDisplay> {
    api: A,
    path: Option<PathBuf>,
    changes: Vec<Change>,
    session: bool,
    blocked: bool,
    warning: Option<String>,
}

impl Default for RefreshController {
    fn default() -> Self {
        Self {
            api: NativeDisplay,
            path: None,
            changes: Vec::new(),
            session: false,
            blocked: false,
            warning: None,
        }
    }
}

impl<A: DisplayApi> RefreshController<A> {
    fn save(&self) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("刷新率恢复记录路径不可用")?;
        let record = Journal {
            boot_time: self.api.boot_time(),
            changes: self.changes.clone(),
        };
        crate::storage::atomic_write(
            path,
            &serde_json::to_vec(&record).map_err(|e| e.to_string())?,
            false,
        )
    }

    fn load(&mut self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("刷新率恢复记录不可读：{error}")),
        };
        let record: Journal =
            serde_json::from_slice(&bytes).map_err(|e| format!("刷新率恢复记录不可读：{e}"))?;
        // Device names and temporary mode ownership do not survive a system boot.
        if record.boot_time.abs_diff(self.api.boot_time()) > 5 {
            self.changes.clear();
            return self.save();
        }
        if record.changes.iter().any(|change| {
            change.device.is_empty()
                || change.identity.is_empty()
                || change.original.hz <= 60
                || change.applied.hz != 60
                || !change.original.same_layout(&change.applied)
        }) {
            return Err("刷新率恢复记录无效".into());
        }
        self.changes = record.changes;
        Ok(())
    }

    fn remove_change(&mut self, index: usize) -> Result<(), String> {
        let removed = self.changes.remove(index);
        if let Err(error) = self.save() {
            self.changes.insert(index, removed);
            return Err(error);
        }
        Ok(())
    }

    pub fn enable(&mut self) {
        if self.session || self.blocked {
            return;
        }
        // Resolve older pending changes before accepting a new baseline.
        if !self.changes.is_empty() {
            if let Err(error) = self.restore() {
                self.warning = Some(error);
            }
            if !self.changes.is_empty() {
                return;
            }
        }
        self.session = true;
        self.warning = None;
        let screens = match self.api.screens() {
            Ok(screens) => screens,
            Err(error) => {
                self.warning = Some(error);
                return;
            }
        };
        let mut warnings = Vec::new();
        let mut eligible = 0;
        for screen in screens {
            if screen.current.hz <= 60 {
                continue;
            }
            let Some(target) = screen
                .modes
                .iter()
                .find(|mode| mode.hz == 60 && screen.current.same_layout(mode))
                .cloned()
            else {
                warnings.push(format!(
                    "{}：不支持当前分辨率下的 60 Hz，已跳过",
                    screen.device
                ));
                continue;
            };
            eligible += 1;
            self.changes.push(Change {
                device: screen.device.clone(),
                identity: screen.identity.clone(),
                original: screen.current.clone(),
                applied: target.clone(),
                confirmed: false,
            });
            if let Err(error) = self.save() {
                self.changes.pop();
                warnings.push(format!("刷新率恢复记录保存失败，已跳过切换：{error}"));
                break;
            }
            // Write-ahead intent survives a crash between the call and verification.
            match self.api.apply(&screen, &target) {
                Ok(()) => {
                    if let Some(change) = self.changes.last_mut() {
                        change.confirmed = true;
                    }
                    if let Err(error) = self.save() {
                        warnings.push(error);
                    }
                }
                Err(error) => {
                    warnings.push(format!("{}：{error}", screen.device));
                    // Keep intent until restore can inspect the actual current mode.
                }
            }
        }
        if eligible == 0 && warnings.is_empty() {
            warnings.push("没有需要调整或可安全调整至 60 Hz 的屏幕".into());
        }
        self.warning = (!warnings.is_empty()).then(|| warnings.join("；"));
    }

    pub fn restore(&mut self) -> Result<(), String> {
        self.session = false;
        if self.blocked || self.changes.is_empty() {
            if !self.blocked {
                self.warning = None;
            }
            return Ok(());
        }
        let screens = self
            .api
            .screens()
            .inspect_err(|error| self.warning = Some(error.clone()))?;
        let mut errors = Vec::new();
        for index in (0..self.changes.len()).rev() {
            let change = self.changes[index].clone();
            let Some(screen) = screens
                .iter()
                .find(|screen| screen.identity == change.identity)
            else {
                continue; // Disconnected: retain the record for reconnection.
            };
            if screen.current != change.applied {
                // Already restored, or changed by the user: never overwrite it.
                if let Err(error) = self.remove_change(index) {
                    errors.push(error);
                }
                continue;
            }
            if !screen.modes.contains(&change.original) {
                errors.push(format!("{}：原刷新率暂不可用", change.device));
                continue;
            }
            match self.api.apply(screen, &change.original) {
                Ok(()) => {
                    if let Err(error) = self.remove_change(index) {
                        errors.push(error);
                    }
                }
                Err(error) => errors.push(format!("{}：刷新率恢复失败：{error}", change.device)),
            }
        }
        if !self.changes.is_empty() && errors.is_empty() {
            self.warning = Some("部分屏幕已断开，重连后将尝试恢复原刷新率".into());
        }
        if errors.is_empty() {
            if self.changes.is_empty() {
                self.warning = None;
            }
            Ok(())
        } else {
            let error = errors.join("；");
            self.warning = Some(error.clone());
            Err(error)
        }
    }

    pub fn changed_count(&self) -> usize {
        if self.session {
            self.changes.iter().filter(|c| c.confirmed).count()
        } else {
            0
        }
    }
    pub fn pending_count(&self) -> usize {
        if self.session {
            self.changes.iter().filter(|c| !c.confirmed).count()
        } else {
            self.changes.len()
        }
    }
    pub fn warning(&self) -> Option<String> {
        self.warning.clone()
    }
}

impl RefreshController {
    pub fn with_journal(path: PathBuf) -> Self {
        let mut controller = Self {
            path: Some(path),
            ..Self::default()
        };
        if let Err(error) = controller.load() {
            controller.blocked = true;
            controller.warning = Some(error);
        } else if let Err(error) = controller.restore() {
            controller.warning = Some(error);
        }
        controller
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use windows::{core::PCWSTR, Win32::Graphics::Gdi::*};

    fn text(value: &[u16]) -> String {
        String::from_utf16_lossy(
            &value[..value.iter().position(|c| *c == 0).unwrap_or(value.len())],
        )
    }
    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }
    fn mode(value: &DEVMODEW) -> Mode {
        let display = unsafe { value.Anonymous1.Anonymous2 };
        Mode {
            width: value.dmPelsWidth,
            height: value.dmPelsHeight,
            bits: value.dmBitsPerPel,
            hz: value.dmDisplayFrequency,
            orientation: display.dmDisplayOrientation.0,
            fixed_output: display.dmDisplayFixedOutput.0,
            x: display.dmPosition.x,
            y: display.dmPosition.y,
            flags: unsafe { value.Anonymous2.dmDisplayFlags },
        }
    }
    fn read(device: &str, index: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
        let name = wide(device);
        let mut value = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        unsafe {
            EnumDisplaySettingsExW(
                PCWSTR(name.as_ptr()),
                index,
                &mut value,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
        }
        .as_bool()
        .then_some(value)
    }
    impl DisplayApi for NativeDisplay {
        fn boot_time(&self) -> u64 {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetTickCount64() -> u64;
            }
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
                .saturating_sub(unsafe { GetTickCount64() } / 1000)
        }
        fn screens(&self) -> Result<Vec<Screen>, String> {
            let mut screens = Vec::new();
            for index in 0..128 {
                let mut adapter = DISPLAY_DEVICEW {
                    cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                    ..Default::default()
                };
                if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut adapter, 0) }.as_bool()
                {
                    break;
                }
                let flags = adapter.StateFlags;
                let description = text(&adapter.DeviceString).to_lowercase();
                if !flags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP)
                    || flags.0
                        & (DISPLAY_DEVICE_MIRRORING_DRIVER.0
                            | DISPLAY_DEVICE_REMOTE.0
                            | DISPLAY_DEVICE_RDPUDD.0)
                        != 0
                    || ["virtual", "indirect", "remote"]
                        .iter()
                        .any(|word| description.contains(word))
                {
                    continue;
                }
                let device = text(&adapter.DeviceName);
                let name = wide(&device);
                let mut monitors = Vec::new();
                for child in 0..128 {
                    let mut monitor = DISPLAY_DEVICEW {
                        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                        ..Default::default()
                    };
                    if !unsafe {
                        EnumDisplayDevicesW(PCWSTR(name.as_ptr()), child, &mut monitor, 1)
                    }
                    .as_bool()
                    {
                        break;
                    }
                    if monitor.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) {
                        monitors.push(text(&monitor.DeviceID));
                    }
                }
                // Multiple physical monitors on one source may be a clone group.
                if monitors.len() != 1 || monitors[0].is_empty() {
                    continue;
                }
                let Some(current) = read(&device, ENUM_CURRENT_SETTINGS) else {
                    continue;
                };
                let current = mode(&current);
                let mut modes = Vec::new();
                for candidate in 0..4096 {
                    let Some(value) = read(&device, ENUM_DISPLAY_SETTINGS_MODE(candidate)) else {
                        break;
                    };
                    let mut value = mode(&value);
                    // Enumerated modes omit desktop placement; switching must keep it.
                    value.x = current.x;
                    value.y = current.y;
                    modes.push(value);
                }
                screens.push(Screen {
                    device,
                    identity: format!("{}|{}", text(&adapter.DeviceID), monitors[0]),
                    current,
                    modes,
                });
            }
            // Conservative clone detection: overlapping source origins are skipped.
            let positions: Vec<_> = screens.iter().map(|s| (s.current.x, s.current.y)).collect();
            screens.retain(|s| {
                positions
                    .iter()
                    .filter(|p| **p == (s.current.x, s.current.y))
                    .count()
                    == 1
            });
            Ok(screens)
        }
        fn apply(&self, screen: &Screen, target: &Mode) -> Result<(), String> {
            let attached = self.screens()?;
            if !attached.iter().any(|s| {
                s.device == screen.device
                    && s.identity == screen.identity
                    && s.current == screen.current
            }) {
                return Err("屏幕连接或模式已改变，已跳过切换".into());
            }
            let mut value =
                read(&screen.device, ENUM_CURRENT_SETTINGS).ok_or("无法读取屏幕当前模式")?;
            if mode(&value) != screen.current || !screen.current.same_layout(target) {
                return Err("屏幕配置已改变，已跳过切换".into());
            }
            value.dmDisplayFrequency = target.hz;
            value.dmFields = DM_DISPLAYFREQUENCY;
            let name = wide(&screen.device);
            let test = unsafe {
                ChangeDisplaySettingsExW(PCWSTR(name.as_ptr()), Some(&value), None, CDS_TEST, None)
            };
            if test != DISP_CHANGE_SUCCESSFUL {
                return Err(format!("刷新率模式测试失败（{}）", test.0));
            }
            // No CDS_UPDATEREGISTRY: apply only for this Windows session.
            let result = unsafe {
                ChangeDisplaySettingsExW(
                    PCWSTR(name.as_ptr()),
                    Some(&value),
                    None,
                    CDS_TYPE(0),
                    None,
                )
            };
            if result != DISP_CHANGE_SUCCESSFUL {
                return Err(format!("刷新率切换失败（{}）", result.0));
            }
            if read(&screen.device, ENUM_CURRENT_SETTINGS)
                .as_ref()
                .map(mode)
                .as_ref()
                != Some(target)
            {
                return Err("刷新率切换后验证失败".into());
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
impl DisplayApi for NativeDisplay {
    fn screens(&self) -> Result<Vec<Screen>, String> {
        Ok(Vec::new())
    }
    fn apply(&self, _: &Screen, _: &Mode) -> Result<(), String> {
        Err("刷新率切换仅支持 Windows".into())
    }
    fn boot_time(&self) -> u64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct FakeDisplay {
        screens: RefCell<Vec<Screen>>,
        calls: RefCell<Vec<(String, u32)>>,
        fail_device: RefCell<Option<String>>,
        boot: Cell<u64>,
        journal: PathBuf,
    }
    impl DisplayApi for FakeDisplay {
        fn boot_time(&self) -> u64 {
            self.boot.get()
        }
        fn screens(&self) -> Result<Vec<Screen>, String> {
            Ok(self.screens.borrow().clone())
        }
        fn apply(&self, screen: &Screen, mode: &Mode) -> Result<(), String> {
            // Every display mutation must already have a durable recovery intent.
            let journal: Journal =
                serde_json::from_slice(&std::fs::read(&self.journal).unwrap()).unwrap();
            assert!(journal
                .changes
                .iter()
                .any(|c| c.identity == screen.identity));
            self.calls
                .borrow_mut()
                .push((screen.device.clone(), mode.hz));
            if self.fail_device.borrow().as_ref() == Some(&screen.device) {
                return Err("driver rejected mode".into());
            }
            let mut screens = self.screens.borrow_mut();
            let current = screens
                .iter_mut()
                .find(|s| s.identity == screen.identity)
                .unwrap();
            current.current = mode.clone();
            Ok(())
        }
    }
    impl Drop for FakeDisplay {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.journal);
            if let Some(parent) = self.journal.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        }
    }
    fn screen(name: &str, hz: u32, supports_60: bool) -> Screen {
        let current = Mode {
            width: 2560,
            height: 1440,
            bits: 32,
            orientation: 0,
            fixed_output: 0,
            flags: 0,
            x: 0,
            y: 0,
            hz,
        };
        let mut modes = vec![current.clone()];
        if supports_60 {
            modes.push(Mode {
                hz: 60,
                ..current.clone()
            });
        }
        Screen {
            device: name.into(),
            identity: format!("monitor:{name}"),
            current,
            modes,
        }
    }
    fn controller(screens: Vec<Screen>) -> RefreshController<FakeDisplay> {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir()
            .join(format!("ql-display-{}-{unique}", std::process::id()))
            .join("recovery.json");
        RefreshController {
            api: FakeDisplay {
                screens: RefCell::new(screens),
                calls: RefCell::new(Vec::new()),
                fail_device: RefCell::new(None),
                boot: Cell::new(100),
                journal: path.clone(),
            },
            path: Some(path),
            changes: Vec::new(),
            session: false,
            blocked: false,
            warning: None,
        }
    }

    #[test]
    fn mixed_screens_only_lower_supported_high_refresh_and_restore() {
        let mut c = controller(vec![
            screen("144Hz", 144, true),
            screen("60Hz", 60, true),
            screen("48Hz", 48, true),
            screen("no60", 120, false),
        ]);
        c.enable();
        assert_eq!(c.changed_count(), 1);
        assert!(c.warning().unwrap().contains("60 Hz"));
        c.enable(); // Never replace the 144 Hz baseline with 60 Hz.
        assert_eq!(c.api.calls.borrow().len(), 1);
        c.restore().unwrap();
        assert_eq!(c.api.screens.borrow()[0].current.hz, 144);
        assert_eq!(c.api.calls.borrow().len(), 2);
        assert_eq!(c.pending_count(), 0);
        assert!(c.warning().is_none());
    }

    #[test]
    fn different_resolution_or_orientation_is_not_a_refresh_candidate() {
        let mut s = screen("144Hz", 144, false);
        s.modes.push(Mode {
            hz: 60,
            width: 1920,
            ..s.current.clone()
        });
        s.modes.push(Mode {
            hz: 60,
            orientation: 1,
            ..s.current.clone()
        });
        let mut c = controller(vec![s]);
        c.enable();
        assert_eq!(c.changed_count(), 0);
        assert!(c.api.calls.borrow().is_empty());
    }

    #[test]
    fn partial_switch_failure_does_not_block_other_screens() {
        let mut c = controller(vec![screen("bad", 144, true), screen("good", 165, true)]);
        *c.api.fail_device.borrow_mut() = Some("bad".into());
        c.enable();
        assert_eq!(c.changed_count(), 1);
        assert_eq!(c.pending_count(), 1);
        assert!(c.warning().is_some());
        c.restore().unwrap(); // Failed screen was never changed, so needs no write.
        assert_eq!(c.api.screens.borrow()[1].current.hz, 165);
        assert!(c.changes.is_empty());
    }

    #[test]
    fn restore_preserves_user_mode_change() {
        let mut c = controller(vec![screen("144Hz", 144, true)]);
        c.enable();
        c.api.screens.borrow_mut()[0].current.hz = 120;
        c.restore().unwrap();
        assert_eq!(c.api.screens.borrow()[0].current.hz, 120);
        assert_eq!(c.api.calls.borrow().len(), 1);
        assert!(c.changes.is_empty());
    }

    #[test]
    fn disconnected_identity_is_retained_until_same_screen_returns() {
        let mut c = controller(vec![screen("144Hz", 144, true)]);
        c.enable();
        let original = c.api.screens.borrow()[0].clone();
        // Same Windows display name, different physical screen.
        c.api.screens.borrow_mut()[0].identity = "different-monitor".into();
        c.restore().unwrap();
        assert_eq!(c.pending_count(), 1);
        assert_eq!(c.api.calls.borrow().len(), 1);
        c.api.screens.borrow_mut()[0] = original;
        c.restore().unwrap();
        assert_eq!(c.pending_count(), 0);
        assert_eq!(c.api.screens.borrow()[0].current.hz, 144);
    }

    #[test]
    fn failed_restore_keeps_journal_and_retries() {
        let mut c = controller(vec![screen("144Hz", 144, true)]);
        c.enable();
        *c.api.fail_device.borrow_mut() = Some("144Hz".into());
        assert!(c.restore().is_err());
        assert_eq!(c.pending_count(), 1);
        let saved: Journal =
            serde_json::from_slice(&std::fs::read(c.path.as_ref().unwrap()).unwrap()).unwrap();
        assert_eq!(saved.changes[0].original.hz, 144);
        *c.api.fail_device.borrow_mut() = None;
        c.restore().unwrap();
        assert!(c.changes.is_empty());
    }

    #[test]
    fn same_boot_restart_recovers_intent_even_before_confirmation() {
        let mut c = controller(vec![screen("144Hz", 144, true)]);
        c.enable();
        c.changes[0].confirmed = false;
        c.save().unwrap();
        c.changes.clear();
        c.session = false;
        c.load().unwrap();
        c.restore().unwrap();
        assert_eq!(c.api.screens.borrow()[0].current.hz, 144);
        assert_eq!(c.pending_count(), 0);
    }

    #[test]
    fn new_system_boot_discards_old_intent_without_display_mutation() {
        let mut c = controller(vec![screen("144Hz", 144, true)]);
        c.enable();
        c.api.boot.set(500);
        c.changes.clear();
        c.session = false;
        c.load().unwrap();
        c.restore().unwrap();
        assert_eq!(c.api.calls.borrow().len(), 1);
        assert!(c.changes.is_empty());
    }

    #[test]
    fn journal_write_failure_prevents_display_mutation() {
        let mut c = controller(vec![screen("144Hz", 144, true)]);
        c.path = None;
        c.enable();
        assert!(c.api.calls.borrow().is_empty());
        assert!(c.changes.is_empty());
        assert!(c.warning().is_some());
    }
}
