use super::default_hotkey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Category {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) color: String,
    pub(super) order: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LauncherItem {
    pub(super) id: String,
    #[serde(default = "default_item_kind")]
    pub(super) kind: ItemKind,
    pub(super) name: String,
    pub(super) path: String,
    #[serde(default)]
    pub(super) args: String,
    #[serde(default)]
    pub(super) target_type: Option<TargetType>,
    pub(super) category_id: String,
    #[serde(default)]
    pub(super) parent_id: Option<String>,
    pub(super) icon_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) shortcut_path: Option<String>,
    #[serde(default)]
    pub(super) auto_start: bool,
    #[serde(default)]
    pub(super) schedule: Option<LaunchSchedule>,
    pub(super) search_key: String,
    pub(super) order: u32,
    #[serde(default)]
    pub(super) launch_count: u32,
    pub(super) created_at: String,
    pub(super) updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum ItemKind {
    Launcher,
    Memo,
    WorkspaceFolder,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct LaunchSchedule {
    #[serde(default = "default_schedule_enabled")]
    pub(super) enabled: bool,
    #[serde(default = "default_schedule_mode")]
    pub(super) mode: ScheduleMode,
    #[serde(default = "default_schedule_interval_minutes")]
    pub(super) interval_minutes: u32,
    #[serde(default = "default_schedule_weekdays")]
    pub(super) weekdays: Vec<u8>,
    #[serde(default)]
    pub(super) daily_times: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum ScheduleMode {
    Interval,
    Daily,
}

pub(super) fn default_item_kind() -> ItemKind {
    ItemKind::Launcher
}

pub(super) fn default_schedule_mode() -> ScheduleMode {
    ScheduleMode::Interval
}

pub(super) fn default_schedule_enabled() -> bool {
    false
}

pub(super) fn default_schedule_interval_minutes() -> u32 {
    30
}

pub(super) fn default_schedule_weekdays() -> Vec<u8> {
    (1..=7).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LauncherSettings {
    #[serde(default = "default_hotkey")]
    pub(super) hotkey: String,
    pub(super) close_to_tray: bool,
    #[serde(default)]
    pub(super) auto_start: bool,
    #[serde(default = "default_true")]
    pub(super) start_minimized_to_tray: bool,
    #[serde(default)]
    pub(super) idle_power_saving_enabled: bool,
    #[serde(default = "default_idle_power_saving_minutes")]
    pub(super) idle_power_saving_minutes: u32,
    #[serde(default = "default_true")]
    pub(super) auto_hide_after_launch: bool,
    #[serde(default)]
    pub(super) auto_hide_on_blur: bool,
    #[serde(default = "default_true")]
    pub(super) auto_sort_by_launch_count: bool,
    #[serde(default = "default_true")]
    pub(super) show_card_meta: bool,
    #[serde(default = "default_launch_mode")]
    pub(super) launch_mode: LaunchMode,
    #[serde(default = "default_theme")]
    pub(super) theme: Theme,
    #[serde(default = "default_language")]
    pub(super) language: Language,
    #[serde(default)]
    pub(super) default_memo_category_id: String,
    #[serde(default)]
    pub(super) window_size: Option<SavedWindowSize>,
}

pub(super) fn default_idle_power_saving_minutes() -> u32 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum LaunchMode {
    Single,
    Double,
}

pub(super) fn default_launch_mode() -> LaunchMode {
    LaunchMode::Single
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Theme {
    Light,
    Dark,
}

pub(super) fn default_theme() -> Theme {
    Theme::Light
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Language {
    En,
    Zh,
}

pub(super) fn default_language() -> Language {
    Language::En
}

pub(super) fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SavedWindowSize {
    pub(super) width: u32,
    pub(super) height: u32,
    #[serde(default)]
    pub(super) logical: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LauncherData {
    pub(super) version: u32,
    pub(super) categories: Vec<Category>,
    pub(super) items: Vec<LauncherItem>,
    pub(super) settings: LauncherSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum TargetType {
    Program,
    Shortcut,
    Folder,
    Url,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DataEnvelope {
    pub(super) data: LauncherData,
    pub(super) data_path: String,
    pub(super) writable: bool,
    pub(super) message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResolvedTarget {
    pub(super) path: String,
    pub(super) args: String,
    pub(super) target_type: TargetType,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WorkspacePathResult {
    pub(super) path: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct GiteeRelease {
    pub(super) tag_name: String,
    #[serde(default)]
    pub(super) body: String,
    #[serde(default)]
    pub(super) prerelease: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UpdateInfo {
    pub(super) version: String,
    pub(super) notes: String,
}
