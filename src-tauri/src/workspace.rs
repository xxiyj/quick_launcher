//! Managed filesystem operations and path validation.
use super::*;

pub(super) fn workspace_root(app: &AppHandle) -> PathBuf {
    state_path(app)
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("launcher-workspace")
}

pub(super) fn canonical_workspace_root(app: &AppHandle) -> Result<PathBuf, String> {
    let root = workspace_root(app);
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    fs::canonicalize(root).map_err(|error| error.to_string())
}

pub(super) fn paths_equal(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .eq_ignore_ascii_case(&right.to_string_lossy())
}

pub(super) fn workspace_entry_path(app: &AppHandle, path: &str) -> Result<PathBuf, String> {
    let root = canonical_workspace_root(app)?;
    let entry = fs::canonicalize(sanitize_path(path)).map_err(|error| error.to_string())?;
    if paths_equal(&entry, &root) || !entry.starts_with(&root) {
        return Err("只能操作应用工作区中的文件".into());
    }
    Ok(entry)
}

pub(super) fn workspace_parent_path(
    app: &AppHandle,
    parent_path: Option<String>,
) -> Result<PathBuf, String> {
    let root = canonical_workspace_root(app)?;
    let parent = match parent_path {
        Some(path) if !path.trim().is_empty() => workspace_entry_path(app, &path)?,
        _ => root,
    };
    if !parent.is_dir() {
        return Err("目标文件夹不存在".into());
    }
    Ok(parent)
}

pub(super) fn clean_workspace_name(value: &str) -> Result<String, String> {
    let cleaned = value
        .trim()
        .chars()
        .map(|character| {
            if character.is_control() || "<>:\"/\\|?*".contains(character) {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    let cleaned = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(['.', ' '])
        .to_string();

    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return Err("名称不能为空".into());
    }

    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| {
                matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
            })
    {
        return Err("名称不能使用 Windows 保留设备名".into());
    }

    Ok(cleaned)
}

pub(super) fn unique_workspace_path(
    parent: &Path,
    requested_name: &str,
    extension: Option<&str>,
    current_path: Option<&Path>,
) -> Result<PathBuf, String> {
    let mut stem = clean_workspace_name(requested_name)?;
    if let Some(extension) = extension {
        let suffix = format!(".{extension}");
        if stem
            .to_ascii_lowercase()
            .ends_with(&suffix.to_ascii_lowercase())
        {
            stem.truncate(stem.len() - suffix.len());
            stem = clean_workspace_name(&stem)?;
        }
    }

    for index in 1..10_000 {
        let name = if index == 1 {
            stem.clone()
        } else {
            format!("{stem} ({index})")
        };
        let file_name = extension
            .map(|extension| format!("{name}.{extension}"))
            .unwrap_or(name);
        let candidate = parent.join(file_name);
        if current_path.is_some_and(|current| paths_equal(&candidate, current))
            || !candidate.exists()
        {
            return Ok(candidate);
        }
    }

    Err("无法生成可用文件名".into())
}

pub(super) fn workspace_path_result(path: PathBuf) -> WorkspacePathResult {
    WorkspacePathResult {
        path: path.to_string_lossy().to_string(),
    }
}

#[tauri::command]
pub(super) async fn create_workspace_folder(
    app: AppHandle,
    parent_path: Option<String>,
    name: String,
) -> Result<WorkspacePathResult, String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        let parent = workspace_parent_path(&app, parent_path)?;
        let output = unique_workspace_path(&parent, &name, None, None)?;
        fs::create_dir(&output).map_err(|error| error.to_string())?;
        Ok(workspace_path_result(output))
    })
    .await
}

#[tauri::command]
pub(super) async fn rename_workspace_folder(
    app: AppHandle,
    path: String,
    name: String,
) -> Result<WorkspacePathResult, String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        let current = workspace_entry_path(&app, &path)?;
        if !current.is_dir() {
            return Err("目标不是应用工作区文件夹".into());
        }
        let parent = current
            .parent()
            .ok_or_else(|| "无法确定父文件夹".to_string())?;
        let output = unique_workspace_path(parent, &name, None, Some(&current))?;
        if !paths_equal(&current, &output) {
            workspace_journal::record(&state_path(&app), &current, &output)?;
            fs::rename(&current, &output).map_err(|error| error.to_string())?;
        }
        Ok(workspace_path_result(output))
    })
    .await
}

#[tauri::command]
pub(super) async fn read_memo(app: AppHandle, path: String) -> Result<String, String> {
    jobs::run(move || {
        let path = workspace_entry_path(&app, &path)?;
        if path.is_dir()
            || !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            return Err("目标不是备忘录文件".into());
        }
        fs::read_to_string(path).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub(super) async fn save_memo(
    app: AppHandle,
    path: Option<String>,
    parent_path: Option<String>,
    name: String,
    content: String,
) -> Result<WorkspacePathResult, String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        let parent = workspace_parent_path(&app, parent_path)?;
        let mut previous = None;
        let output = match path.filter(|path| !path.trim().is_empty()) {
            Some(path) => {
                let current = workspace_entry_path(&app, &path)?;
                if current.is_dir() {
                    return Err("目标不是备忘录文件".into());
                }
                let output = unique_workspace_path(&parent, &name, Some("md"), Some(&current))?;
                if !paths_equal(&current, &output) {
                    previous = Some(current);
                }
                output
            }
            None => unique_workspace_path(&parent, &name, Some("md"), None)?,
        };
        storage::atomic_write(&output, content.as_bytes(), true)?;
        if let Some(previous) = previous {
            workspace_journal::record(&state_path(&app), &previous, &output)?;
            if let Err(error) = fs::remove_file(&previous) {
                let _ = fs::remove_file(&output);
                return Err(error.to_string());
            }
        }
        Ok(workspace_path_result(output))
    })
    .await
}

#[tauri::command]
pub(super) async fn move_workspace_file(
    app: AppHandle,
    path: String,
    destination_path: String,
) -> Result<WorkspacePathResult, String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        let source = workspace_entry_path(&app, &path)?;
        if source.is_dir() {
            return Err("只能移动工作区中的文件".into());
        }
        let destination = workspace_entry_path(&app, &destination_path)?;
        if !destination.is_dir() {
            return Err("目标不是文件夹".into());
        }
        let output = move_file_to_directory(&source, &destination, |output| {
            workspace_journal::record(&state_path(&app), &source, output)
        })?;
        Ok(workspace_path_result(output))
    })
    .await
}

pub(super) fn move_file_to_directory(
    source: &Path,
    destination: &Path,
    before_move: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    if !source.is_file() {
        return Err("只能移动工作区中的文件".into());
    }
    if !destination.is_dir() {
        return Err("目标不是文件夹".into());
    }
    let source_parent = source
        .parent()
        .ok_or_else(|| "无法确定父文件夹".to_string())?;
    if paths_equal(source_parent, destination) {
        return Ok(source.to_path_buf());
    }
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "文件名无效".to_string())?;
    let extension = source.extension().and_then(|value| value.to_str());
    let output = unique_workspace_path(destination, stem, extension, None)?;
    before_move(&output)?;
    fs::rename(source, &output).map_err(|error| error.to_string())?;
    Ok(output)
}

pub(super) fn copy_shortcut_to_directory(
    source: &Path,
    destination: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    if !source.is_file() {
        return Err("快捷方式文件不存在".into());
    }
    if !destination.is_dir() {
        return Err("快捷方式备份目录不可用".into());
    }
    let output = unique_workspace_path(destination, name, Some("lnk"), None)?;
    fs::copy(source, &output).map_err(|error| error.to_string())?;
    Ok(output)
}

pub(super) fn copy_internet_shortcut_to_directory(
    source: &Path,
    destination: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    if !source.is_file() {
        return Err("网址快捷方式文件不存在".into());
    }
    if !destination.is_dir() {
        return Err("快捷方式目标目录不可用".into());
    }
    let output = unique_workspace_path(destination, name, Some("url"), None)?;
    fs::copy(source, &output).map_err(|error| error.to_string())?;
    Ok(output)
}

pub(super) fn internal_shortcuts_directory(app: &AppHandle) -> Result<PathBuf, String> {
    let root = canonical_workspace_root(app)?;
    let directory = root.join(INTERNAL_SHORTCUTS_DIR);
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let directory = fs::canonicalize(directory).map_err(|error| error.to_string())?;
    if paths_equal(&directory, &root) || !directory.starts_with(&root) {
        return Err("快捷方式备份目录不在应用工作区中".into());
    }
    Ok(directory)
}

#[tauri::command]
pub(super) async fn backup_shortcut(
    app: AppHandle,
    source_path: String,
    name: String,
) -> Result<WorkspacePathResult, String> {
    jobs::run(move || {
        let source_path = sanitize_path(&source_path);
        if !is_shortcut_path(&source_path) && !is_internet_shortcut_path(&source_path) {
            return Err("只能备份 Windows 快捷方式文件".into());
        }
        let source = fs::canonicalize(&source_path)
            .map_err(|error| format!("快捷方式文件不可用：{error}"))?;
        if !source.is_file() {
            return Err("快捷方式文件不存在".into());
        }

        let root = canonical_workspace_root(&app)?;
        if source.starts_with(&root) && !paths_equal(&source, &root) {
            return Ok(workspace_path_result(source));
        }

        let destination = internal_shortcuts_directory(&app)?;
        if is_internet_shortcut_path(&source_path) {
            copy_internet_shortcut_to_directory(&source, &destination, &name)
                .map(workspace_path_result)
        } else {
            copy_shortcut_to_directory(&source, &destination, &name).map(workspace_path_result)
        }
    })
    .await
}

#[tauri::command]
pub(super) async fn create_workspace_shortcut(
    app: AppHandle,
    source_path: String,
    args: String,
    destination_path: Option<String>,
    name: String,
    edit_args: Option<bool>,
) -> Result<WorkspacePathResult, String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        let destination = workspace_parent_path(&app, destination_path)?;

        let source_path = sanitize_path(&source_path);
        if is_shortcut_path(&source_path) || is_internet_shortcut_path(&source_path) {
            let source = fs::canonicalize(&source_path)
                .map_err(|error| format!("快捷方式不可用：{error}"))?;
            let managed = workspace_entry_path(&app, &source_path).is_ok();
            let extension = if is_internet_shortcut_path(&source_path) {
                "url"
            } else {
                "lnk"
            };
            let output = unique_workspace_path(
                &destination,
                &name,
                Some(extension),
                managed.then_some(source.as_path()),
            )?;
            if edit_args.unwrap_or(false) && extension == "lnk" {
                edit_shortcut_native(&source, &args, &output)?;
            } else if !paths_equal(&source, &output) {
                storage::atomic_write(
                    &output,
                    &fs::read(&source).map_err(|e| e.to_string())?,
                    false,
                )?;
            }
            if managed && !paths_equal(&source, &output) {
                workspace_journal::record(&state_path(&app), &source, &output)?;
                if let Err(error) = fs::remove_file(&source) {
                    let _ = fs::remove_file(&output);
                    return Err(error.to_string());
                }
            }
            return Ok(workspace_path_result(output));
        }
        if is_url_path(&source_path) {
            let output = unique_workspace_path(&destination, &name, Some("url"), None)?;
            write_internet_shortcut(&source_path, &output)?;
            return Ok(workspace_path_result(output));
        }
        let output = unique_workspace_path(&destination, &name, Some("lnk"), None)?;
        create_shortcut_native(&source_path, &args, &output)?;
        Ok(workspace_path_result(output))
    })
    .await
}

pub(super) fn write_internet_shortcut(url: &str, output: &Path) -> Result<(), String> {
    let url = url.replace(['\r', '\n'], "");
    if !is_url_path(&url) {
        return Err("网址必须以 http:// 或 https:// 开头".into());
    }
    storage::atomic_write(
        output,
        format!("[InternetShortcut]\r\nURL={url}\r\n").as_bytes(),
        true,
    )
}

pub(super) fn read_internet_shortcut_url(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let text = if bytes.starts_with(&[0xff, 0xfe]) {
        let units = bytes[2..]
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&units)
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        let units = bytes[2..]
            .chunks_exact(2)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };

    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("url") {
            let url = value.trim().trim_matches('\0');
            if is_valid_internet_shortcut_url(url) {
                return Ok(url.to_string());
            }
        }
    }
    Err("网址快捷方式中没有有效的 URL".into())
}

#[tauri::command]
pub(super) async fn recycle_workspace_path(app: AppHandle, path: String) -> Result<bool, String> {
    jobs::run(move || {
        let _operation = workspace_journal::OPERATION_LOCK
            .lock()
            .map_err(|_| "工作区状态不可用")?;
        let root = workspace_root(&app);
        if !root.exists() {
            return Ok(false);
        }
        let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
        let path = PathBuf::from(sanitize_path(&path));
        if !path.exists() {
            return Ok(false);
        }
        let path = fs::canonicalize(path).map_err(|error| error.to_string())?;
        if paths_equal(&path, &root) || !path.starts_with(&root) {
            return Ok(false);
        }
        recycle_path_native(&shell_compatible_path(&path))?;
        Ok(true)
    })
    .await
}

pub(super) fn shell_compatible_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("\\\\?\\unc\\") {
        return PathBuf::from(format!("\\\\{}", &text[8..]));
    }
    if lower.starts_with("\\\\?\\") {
        return PathBuf::from(&text[4..]);
    }
    path.to_path_buf()
}
