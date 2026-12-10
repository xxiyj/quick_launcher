//! Temporarily link the Windows Energy Saver switch and classic Power Saver plan.
//! The WNF override is an undocumented Windows interface: validate its payload and
//! use its change stamp for conditional writes rather than overwriting newer data.
use std::sync::Mutex;

#[cfg(windows)]
mod native {
    use std::{
        ffi::c_void,
        ptr, thread,
        time::{Duration, Instant},
    };
    use windows::{
        core::GUID,
        Win32::{
            Foundation::{LocalFree, ERROR_MORE_DATA, HLOCAL},
            System::Power::{PowerGetActiveScheme, PowerReadFriendlyName, PowerSetActiveScheme},
        },
    };

    pub const SAVER_PLAN: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }
    pub fn boot_time() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .saturating_sub(unsafe { GetTickCount64() } / 1000)
    }
    const OVERRIDE: u64 = 0x41c6013da3bc3075; // WNF_PO_ENERGY_SAVER_OVERRIDE
    const UI_STATE: u64 = 0x41840b3ea3bdf075; // WNF battery/energy saver UI state

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryWnfStateData(
            name: *const u64,
            type_id: *const c_void,
            scope: *const c_void,
            stamp: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
        fn NtUpdateWnfStateData(
            name: *const u64,
            data: *const c_void,
            size: u32,
            type_id: *const c_void,
            scope: *const c_void,
            stamp: u32,
            check_stamp: u32,
        ) -> i32;
    }

    fn query(name: u64, expected_size: u32) -> Result<(u64, u32), String> {
        let (mut data, mut stamp, mut size) = (0u64, 0u32, 8u32);
        let status = unsafe {
            NtQueryWnfStateData(
                &name,
                ptr::null(),
                ptr::null(),
                &mut stamp,
                (&mut data as *mut u64).cast(),
                &mut size,
            )
        };
        if status < 0 || size != expected_size {
            return Err(format!(
                "当前 Windows 不支持节能控制接口（0x{:08X}，长度 {size}）",
                status as u32
            ));
        }
        Ok((data, stamp))
    }

    pub fn saver_override() -> Result<(u32, u32), String> {
        let (value, stamp) = query(OVERRIDE, 4)?;
        if value > 2 {
            return Err("Windows 返回了未知的节能设置".into());
        }
        Ok((value as u32, stamp))
    }

    pub fn write_override(value: u32) -> Result<(), String> {
        write_override_if_owned(value, None)
    }

    pub fn write_override_if_owned(value: u32, expected_stamp: Option<u32>) -> Result<(), String> {
        let (current, stamp) = saver_override()?;
        if expected_stamp.is_some_and(|expected| expected != stamp) {
            return Ok(());
        }
        if current == value {
            return Ok(());
        }
        let status = unsafe {
            NtUpdateWnfStateData(
                &OVERRIDE,
                (&value as *const u32).cast(),
                4,
                ptr::null(),
                ptr::null(),
                stamp,
                1,
            )
        };
        if status < 0 {
            return Err(format!(
                "无法切换 Windows 节能模式（0x{:08X}）",
                status as u32
            ));
        }
        Ok(())
    }

    pub fn saver_enabled() -> Result<bool, String> {
        let (flags, _) = query(UI_STATE, 8)?;
        // Current Windows 11 exposes Standard/High Savings in these UI flags.
        Ok(flags as u32 & 0x003f_c000 != 0)
    }

    pub fn wait_for_saver() -> Result<(), String> {
        let started = Instant::now();
        loop {
            if saver_override()?.0 != 1 {
                return Err("Windows 节能设置已被其他程序修改".into());
            }
            if saver_enabled()? {
                return Ok(());
            }
            if started.elapsed() >= Duration::from_secs(3) {
                return Err("Windows 未能开启节能模式，当前系统或电源状态可能不支持".into());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn active_plan() -> Result<GUID, String> {
        let mut plan = ptr::null_mut();
        unsafe {
            PowerGetActiveScheme(None, &mut plan)
                .ok()
                .map_err(|e| format!("无法读取电源计划：{e}"))?;
            if plan.is_null() {
                return Err("Windows 未返回电源计划".into());
            }
            let value = *plan;
            let _ = LocalFree(Some(HLOCAL(plan.cast())));
            Ok(value)
        }
    }

    pub fn set_plan(plan: GUID) -> Result<(), String> {
        unsafe { PowerSetActiveScheme(None, Some(&plan)).ok() }
            .map_err(|e| format!("无法切换电源计划，请确认系统存在“节能”计划：{e}"))?;
        if active_plan()? != plan {
            return Err("电源计划未生效".into());
        }
        Ok(())
    }

    pub fn check_saver_plan() -> Result<(), String> {
        let mut size = 0;
        let result =
            unsafe { PowerReadFriendlyName(None, Some(&SAVER_PLAN), None, None, None, &mut size) };
        if result.is_ok() || result == ERROR_MORE_DATA {
            Ok(())
        } else {
            Err(format!("系统没有可用的“节能”电源计划（错误 {}）", result.0))
        }
    }
}

trait PowerApi {
    type Plan: Copy;
    fn capture(&self) -> Result<(Self::Plan, Option<u32>), String>;
    fn enable_plan(&self) -> Result<(), String>;
    fn enable_saver(&self) -> Result<(), String>;
    fn owns_plan(&self) -> Result<bool, String>;
    fn owns_saver(&self) -> Result<bool, String>;
    fn restore_plan(&self, plan: Self::Plan) -> Result<(), String>;
    fn restore_saver(&self, value: u32) -> Result<(), String>;
    fn saver_warning(&self) -> Option<String>;
    fn disable_saver(&self, reason: String);
    fn checkpoint(&self, _original: Option<(Self::Plan, Option<u32>)>) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Default)]
pub struct WindowsPower {
    saver_stamp: std::cell::Cell<Option<u32>>,
    journal: Option<std::path::PathBuf>,
    original: std::cell::Cell<Option<(windows::core::GUID, Option<u32>)>>,
    recovery_error: std::cell::RefCell<Option<String>>,
    saver_warning: std::cell::RefCell<Option<String>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Recovery {
    plan: String,
    saver: Option<u32>,
    stamp: Option<u32>,
    #[serde(default)]
    boot_time: u64,
}

#[cfg(windows)]
impl PowerApi for WindowsPower {
    type Plan = windows::core::GUID;
    fn capture(&self) -> Result<(Self::Plan, Option<u32>), String> {
        if let Some(error) = self.recovery_error.borrow().as_ref() {
            return Err(error.clone());
        }
        // A classic plan works independently of the optional Energy Saver API.
        native::check_saver_plan()?;
        let plan = native::active_plan()?;
        let saver = if self.saver_warning.borrow().is_none() {
            match native::saver_enabled().and_then(|_| native::saver_override()) {
                Ok((value, _)) => Some(value),
                Err(error) => {
                    self.disable_saver(error);
                    None
                }
            }
        } else {
            None
        };
        Ok((plan, saver))
    }
    fn enable_plan(&self) -> Result<(), String> {
        native::set_plan(native::SAVER_PLAN)
    }
    fn enable_saver(&self) -> Result<(), String> {
        native::write_override(1)?;
        self.saver_stamp.set(Some(native::saver_override()?.1));
        self.checkpoint(self.original.get())?;
        native::wait_for_saver()
    }
    fn owns_plan(&self) -> Result<bool, String> {
        Ok(native::active_plan()? == native::SAVER_PLAN)
    }
    fn owns_saver(&self) -> Result<bool, String> {
        if self.saver_stamp.get().is_none() {
            return Ok(false);
        }
        let (value, stamp) = native::saver_override()?;
        Ok(value == 1 && self.saver_stamp.get() == Some(stamp))
    }
    fn restore_plan(&self, plan: Self::Plan) -> Result<(), String> {
        native::set_plan(plan)
    }
    fn restore_saver(&self, value: u32) -> Result<(), String> {
        native::write_override_if_owned(value, self.saver_stamp.get())?;
        self.saver_stamp.set(None);
        Ok(())
    }
    fn saver_warning(&self) -> Option<String> {
        self.saver_warning.borrow().clone()
    }
    fn disable_saver(&self, reason: String) {
        *self.saver_warning.borrow_mut() = Some(reason);
    }
    fn checkpoint(&self, original: Option<(Self::Plan, Option<u32>)>) -> Result<(), String> {
        self.original.set(original);
        let Some(path) = &self.journal else {
            return Ok(());
        };
        let record = original.map(|(plan, saver)| Recovery {
            plan: format!("{:032x}", plan.to_u128()),
            saver,
            stamp: self.saver_stamp.get(),
            boot_time: native::boot_time(),
        });
        crate::storage::atomic_write(
            path,
            &serde_json::to_vec(&record).map_err(|e| e.to_string())?,
            false,
        )
    }
}

#[cfg(not(windows))]
impl PowerApi for WindowsPower {
    type Plan = ();
    fn capture(&self) -> Result<((), Option<u32>), String> {
        Err("节能模式仅支持 Windows".into())
    }
    fn enable_plan(&self) -> Result<(), String> {
        self.capture().map(|_| ())
    }
    fn enable_saver(&self) -> Result<(), String> {
        self.enable_plan()
    }
    fn owns_plan(&self) -> Result<bool, String> {
        Ok(false)
    }
    fn owns_saver(&self) -> Result<bool, String> {
        Ok(false)
    }
    fn restore_plan(&self, _: ()) -> Result<(), String> {
        self.enable_plan()
    }
    fn restore_saver(&self, _: u32) -> Result<(), String> {
        self.enable_plan()
    }
    fn saver_warning(&self) -> Option<String> {
        Some("节能模式仅支持 Windows".into())
    }
    fn disable_saver(&self, _: String) {}
}

struct Controller<A: PowerApi> {
    api: A,
    original: Option<(A::Plan, Option<u32>)>,
    enabled: bool,
    automatic_owner: bool,
    snoozed_until_input: bool,
    availability_checked: bool,
    failure: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerSavingStatus {
    enabled: bool,
    plan_only: bool,
    warning: Option<String>,
    unavailable: Option<String>,
    refresh_changed_count: usize,
    refresh_pending_count: usize,
    refresh_warning: Option<String>,
}

impl<A: PowerApi> Controller<A> {
    fn restore(&mut self) -> Result<(), String> {
        let Some((plan, saver)) = self.original else {
            return Ok(());
        };
        // Always attempt both restores. Keep the snapshot if either fails, so a
        // second click or application exit can retry with the original baseline.
        let plan_result = self.api.owns_plan().and_then(|owned| {
            if owned {
                self.api.restore_plan(plan)
            } else {
                Ok(())
            }
        });
        let saver_result = self.restore_optional_saver(saver);
        let errors: Vec<_> = [plan_result, saver_result]
            .into_iter()
            .filter_map(Result::err)
            .collect();
        if !errors.is_empty() {
            return Err(errors.join("；"));
        }
        self.api.checkpoint(None)?;
        self.original = None;
        self.enabled = false;
        Ok(())
    }

    fn restore_optional_saver(&self, saver: Option<u32>) -> Result<(), String> {
        if let Some(saver) = saver {
            if self.api.owns_saver()? {
                self.api.restore_saver(saver)?;
            }
        }
        Ok(())
    }

    fn set_enabled(&mut self, enabled: bool) -> Result<bool, String> {
        if !enabled {
            self.restore()?;
            return Ok(false);
        }
        if self.is_enabled()? {
            return Ok(true);
        }
        // A failed rollback must be restored before taking another snapshot.
        self.restore()?;
        self.original = Some(self.api.capture()?);
        self.api.checkpoint(self.original)?;
        let enable_result = self.api.enable_plan().and_then(|_| {
            let (plan, saver) = self.original.ok_or("节能恢复记录缺失")?;
            if saver.is_some() {
                if let Err(error) = self.api.enable_saver() {
                    // Undo any partial system-saver change before keeping only
                    // the plan. A failed restore must retain the full journal.
                    self.restore_optional_saver(saver)?;
                    let plan_only = Some((plan, None));
                    self.api.checkpoint(plan_only)?;
                    self.original = plan_only;
                    self.api.disable_saver(error);
                }
            }
            Ok(())
        });
        if let Err(error) = enable_result {
            return match self.restore() {
                Ok(()) => Err(error),
                Err(restore) => Err(format!("{error}；恢复原设置失败，请重试：{restore}")),
            };
        }
        self.enabled = true;
        Ok(true)
    }
}

pub struct PowerSavingController(
    Controller<WindowsPower>,
    crate::display_power::RefreshController,
);
impl<A: PowerApi> Controller<A> {
    fn is_enabled(&self) -> Result<bool, String> {
        let requires_saver = self.original.is_some_and(|(_, saver)| saver.is_some());
        Ok(self.enabled && self.api.owns_plan()? && (!requires_saver || self.api.owns_saver()?))
    }

    fn status(&mut self) -> Result<PowerSavingStatus, String> {
        if !self.availability_checked {
            self.availability_checked = true;
            if let Err(error) = self.api.capture() {
                self.failure = Some(error);
            }
        }
        Ok(PowerSavingStatus {
            enabled: self.is_enabled()?,
            plan_only: self.api.saver_warning().is_some(),
            warning: self.api.saver_warning(),
            // Keep the button usable if a partial operation still needs restoring.
            unavailable: if self.original.is_none() {
                self.failure.clone()
            } else {
                None
            },
            refresh_changed_count: 0,
            refresh_pending_count: 0,
            refresh_warning: None,
        })
    }

    fn set_manual(&mut self, enabled: bool) -> Result<bool, String> {
        if enabled {
            self.failure = None;
        }
        let was_automatic = self.automatic_owner;
        let result = self.set_enabled(enabled).inspect_err(|error| {
            self.failure = Some(error.clone());
        })?;
        self.automatic_owner = false;
        if !enabled && was_automatic {
            self.snoozed_until_input = true;
        }
        Ok(result)
    }

    fn update_idle(
        &mut self,
        idle: Option<std::time::Duration>,
        minutes: u32,
    ) -> Result<(), String> {
        let reached_threshold = idle.is_some_and(|idle| {
            idle >= std::time::Duration::from_secs(u64::from(minutes.clamp(1, 1440)) * 60)
        });
        if reached_threshold {
            // Keep an existing automatic session active throughout the idle period.
            // A manual session must never be claimed by the automatic monitor.
            if !self.automatic_owner
                && !self.snoozed_until_input
                && !self.enabled
                && self.failure.is_none()
            {
                self.set_enabled(true).inspect_err(|error| {
                    // Stop automatic retries for this run, including after input.
                    self.failure = Some(error.clone());
                })?;
                self.automatic_owner = true;
            }
        } else {
            if self.automatic_owner {
                self.set_enabled(false)?;
                self.automatic_owner = false;
            }
            self.snoozed_until_input = false;
        }
        Ok(())
    }
}

impl PowerSavingController {
    pub fn update_idle(
        &mut self,
        idle: Option<std::time::Duration>,
        minutes: u32,
    ) -> Result<(), String> {
        let was_enabled = self.0.enabled;
        let should_restore = self.0.automatic_owner
            && idle.is_none_or(|idle| {
                idle < std::time::Duration::from_secs(u64::from(minutes.clamp(1, 1440)) * 60)
            });
        let power_result = self.0.update_idle(idle, minutes);
        let display_result = if should_restore || !self.0.enabled {
            self.1.restore()
        } else {
            if !was_enabled && self.0.enabled {
                self.1.enable();
            }
            Ok(())
        };
        combine_restore_results(power_result, display_result)
    }

    pub fn status(&mut self) -> Result<PowerSavingStatus, String> {
        let mut status = self.0.status()?;
        status.refresh_changed_count = self.1.changed_count();
        status.refresh_pending_count = self.1.pending_count();
        status.refresh_warning = self.1.warning();
        if status.refresh_pending_count > 0 {
            status.unavailable = None;
        }
        Ok(status)
    }
}

impl Default for PowerSavingController {
    fn default() -> Self {
        Self(
            Controller {
                api: WindowsPower::default(),
                original: None,
                enabled: false,
                automatic_owner: false,
                snoozed_until_input: false,
                availability_checked: false,
                failure: None,
            },
            crate::display_power::RefreshController::default(),
        )
    }
}

impl PowerSavingController {
    pub fn with_journal(path: std::path::PathBuf) -> Self {
        let mut controller = Self::default();
        controller.0.api.journal = Some(path.clone());
        controller.1 = crate::display_power::RefreshController::with_journal(
            path.with_file_name("launcher-display-recovery.json"),
        );
        #[cfg(windows)]
        {
            let result = (|| {
                let bytes = match std::fs::read(path) {
                    Ok(bytes) => bytes,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(e) => return Err(e.to_string()),
                };
                let recovery: Option<Recovery> = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("节能恢复记录不可读：{e}"))?;
                if let Some(record) = recovery {
                    let plan = u128::from_str_radix(&record.plan, 16).map_err(|e| e.to_string())?;
                    if record.saver.is_some_and(|saver| saver > 2) {
                        return Err("节能恢复记录无效".into());
                    }
                    controller.0.original =
                        Some((windows::core::GUID::from_u128(plan), record.saver));
                    // WNF change stamps are only meaningful within the same boot.
                    if record.boot_time.abs_diff(native::boot_time()) <= 5 {
                        controller.0.api.saver_stamp.set(record.stamp);
                    }
                    controller.0.restore()?;
                }
                Ok(())
            })();
            if let Err(error) = result {
                *controller.0.api.recovery_error.borrow_mut() = Some(error);
            }
        }
        controller
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, String> {
        let was_enabled = self.0.enabled;
        let power_result = self.0.set_manual(enabled);
        if enabled {
            if power_result.is_ok() && !was_enabled {
                self.1.enable();
            }
            power_result
        } else {
            let display_result = self.1.restore();
            combine_restore_results(power_result.map(|_| ()), display_result).map(|_| false)
        }
    }
}

fn combine_restore_results(
    power: Result<(), String>,
    display: Result<(), String>,
) -> Result<(), String> {
    let errors: Vec<_> = [power, display]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}

#[tauri::command]
pub fn get_power_saving(
    state: tauri::State<'_, Mutex<PowerSavingController>>,
) -> Result<PowerSavingStatus, String> {
    state.lock().map_err(|_| "节能状态不可用")?.status()
}

#[tauri::command]
pub async fn set_power_saving(
    app: tauri::AppHandle,
    enabled: bool,
) -> Result<PowerSavingStatus, String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Mutex<PowerSavingController>>();
        let mut controller = state.lock().map_err(|_| "节能状态不可用")?;
        controller.set_enabled(enabled)?;
        controller.status()
    })
    .await
    .map_err(|e| format!("节能切换任务失败：{e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct FakePower {
        plan: Cell<u32>,
        saver: Cell<u32>,
        fail_enable: Cell<bool>,
        fail_restore: Cell<bool>,
        fail_restore_saver: Cell<bool>,
        fail_plan: Cell<bool>,
        saver_supported: Cell<bool>,
        plan_supported: Cell<bool>,
        capture_count: Cell<u32>,
        saver_attempts: Cell<u32>,
        warning: RefCell<Option<String>>,
        journal: Cell<Option<(u32, Option<u32>)>>,
    }

    impl PowerApi for FakePower {
        type Plan = u32;
        fn capture(&self) -> Result<(u32, Option<u32>), String> {
            self.capture_count.set(self.capture_count.get() + 1);
            if !self.plan_supported.get() {
                return Err("plan unavailable".into());
            }
            let saver = if self.saver_supported.get() && self.warning.borrow().is_none() {
                Some(self.saver.get())
            } else {
                self.disable_saver("system saver unavailable".into());
                None
            };
            Ok((self.plan.get(), saver))
        }
        fn enable_plan(&self) -> Result<(), String> {
            self.plan.set(99);
            if self.fail_plan.get() {
                return Err("plan switch denied".into());
            }
            Ok(())
        }
        fn enable_saver(&self) -> Result<(), String> {
            self.saver_attempts.set(self.saver_attempts.get() + 1);
            self.saver.set(1);
            if self.fail_enable.get() {
                Err("enable failed".into())
            } else {
                Ok(())
            }
        }
        fn owns_plan(&self) -> Result<bool, String> {
            Ok(self.plan.get() == 99)
        }
        fn owns_saver(&self) -> Result<bool, String> {
            Ok(self.saver.get() == 1)
        }
        fn restore_plan(&self, plan: u32) -> Result<(), String> {
            if self.fail_restore.get() {
                return Err("restore failed".into());
            }
            self.plan.set(plan);
            Ok(())
        }
        fn restore_saver(&self, saver: u32) -> Result<(), String> {
            if self.fail_restore_saver.get() {
                return Err("saver restore failed".into());
            }
            self.saver.set(saver);
            Ok(())
        }
        fn saver_warning(&self) -> Option<String> {
            self.warning.borrow().clone()
        }
        fn disable_saver(&self, reason: String) {
            *self.warning.borrow_mut() = Some(reason);
        }
        fn checkpoint(&self, original: Option<(u32, Option<u32>)>) -> Result<(), String> {
            self.journal.set(original);
            Ok(())
        }
    }

    fn controller(saver: u32) -> Controller<FakePower> {
        Controller {
            api: FakePower {
                plan: Cell::new(7),
                saver: Cell::new(saver),
                fail_enable: Cell::new(false),
                fail_restore: Cell::new(false),
                fail_restore_saver: Cell::new(false),
                fail_plan: Cell::new(false),
                saver_supported: Cell::new(true),
                plan_supported: Cell::new(true),
                capture_count: Cell::new(0),
                saver_attempts: Cell::new(0),
                warning: RefCell::new(None),
                journal: Cell::new(None),
            },
            original: None,
            enabled: false,
            automatic_owner: false,
            snoozed_until_input: false,
            availability_checked: false,
            failure: None,
        }
    }

    #[test]
    fn restores_original_plan_and_each_saver_policy() {
        for policy in 0..=2 {
            let mut controller = controller(policy);
            assert!(!controller.enabled);
            assert_eq!(controller.api.capture().unwrap(), (7, Some(policy)));
            assert!(controller.set_enabled(true).unwrap());
            assert_eq!(controller.api.capture().unwrap(), (99, Some(1)));
            // Repeated enable must not replace the original snapshot.
            assert!(controller.set_enabled(true).unwrap());
            assert!(!controller.set_enabled(false).unwrap());
            assert_eq!(controller.api.capture().unwrap(), (7, Some(policy)));
            assert!(controller.original.is_none());
        }
    }

    #[test]
    fn failed_system_enable_restores_saver_and_keeps_plan() {
        let mut controller = controller(0);
        controller.api.fail_enable.set(true);
        assert!(controller.set_enabled(true).unwrap());
        assert_eq!(controller.api.plan.get(), 99);
        assert_eq!(controller.api.saver.get(), 0);
        assert_eq!(controller.original, Some((7, None)));
        assert_eq!(controller.api.journal.get(), Some((7, None)));
        assert!(controller.status().unwrap().plan_only);
        assert!(controller.is_enabled().unwrap());
        controller.set_enabled(false).unwrap();
        assert_eq!(controller.api.plan.get(), 7);
        assert!(controller.api.journal.get().is_none());
    }

    #[test]
    fn external_changes_are_preserved_during_restore() {
        let mut controller = controller(0);
        controller.set_enabled(true).unwrap();
        controller.api.plan.set(42);
        controller.api.saver.set(2);
        controller.set_enabled(false).unwrap();
        assert_eq!(controller.api.capture().unwrap(), (42, Some(2)));
    }

    #[test]
    fn failed_restore_keeps_baseline_and_attempts_both_settings() {
        let mut controller = controller(2);
        controller.set_enabled(true).unwrap();
        controller.api.fail_restore.set(true);
        assert!(controller.set_enabled(false).is_err());
        assert_eq!(controller.api.saver.get(), 2);
        assert_eq!(controller.original, Some((7, Some(2))));
        controller.api.fail_restore.set(false);
        controller.set_enabled(false).unwrap();
        assert_eq!(controller.api.capture().unwrap(), (7, Some(2)));
    }

    #[test]
    fn unsupported_system_saver_uses_plan_without_touching_saver() {
        use std::time::Duration;
        let mut power = controller(2);
        power.api.saver_supported.set(false);
        let status = power.status().unwrap();
        assert!(status.plan_only);
        assert!(status.warning.is_some());
        assert!(status.unavailable.is_none());
        power
            .update_idle(Some(Duration::from_secs(600)), 10)
            .unwrap();
        assert!(power.status().unwrap().enabled);
        assert_eq!(power.api.saver_attempts.get(), 0);
        assert_eq!(power.api.saver.get(), 2);
        assert_eq!(power.api.journal.get(), Some((7, None)));
        power.update_idle(Some(Duration::ZERO), 10).unwrap();
        assert_eq!(power.api.plan.get(), 7);
        assert_eq!(power.api.saver.get(), 2);
        assert!(power.api.journal.get().is_none());
    }

    #[test]
    fn unsupported_power_settings_stop_probing_and_automatic_retries() {
        use std::time::Duration;
        let mut power = controller(0);
        power.api.plan_supported.set(false);
        power.api.saver_supported.set(false);
        assert!(power.status().unwrap().unavailable.is_some());
        let probes = power.api.capture_count.get();
        for idle in [600, 605, 0, 600] {
            power
                .update_idle(Some(Duration::from_secs(idle)), 10)
                .unwrap();
            assert!(!power.status().unwrap().enabled);
        }
        assert_eq!(power.api.capture_count.get(), probes);
        assert_eq!(power.api.plan.get(), 7);
        assert_eq!(power.api.saver_attempts.get(), 0);
        assert!(power.original.is_none());
    }

    #[test]
    fn runtime_plan_failure_rolls_back_and_stops_automatic_retries() {
        use std::time::Duration;
        let mut power = controller(0);
        power.status().unwrap();
        power.api.fail_plan.set(true);
        assert!(power
            .update_idle(Some(Duration::from_secs(600)), 10)
            .is_err());
        assert_eq!(power.api.plan.get(), 7);
        assert_eq!(power.api.saver.get(), 0);
        let probes = power.api.capture_count.get();
        power.update_idle(Some(Duration::ZERO), 10).unwrap();
        power
            .update_idle(Some(Duration::from_secs(600)), 10)
            .unwrap();
        assert_eq!(power.api.capture_count.get(), probes);
        assert!(power.status().unwrap().unavailable.is_some());
    }

    #[test]
    fn plan_only_restore_preserves_external_plan_change() {
        let mut power = controller(0);
        power.api.saver_supported.set(false);
        power.set_manual(true).unwrap();
        power.api.plan.set(42);
        power.set_manual(false).unwrap();
        assert_eq!(power.api.plan.get(), 42);
        assert_eq!(power.api.saver.get(), 0);
    }

    #[test]
    fn plan_only_journal_restores_after_restart_without_system_saver() {
        let mut before = controller(2);
        before.api.saver_supported.set(false);
        before.set_manual(true).unwrap();
        let snapshot = before.api.journal.get();
        let mut after = controller(2);
        after.api.plan.set(99);
        after.api.saver_supported.set(false);
        after.original = snapshot;
        after.restore().unwrap();
        assert_eq!(after.api.plan.get(), 7);
        assert_eq!(after.api.saver.get(), 2);
        assert!(after.original.is_none());
    }

    #[test]
    fn recovery_accepts_legacy_and_plan_only_records() {
        for saver in [serde_json::json!(2), serde_json::Value::Null] {
            let value = serde_json::json!({
                "plan": "a184130835414fabbc81f71556f20b4a", "saver": saver, "stamp": null,
            });
            let record: Recovery = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(
                serde_json::to_value(record).unwrap()["saver"],
                value["saver"]
            );
        }
    }

    #[test]
    fn failed_rollback_does_not_replace_original_baseline() {
        let mut controller = controller(0);
        controller.api.fail_enable.set(true);
        controller.api.fail_restore.set(true);
        controller.api.fail_restore_saver.set(true);
        assert!(controller.set_enabled(true).is_err());
        assert!(controller.set_enabled(true).is_err());
        assert_eq!(controller.original, Some((7, Some(0))));
        controller.api.fail_restore.set(false);
        controller.api.fail_restore_saver.set(false);
        controller.set_enabled(false).unwrap();
        assert_eq!(controller.api.capture().unwrap(), (7, Some(0)));
    }

    #[test]
    fn automatic_session_stays_on_until_input_and_restores_baseline() {
        use std::time::Duration;
        let mut power = controller(2);
        power
            .update_idle(Some(Duration::from_secs(599)), 10)
            .unwrap();
        assert!(!power.is_enabled().unwrap());
        for seconds in [600, 605, 610, 3600] {
            power
                .update_idle(Some(Duration::from_secs(seconds)), 10)
                .unwrap();
            assert!(power.is_enabled().unwrap());
            assert!(power.automatic_owner);
            assert_eq!(power.original, Some((7, Some(2))));
        }
        power.update_idle(Some(Duration::from_secs(1)), 10).unwrap();
        assert!(!power.is_enabled().unwrap());
        assert_eq!(power.api.capture().unwrap(), (7, Some(2)));
        assert!(!power.automatic_owner);
    }

    #[test]
    fn mouse_input_and_disabling_automation_preserve_manual_session() {
        use std::time::Duration;
        let mut power = controller(0);
        power.set_manual(true).unwrap();
        for idle in [Some(Duration::from_secs(600)), Some(Duration::ZERO), None] {
            power.update_idle(idle, 10).unwrap();
            assert!(power.is_enabled().unwrap());
            assert!(!power.automatic_owner);
        }
        power.set_manual(false).unwrap();
        assert_eq!(power.api.capture().unwrap(), (7, Some(0)));
    }

    #[test]
    fn manual_off_pauses_automatic_saving_until_new_input() {
        use std::time::Duration;
        let mut power = controller(0);
        power
            .update_idle(Some(Duration::from_secs(600)), 10)
            .unwrap();
        power.set_manual(false).unwrap();
        power
            .update_idle(Some(Duration::from_secs(605)), 10)
            .unwrap();
        assert!(!power.is_enabled().unwrap());
        power.update_idle(Some(Duration::ZERO), 10).unwrap();
        power
            .update_idle(Some(Duration::from_secs(600)), 10)
            .unwrap();
        assert!(power.is_enabled().unwrap());
        assert!(power.automatic_owner);
    }

    #[test]
    fn disabling_automation_restores_automatic_session() {
        use std::time::Duration;
        let mut power = controller(0);
        power
            .update_idle(Some(Duration::from_secs(600)), 10)
            .unwrap();
        power.update_idle(None, 10).unwrap();
        assert!(!power.is_enabled().unwrap());
        assert_eq!(power.api.capture().unwrap(), (7, Some(0)));
    }

    #[test]
    fn failed_automatic_restore_is_retried_without_losing_baseline() {
        use std::time::Duration;
        let mut power = controller(2);
        power
            .update_idle(Some(Duration::from_secs(600)), 10)
            .unwrap();
        power.api.fail_restore.set(true);
        assert!(power.update_idle(Some(Duration::ZERO), 10).is_err());
        assert!(power.automatic_owner);
        assert_eq!(power.original, Some((7, Some(2))));
        power.api.fail_restore.set(false);
        power.update_idle(Some(Duration::from_secs(5)), 10).unwrap();
        assert_eq!(power.api.capture().unwrap(), (7, Some(2)));
        assert!(!power.automatic_owner);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "temporarily changes Windows power settings; run explicitly for integration verification"]
    fn windows_toggle_and_restore() {
        struct RestoreOnDrop(PowerSavingController);
        impl Drop for RestoreOnDrop {
            fn drop(&mut self) {
                self.0
                    .set_enabled(false)
                    .expect("restore Windows power settings");
            }
        }
        let before = WindowsPower::default().capture().unwrap();
        let mut guard = RestoreOnDrop(PowerSavingController::default());
        assert!(guard.0.set_enabled(true).unwrap());
        assert_eq!(native::active_plan().unwrap(), native::SAVER_PLAN);
        assert_eq!(native::saver_override().unwrap().0, 1);
        assert!(native::saver_enabled().unwrap());
        assert!(!guard.0.set_enabled(false).unwrap());
        assert_eq!(WindowsPower::default().capture().unwrap(), before);
    }
}
