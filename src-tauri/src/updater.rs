//! Release discovery. Unsigned releases are installed manually from the release page.
//! Do not execute an unverified binary or overwrite the running application.
use crate::{GiteeRelease, UpdateInfo, GITEE_LATEST_RELEASE_URL};
use std::{io::Read, time::Duration};

pub(super) fn current_version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("valid package version")
}
pub(super) fn release_version(release: &GiteeRelease) -> Result<semver::Version, String> {
    semver::Version::parse(release.tag_name.trim_start_matches(['v', 'V']))
        .map_err(|e| e.to_string())
}
fn latest_release() -> Result<GiteeRelease, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("QuickLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(GITEE_LATEST_RELEASE_URL)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("无法检查更新：{e}"))?;
    let mut bytes = Vec::new();
    response
        .take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1_048_576 {
        return Err("更新信息过大".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    crate::jobs::run(|| {
        let release = latest_release()?;
        let version = release_version(&release)?;
        if release.prerelease || !version.pre.is_empty() || version <= current_version() {
            return Ok(None);
        }
        Ok(Some(UpdateInfo {
            version: version.to_string(),
            notes: release.body,
        }))
    })
    .await
}
#[tauri::command]
pub async fn install_update(version: String) -> Result<(), String> {
    crate::jobs::run(move || {
        let requested =
            semver::Version::parse(version.trim_start_matches('v')).map_err(|e| e.to_string())?;
        let release = latest_release()?;
        if release.prerelease
            || release_version(&release)? != requested
            || requested <= current_version()
        {
            return Err("版本已变化，请重新检查更新".into());
        }
        crate::launch_target_native(
            "https://gitee.com/capitalist/quick_launcher/releases".into(),
            String::new(),
            crate::TargetType::Url,
            None,
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_comparison_uses_semver_and_rejects_malformed_tags() {
        let release = |tag: &str| GiteeRelease {
            tag_name: tag.into(),
            body: String::new(),
            prerelease: false,
        };
        assert!(release_version(&release("v999.0.0")).unwrap() > current_version());
        assert!(release_version(&release("../../payload")).is_err());
    }
}
