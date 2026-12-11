#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod idle_power;
mod jobs;
mod power;
#[cfg(test)]
mod regression_tests;
mod resources;
mod scheduler;
mod storage;
mod updater;
mod workspace;
mod workspace_journal;
use workspace::*;

mod model;
use model::*;
mod startup;
use startup::{set_launcher_item_startup, set_startup_enabled, StartupRequest, StartupRequests};
#[cfg(windows)]
use std::{
    ffi::{OsStr, OsString},
    mem::size_of,
    os::windows::ffi::{OsStrExt, OsStringExt},
    os::windows::process::CommandExt,
};
use std::{
    fs,
    io::{Error as IoError, ErrorKind},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalSize, Manager, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
#[cfg(windows)]
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        Graphics::Gdi::{
            DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, STGM_READ,
        },
        UI::{
            Shell::{
                IShellLinkW, SHGetFileInfoW, ShellExecuteW, ShellLink, FOF_NOCONFIRMATION,
                FOF_SILENT, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SLGP_UNCPRIORITY,
            },
            WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO, SW_SHOWNORMAL},
        },
    },
};

struct AppState {
    data_path: PathBuf,
    data: Option<LauncherData>,
    current_hotkey: String,
    exit_nonce: u64,
    exit_authorized: bool,
    startup_warnings: Vec<String>,
    last_shortcut_at: Option<Instant>,
    suppress_blur_hide_until: Option<Instant>,
    /// Cached from settings so close-to-tray check never needs a disk read.
    close_to_tray: bool,
    /// Cached from settings so blur-hide check never needs a disk read.
    auto_hide_on_blur: bool,
}

const SHORTCUT_DEBOUNCE: Duration = Duration::from_millis(350);
const BLUR_HIDE_SUPPRESSION: Duration = Duration::from_millis(1500);
const ALL_CATEGORY_ID: &str = "all";
const DEFAULT_HOTKEY: &str = "Alt+R";
const INTERNAL_SHORTCUTS_DIR: &str = ".quick-launcher-shortcuts";
const GITEE_LATEST_RELEASE_URL: &str =
    "https://gitee.com/api/v5/repos/capitalist/quick_launcher/releases/latest";

fn main() {
    tauri::Builder::default()
        .manage(Mutex::new(StartupRequests::default()))
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // Never touch AppState or the workspace lock from an early callback.
            // In particular, each enabled Run item can arrive during setup.
            let queue = app.state::<Mutex<StartupRequests>>();
            let request = match queue.lock() {
                Ok(mut queue) => queue.submit(&args),
                Err(error) => {
                    eprintln!("Unable to queue startup request: {error}");
                    return;
                }
            };
            if let Some(request) = request {
                dispatch_startup_request(app, request);
            }
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let should_ignore = app
                        .state::<Mutex<AppState>>()
                        .lock()
                        .map(|mut state| {
                            should_ignore_shortcut(&mut state.last_shortcut_at, Instant::now())
                        })
                        .unwrap_or(false);
                    if should_ignore {
                        return;
                    }
                    if let Some(window) = app.get_webview_window("main") {
                        let visible = window.is_visible().unwrap_or(false);
                        let minimized = window.is_minimized().unwrap_or(false);
                        if visible && !minimized {
                            let _ = window.hide();
                        } else {
                            show_main_window_from_external_trigger(app);
                        }
                    }
                })
                .build(),
        )
        .setup(|app| {
            let data_path = resources::select_data_path(app.handle())?;
            app.manage(Mutex::new(power::PowerSavingController::with_journal(
                data_path.with_file_name("launcher-power-recovery.json"),
            )));
            // Read settings once at startup to prime the cached flags in AppState
            // so close-to-tray and blur-hide checks never need to touch the disk.
            let initial_data = read_data(&data_path);
            let (close_to_tray, auto_hide_on_blur, auto_start, start_minimized_to_tray) =
                initial_data
                    .as_ref()
                    .map(|d| {
                        (
                            d.settings.close_to_tray,
                            d.settings.auto_hide_on_blur,
                            d.settings.auto_start,
                            d.settings.start_minimized_to_tray,
                        )
                    })
                    .unwrap_or((true, false, false, true));
            app.manage(Mutex::new(AppState {
                data_path,
                data: initial_data.as_ref().ok().cloned(),
                current_hotkey: String::new(),
                exit_nonce: 0,
                exit_authorized: false,
                startup_warnings: Vec::new(),
                last_shortcut_at: None,
                suppress_blur_hide_until: None,
                close_to_tray,
                auto_hide_on_blur,
            }));
            if let Err(error) = idle_power::start(app.handle().clone()) {
                app.state::<Mutex<AppState>>()
                    .lock()
                    .map_err(|_| "数据状态不可用")?
                    .startup_warnings
                    .push(error);
            }
            app.asset_protocol_scope()
                .allow_directory(icons_dir(&state_path(app.handle())), true)?;
            if let Ok(data) = initial_data.as_ref() {
                allow_configured_icons(app.handle(), data, &state_path(app.handle()))?;
            }
            setup_tray(app.handle())?;
            if let Err(error) = scheduler::start(app.handle().clone()) {
                app.state::<Mutex<AppState>>()
                    .lock()
                    .map_err(|_| "数据状态不可用")?
                    .startup_warnings
                    .push(error);
            }

            // Refresh the startup command so existing installations pick up
            // the current minimized-to-tray preference after an update.
            if auto_start {
                let _ = set_startup_enabled(true, start_minimized_to_tray);
            }

            let run_item_requested =
                launch_requested_item(app.handle(), &std::env::args().collect::<Vec<_>>());
            let launched_minimized = run_item_requested
                || start_minimized_to_tray
                    && std::env::args().any(|arg| arg == "--start-minimized");

            match initial_data {
                Ok(data) => {
                    for item in data
                        .items
                        .iter()
                        .filter(|item| item.auto_start && item.kind == ItemKind::Launcher)
                    {
                        if let Err(error) = set_launcher_item_startup(
                            &item.id,
                            true,
                            &item.path,
                            &item.args,
                            item.target_type.as_ref().unwrap_or(&TargetType::Program),
                            item.shortcut_path.as_deref(),
                        ) {
                            eprintln!("Startup registration failed: {error}");
                        }
                    }
                    apply_saved_window_size(app.handle(), &data);
                    let _ = register_hotkey(app.handle(), &data.settings.hotkey);
                }
                Err(_) => {
                    let _ = register_hotkey(app.handle(), DEFAULT_HOTKEY);
                }
            }
            if let Some(window) = app.get_webview_window("main") {
                if launched_minimized {
                    let _ = window.hide();
                } else {
                    let _ = window.show();
                }
            }
            let pending = app
                .state::<Mutex<StartupRequests>>()
                .lock()
                .map_err(|_| "启动请求状态不可用")?
                .finish_setup();
            for request in pending {
                dispatch_startup_request(app.handle(), request);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(
                event,
                WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }
            ) {
                fit_current_window(window.app_handle());
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if should_close_to_tray(window.app_handle()) {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    api.prevent_close();
                    request_exit(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            load_data,
            save_data,
            choose_target,
            resolve_target,
            choose_icon,
            extract_icon,
            store_icon,
            launch_target,
            open_program_in_explorer,
            open_program_in_terminal,
            updater::check_for_update,
            updater::install_update,
            show_main_window,
            hide_main_window,
            reveal_data_dir,
            finish_exit,
            workspace::create_workspace_folder,
            workspace::rename_workspace_folder,
            workspace::read_memo,
            workspace::save_memo,
            workspace::move_workspace_file,
            workspace::create_workspace_shortcut,
            workspace::backup_shortcut,
            workspace::recycle_workspace_path,
            power::get_power_saving,
            power::set_power_saving
        ])
        .build(tauri::generate_context!())
        .expect("error while building Quick Launcher")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = &event {
                let allowed = app
                    .state::<Mutex<AppState>>()
                    .lock()
                    .map(|s| s.exit_authorized)
                    .unwrap_or(false);
                if !allowed {
                    api.prevent_exit();
                    request_exit(app);
                }
            }
            if matches!(event, tauri::RunEvent::Exit) {
                if let Ok(mut controller) =
                    app.state::<Mutex<power::PowerSavingController>>().lock()
                {
                    if let Err(error) = controller.set_enabled(false) {
                        eprintln!("Failed to restore power settings: {error}");
                    }
                }
            }
        });
}

fn default_data() -> LauncherData {
    LauncherData {
        version: 2,
        categories: vec![Category {
            id: "default".into(),
            name: "常用".into(),
            color: "#2f80ed".into(),
            order: 0,
        }],
        items: vec![],
        settings: LauncherSettings {
            hotkey: default_hotkey(),
            close_to_tray: true,
            auto_start: false,
            start_minimized_to_tray: true,
            idle_power_saving_enabled: false,
            idle_power_saving_minutes: default_idle_power_saving_minutes(),
            auto_hide_after_launch: true,
            auto_hide_on_blur: false,
            auto_sort_by_launch_count: true,
            show_card_meta: true,
            launch_mode: LaunchMode::Single,
            theme: Theme::Light,
            language: default_language(),
            default_memo_category_id: "default".into(),
            window_size: None,
        },
    }
}

fn request_exit(app: &AppHandle) {
    let nonce = {
        let state_handle = app.state::<Mutex<AppState>>();
        let Ok(mut state) = state_handle.lock() else {
            return;
        };
        state.exit_nonce = state.exit_nonce.wrapping_add(1);
        state.exit_nonce
    };
    if let Err(error) = app.emit("prepare-exit", serde_json::json!({ "nonce": nonce })) {
        eprintln!("Unable to request save before exit: {error}");
        show_main_window_unchecked(app);
    }
}

#[tauri::command]
async fn finish_exit(app: AppHandle, nonce: u64) -> Result<(), String> {
    jobs::run(move || {
        app.state::<Mutex<power::PowerSavingController>>()
            .lock()
            .map_err(|_| "节能状态不可用")?
            .set_enabled(false)?;
        {
            let state_handle = app.state::<Mutex<AppState>>();
            let mut state = state_handle.lock().map_err(|_| "退出状态不可用")?;
            if nonce != state.exit_nonce {
                return Ok(());
            }
            state.exit_authorized = true;
        }
        app.exit(0);
        Ok(())
    })
    .await
}

fn launch_requested_item(app: &AppHandle, args: &[String]) -> bool {
    let Some(index) = args.iter().position(|arg| arg == "--run-item") else {
        return false;
    };
    if let Some(id) = args.get(index + 1).cloned() {
        dispatch_startup_request(app, StartupRequest::RunItem(id));
    }
    true
}

fn dispatch_startup_request(app: &AppHandle, request: StartupRequest) {
    match request {
        StartupRequest::ShowWindow => show_main_window_from_external_trigger(app),
        StartupRequest::RunItem(id) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let handle = app.clone();
                if let Err(error) = jobs::run(move || launch_item_by_id(&handle, &id)).await {
                    let _ = app.emit("scheduler-error", error);
                    show_main_window_unchecked(&app);
                }
            });
        }
    }
}

fn launch_item_by_id<R: tauri::Runtime>(app: &AppHandle<R>, id: &str) -> Result<(), String> {
    // Check before taking the operation lock: state() would panic during setup
    // and poison this process-wide lock, preventing all subsequent data loads.
    let state_handle = app
        .try_state::<Mutex<AppState>>()
        .ok_or("应用尚未完成初始化")?;
    let _operation = workspace_journal::OPERATION_LOCK
        .lock()
        .map_err(|_| "工作区状态不可用")?;
    let item = state_handle
        .lock()
        .map_err(|_| "数据状态不可用")?
        .data
        .as_ref()
        .and_then(|data| {
            data.items
                .iter()
                .find(|item| item.id == id && item.kind == ItemKind::Launcher)
        })
        .cloned()
        .ok_or("启动项不存在")?;
    if state_handle
        .lock()
        .map_err(|_| "退出状态不可用")?
        .exit_authorized
    {
        return Err("应用正在退出".into());
    }
    launch_target_native(
        item.path,
        item.args,
        item.target_type.unwrap_or(TargetType::Program),
        item.shortcut_path,
    )?;
    let updated = {
        let mut state = state_handle.lock().map_err(|_| "数据状态不可用")?;
        let mut data = state.data.clone().ok_or("数据不可用")?;
        let Some(item) = data.items.iter_mut().find(|item| item.id == id) else {
            return Ok(());
        };
        item.launch_count = item.launch_count.saturating_add(1);
        item.updated_at = jiff::Timestamp::now().to_string();
        let updated = item.clone();
        write_data(&state.data_path, &data)?;
        state.data = Some(data);
        updated
    };
    app.emit("item-launched", &updated)
        .map_err(|e| e.to_string())
}

fn default_hotkey() -> String {
    DEFAULT_HOTKEY.into()
}

fn should_ignore_shortcut(last_shortcut_at: &mut Option<Instant>, now: Instant) -> bool {
    if last_shortcut_at.is_some_and(|last| now.duration_since(last) < SHORTCUT_DEBOUNCE) {
        true
    } else {
        *last_shortcut_at = Some(now);
        false
    }
}

fn should_ignore_blur_hide(suppress_blur_hide_until: Option<Instant>, now: Instant) -> bool {
    suppress_blur_hide_until.is_some_and(|until| now < until)
}

fn data_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("launcher-data.json")
}

fn state_path(app: &AppHandle) -> PathBuf {
    app.state::<Mutex<AppState>>()
        .lock()
        .map(|state| state.data_path.clone())
        .unwrap_or_else(|_| data_path())
}

fn icons_dir(path: &Path) -> PathBuf {
    path.parent()
        .unwrap_or_else(|| Path::new("."))
        .join("icons")
}

fn relative_icon_path(data_path: &Path, icon_path: &Path) -> Option<String> {
    let root = data_path.parent()?;
    icon_path
        .strip_prefix(root)
        .ok()
        .map(|path| path.to_string_lossy().to_string())
}

fn normalize_icon_paths(data: &mut LauncherData, data_path: &Path) {
    for item in &mut data.items {
        let Some(icon_path) = item.icon_path.as_ref() else {
            continue;
        };
        let icon_path = PathBuf::from(sanitize_path(icon_path));
        if !icon_path.is_absolute() {
            continue;
        }
        if let Some(relative_path) = relative_icon_path(data_path, &icon_path) {
            item.icon_path = Some(relative_path);
        }
    }
}

/// Older installations can reference icons outside the current cache directory.
/// Grant only the configured image files, never their parent directories.
fn configured_icon_files(
    data: &LauncherData,
    data_path: &Path,
) -> std::collections::HashSet<PathBuf> {
    let Some(root) = data_path.parent() else {
        return Default::default();
    };
    data.items
        .iter()
        .filter_map(|item| {
            let path = PathBuf::from(sanitize_path(item.icon_path.as_deref()?));
            let path = if path.is_absolute() {
                path
            } else {
                root.join(path)
            };
            let path = fs::canonicalize(path).ok()?;
            (path.is_file() && is_image_icon_file(&path)).then_some(path)
        })
        .collect()
}

fn allow_configured_icons<R: tauri::Runtime>(
    app: &AppHandle<R>,
    data: &LauncherData,
    data_path: &Path,
) -> Result<(), String> {
    let scope = app.asset_protocol_scope();
    for path in configured_icon_files(data, data_path) {
        scope
            .allow_file(path)
            .map_err(|error| format!("无法授权图标读取：{error}"))?;
    }
    Ok(())
}

fn read_data(path: &Path) -> Result<LauncherData, String> {
    if !path.exists() {
        return Ok(default_data());
    }
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    if serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| value.get("version").and_then(|v| v.as_u64()))
        .is_some_and(|version| version > 2)
    {
        return Err("数据由较新版本创建，请使用相同或更高版本的程序".into());
    }
    let mut data: LauncherData = match serde_json::from_str(&text) {
        Ok(data) => data,
        Err(error) => {
            let backup = fs::read_to_string(storage::backup_path(path))
                .map_err(|_| format!("数据读取失败，原文件已保留：{error}"))?;
            serde_json::from_str(&backup)
                .map_err(|_| format!("数据和备份均无法读取，原文件已保留：{error}"))?
        }
    };
    if data.version > 2 {
        return Err("数据由较新版本创建，请使用相同或更高版本的程序".into());
    }
    resources::expand_paths(&mut data, path)?;
    workspace_journal::recover(&mut data, path)?;
    normalize_data(&mut data);
    normalize_icon_paths(&mut data, path);
    Ok(data)
}

fn normalize_data(data: &mut LauncherData) {
    if data.categories.is_empty() {
        data.categories = default_data().categories;
    }

    let fallback_category = data
        .categories
        .first()
        .map(|category| category.id.clone())
        .unwrap_or_else(|| "default".into());
    if !data
        .categories
        .iter()
        .any(|category| category.id == data.settings.default_memo_category_id)
    {
        data.settings.default_memo_category_id = fallback_category.clone();
    }

    for item in &mut data.items {
        if item.category_id != ALL_CATEGORY_ID
            && !data
                .categories
                .iter()
                .any(|category| category.id == item.category_id)
        {
            item.category_id = fallback_category.clone();
        }
        if matches!(&item.kind, ItemKind::Launcher) && is_internet_shortcut_path(&item.path) {
            item.target_type = Some(TargetType::Shortcut);
        }
        if let Some(schedule) = item.schedule.as_mut() {
            normalize_launch_schedule(schedule);
        }
    }
    data.version = 2;
}

fn normalize_launch_schedule(schedule: &mut LaunchSchedule) {
    schedule.interval_minutes = schedule.interval_minutes.clamp(1, 10_080);
    schedule.weekdays.retain(|day| (1..=7).contains(day));
    schedule.weekdays.sort();
    schedule.weekdays.dedup();
    if schedule.weekdays.is_empty() {
        schedule.weekdays = default_schedule_weekdays();
    }
    schedule
        .daily_times
        .retain(|time| is_valid_schedule_time(time));
    schedule.daily_times.sort();
    schedule.daily_times.dedup();
    if matches!(schedule.mode, ScheduleMode::Daily) && schedule.daily_times.is_empty() {
        schedule.daily_times.push("08:00".into());
    }
}

fn is_valid_schedule_time(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 5
        || bytes[2] != b':'
        || !bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 2 || byte.is_ascii_digit())
    {
        return false;
    }
    let hours = value[..2].parse::<u8>().unwrap_or(u8::MAX);
    let minutes = value[3..].parse::<u8>().unwrap_or(u8::MAX);
    hours < 24 && minutes < 60
}

fn write_data(path: &Path, data: &LauncherData) -> Result<(), String> {
    let mut stored = data.clone();
    resources::relativize_paths(&mut stored, path);
    let text = serde_json::to_vec_pretty(&stored).map_err(|error| error.to_string())?;
    let existing = fs::read(path).ok();
    let valid_existing = existing
        .as_ref()
        .is_some_and(|bytes| serde_json::from_slice::<LauncherData>(bytes).is_ok());
    if let Some(bytes) = existing.filter(|_| !valid_existing) {
        let mut preserved = path.as_os_str().to_os_string();
        preserved.push(format!(
            ".corrupt-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        storage::atomic_write(Path::new(&preserved), &bytes, false)?;
    }
    storage::atomic_write(path, &text, valid_existing)
}

fn apply_saved_window_size(app: &AppHandle, data: &LauncherData) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());
    let scale = monitor.as_ref().map(|m| m.scale_factor()).unwrap_or(1.0);
    let (max_width, max_height) = monitor
        .as_ref()
        .map(|m| {
            (
                m.work_area().size.width as f64 / scale,
                m.work_area().size.height as f64 / scale,
            )
        })
        .unwrap_or((1100.0, 720.0));
    let (width, height) = data
        .settings
        .window_size
        .as_ref()
        .map(|s| {
            let factor = if s.logical { 1.0 } else { scale };
            (f64::from(s.width) / factor, f64::from(s.height) / factor)
        })
        .unwrap_or((1100.0, 720.0));
    let _ = window.set_min_size(Some(LogicalSize::new(
        640.0_f64.min(max_width),
        420.0_f64.min(max_height),
    )));
    let _ = window.set_size(LogicalSize::new(
        width.max(640.0).min(max_width),
        height.max(420.0).min(max_height),
    ));
    let _ = window.center();
}

fn should_close_to_tray(app: &AppHandle) -> bool {
    app.state::<Mutex<AppState>>()
        .lock()
        .map(|state| state.close_to_tray)
        .unwrap_or(true)
}

fn fit_current_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_maximized().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return;
    }
    let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.inner_size()) else {
        return;
    };
    let scale = monitor.scale_factor();
    let available = monitor.work_area().size;
    let _ = window.set_min_size(Some(LogicalSize::new(
        640.0_f64.min(available.width as f64 / scale),
        420.0_f64.min(available.height as f64 / scale),
    )));
    if size.width > available.width || size.height > available.height {
        let _ = window.set_size(LogicalSize::new(
            size.width.min(available.width) as f64 / scale,
            size.height.min(available.height) as f64 / scale,
        ));
        let _ = window.center();
    }
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示/隐藏", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &settings, &quit])?;
    let icon = app.default_window_icon().cloned().ok_or_else(|| {
        tauri::Error::InvalidIcon(IoError::new(
            ErrorKind::NotFound,
            "default window icon is missing",
        ))
    })?;

    TrayIconBuilder::new()
        .icon(icon)
        .tooltip("Quick Launcher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::DoubleClick { button, .. } = event {
                if button == MouseButton::Left {
                    show_main_window_from_external_trigger(tray.app_handle());
                }
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" | "settings" => {
                if let Some(window) = app.get_webview_window("main") {
                    let visible = window.is_visible().unwrap_or(false);
                    if visible && event.id().as_ref() == "show" {
                        let _ = window.hide();
                    } else {
                        show_main_window_from_external_trigger(app);
                    }
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    Ok(())
}

fn normalize_hotkey(value: &str) -> String {
    value
        .replace("CommandOrControl", "Ctrl")
        .replace("CmdOrControl", "Ctrl")
        .replace("Control", "Ctrl")
        .replace(' ', "")
}

fn replace_hotkey(app: &AppHandle, previous: &str, next: &str) -> Result<(), String> {
    let previous = normalize_hotkey(previous);
    let next = normalize_hotkey(next);
    if previous == next {
        return Ok(());
    }
    if !next.is_empty() {
        app.global_shortcut()
            .register(next.as_str())
            .map_err(|e| format!("热键不可用（{next}）：{e}"))?;
    }
    if !previous.is_empty() {
        if let Err(error) = app.global_shortcut().unregister(previous.as_str()) {
            if !next.is_empty() {
                let _ = app.global_shortcut().unregister(next.as_str());
            }
            return Err(error.to_string());
        }
    }
    Ok(())
}

fn register_hotkey(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    let previous = app
        .state::<Mutex<AppState>>()
        .lock()
        .map_err(|_| "热键状态不可用")?
        .current_hotkey
        .clone();
    replace_hotkey(app, &previous, hotkey)?;
    app.state::<Mutex<AppState>>()
        .lock()
        .map_err(|_| "热键状态不可用")?
        .current_hotkey = normalize_hotkey(hotkey);
    Ok(())
}

#[tauri::command]
async fn load_data(app: AppHandle) -> Result<DataEnvelope, String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        let path = state_path(&app);
        let data = read_data(&path)?;
        allow_configured_icons(&app, &data, &path)?;
        let writable = path.parent().is_some_and(storage::writable_directory);
        let state_handle = app.state::<Mutex<AppState>>();
        let mut state = state_handle.lock().map_err(|_| "数据状态不可用")?;
        state.data = Some(data.clone());
        let mut warnings = state.startup_warnings.clone();
        let message = if !writable {
            Some("数据目录不可写，已阻止修改。请检查目录权限。".into())
        } else if fs::read(&path)
            .is_ok_and(|bytes| serde_json::from_slice::<LauncherData>(&bytes).is_err())
        {
            Some("已从备份恢复，原损坏文件将在下次提交时另存。".into())
        } else if state.current_hotkey.is_empty() {
            Some("全局热键不可用，请在设置中更换组合。".into())
        } else {
            None
        };
        warnings.extend(message);
        Ok(DataEnvelope {
            data,
            data_path: path.to_string_lossy().to_string(),
            writable,
            message: (!warnings.is_empty()).then(|| warnings.join("；")),
        })
    })
    .await
}

#[tauri::command]
async fn save_data(app: AppHandle, mut data: LauncherData) -> Result<(), String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        normalize_data(&mut data);
        let state_handle = app.state::<Mutex<AppState>>();
        let mut state = state_handle.lock().map_err(|_| "数据状态不可用")?;
        let previous = state
            .data
            .clone()
            .ok_or("尚未成功读取数据，禁止覆盖原文件")?;
        let previous_items: std::collections::HashMap<_, _> = previous
            .items
            .iter()
            .map(|item| (item.id.as_str(), item))
            .collect();
        for item in &mut data.items {
            if let Some(old) = previous_items.get(item.id.as_str()) {
                item.launch_count = item.launch_count.max(old.launch_count);
            }
        }
        workspace_journal::recover(&mut data, &state.data_path)?;
        normalize_icon_paths(&mut data, &state.data_path);
        allow_configured_icons(&app, &data, &state.data_path)?;
        let old_hotkey = state.current_hotkey.clone();
        replace_hotkey(&app, &old_hotkey, &data.settings.hotkey)?;
        let result =
            sync_startup(&previous, &data).and_then(|_| write_data(&state.data_path, &data));
        if let Err(error) = result {
            let startup_rollback = sync_startup(&data, &previous).err();
            let hotkey_rollback = replace_hotkey(&app, &data.settings.hotkey, &old_hotkey).err();
            return Err(format!(
                "{error}{}{}",
                startup_rollback
                    .map(|e| format!("；自启动恢复失败：{e}"))
                    .unwrap_or_default(),
                hotkey_rollback
                    .map(|e| format!("；热键恢复失败：{e}"))
                    .unwrap_or_default()
            ));
        }
        state.current_hotkey = normalize_hotkey(&data.settings.hotkey);
        state.close_to_tray = data.settings.close_to_tray;
        state.auto_hide_on_blur = data.settings.auto_hide_on_blur;
        state.data = Some(data);
        if let Err(error) = workspace_journal::clear(&state.data_path) {
            eprintln!("Workspace journal cleanup failed: {error}");
        }
        Ok(())
    })
    .await
}

fn sync_startup(previous: &LauncherData, next: &LauncherData) -> Result<(), String> {
    let previous_enabled: std::collections::HashSet<_> = previous
        .items
        .iter()
        .filter(|item| item.auto_start)
        .map(|item| item.id.as_str())
        .collect();
    let next_enabled: std::collections::HashSet<_> = next
        .items
        .iter()
        .filter(|item| item.auto_start)
        .map(|item| item.id.as_str())
        .collect();
    if previous.settings.auto_start != next.settings.auto_start
        || previous.settings.start_minimized_to_tray != next.settings.start_minimized_to_tray
    {
        set_startup_enabled(
            next.settings.auto_start,
            next.settings.start_minimized_to_tray,
        )?;
    }
    for item in &previous.items {
        if item.auto_start && !next_enabled.contains(item.id.as_str()) {
            set_launcher_item_startup(&item.id, false, "", "", &TargetType::Program, None)?;
        }
    }
    for item in &next.items {
        if item.auto_start && !previous_enabled.contains(item.id.as_str()) {
            set_launcher_item_startup(
                &item.id,
                true,
                &item.path,
                &item.args,
                item.target_type.as_ref().unwrap_or(&TargetType::Program),
                item.shortcut_path.as_deref(),
            )?;
        }
    }
    Ok(())
}

#[tauri::command]
async fn choose_target(target_type: TargetType) -> Result<Option<String>, String> {
    jobs::run(move || {
        let picked = match target_type {
            TargetType::Folder => rfd::FileDialog::new().pick_folder(),
            TargetType::Program => rfd::FileDialog::new()
                .add_filter("程序", &["exe"])
                .add_filter("快捷方式", &["lnk", "link", "url"])
                .pick_file(),
            TargetType::Shortcut => rfd::FileDialog::new()
                .add_filter("快捷方式", &["lnk", "link", "url"])
                .pick_file(),
            TargetType::Url => None,
        };
        Ok(picked.map(|path| path.to_string_lossy().to_string()))
    })
    .await
}

fn is_shortcut_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".lnk") || lower.ends_with(".link")
}

fn is_internet_shortcut_path(path: &str) -> bool {
    !is_url_path(path) && path.trim().to_ascii_lowercase().ends_with(".url")
}

fn is_url_path(path: &str) -> bool {
    let path = path.trim().to_ascii_lowercase();
    path.starts_with("https://") || path.starts_with("http://")
}

fn is_valid_internet_shortcut_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty()
        || url
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return false;
    }

    let bytes = url.as_bytes();
    if !bytes[0].is_ascii_alphabetic() {
        return false;
    }

    for byte in &bytes[1..] {
        if *byte == b':' {
            return true;
        }
        if !byte.is_ascii_alphanumeric() && !matches!(*byte, b'+' | b'-' | b'.') {
            return false;
        }
    }
    false
}

fn sanitize_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn infer_target_type(path: &str) -> TargetType {
    if is_url_path(path) {
        TargetType::Url
    } else if Path::new(path).is_dir() {
        TargetType::Folder
    } else if is_shortcut_path(path) || is_internet_shortcut_path(path) {
        TargetType::Shortcut
    } else {
        TargetType::Program
    }
}

#[tauri::command]
async fn resolve_target(path: String) -> Result<ResolvedTarget, String> {
    jobs::run(move || {
        let path = sanitize_path(&path);
        if is_url_path(&path) {
            return Ok(ResolvedTarget {
                target_type: TargetType::Url,
                path,
                args: String::new(),
            });
        }
        if is_internet_shortcut_path(&path) {
            return Ok(ResolvedTarget {
                target_type: TargetType::Shortcut,
                path,
                args: String::new(),
            });
        }
        if !is_shortcut_path(&path) {
            return Ok(ResolvedTarget {
                target_type: infer_target_type(&path),
                path,
                args: String::new(),
            });
        }

        let (resolved_path, args) = resolve_shortcut_native(&path)?;
        Ok(ResolvedTarget {
            target_type: infer_target_type(&resolved_path),
            path: resolved_path,
            args,
        })
    })
    .await
}

#[cfg(not(windows))]
fn resolve_shortcut_native(_path: &str) -> Result<(String, String), String> {
    Err("Shortcut resolution is only available on Windows".into())
}

#[cfg(windows)]
fn resolve_shortcut_native(path: &str) -> Result<(String, String), String> {
    resolve_shortcut_shell_link(path)
}

#[cfg(windows)]
fn resolve_shortcut_shell_link(path: &str) -> Result<(String, String), String> {
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|error| error.to_string())?;
            let persist_file: IPersistFile =
                shell_link.cast().map_err(|error| error.to_string())?;
            let shortcut_path = wide_path(path);
            persist_file
                .Load(PCWSTR(shortcut_path.as_ptr()), STGM_READ)
                .map_err(|error| error.to_string())?;

            let mut target = vec![0u16; 32768];
            shell_link
                .GetPath(&mut target, std::ptr::null_mut(), SLGP_UNCPRIORITY.0 as u32)
                .map_err(|error| error.to_string())?;

            let mut args = vec![0u16; 4096];
            shell_link
                .GetArguments(&mut args)
                .map_err(|error| error.to_string())?;

            let resolved_path = wide_buffer_to_string(&target);
            if resolved_path.trim().is_empty() {
                Err("Shortcut target is empty".into())
            } else {
                Ok((resolved_path, wide_buffer_to_string(&args)))
            }
        })();
        if initialized {
            CoUninitialize();
        }
        result
    }
}

#[cfg(windows)]
fn edit_shortcut_native(source: &Path, args: &str, output: &Path) -> Result<(), String> {
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
            let persist: IPersistFile = link.cast().map_err(|e| e.to_string())?;
            let source_wide = wide_path(&source.to_string_lossy());
            persist
                .Load(PCWSTR(source_wide.as_ptr()), STGM_READ)
                .map_err(|e| e.to_string())?;
            let arguments = wide_path(args);
            link.SetArguments(PCWSTR(arguments.as_ptr()))
                .map_err(|e| e.to_string())?;
            let temporary = output.with_extension(format!(
                "{}.lnk",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            let temporary_wide = wide_path(&temporary.to_string_lossy());
            let saved = persist
                .Save(PCWSTR(temporary_wide.as_ptr()), true)
                .map_err(|e| e.to_string())
                .and_then(|_| fs::read(&temporary).map_err(|e| e.to_string()))
                .and_then(|bytes| storage::atomic_write(output, &bytes, true));
            let _ = fs::remove_file(temporary);
            saved
        })();
        if initialized {
            CoUninitialize();
        }
        result
    }
}

#[cfg(not(windows))]
fn edit_shortcut_native(_source: &Path, _args: &str, _output: &Path) -> Result<(), String> {
    Err("Shortcut editing is only available on Windows".into())
}

#[cfg(windows)]
fn create_shortcut_native(target: &str, args: &str, output: &Path) -> Result<(), String> {
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|error| error.to_string())?;
            let target_path = wide_path(target);
            shell_link
                .SetPath(PCWSTR(target_path.as_ptr()))
                .map_err(|error| error.to_string())?;

            if !args.trim().is_empty() {
                let arguments = wide_path(args);
                shell_link
                    .SetArguments(PCWSTR(arguments.as_ptr()))
                    .map_err(|error| error.to_string())?;
            }
            if let Some(parent) = Path::new(target).parent() {
                let working_dir = wide_path(&parent.to_string_lossy());
                let _ = shell_link.SetWorkingDirectory(PCWSTR(working_dir.as_ptr()));
            }

            let persist_file: IPersistFile =
                shell_link.cast().map_err(|error| error.to_string())?;
            let output_path = wide_path(&output.to_string_lossy());
            persist_file
                .Save(PCWSTR(output_path.as_ptr()), true)
                .map_err(|error| error.to_string())
        })();
        if initialized {
            CoUninitialize();
        }
        result
    }
}

#[cfg(not(windows))]
fn create_shortcut_native(_target: &str, _args: &str, _output: &Path) -> Result<(), String> {
    Err("Shortcut creation is only available on Windows".into())
}

#[cfg(windows)]
fn recycle_path_native(path: &Path) -> Result<(), String> {
    use windows::Win32::{
        Storage::FileSystem::GetDriveTypeW,
        UI::Shell::{
            FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
            FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_NOERRORUI,
        },
    };
    let display = shell_compatible_path(path).to_string_lossy().into_owned();
    if display.starts_with("\\\\") || display.len() < 3 {
        return Err("网络目录无法保证回收站恢复，请在资源管理器中手动处理".into());
    }
    let drive = wide_path(&display[..3]);
    if unsafe { GetDriveTypeW(PCWSTR(drive.as_ptr())) } != 3 {
        return Err("仅在本地固定磁盘上提供回收站删除，请在资源管理器中手动处理".into());
    }
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let operation: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            operation
                .SetOperationFlags(
                    FOFX_RECYCLEONDELETE
                        | FOFX_EARLYFAILURE
                        | FOF_NOCONFIRMATION
                        | FOF_SILENT
                        | FOF_NOERRORUI,
                )
                .map_err(|e| e.to_string())?;
            let path = wide_path(&display);
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None)
                .map_err(|e| e.to_string())?;
            operation
                .DeleteItem(&item, None)
                .map_err(|e| e.to_string())?;
            operation
                .PerformOperations()
                .map_err(|e| format!("移入回收站失败：{e}"))?;
            if operation
                .GetAnyOperationsAborted()
                .map_err(|e| e.to_string())?
                .as_bool()
            {
                return Err("已取消移入回收站".into());
            }
            Ok(())
        })();
        if initialized {
            CoUninitialize();
        }
        result
    }
}

#[cfg(not(windows))]
fn recycle_path_native(_path: &Path) -> Result<(), String> {
    Err("Recycle Bin integration is only available on Windows".into())
}

#[tauri::command]
async fn choose_icon() -> Result<Option<String>, String> {
    jobs::run(move || {
        Ok(rfd::FileDialog::new()
            .add_filter(
                "图标来源",
                &["png", "jpg", "jpeg", "ico", "exe", "lnk", "link"],
            )
            .add_filter("程序", &["exe"])
            .add_filter("快捷方式", &["lnk", "link"])
            .add_filter("图片", &["png", "jpg", "jpeg", "ico"])
            .pick_file()
            .map(|path| path.to_string_lossy().to_string()))
    })
    .await
}

#[tauri::command]
async fn extract_icon(
    app: AppHandle,
    path: String,
    item_id: String,
) -> Result<Option<String>, String> {
    jobs::run(move || {
        let path = sanitize_path(&path);
        match extract_icon_native(&app, &path, &item_id) {
            Ok(icon_path) => Ok(Some(icon_path)),
            Err(_) => Ok(None),
        }
    })
    .await
}

fn is_image_icon_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "ico"
            )
        })
        .unwrap_or(false)
}

fn icon_file_stem(item_id: &str) -> Result<String, String> {
    let stem = item_id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    if stem.is_empty() {
        Err("图标标识不能为空".into())
    } else {
        Ok(stem)
    }
}

#[tauri::command]
async fn store_icon(app: AppHandle, path: String, item_id: String) -> Result<String, String> {
    jobs::run(move || store_icon_file(&state_path(&app), &path, &item_id)).await
}

fn store_icon_file(data_path: &Path, path: &str, item_id: &str) -> Result<String, String> {
    let root = data_path
        .parent()
        .ok_or_else(|| "无法定位应用目录".to_string())?;
    let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
    let requested = PathBuf::from(sanitize_path(path));
    let source = if requested.is_absolute() {
        requested
    } else {
        root.join(requested)
    };
    let source = fs::canonicalize(source).map_err(|error| format!("图标文件不可用：{error}"))?;

    if !is_image_icon_file(&source) {
        return Err("图标仅支持 PNG、JPG、JPEG 或 ICO 图片".into());
    }
    if source.starts_with(root.join("icons")) {
        return Ok(source
            .strip_prefix(&root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .to_string());
    }

    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .ok_or_else(|| "图标文件缺少扩展名".to_string())?;
    let relative_path =
        Path::new("icons").join(format!("{}.{}", icon_file_stem(item_id)?, extension));
    let output = root.join(&relative_path);
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    storage::atomic_write(
        &output,
        &fs::read(&source).map_err(|e| e.to_string())?,
        false,
    )?;
    Ok(relative_path.to_string_lossy().to_string())
}

#[cfg(not(windows))]
fn split_args(args: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;

    for char in args.chars() {
        match char {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(char),
        }
    }

    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

#[cfg(windows)]
fn extract_icon_native(_app: &AppHandle, _path: &str, _item_id: &str) -> Result<String, String> {
    let data_path = state_path(_app);
    let dir = icons_dir(&data_path);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let relative_path = Path::new("icons").join(format!("{}.png", icon_file_stem(_item_id)?));
    let output = data_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(&relative_path);

    let icon = file_icon(_path)?;
    let result = hicon_to_png(icon, &output);
    unsafe {
        let _ = DestroyIcon(icon);
    }
    result?;

    if output.exists() {
        Ok(relative_path.to_string_lossy().to_string())
    } else {
        Err("Icon extraction did not create an output file".into())
    }
}

#[cfg(not(windows))]
fn extract_icon_native(_app: &AppHandle, _path: &str, _item_id: &str) -> Result<String, String> {
    Err("Native icon extraction is only available on Windows".into())
}

#[cfg(windows)]
fn wide_path(path: &str) -> Vec<u16> {
    OsStr::new(path).encode_wide().chain(Some(0)).collect()
}

#[cfg(windows)]
fn wide_buffer_to_string(buffer: &[u16]) -> String {
    let len = buffer
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(buffer.len());
    OsString::from_wide(&buffer[..len])
        .to_string_lossy()
        .to_string()
}

#[cfg(windows)]
fn file_icon(path: &str) -> Result<windows::Win32::UI::WindowsAndMessaging::HICON, String> {
    let wide = wide_path(path);
    let mut info = SHFILEINFOW::default();
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };

    if result == 0 || info.hIcon.is_invalid() {
        Err("No icon was returned for this file".into())
    } else {
        Ok(info.hIcon)
    }
}

#[cfg(windows)]
fn hicon_to_png(
    icon: windows::Win32::UI::WindowsAndMessaging::HICON,
    output: &Path,
) -> Result<(), String> {
    let mut icon_info = ICONINFO::default();
    unsafe {
        GetIconInfo(icon, &mut icon_info).map_err(|error| error.to_string())?;
    }

    let bitmap_handle = if !icon_info.hbmColor.is_invalid() {
        icon_info.hbmColor
    } else {
        icon_info.hbmMask
    };

    let mut bitmap = BITMAP::default();
    let object_size = unsafe {
        GetObjectW(
            bitmap_handle.into(),
            size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut _ as *mut _),
        )
    };
    if object_size == 0 {
        unsafe {
            let _ = DeleteObject(icon_info.hbmColor.into());
            let _ = DeleteObject(icon_info.hbmMask.into());
        }
        return Err("Unable to inspect icon bitmap".into());
    }

    let width = bitmap.bmWidth as u32;
    let height = if icon_info.hbmColor.is_invalid() {
        (bitmap.bmHeight / 2) as u32
    } else {
        bitmap.bmHeight as u32
    };

    if width == 0 || height == 0 {
        unsafe {
            let _ = DeleteObject(icon_info.hbmColor.into());
            let _ = DeleteObject(icon_info.hbmMask.into());
        }
        return Err("Icon bitmap has no size".into());
    }

    let mut bitmap_info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let dc = unsafe { GetDC(None) };
    if dc.is_invalid() {
        unsafe {
            let _ = DeleteObject(icon_info.hbmColor.into());
            let _ = DeleteObject(icon_info.hbmMask.into());
        }
        return Err("Unable to acquire a device context".into());
    }

    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap_handle,
            0,
            height,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bitmap_info,
            DIB_RGB_COLORS,
        )
    };
    unsafe {
        let _ = ReleaseDC(None, dc);
        let _ = DeleteObject(icon_info.hbmColor.into());
        let _ = DeleteObject(icon_info.hbmMask.into());
    }

    if lines == 0 {
        return Err("Unable to read icon pixels".into());
    }

    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    if !bgra.chunks_exact(4).any(|pixel| pixel[3] != 0) {
        for pixel in bgra.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }

    image::RgbaImage::from_raw(width, height, bgra)
        .ok_or_else(|| "Unable to build icon image".to_string())?
        .save(output)
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn launch_target(
    path: String,
    args: String,
    target_type: TargetType,
    shortcut_path: Option<String>,
) -> Result<(), String> {
    jobs::run(move || {
        launch_target_native(
            sanitize_path(&path),
            args,
            target_type,
            shortcut_path.map(|path| sanitize_path(&path)),
        )
    })
    .await
}

fn directory_from_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("程序路径不能为空".into());
    }
    if path.is_dir() {
        return Ok(path.to_path_buf());
    }
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .ok_or_else(|| "无法确定程序所在目录".into())
}

fn location_target_path(path: &str, shortcut_path: Option<&str>) -> Result<PathBuf, String> {
    let path = sanitize_path(path);
    if path.trim().is_empty() || is_url_path(&path) {
        return Err("网址没有可打开的本地目录".into());
    }
    let resolve_existing_shortcut = |candidate: &str| {
        if !is_shortcut_path(candidate) {
            return None;
        }
        resolve_shortcut_native(candidate)
            .ok()
            .map(|(resolved, _)| resolved)
            .filter(|resolved| Path::new(resolved).exists())
    };
    let target = if is_shortcut_path(&path) {
        resolve_existing_shortcut(&path)
            .or_else(|| shortcut_path.and_then(resolve_existing_shortcut))
            .unwrap_or(path)
    } else if !Path::new(&path).exists() {
        shortcut_path
            .and_then(resolve_existing_shortcut)
            .unwrap_or(path)
    } else {
        path
    };
    Ok(PathBuf::from(target))
}

#[tauri::command]
async fn open_program_in_explorer(
    path: String,
    shortcut_path: Option<String>,
) -> Result<(), String> {
    jobs::run(move || {
        let target = location_target_path(&path, shortcut_path.as_deref())?;
        open_program_in_explorer_native(&target)
    })
    .await
}

#[cfg(windows)]
fn open_program_in_explorer_native(target: &Path) -> Result<(), String> {
    let mut command = Command::new("explorer");
    if target.is_dir() {
        command.raw_arg(format!("\"{}\"", target.to_string_lossy()));
    } else {
        // Explorer requires the selected path to be quoted when it contains spaces.
        command.raw_arg(format!("/select,\"{}\"", target.to_string_lossy()));
    }
    command.spawn().map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(not(windows))]
fn open_program_in_explorer_native(target: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(directory_from_path(target)?)
        .spawn()
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
async fn open_program_in_terminal(path: String) -> Result<(), String> {
    jobs::run(move || {
        let target = location_target_path(&path, None)?;
        let directory = directory_from_path(&target)?;
        open_program_in_terminal_native(&directory)
    })
    .await
}

#[cfg(windows)]
fn open_program_in_terminal_native(directory: &Path) -> Result<(), String> {
    match Command::new("wt.exe").arg("-d").arg(directory).spawn() {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Command::new("powershell.exe")
            .current_dir(directory)
            .arg("-NoExit")
            .spawn()
            .map(|_| ())
            .map_err(|fallback_error| fallback_error.to_string()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(not(windows))]
fn open_program_in_terminal_native(directory: &Path) -> Result<(), String> {
    Command::new("x-terminal-emulator")
        .current_dir(directory)
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(windows)]
fn shell_execute_target_native(
    path: &str,
    args: &str,
    target_type: &TargetType,
) -> Result<(), isize> {
    let launch_path =
        if matches!(target_type, TargetType::Shortcut) && is_internet_shortcut_path(path) {
            read_internet_shortcut_url(Path::new(path)).unwrap_or_else(|_| path.to_string())
        } else {
            path.to_string()
        };
    let launch_path = if is_url_path(&launch_path) {
        launch_path
    } else {
        shell_compatible_path(Path::new(&launch_path))
            .to_string_lossy()
            .into_owned()
    };
    let file = wide_path(&launch_path);
    let params = if matches!(target_type, TargetType::Program) && !args.trim().is_empty() {
        Some(wide_path(args.trim()))
    } else {
        None
    };
    let working_dir = if matches!(target_type, TargetType::Program) {
        Path::new(path)
            .parent()
            .map(|dir| wide_path(&dir.to_string_lossy()))
    } else {
        None
    };
    let result = unsafe {
        ShellExecuteW(
            None,
            None,
            PCWSTR(file.as_ptr()),
            params
                .as_ref()
                .map(|value| PCWSTR(value.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            working_dir
                .as_ref()
                .map(|value| PCWSTR(value.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code <= 32 {
        Err(code)
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn shell_execute_failure_message(path: &str, code: isize) -> String {
    let reason = match code {
        2 => "找不到目标文件或路径",
        3 => "找不到目标目录",
        5 => "访问被拒绝",
        31 => "没有可用于打开该目标的关联程序",
        _ => "Windows 无法启动该目标",
    };
    format!("{reason}：{path}（ShellExecute 错误代码 {code}）")
}

#[cfg(windows)]
fn launch_target_native(
    path: String,
    args: String,
    target_type: TargetType,
    shortcut_path: Option<String>,
) -> Result<(), String> {
    let fallback = shortcut_path
        .filter(|shortcut_path| !shortcut_path.trim().is_empty())
        .filter(|shortcut_path| !paths_equal(Path::new(shortcut_path), Path::new(&path)));
    if let Some(fallback) = fallback {
        match shell_execute_target_native(&fallback, "", &TargetType::Shortcut) {
            Ok(()) => return Ok(()),
            Err(fallback_error) => {
                let primary_error = match shell_execute_target_native(&path, &args, &target_type) {
                    Ok(()) => return Ok(()),
                    Err(code) => code,
                };
                return Err(format!(
                    "应用内快捷方式备份无法启动：{fallback}（ShellExecute 错误代码 {fallback_error}）；{}",
                    shell_execute_failure_message(&path, primary_error)
                ));
            }
        }
    }

    let primary_error = match shell_execute_target_native(&path, &args, &target_type) {
        Ok(()) => return Ok(()),
        Err(code) => code,
    };
    let message = shell_execute_failure_message(&path, primary_error);
    if primary_error == 2
        && matches!(target_type, TargetType::Shortcut)
        && is_internet_shortcut_path(&path)
    {
        return Err(format!(
            "{message}；原始网址快捷方式已不存在，请重新拖入或选择该 .url 文件"
        ));
    }
    Err(message)
}

#[cfg(not(windows))]
fn launch_target_native(
    path: String,
    args: String,
    target_type: TargetType,
    _shortcut_path: Option<String>,
) -> Result<(), String> {
    match target_type {
        TargetType::Folder => {
            Command::new("explorer")
                .arg(path)
                .spawn()
                .map_err(|error| error.to_string())?;
        }
        TargetType::Program => {
            Command::new(path)
                .args(split_args(&args))
                .spawn()
                .map_err(|error| error.to_string())?;
        }
        TargetType::Shortcut => {
            Command::new("cmd")
                .args(["/C", "start", "", &path])
                .spawn()
                .map_err(|error| error.to_string())?;
        }
        TargetType::Url => {
            Command::new("xdg-open")
                .arg(path)
                .spawn()
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
fn show_main_window(app: AppHandle) -> Result<(), String> {
    show_main_window_from_external_trigger(&app);
    Ok(())
}

fn show_main_window_from_external_trigger(app: &AppHandle) {
    if let Ok(mut state) = app.state::<Mutex<AppState>>().lock() {
        state.suppress_blur_hide_until = Some(Instant::now() + BLUR_HIDE_SUPPRESSION);
    }
    show_main_window_unchecked(app);
}

fn show_main_window_unchecked(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[tauri::command]
fn hide_main_window(app: AppHandle, reason: Option<String>) -> Result<(), String> {
    if reason.as_deref() == Some("blur") {
        // Both flags are cached in AppState; no disk read needed.
        let should_hide = app
            .state::<Mutex<AppState>>()
            .lock()
            .map(|state| {
                state.auto_hide_on_blur
                    && !should_ignore_blur_hide(state.suppress_blur_hide_until, Instant::now())
            })
            .unwrap_or(false);
        if !should_hide {
            return Ok(());
        }
    }
    if let Some(window) = app.get_webview_window("main") {
        window.hide().map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn reveal_data_dir(app: AppHandle) -> Result<(), String> {
    let path = state_path(&app);
    if let Some(parent) = path.parent() {
        Command::new("explorer")
            .arg(parent)
            .spawn()
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_debounce_ignores_immediate_repeat() {
        let start = Instant::now();
        let mut last_shortcut_at = None;

        assert!(!should_ignore_shortcut(&mut last_shortcut_at, start));
        assert!(should_ignore_shortcut(
            &mut last_shortcut_at,
            start + SHORTCUT_DEBOUNCE - Duration::from_millis(1)
        ));
        assert!(!should_ignore_shortcut(
            &mut last_shortcut_at,
            start + SHORTCUT_DEBOUNCE
        ));
    }

    #[test]
    fn blur_hide_suppression_expires() {
        let start = Instant::now();
        assert!(should_ignore_blur_hide(
            Some(start + BLUR_HIDE_SUPPRESSION),
            start
        ));
        assert!(!should_ignore_blur_hide(
            Some(start + BLUR_HIDE_SUPPRESSION),
            start + BLUR_HIDE_SUPPRESSION
        ));
    }

    #[test]
    fn blur_hide_defaults_to_disabled() {
        assert!(!default_data().settings.auto_hide_on_blur);

        let settings: LauncherSettings = serde_json::from_value(serde_json::json!({
            "closeToTray": true
        }))
        .unwrap();
        assert!(!settings.auto_hide_on_blur);
    }

    #[test]
    fn default_hotkey_is_alt_r() {
        assert_eq!(default_data().settings.hotkey, DEFAULT_HOTKEY);
    }

    #[test]
    fn program_directory_uses_the_file_parent_or_directory_itself() {
        let directory = std::env::temp_dir();
        assert_eq!(
            directory_from_path(&directory.join("quick-launcher-test.exe")).unwrap(),
            directory
        );
        assert_eq!(directory_from_path(&directory).unwrap(), directory);
    }

    #[test]
    fn icon_path_inside_the_app_directory_is_saved_relatively() {
        let directory = std::env::temp_dir().join("quick-launcher-icon-path-test");
        let data_path = directory.join("launcher-data.json");
        let icon_path = directory.join("icons").join("app.png");

        assert_eq!(
            PathBuf::from(relative_icon_path(&data_path, &icon_path).unwrap()),
            PathBuf::from("icons").join("app.png")
        );
    }

    #[test]
    fn launch_schedule_normalizes_intervals_and_daily_times() {
        let mut schedule = LaunchSchedule {
            enabled: true,
            mode: ScheduleMode::Daily,
            interval_minutes: 0,
            weekdays: vec![5, 3, 1, 3, 9],
            daily_times: vec![
                "20:30".into(),
                "08:00".into(),
                "20:30".into(),
                "25:00".into(),
            ],
        };

        normalize_launch_schedule(&mut schedule);

        assert_eq!(schedule.interval_minutes, 1);
        assert_eq!(schedule.weekdays, vec![1, 3, 5]);
        assert_eq!(schedule.daily_times, vec!["08:00", "20:30"]);
    }

    #[test]
    fn legacy_daily_schedule_defaults_to_all_weekdays() {
        let schedule: LaunchSchedule = serde_json::from_value(serde_json::json!({
            "enabled": true,
            "mode": "daily",
            "intervalMinutes": 30,
            "dailyTimes": ["08:00"]
        }))
        .unwrap();

        assert_eq!(schedule.weekdays, vec![1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn schedule_without_enabled_flag_defaults_to_disabled() {
        let schedule: LaunchSchedule = serde_json::from_value(serde_json::json!({
            "mode": "interval",
            "intervalMinutes": 30
        }))
        .unwrap();

        assert!(!schedule.enabled);
    }

    #[test]
    fn legacy_data_migrates_to_workspace_nodes() {
        let mut data: LauncherData = serde_json::from_value(serde_json::json!({
            "version": 1,
            "categories": [{ "id": "current", "name": "当前", "color": "#2f80ed", "order": 0 }],
            "items": [{
                "id": "legacy",
                "name": "Legacy App",
                "path": "C:\\Tools\\legacy.exe",
                "args": "",
                "targetType": "program",
                "categoryId": "missing",
                "searchKey": "legacy",
                "order": 0,
                "createdAt": "2026-01-01T00:00:00.000Z",
                "updatedAt": "2026-01-01T00:00:00.000Z"
            }],
            "settings": {
                "hotkey": "Ctrl+Space",
                "closeToTray": true,
                "autoStart": false,
                "autoHideAfterLaunch": true,
                "autoHideOnBlur": true,
                "autoSortByLaunchCount": true,
                "launchMode": "single"
            }
        }))
        .unwrap();

        normalize_data(&mut data);

        assert_eq!(data.version, 2);
        assert_eq!(data.settings.default_memo_category_id, "current");
        assert!(data.settings.show_card_meta);
        assert!(matches!(data.settings.theme, Theme::Light));
        assert_eq!(data.items[0].kind, ItemKind::Launcher);
        assert_eq!(data.items[0].parent_id, None);
        assert_eq!(data.items[0].category_id, "current");
        assert!(matches!(
            data.items[0].target_type,
            Some(TargetType::Program)
        ));
        assert!(data.items[0].shortcut_path.is_none());
    }

    #[test]
    fn theme_is_saved_and_restored() {
        let mut data = default_data();
        data.settings.theme = Theme::Dark;
        data.settings.language = Language::Zh;

        let value = serde_json::to_value(&data).unwrap();
        assert_eq!(value["settings"]["theme"], "dark");
        assert_eq!(value["settings"]["language"], "zh");

        let restored: LauncherData = serde_json::from_value(value).unwrap();
        assert!(matches!(restored.settings.theme, Theme::Dark));
        assert!(matches!(restored.settings.language, Language::Zh));
    }

    #[test]
    fn missing_language_defaults_to_english_for_legacy_data() {
        let settings: LauncherSettings = serde_json::from_value(serde_json::json!({
            "closeToTray": true
        }))
        .unwrap();

        assert!(matches!(settings.language, Language::En));
    }

    #[test]
    fn virtual_all_category_is_preserved() {
        let mut data: LauncherData = serde_json::from_value(serde_json::json!({
            "version": 2,
            "categories": [{ "id": "current", "name": "当前", "color": "#2f80ed", "order": 0 }],
            "items": [{
                "id": "ungrouped",
                "kind": "launcher",
                "name": "Ungrouped App",
                "path": "C:\\Tools\\ungrouped.exe",
                "args": "",
                "targetType": "program",
                "categoryId": "all",
                "parentId": null,
                "searchKey": "ungrouped",
                "order": 0,
                "createdAt": "2026-01-01T00:00:00.000Z",
                "updatedAt": "2026-01-01T00:00:00.000Z"
            }],
            "settings": {
                "hotkey": "Ctrl+Space",
                "closeToTray": true,
                "autoStart": false,
                "autoHideAfterLaunch": true,
                "autoHideOnBlur": true,
                "autoSortByLaunchCount": true,
                "launchMode": "single",
                "defaultMemoCategoryId": "current"
            }
        }))
        .unwrap();

        normalize_data(&mut data);

        assert_eq!(data.items[0].category_id, ALL_CATEGORY_ID);
    }

    #[test]
    fn workspace_names_are_sanitized_and_unique() {
        assert_eq!(clean_workspace_name("  项目<>计划  ").unwrap(), "项目 计划");
        assert!(clean_workspace_name("CON").is_err());
        assert!(clean_workspace_name("...").is_err());

        let unique = format!(
            "quick-launcher-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let directory = std::env::temp_dir().join(unique);
        fs::create_dir_all(&directory).unwrap();
        let first = unique_workspace_path(&directory, "会议记录", Some("md"), None).unwrap();
        fs::write(&first, "test").unwrap();
        let second = unique_workspace_path(&directory, "会议记录", Some("md"), None).unwrap();

        assert_eq!(
            first.file_name().and_then(|name| name.to_str()),
            Some("会议记录.md")
        );
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("会议记录 (2).md")
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn workspace_files_move_into_nested_directories() {
        let unique = format!(
            "quick-launcher-move-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let directory = std::env::temp_dir().join(unique);
        let source_directory = directory.join("source");
        let destination_directory = directory.join("destination").join("nested");
        fs::create_dir_all(&source_directory).unwrap();
        fs::create_dir_all(&destination_directory).unwrap();
        let source = source_directory.join("memo.md");
        fs::write(&source, "# test").unwrap();

        let output = move_file_to_directory(&source, &destination_directory, |_| Ok(())).unwrap();

        assert!(!source.exists());
        assert_eq!(fs::read_to_string(&output).unwrap(), "# test");
        assert_eq!(output.parent(), Some(destination_directory.as_path()));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn external_shortcuts_are_copied_without_removing_the_source() {
        let unique = format!(
            "quick-launcher-shortcut-copy-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let directory = std::env::temp_dir().join(unique);
        let source_directory = directory.join("desktop");
        let destination_directory = directory.join("workspace");
        fs::create_dir_all(&source_directory).unwrap();
        fs::create_dir_all(&destination_directory).unwrap();
        let source = source_directory.join("Example.lnk");
        fs::write(&source, "shortcut contents").unwrap();

        let first = copy_shortcut_to_directory(&source, &destination_directory, "Example").unwrap();
        let second =
            copy_shortcut_to_directory(&source, &destination_directory, "Example").unwrap();

        assert_eq!(fs::read_to_string(&first).unwrap(), "shortcut contents");
        assert_eq!(fs::read_to_string(&second).unwrap(), "shortcut contents");
        assert_eq!(
            first.file_name().and_then(|name| name.to_str()),
            Some("Example.lnk")
        );
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("Example (2).lnk")
        );
        fs::remove_file(&source).unwrap();
        assert!(!source.exists());
        assert!(first.exists());
        assert!(second.exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn shell_execute_errors_describe_missing_targets() {
        let message = shell_execute_failure_message("C:\\Missing\\app.exe", 2);
        assert!(message.contains("找不到目标文件或路径"));
        assert!(message.contains("错误代码 2"));
    }

    #[test]
    fn internet_shortcuts_are_classified_as_shortcuts() {
        let path = r"C:\Users\Administrator\Desktop\OpenAI.url";

        assert!(matches!(infer_target_type(path), TargetType::Shortcut));
        assert!(matches!(
            tauri::async_runtime::block_on(resolve_target(path.into()))
                .unwrap()
                .target_type,
            TargetType::Shortcut
        ));
        assert_eq!(
            location_target_path(path, None).unwrap(),
            PathBuf::from(path)
        );
        assert!(matches!(
            infer_target_type("https://openai.com"),
            TargetType::Url
        ));
    }

    #[test]
    fn shell_paths_drop_extended_length_prefixes() {
        assert_eq!(
            shell_compatible_path(Path::new(r"\\?\C:\workspace\item.url")),
            PathBuf::from(r"C:\workspace\item.url")
        );
        assert_eq!(
            shell_compatible_path(Path::new(r"\\?\UNC\server\share\item.url")),
            PathBuf::from(r"\\server\share\item.url")
        );
        assert_eq!(
            shell_compatible_path(Path::new(r"C:\workspace\item.url")),
            PathBuf::from(r"C:\workspace\item.url")
        );
    }

    #[test]
    fn internet_shortcut_urls_are_read_from_ini_content() {
        let unique = format!(
            "quick-launcher-url-read-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let directory = std::env::temp_dir().join(unique);
        fs::create_dir_all(&directory).unwrap();
        let output = directory.join("OpenAI.url");
        fs::write(
            &output,
            "[InternetShortcut]\r\nIconIndex=0\r\nURL=https://openai.com/path\r\n",
        )
        .unwrap();

        assert_eq!(
            read_internet_shortcut_url(&output).unwrap(),
            "https://openai.com/path"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn internet_shortcuts_accept_custom_uri_schemes() {
        assert!(is_valid_internet_shortcut_url("steam://rungameid/123"));
        assert!(is_valid_internet_shortcut_url("ms-settings:display"));
        assert!(!is_valid_internet_shortcut_url(
            "https://openai.com/path with spaces"
        ));
        assert!(!is_valid_internet_shortcut_url("openai.com"));
        assert!(!is_valid_internet_shortcut_url("javascript:\nalert(1)"));
    }

    #[test]
    fn external_internet_shortcuts_are_copied_without_removing_the_source() {
        let unique = format!(
            "quick-launcher-url-copy-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let directory = std::env::temp_dir().join(unique);
        let source_directory = directory.join("desktop");
        let destination_directory = directory.join("workspace");
        fs::create_dir_all(&source_directory).unwrap();
        fs::create_dir_all(&destination_directory).unwrap();
        let source = source_directory.join("OpenAI.url");
        fs::write(&source, "[InternetShortcut]\r\nURL=https://openai.com\r\n").unwrap();

        let first =
            copy_internet_shortcut_to_directory(&source, &destination_directory, "OpenAI").unwrap();
        let second =
            copy_internet_shortcut_to_directory(&source, &destination_directory, "OpenAI").unwrap();

        assert!(source.exists());
        assert_eq!(
            fs::read_to_string(&first).unwrap(),
            fs::read_to_string(&source).unwrap()
        );
        assert_eq!(
            fs::read_to_string(&second).unwrap(),
            fs::read_to_string(&source).unwrap()
        );
        assert_eq!(
            first.file_name().and_then(|name| name.to_str()),
            Some("OpenAI.url")
        );
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("OpenAI (2).url")
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn internet_shortcuts_are_written_as_url_files() {
        let unique = format!(
            "quick-launcher-url-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let directory = std::env::temp_dir().join(unique);
        fs::create_dir_all(&directory).unwrap();
        let output = directory.join("OpenAI.url");

        write_internet_shortcut("https://openai.com", &output).unwrap();

        assert_eq!(
            fs::read_to_string(&output).unwrap(),
            "[InternetShortcut]\r\nURL=https://openai.com\r\n"
        );
        assert!(is_url_path("https://openai.com"));
        assert!(is_internet_shortcut_path("OpenAI.url"));
        assert!(!is_internet_shortcut_path("https://openai.com/OpenAI.url"));
        fs::remove_dir_all(directory).unwrap();
    }
}
