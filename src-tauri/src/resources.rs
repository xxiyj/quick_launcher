//! Portable managed resource references; external targets retain their paths.
use crate::{storage, LauncherData};
use std::path::{Component, Path, PathBuf};
use tauri::Manager;

pub fn select_data_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let legacy = crate::data_path();
    let root = legacy.parent().ok_or("程序目录不可用")?;
    let explicit_portable = root.join("launcher-portable").exists();
    if explicit_portable || (legacy.exists() && storage::writable_directory(root)) {
        return Ok(legacy);
    }
    let destination = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("launcher-data.json");
    if legacy.exists() && !destination.exists() {
        // Parse before copying. Never replace an unreadable legacy installation with defaults.
        let mut data = crate::read_data(&legacy)?;
        let target_root = destination.parent().ok_or("用户数据目录不可用")?;
        for directory in ["icons", "launcher-workspace", crate::INTERNAL_SHORTCUTS_DIR] {
            storage::copy_managed_tree(&root.join(directory), &target_root.join(directory))?;
        }
        relativize_paths(&mut data, &legacy);
        expand_paths(&mut data, &destination)?;
        crate::write_data(&destination, &data)?;
    }
    std::fs::create_dir_all(destination.parent().ok_or("用户数据目录不可用")?)
        .map_err(|e| e.to_string())?;
    Ok(destination)
}

fn expand(value: &str, root: &Path) -> Result<String, String> {
    let path = Path::new(value);
    if path.is_absolute() || value.contains("://") {
        return Ok(value.into());
    }
    if path
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("数据包含不安全的相对资源路径".into());
    }
    if path.starts_with("launcher-workspace") || path.starts_with(crate::INTERNAL_SHORTCUTS_DIR) {
        return Ok(root.join(path).to_string_lossy().into_owned());
    }
    Ok(value.into())
}

pub fn expand_paths(data: &mut LauncherData, data_path: &Path) -> Result<(), String> {
    let root = data_path.parent().ok_or("数据目录不可用")?;
    for item in &mut data.items {
        // Recover legacy absolute managed paths when the entire portable folder moved.
        // Only relocate managed node types and shortcut files; never redirect an external exe.
        if item.kind != crate::ItemKind::Launcher || crate::is_shortcut_path(&item.path) {
            item.path = rebase_legacy(&item.path, root);
        }
        item.path = expand(&item.path, root)?;
        if let Some(path) = &mut item.shortcut_path {
            *path = rebase_legacy(path, root);
            *path = expand(path, root)?;
        }
    }
    Ok(())
}

fn rebase_legacy(value: &str, root: &Path) -> String {
    let path = Path::new(value);
    if !path.is_absolute() || path.exists() {
        return value.into();
    }
    let parts: Vec<_> = path.components().collect();
    if let Some(index) = parts
        .iter()
        .position(|part| part.as_os_str() == "launcher-workspace")
    {
        let suffix: PathBuf = parts[index..].iter().map(|part| part.as_os_str()).collect();
        let candidate = root.join(suffix);
        if candidate.exists() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    value.into()
}

pub fn relativize_paths(data: &mut LauncherData, data_path: &Path) {
    let Some(root) = data_path.parent() else {
        return;
    };
    // canonicalize yields extended-length paths on Windows; compare equivalent forms.
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    for item in &mut data.items {
        for value in std::iter::once(&mut item.path).chain(item.shortcut_path.iter_mut()) {
            let path = Path::new(value);
            if let Ok(relative) = path
                .strip_prefix(root)
                .or_else(|_| path.strip_prefix(&canonical))
            {
                if relative.starts_with("launcher-workspace")
                    || relative.starts_with(crate::INTERNAL_SHORTCUTS_DIR)
                {
                    *value = relative.to_string_lossy().into_owned();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_references_rebase_and_traversal_is_rejected() {
        let root = std::env::temp_dir().join("新目录 with spaces");
        assert_eq!(
            expand("launcher-workspace/note.md", &root).unwrap(),
            root.join("launcher-workspace/note.md").to_string_lossy()
        );
        assert!(expand("launcher-workspace/../outside", &root).is_err());
        assert_eq!(
            expand("https://example.com/Case", &root).unwrap(),
            "https://example.com/Case"
        );
    }
}
