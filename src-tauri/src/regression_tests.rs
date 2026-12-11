use super::*;

fn temp(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "ql-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}
fn item(path: &Path) -> LauncherItem {
    serde_json::from_value(serde_json::json!({
        "id": "note", "kind": "memo", "name": "备忘录", "path": path,
        "categoryId": "default", "iconPath": null, "searchKey": "memo", "order": 0,
        "createdAt": "2026-12-08", "updatedAt": "2026-12-08"
    }))
    .unwrap()
}

#[test]
fn early_item_launch_does_not_panic_or_poison_workspace_loading() {
    let app = tauri::test::mock_app();
    let result = launch_item_by_id(app.handle(), "startup-item");
    assert_eq!(result.unwrap_err(), "应用尚未完成初始化");
    assert!(workspace_journal::OPERATION_LOCK.lock().is_ok());
}

#[test]
fn legacy_icon_files_are_allowed_without_exposing_their_directory() {
    let root = temp("icon-scope");
    let old = root.join("旧 icons [cache]");
    let current = root.join("current");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(current.join("custom")).unwrap();
    let legacy = old.join("ToDesk.png");
    let sibling = old.join("unreferenced.png");
    let non_image = old.join("private.json");
    let local = current.join("custom").join("中文 icon.png");
    for path in [&legacy, &sibling, &local] {
        image::RgbaImage::new(1, 1).save(path).unwrap();
    }
    fs::write(&non_image, b"{}").unwrap();
    let data_path = current.join("launcher-data.json");
    let mut data = default_data();
    for path in [
        &legacy,
        Path::new("custom/中文 icon.png"),
        &non_image,
        Path::new("missing.png"),
    ] {
        let mut node = item(Path::new("unused.md"));
        node.icon_path = Some(path.to_string_lossy().into_owned());
        data.items.push(node);
    }
    let app = tauri::test::mock_app();
    let scope = app.asset_protocol_scope();
    assert!(!scope.is_allowed(&legacy));
    allow_configured_icons(app.handle(), &data, &data_path).unwrap();
    assert!(scope.is_allowed(&legacy));
    assert!(scope.is_allowed(fs::canonicalize(&legacy).unwrap()));
    assert!(scope.is_allowed(&local));
    assert!(!scope.is_allowed(&sibling));
    assert!(!scope.is_allowed(&non_image));
    assert!(!scope.is_allowed(&old));
    assert!(legacy.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn image_outside_icons_cache_is_copied_even_when_inside_the_data_directory() {
    let root = temp("store-icon");
    let source = root.join("custom").join("中文 icon.png");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    image::RgbaImage::new(1, 1).save(&source).unwrap();
    let original = fs::read(&source).unwrap();
    let data_path = root.join("launcher-data.json");
    let stored = store_icon_file(&data_path, "custom/中文 icon.png", "app-one").unwrap();
    assert_eq!(Path::new(&stored), Path::new("icons/app-one.png"));
    assert_eq!(fs::read(root.join(&stored)).unwrap(), original);
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(
        store_icon_file(&data_path, &stored, "app-one").unwrap(),
        stored
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn corrupt_data_recovers_without_truncating_original_or_valid_backup() {
    let root = temp("recovery");
    let path = root.join("launcher-data.json");
    let mut data = default_data();
    write_data(&path, &data).unwrap();
    data.categories[0].name = "changed".into();
    write_data(&path, &data).unwrap();
    fs::write(&path, b"{ broken data").unwrap();
    let recovered = read_data(&path).unwrap();
    assert_ne!(recovered.categories[0].name, "changed");
    assert_eq!(fs::read(&path).unwrap(), b"{ broken data");
    write_data(&path, &recovered).unwrap();
    assert!(fs::read_dir(&root)
        .unwrap()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().contains(".corrupt-")));
    assert!(read_data(&storage::backup_path(&path)).is_ok());
    fs::write(&path, br#"{"version":999,"unknownNewSchema":true}"#).unwrap();
    assert!(read_data(&path).unwrap_err().contains("较新版本"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn managed_resources_survive_portable_directory_relocation() {
    let root = temp("portable");
    let old = root.join("old");
    let new = root.join("中文 new home");
    let note = old.join("launcher-workspace").join("中文.md");
    fs::create_dir_all(note.parent().unwrap()).unwrap();
    fs::write(&note, "content").unwrap();
    let mut data = default_data();
    data.items.push(item(&note));
    write_data(&old.join("launcher-data.json"), &data).unwrap();
    assert!(!fs::read_to_string(old.join("launcher-data.json"))
        .unwrap()
        .contains(&old.to_string_lossy().replace('\\', "\\\\")));
    fs::rename(&old, &new).unwrap();
    let restored = read_data(&new.join("launcher-data.json")).unwrap();
    assert_eq!(
        fs::read_to_string(&restored.items[0].path).unwrap(),
        "content"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rename_journal_recovers_metadata_after_filesystem_move() {
    let root = temp("rename");
    let data_path = root.join("launcher-data.json");
    let old = root.join("launcher-workspace").join("old.md");
    let new = old.with_file_name("new.md");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "keep me").unwrap();
    let mut data = default_data();
    data.items.push(item(&old));
    write_data(&data_path, &data).unwrap();
    workspace_journal::record(&data_path, &old, &new).unwrap();
    fs::rename(old, &new).unwrap();
    assert_eq!(
        Path::new(&read_data(&data_path).unwrap().items[0].path),
        new
    );
    fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
fn shortcut_argument_edit_preserves_source_with_unicode_paths() {
    let root = temp("中文 shortcut");
    let source = root.join("原始.lnk");
    let edited = root.join("修改.lnk");
    let target = root.join("程序.exe");
    create_shortcut_native(&target.to_string_lossy(), "--original", &source).unwrap();
    edit_shortcut_native(&source, "--title=\"中文 value\"", &edited).unwrap();
    assert_eq!(
        resolve_shortcut_native(&source.to_string_lossy())
            .unwrap()
            .1,
        "--original"
    );
    assert_eq!(
        resolve_shortcut_native(&edited.to_string_lossy())
            .unwrap()
            .1,
        "--title=\"中文 value\""
    );
    fs::remove_dir_all(root).unwrap();
}
