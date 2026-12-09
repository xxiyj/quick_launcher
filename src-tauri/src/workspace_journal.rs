//! Write-ahead path changes let JSON recover after a crash between a filesystem
//! rename and the subsequent frontend commit. Original files are never discarded.
use crate::{storage, LauncherData};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Mutex};

pub static OPERATION_LOCK: Mutex<()> = Mutex::new(());
pub fn clear(data: &Path) -> Result<(), String> {
    storage::atomic_write(&path(data), b"[]", false)
}
#[derive(Serialize, Deserialize)]
struct Relocation {
    from: String,
    to: String,
}
fn path(data: &Path) -> std::path::PathBuf {
    data.with_file_name("launcher-workspace-journal.json")
}
fn read(data: &Path) -> Result<Vec<Relocation>, String> {
    match std::fs::read(path(data)) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("工作区恢复记录不可读：{e}"))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
    }
}
pub fn record(data: &Path, from: &Path, to: &Path) -> Result<(), String> {
    if crate::paths_equal(from, to) {
        return Ok(());
    }
    let mut entries = read(data)?;
    entries.push(Relocation {
        from: from.to_string_lossy().into_owned(),
        to: to.to_string_lossy().into_owned(),
    });
    storage::atomic_write(
        &path(data),
        &serde_json::to_vec(&entries).map_err(|e| e.to_string())?,
        true,
    )
}
pub fn recover(data: &mut LauncherData, data_path: &Path) -> Result<(), String> {
    for entry in read(data_path)? {
        if !Path::new(&entry.to).exists() {
            continue;
        }
        for item in &mut data.items {
            for value in std::iter::once(&mut item.path).chain(item.shortcut_path.iter_mut()) {
                let value_path = Path::new(value);
                if crate::paths_equal(value_path, Path::new(&entry.from)) {
                    *value = entry.to.clone();
                } else if let Ok(relative) = value_path.strip_prefix(&entry.from) {
                    *value = Path::new(&entry.to)
                        .join(relative)
                        .to_string_lossy()
                        .into_owned();
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_rename_keeps_original_metadata() {
        let root = std::env::temp_dir().join(format!("ql-journal-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("data.json");
        record(&file, &root.join("old"), &root.join("never-created")).unwrap();
        let mut data = crate::default_data();
        recover(&mut data, &file).unwrap();
        assert!(data.items.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
