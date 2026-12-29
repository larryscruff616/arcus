//! GitHub Releases auto-updater for Arcus v0.4.0.

use crate::models::AppUpdateInfo;
use serde::Deserialize;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/larryscruff616/arcus/releases/latest";
const ALLOWED_DOWNLOAD_PREFIXES: &[&str] = &[
    "https://github.com/larryscruff616/arcus/releases/download/",
];
const ALLOWED_REDIRECT_HOSTS: &[&str] = &[
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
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

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const MAX_UPDATER_BYTES: usize = 250 * 1024 * 1024; // 250 MB

fn select_installer_asset(assets: &[GitHubAsset]) -> Option<String> {
    // 1) Prefer NSIS *_x64-setup.exe installer first
    if let Some(nsis) = assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with("_x64-setup.exe"))
    {
        return Some(nsis.browser_download_url.clone());
    }
    // 2) Then any .exe whose name indicates an installer (setup/installer)
    if let Some(exe) = assets.iter().find(|a| {
        let lower = a.name.to_ascii_lowercase();
        lower.ends_with(".exe") && (lower.contains("setup") || lower.contains("installer"))
    }) {
        return Some(exe.browser_download_url.clone());
    }
    // 3) Fallback to .msi installer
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

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_allowed_redirect_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    ALLOWED_REDIRECT_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

fn extract_installer_filename(download_url: &str) -> String {
    let without_frag = download_url.split('#').next().unwrap_or(download_url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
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

fn validate_installer_filename(filename: &str) -> Result<(), String> {
    if filename.is_empty()
        || filename == "."
        || filename == ".."
        || filename.contains('/')
        || filename.contains('\\')
    {
        return Err(format!("Invalid installer filename: {}", filename));
    }
    let lower = filename.to_ascii_lowercase();
    if !lower.ends_with(".exe") && !lower.ends_with(".msi") {
        return Err(format!("Unsupported installer file type: {}", filename));
    }
    Ok(())
}

/// Downloads the Arcus installer to the temp directory and launches it.
pub async fn download_and_launch_update(download_url: &str) -> Result<(), String> {
    validate_download_url(download_url)?;
    let filename = extract_installer_filename(download_url);
    validate_installer_filename(&filename)?;

    #[cfg(not(target_os = "windows"))]
    {
        return Err("In-place installer execution is only supported on Windows.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::io::Write;

        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("Too many redirects while downloading update");
            }
            if !is_allowed_redirect_url(attempt.url()) {
                let msg = format!(
                    "Refusing redirect to untrusted update URL: {}",
                    attempt.url()
                );
                return attempt.error(msg);
            }
            attempt.follow()
        });

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .user_agent("Arcus-Launcher")
            .redirect(redirect_policy)
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

        let mut resp = client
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

        if let Some(len) = resp.content_length() {
            if len > MAX_UPDATER_BYTES as u64 {
                return Err(format!(
                    "Update installer exceeds maximum allowed size of {} MB.",
                    MAX_UPDATER_BYTES / (1024 * 1024)
                ));
            }
        }

        let unique_name = format!("{}-{}", uuid::Uuid::new_v4(), filename);
        let dest_path = std::env::temp_dir().join(&unique_name);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest_path)
            .map_err(|e| format!("Failed to create temp file for update installer: {}", e))?;

        let mut total_bytes: usize = 0;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    total_bytes = total_bytes.saturating_add(chunk.len());
                    if total_bytes > MAX_UPDATER_BYTES {
                        drop(file);
                        let _ = std::fs::remove_file(&dest_path);
                        return Err(format!(
                            "Update installer exceeds maximum allowed size of {} MB.",
                            MAX_UPDATER_BYTES / (1024 * 1024)
                        ));
                    }
                    if let Err(e) = file.write_all(&chunk) {
                        drop(file);
                        let _ = std::fs::remove_file(&dest_path);
                        return Err(format!("Failed to write update installer bytes: {}", e));
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    drop(file);
                    let _ = std::fs::remove_file(&dest_path);
                    return Err(format!("Failed to read update installer bytes: {}", e));
                }
            }
        }
        if let Err(e) = file.flush() {
            drop(file);
            let _ = std::fs::remove_file(&dest_path);
            return Err(format!("Failed to flush update installer file: {}", e));
        }
        drop(file);

        if total_bytes == 0 {
            let _ = std::fs::remove_file(&dest_path);
            return Err("Downloaded update installer is empty.".to_string());
        }

        let lower = filename.to_ascii_lowercase();
        if lower.ends_with(".exe") {
            std::process::Command::new(&dest_path)
                .args(["/P", "/UPDATE", "/R"])
                .spawn()
                .map_err(|e| format!("Failed to launch NSIS installer: {}", e))?;
        } else if lower.ends_with(".msi") {
            let path_str = dest_path.to_string_lossy().to_string();
            std::process::Command::new("msiexec")
                .args(["/i", &path_str, "/passive"])
                .spawn()
                .map_err(|e| format!("Failed to launch MSI installer: {}", e))?;
        } else {
            let _ = std::fs::remove_file(&dest_path);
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
        .is_err());
        assert!(validate_download_url(
            "https://github.com/larryscruff616/arcus/archive/refs/heads/main.zip"
        )
        .is_err());
        assert!(validate_download_url("https://evil.example.com/setup.exe").is_err());
    }

    #[test]
    fn validates_redirect_hosts_and_https_only() {
        assert!(is_allowed_redirect_url(
            &reqwest::Url::parse("https://github.com/larryscruff616/arcus/releases/download/v1.0.0/setup.exe").unwrap()
        ));
        assert!(is_allowed_redirect_url(
            &reqwest::Url::parse("https://release-assets.githubusercontent.com/foo/bar.exe").unwrap()
        ));
        assert!(is_allowed_redirect_url(
            &reqwest::Url::parse("https://objects.githubusercontent.com/foo/bar.exe").unwrap()
        ));
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("http://objects.githubusercontent.com/foo/bar.exe").unwrap()
        ));
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("https://evil.example.com/foo/bar.exe").unwrap()
        ));
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("https://user@github.com/foo/bar.exe").unwrap()
        ));
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("https://user:pass@objects.githubusercontent.com/foo/bar.exe").unwrap()
        ));
    }

    #[test]
    fn strips_fragment_and_query_from_installer_filename() {
        assert_eq!(
            extract_installer_filename(
                "https://github.com/larryscruff616/arcus/releases/download/v1.0.0/Arcus_1.0.0_x64-setup.exe?token=abc#section"
            ),
            "Arcus_1.0.0_x64-setup.exe"
        );
        assert_eq!(
            extract_installer_filename(
                "https://github.com/larryscruff616/arcus/releases/download/v1.0.0/Arcus_1.0.0_x64-setup.exe#frag"
            ),
            "Arcus_1.0.0_x64-setup.exe"
        );
    }

    #[test]
    fn validates_installer_filenames() {
        assert!(validate_installer_filename("Arcus_0.14.1_x64-setup.exe").is_ok());
        assert!(validate_installer_filename("Arcus_0.14.1_x64_en-US.MSI").is_ok());
        assert!(validate_installer_filename("payload.bat").is_err());
        assert!(validate_installer_filename("../setup.exe").is_err());
        assert!(validate_installer_filename("dir\\setup.exe").is_err());
        assert!(validate_installer_filename(".").is_err());
        assert!(validate_installer_filename("..").is_err());
        assert!(validate_installer_filename("").is_err());
    }

    #[test]
    fn prefers_nsis_setup_exe_then_installer_exe_then_msi() {
        let assets = vec![
            GitHubAsset {
                name: "Arcus_0.4.0_x64_en-US.msi".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/msi".to_string(),
            },
            GitHubAsset {
                name: "Arcus_0.4.0_portable.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/other-exe".to_string(),
            },
            GitHubAsset {
                name: "Arcus_0.4.0_x64-setup.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/nsis-exe".to_string(),
            },
        ];
        assert_eq!(
            select_installer_asset(&assets).as_deref(),
            Some("https://github.com/larryscruff616/arcus/nsis-exe")
        );

        let installer_exe_and_msi = vec![
            GitHubAsset {
                name: "Arcus_0.4.0_x64_en-US.msi".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/msi".to_string(),
            },
            GitHubAsset {
                name: "Arcus_0.4.0_Installer.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/installer-exe".to_string(),
            },
        ];
        assert_eq!(
            select_installer_asset(&installer_exe_and_msi).as_deref(),
            Some("https://github.com/larryscruff616/arcus/installer-exe")
        );

        // Portable/unrelated .exe must not be selected over .msi for NSIS /P /UPDATE /R.
        let portable_and_msi = vec![
            GitHubAsset {
                name: "Arcus_0.4.0_x64_en-US.msi".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/msi".to_string(),
            },
            GitHubAsset {
                name: "Arcus_0.4.0_portable.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/portable-exe".to_string(),
            },
        ];
        assert_eq!(
            select_installer_asset(&portable_and_msi).as_deref(),
            Some("https://github.com/larryscruff616/arcus/msi")
        );

        let portable_only = vec![GitHubAsset {
            name: "Arcus_0.4.0_portable.exe".to_string(),
            browser_download_url: "https://github.com/larryscruff616/arcus/portable-exe".to_string(),
        }];
        assert_eq!(select_installer_asset(&portable_only), None);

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
