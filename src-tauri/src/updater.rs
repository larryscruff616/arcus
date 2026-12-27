//! GitHub Releases auto-updater for Arcus v0.4.0.

use crate::models::AppUpdateInfo;
use serde::Deserialize;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/larryscruff616/arcus/releases/latest";
const ALLOWED_DOWNLOAD_PREFIXES: &[&str] = &[
    "https://github.com/larryscruff616/arcus/",
    "https://objects.githubusercontent.com/",
];

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

fn parse_semver_triplet(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_prefix = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    // Strip optional pre-release or build metadata suffix
    let core = without_prefix
        .split(['-', '+'])
        .next()
        .unwrap_or(without_prefix);
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let major = parts[0].parse::<u64>().ok()?;
    let minor = parts[1].parse::<u64>().ok()?;
    let patch = parts[2].parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` if `latest` is strictly newer than `current` (comparing major/minor/patch numerically).
/// Leading `v`/`V` prefixes are stripped. Returns `false` for invalid version strings.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let (Some(curr), Some(lat)) = (parse_semver_triplet(current), parse_semver_triplet(latest))
    else {
        return false;
    };
    lat > curr
}

fn select_installer_asset(assets: &[GitHubAsset]) -> Option<String> {
    // Prefer NSIS *_x64-setup.exe installer first
    if let Some(exe) = assets.iter().find(|a| {
        let lower = a.name.to_ascii_lowercase();
        lower.ends_with("_x64-setup.exe") || lower.ends_with(".exe")
    }) {
        return Some(exe.browser_download_url.clone());
    }
    // Fallback to .msi installer
    assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".msi"))
        .map(|a| a.browser_download_url.clone())
}

/// Checks GitHub Releases for a newer Arcus version.
pub async fn check_app_update(current_version: &str) -> Result<AppUpdateInfo, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Arcus-Launcher")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

    let resp = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .send()
        .await
        .map_err(|e| format!("Failed to check for updates: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub Releases API returned HTTP {}", resp.status()));
    }

    let release: GitHubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GitHub release response: {}", e))?;

    let update_available = is_newer_version(current_version, &release.tag_name);
    let installer_download_url = select_installer_asset(&release.assets);

    Ok(AppUpdateInfo {
        current_version: current_version.to_string(),
        latest_version: Some(release.tag_name),
        update_available,
        release_url: Some(release.html_url),
        installer_download_url,
        release_notes: release.body,
    })
}

fn validate_download_url(download_url: &str) -> Result<(), String> {
    if ALLOWED_DOWNLOAD_PREFIXES
        .iter()
        .any(|prefix| download_url.starts_with(prefix))
    {
        Ok(())
    } else {
        Err(format!(
            "Refusing to download update from untrusted URL: {}",
            download_url
        ))
    }
}

fn extract_installer_filename(download_url: &str) -> String {
    let without_query = download_url.split('?').next().unwrap_or(download_url);
    let candidate = without_query
        .rsplit('/')
        .next()
        .unwrap_or("arcus-update-setup.exe");
    let sanitized: String = candidate
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    if sanitized.is_empty() {
        "arcus-update-setup.exe".to_string()
    } else {
        sanitized
    }
}

/// Downloads the Arcus installer to the temp directory and launches it.
pub async fn download_and_launch_update(download_url: &str) -> Result<(), String> {
    validate_download_url(download_url)?;

    #[cfg(not(target_os = "windows"))]
    {
        let _ = extract_installer_filename(download_url);
        return Err("In-place installer execution is only supported on Windows.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .user_agent("Arcus-Launcher")
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

        let resp = client
            .get(download_url)
            .send()
            .await
            .map_err(|e| format!("Failed to download update installer: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!(
                "Update download failed with HTTP {}",
                resp.status()
            ));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed to read update installer bytes: {}", e))?;

        if bytes.is_empty() {
            return Err("Downloaded update installer is empty.".to_string());
        }

        let filename = extract_installer_filename(download_url);
        let dest_path = std::env::temp_dir().join(&filename);
        std::fs::write(&dest_path, &bytes)
            .map_err(|e| format!("Failed to save update installer to temp dir: {}", e))?;

        let lower = filename.to_ascii_lowercase();
        if lower.ends_with(".exe") {
            std::process::Command::new(&dest_path)
                .args(["/P", "/UPDATE"])
                .spawn()
                .map_err(|e| format!("Failed to launch NSIS installer: {}", e))?;
        } else if lower.ends_with(".msi") {
            let path_str = dest_path.to_string_lossy().to_string();
            std::process::Command::new("msiexec")
                .args(["/i", &path_str, "/passive"])
                .spawn()
                .map_err(|e| format!("Failed to launch MSI installer: {}", e))?;
        } else {
            return Err(format!("Unsupported installer file type: {}", filename));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_correctly() {
        assert!(is_newer_version("0.3.0", "v0.4.0"));
        assert!(!is_newer_version("0.4.0", "v0.4.0"));
        assert!(!is_newer_version("0.10.0", "0.9.9"));
        assert!(is_newer_version("0.9.9", "0.10.0"));
        assert!(!is_newer_version("0.4.0", "invalid"));
        assert!(!is_newer_version("bad", "v0.5.0"));
        assert!(!is_newer_version("0.4.0", "v0.4"));
    }

    #[test]
    fn validates_allowed_download_urls() {
        assert!(validate_download_url(
            "https://github.com/larryscruff616/arcus/releases/download/v0.4.0/Arcus_0.4.0_x64-setup.exe"
        )
        .is_ok());
        assert!(validate_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset-123/setup.exe"
        )
        .is_ok());
        assert!(validate_download_url("https://evil.example.com/setup.exe").is_err());
    }

    #[test]
    fn prefers_nsis_setup_exe_then_msi() {
        let assets = vec![
            GitHubAsset {
                name: "Arcus_0.4.0_x64_en-US.msi".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/msi".to_string(),
            },
            GitHubAsset {
                name: "Arcus_0.4.0_x64-setup.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/exe".to_string(),
            },
        ];
        assert_eq!(
            select_installer_asset(&assets).as_deref(),
            Some("https://github.com/larryscruff616/arcus/exe")
        );

        let msi_only = vec![GitHubAsset {
            name: "Arcus_0.4.0_x64_en-US.msi".to_string(),
            browser_download_url: "https://github.com/larryscruff616/arcus/msi".to_string(),
        }];
        assert_eq!(
            select_installer_asset(&msi_only).as_deref(),
            Some("https://github.com/larryscruff616/arcus/msi")
        );
    }
}
