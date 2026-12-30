use crate::models::EmulatorUpdateInfo;
use regex::Regex;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    assets: Option<Vec<GithubAsset>>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: Option<String>,
    browser_download_url: Option<String>,
}

pub(super) fn is_valid_github_repo(repo: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?/[A-Za-z0-9._-]+$").unwrap()
    });
    re.is_match(repo) && !repo.contains("..")
}

/// Checks GitHub Releases API for the latest version of `update_repo`.
pub async fn check_emulator_update(
    update_repo: &str,
    installed_version: Option<&str>,
) -> Result<EmulatorUpdateInfo, String> {
    let repo = update_repo.trim().trim_matches('/');
    if !is_valid_github_repo(repo) {
        return Err(format!("Invalid GitHub repository '{update_repo}'"));
    }

    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Arcus-Launcher/0.1")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("GitHub release check failed for '{repo}': {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub API returned HTTP {} for '{repo}'",
            resp.status()
        ));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GitHub release JSON: {e}"))?;

    let latest_version = release.tag_name.map(|t| t.trim().to_string());
    let update_available = is_update_available(installed_version, latest_version.as_deref());

    let download_url = release
        .assets
        .as_deref()
        .and_then(|assets| {
            assets.iter().find(|a| {
                a.name
                    .as_deref()
                    .is_some_and(is_windows_release_asset)
            })
        })
        .and_then(|a| a.browser_download_url.clone())
        .or(release.html_url);

    Ok(EmulatorUpdateInfo {
        update_repo: repo.to_string(),
        installed_version: installed_version.map(String::from),
        latest_version,
        update_available,
        download_url,
        release_notes: release.body,
    })
}

pub(super) fn is_windows_release_asset(asset_name: &str) -> bool {
    let name = asset_name.trim().to_ascii_lowercase();
    let has_ext = name.ends_with(".zip") || name.ends_with(".7z") || name.ends_with(".exe");
    if !has_ext {
        return false;
    }
    const EXCLUDED: &[&str] = &[
        "linux",
        "macos",
        "osx",
        "darwin",
        "appimage",
        "flatpak",
        "android",
        "freebsd",
    ];
    if EXCLUDED.iter().any(|bad| name.contains(bad)) {
        return false;
    }
    name.contains("win")
        || name.contains("windows")
        || name.contains("mingw")
        || name.contains("msvc")
        || name.ends_with(".exe")
}

fn normalize_version(v: &str) -> String {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .to_ascii_lowercase()
}

pub(super) fn parse_version_tuple(v: &str) -> Option<Vec<u64>> {
    let norm = normalize_version(v);
    if norm.is_empty() {
        return None;
    }
    let core = norm
        .split(['-', '+', ' '])
        .next()
        .unwrap_or(&norm);
    let mut parts: Vec<u64> = Vec::new();
    for seg in core.split('.') {
        if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(seg.parse::<u64>().ok()?);
    }
    if parts.is_empty() {
        return None;
    }
    while parts.len() > 1 && parts.last() == Some(&0) {
        parts.pop();
    }
    Some(parts)
}

pub(super) fn is_update_available(installed: Option<&str>, latest: Option<&str>) -> bool {
    match (installed, latest) {
        (Some(cur), Some(lat)) if !cur.trim().is_empty() => {
            match (parse_version_tuple(cur), parse_version_tuple(lat)) {
                (Some(cur_t), Some(lat_t)) => lat_t > cur_t,
                _ => normalize_version(cur) != normalize_version(lat),
            }
        }
        (None, Some(_)) => true,
        _ => false,
    }
}
