//! GitHub Releases auto-updater for Arcus v0.4.0.

use crate::models::AppUpdateInfo;
use serde::Deserialize;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/larryscruff616/arcus/releases/latest";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const GITHUB_RELEASE_BY_TAG_PREFIX: &str =
    "https://api.github.com/repos/larryscruff616/arcus/releases/tags/";
const ALLOWED_DOWNLOAD_PATH_PREFIX: &str = "/larryscruff616/arcus/releases/download/";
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
    #[serde(default)]
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer<'a> {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<Vec<&'a str>>,
}

fn is_numeric_ident(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn cmp_numeric_ident(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<u128>(), b.parse::<u128>()) {
        (Ok(av), Ok(bv)) => av.cmp(&bv),
        _ => {
            let a_trim = a.trim_start_matches('0');
            let b_trim = b.trim_start_matches('0');
            a_trim.len().cmp(&b_trim.len()).then_with(|| a_trim.cmp(b_trim))
        }
    }
}

fn cmp_prerelease_ident(a: &str, b: &str) -> std::cmp::Ordering {
    match (is_numeric_ident(a), is_numeric_ident(b)) {
        (true, true) => cmp_numeric_ident(a, b),
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

impl Ord for SemVer<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let core_ord = (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core_ord != std::cmp::Ordering::Equal {
            return core_ord;
        }
        match (&self.prerelease, &other.prerelease) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(a), Some(b)) => {
                for (ia, ib) in a.iter().zip(b.iter()) {
                    let ord = cmp_prerelease_ident(ia, ib);
                    if ord != std::cmp::Ordering::Equal {
                        return ord;
                    }
                }
                a.len().cmp(&b.len())
            }
        }
    }
}

impl PartialOrd for SemVer<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver(raw: &str) -> Option<SemVer<'_>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_prefix = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    // Ignore build metadata suffix per SemVer 2.0.0.
    let without_build = without_prefix
        .split_once('+')
        .map(|(head, _)| head)
        .unwrap_or(without_prefix);
    let (core, prerelease) = match without_build.split_once('-') {
        Some((c, pre)) => {
            if pre.is_empty() {
                return None;
            }
            let idents: Vec<&str> = pre.split('.').collect();
            if idents.iter().any(|id| {
                id.is_empty()
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }) {
                return None;
            }
            (c, Some(idents))
        }
        None => (without_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let major = parts[0].parse::<u64>().ok()?;
    let minor = parts[1].parse::<u64>().ok()?;
    let patch = parts[2].parse::<u64>().ok()?;
    Some(SemVer {
        major,
        minor,
        patch,
        prerelease,
    })
}

/// Returns `true` if `latest` is strictly newer than `current` per SemVer 2.0.0
/// (comparing major/minor/patch numerically, then pre-release identifiers; ignoring `+build`).
/// Leading `v`/`V` prefixes are stripped. Returns `false` for invalid version strings.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let (Some(curr), Some(lat)) = (parse_semver(current), parse_semver(latest)) else {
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

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn has_dot_segments(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|seg| matches!(seg, "." | ".."))
}

fn raw_url_path(url: &str) -> &str {
    let after_scheme = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    let before_suffix = after_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(after_scheme);
    match before_suffix.find('/') {
        Some(idx) => &before_suffix[idx..],
        None => "",
    }
}

fn validate_download_url(download_url: &str) -> Result<(), String> {
    let raw_path = raw_url_path(download_url);
    let decoded_raw_path = percent_decode_path(raw_path);
    if has_dot_segments(raw_path) || has_dot_segments(&decoded_raw_path) {
        return Err(format!(
            "Refusing to download update with dot segments in path: {}",
            download_url
        ));
    }

    let parsed = reqwest::Url::parse(download_url)
        .map_err(|e| format!("Invalid update download URL '{}': {}", download_url, e))?;

    if parsed.scheme() != "https" {
        return Err(format!(
            "Refusing to download update over non-HTTPS URL: {}",
            download_url
        ));
    }
    if parsed.host_str() != Some("github.com") {
        return Err(format!(
            "Refusing to download update from untrusted host: {}",
            download_url
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!(
            "Refusing to download update from URL with embedded credentials: {}",
            download_url
        ));
    }
    let path = parsed.path();
    let decoded_path = percent_decode_path(path);
    if !path.starts_with(ALLOWED_DOWNLOAD_PATH_PREFIX)
        || has_dot_segments(path)
        || has_dot_segments(&decoded_path)
    {
        return Err(format!(
            "Refusing to download update from untrusted URL: {}",
            download_url
        ));
    }
    Ok(())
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

// ---------------------------------------------------------------------------
// Pure-Rust FIPS 180-4 SHA-256 & release checksum verification (SEC-02)
// ---------------------------------------------------------------------------

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_len: u64,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buffer: [0u8; 64],
            buffer_len: 0,
            total_len: 0,
        }
    }

    fn compress_block(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            let j = i * 4;
            w[i] = u32::from_be_bytes([block[j], block[j + 1], block[j + 2], block[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buffer_len > 0 {
            let needed = 64 - self.buffer_len;
            if data.len() < needed {
                self.buffer[self.buffer_len..self.buffer_len + data.len()].copy_from_slice(data);
                self.buffer_len += data.len();
                return;
            }
            self.buffer[self.buffer_len..64].copy_from_slice(&data[..needed]);
            Self::compress_block(&mut self.state, &self.buffer);
            self.buffer_len = 0;
            data = &data[needed..];
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress_block(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buffer[self.buffer_len] = 0x80;
        self.buffer_len += 1;
        if self.buffer_len > 56 {
            self.buffer[self.buffer_len..64].fill(0);
            Self::compress_block(&mut self.state, &self.buffer);
            self.buffer_len = 0;
        }
        self.buffer[self.buffer_len..56].fill(0);
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        Self::compress_block(&mut self.state, &self.buffer);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn finalize_hex(self) -> String {
        let digest = self.finalize();
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(64);
        for b in digest {
            s.push(HEX[(b >> 4) as usize] as char);
            s.push(HEX[(b & 0x0f) as usize] as char);
        }
        s
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_valid_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 128
        && tag != "."
        && tag != ".."
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn extract_release_tag(download_url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(download_url).ok()?;
    let rest = parsed.path().strip_prefix(ALLOWED_DOWNLOAD_PATH_PREFIX)?;
    let (tag, filename_part) = rest.split_once('/')?;
    if filename_part.is_empty() || !is_valid_release_tag(tag) {
        return None;
    }
    Some(tag.to_string())
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_sha256_hex(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_asset_digest_sha256(digest: &str) -> Option<String> {
    let trimmed = digest.trim();
    if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("sha256:") {
        parse_sha256_hex(&trimmed[7..])
    } else {
        None
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_sha256sums_for_file(contents: &str, filename: &str) -> Option<String> {
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash_raw = parts.next()?;
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let Some(hash) = parse_sha256_hex(hash_raw) else {
            continue;
        };
        let cleaned_name = name_raw.strip_prefix('*').unwrap_or(name_raw);
        let base_name = cleaned_name.rsplit(['/', '\\']).next().unwrap_or(cleaned_name);
        if cleaned_name.eq_ignore_ascii_case(filename) || base_name.eq_ignore_ascii_case(filename) {
            return Some(hash);
        }
    }
    None
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn resolve_expected_sha256_from_sources(
    asset_digest: Option<&str>,
    sums_text: Option<&str>,
    filename: &str,
) -> Result<String, String> {
    let from_digest = asset_digest.and_then(parse_asset_digest_sha256);
    let from_sums = sums_text.and_then(|text| parse_sha256sums_for_file(text, filename));
    match (from_digest, from_sums) {
        (Some(d), Some(s)) => {
            if d == s {
                Ok(d)
            } else {
                Err(format!(
                    "Conflicting SHA-256 checksums for '{filename}' (release asset digest does not match SHA256SUMS.txt)."
                ))
            }
        }
        (Some(d), None) => Ok(d),
        (None, Some(s)) => Ok(s),
        (None, None) => Err(format!(
            "No SHA-256 checksum found for update installer '{filename}'."
        )),
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn verify_sha256_digest(actual_hex: &str, expected_hex: &str) -> Result<(), String> {
    let a = actual_hex.trim().to_ascii_lowercase();
    let b = expected_hex.trim().to_ascii_lowercase();
    let matches = a.len() == 64
        && b.len() == 64
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0;
    if matches {
        Ok(())
    } else {
        Err(format!(
            "Update installer SHA-256 checksum mismatch (expected {b}, got {a})."
        ))
    }
}

#[cfg(target_os = "windows")]
async fn fetch_expected_installer_sha256(
    client: &reqwest::Client,
    download_url: &str,
    filename: &str,
) -> Result<String, String> {
    let tag = extract_release_tag(download_url)
        .ok_or_else(|| "Could not determine valid release tag from update URL.".to_string())?;
    let release_api_url = format!("{GITHUB_RELEASE_BY_TAG_PREFIX}{tag}");
    let api_redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many redirects while fetching release metadata");
        }
        let allowed = attempt.url().scheme() == "https"
            && attempt.url().host_str().is_some_and(|h| {
                let lower = h.to_ascii_lowercase();
                lower == "api.github.com" || is_allowed_redirect_url(attempt.url())
            });
        if !allowed {
            return attempt.error("Refusing redirect to untrusted GitHub API URL");
        }
        attempt.follow()
    });
    let api_client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("Arcus-Launcher")
        .redirect(api_redirect_policy)
        .build()
        .map_err(|e| format!("Failed to build GitHub API client: {}", e))?;
    let resp = api_client
        .get(&release_api_url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch release checksums: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!(
            "GitHub Releases tag API returned HTTP {} while verifying update checksum.",
            resp.status()
        ));
    }
    let release: GitHubRelease =
        crate::artwork::read_response_json_limited(resp, 2 * 1024 * 1024).await?;

    let asset_digest = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(filename))
        .and_then(|a| a.digest.as_deref());

    let sums_text = if let Some(sums_asset) = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
    {
        validate_download_url(&sums_asset.browser_download_url)?;
        let sums_resp = client
            .get(&sums_asset.browser_download_url)
            .send()
            .await
            .map_err(|e| format!("Failed to download SHA256SUMS.txt: {}", e.without_url()))?;
        if !sums_resp.status().is_success() {
            return Err(format!(
                "SHA256SUMS.txt download failed with HTTP {}",
                sums_resp.status()
            ));
        }
        Some(crate::artwork::read_response_text_limited(sums_resp, 256 * 1024).await?)
    } else {
        None
    };

    resolve_expected_sha256_from_sources(asset_digest, sums_text.as_deref(), filename)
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

        let mut hasher = Sha256::new();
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
                    hasher.update(&chunk);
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

        let actual_sha256 = hasher.finalize_hex();
        let expected_sha256 = match fetch_expected_installer_sha256(&client, download_url, &filename).await {
            Ok(hash) => hash,
            Err(e) => {
                let _ = std::fs::remove_file(&dest_path);
                return Err(e);
            }
        };
        if let Err(e) = verify_sha256_digest(&actual_sha256, &expected_sha256) {
            let _ = std::fs::remove_file(&dest_path);
            return Err(e);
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

        // SEC-06: SemVer 2.0.0 pre-release ordering and +build metadata ignored
        assert!(is_newer_version("1.0.0-alpha", "1.0.0-alpha.1"));
        assert!(is_newer_version("1.0.0-alpha.1", "1.0.0-alpha.beta"));
        assert!(is_newer_version("1.0.0-alpha.2", "1.0.0-alpha.10"));
        assert!(!is_newer_version("1.0.0-alpha.10", "1.0.0-alpha.2"));
        assert!(is_newer_version("1.0.0-beta.2", "1.0.0-beta.11"));
        assert!(is_newer_version("1.0.0-beta.11", "1.0.0-rc.1"));
        assert!(is_newer_version("1.0.0-rc.1", "1.0.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0-rc.1"));
        assert!(!is_newer_version("1.0.0+build.1", "1.0.0+build.2"));
        assert!(is_newer_version("1.0.0-alpha+001", "1.0.0-alpha.1+002"));
        assert!(!is_newer_version("1.0.0-", "1.0.0"));
        assert!(!is_newer_version("1.0.0-alpha..1", "1.0.0"));
        // Numeric < alphanumeric identifier per SemVer 2.0.0
        assert!(is_newer_version("1.0.0-1", "1.0.0-alpha"));
        assert!(!is_newer_version("1.0.0-alpha", "1.0.0-1"));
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

        // SEC-02: reject non-HTTPS, credentials, and raw/encoded dot segments
        assert!(validate_download_url(
            "http://github.com/larryscruff616/arcus/releases/download/v0.4.0/setup.exe"
        )
        .is_err());
        assert!(validate_download_url(
            "https://user:pass@github.com/larryscruff616/arcus/releases/download/v0.4.0/setup.exe"
        )
        .is_err());
        assert!(validate_download_url(
            "https://user@github.com/larryscruff616/arcus/releases/download/v0.4.0/setup.exe"
        )
        .is_err());
        assert!(validate_download_url(
            "https://github.com/larryscruff616/arcus/releases/download/../archive/setup.exe"
        )
        .is_err());
        assert!(validate_download_url(
            "https://github.com/larryscruff616/arcus/releases/download/./v0.4.0/setup.exe"
        )
        .is_err());
        assert!(validate_download_url(
            "https://github.com/larryscruff616/arcus/releases/download/%2e%2e/other/setup.exe"
        )
        .is_err());
        assert!(validate_download_url(
            "https://github.com/larryscruff616/arcus/releases/download/%2E/v0.4.0/setup.exe"
        )
        .is_err());
        assert!(validate_download_url(
            "https://github.com/larryscruff616/arcus/releases/download/v0.4.0%2f..%2fsetup.exe"
        )
        .is_err());
        assert!(validate_download_url("not-a-valid-url").is_err());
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
                digest: None,
            },
            GitHubAsset {
                name: "Arcus_0.4.0_portable.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/other-exe".to_string(),
                digest: None,
            },
            GitHubAsset {
                name: "Arcus_0.4.0_x64-setup.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/nsis-exe".to_string(),
                digest: None,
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
                digest: None,
            },
            GitHubAsset {
                name: "Arcus_0.4.0_Installer.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/installer-exe".to_string(),
                digest: None,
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
                digest: None,
            },
            GitHubAsset {
                name: "Arcus_0.4.0_portable.exe".to_string(),
                browser_download_url: "https://github.com/larryscruff616/arcus/portable-exe".to_string(),
                digest: None,
            },
        ];
        assert_eq!(
            select_installer_asset(&portable_and_msi).as_deref(),
            Some("https://github.com/larryscruff616/arcus/msi")
        );

        let portable_only = vec![GitHubAsset {
            name: "Arcus_0.4.0_portable.exe".to_string(),
            browser_download_url: "https://github.com/larryscruff616/arcus/portable-exe".to_string(),
            digest: None,
        }];
        assert_eq!(select_installer_asset(&portable_only), None);

        let msi_only = vec![GitHubAsset {
            name: "Arcus_0.4.0_x64_en-US.msi".to_string(),
            browser_download_url: "https://github.com/larryscruff616/arcus/msi".to_string(),
            digest: None,
        }];
        assert_eq!(
            select_installer_asset(&msi_only).as_deref(),
            Some("https://github.com/larryscruff616/arcus/msi")
        );
    }

    #[test]
    fn computes_fips_180_4_sha256_vectors() {
        let mut h_empty = Sha256::new();
        h_empty.update(b"");
        assert_eq!(
            h_empty.finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut h_abc = Sha256::new();
        h_abc.update(b"abc");
        assert_eq!(
            h_abc.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let multi = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        let mut h_multi = Sha256::new();
        h_multi.update(&multi[..17]);
        h_multi.update(&multi[17..]);
        assert_eq!(
            h_multi.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn extracts_and_validates_release_tags() {
        assert_eq!(
            extract_release_tag(
                "https://github.com/larryscruff616/arcus/releases/download/v0.14.5/Arcus_0.14.5_x64-setup.exe"
            )
            .as_deref(),
            Some("v0.14.5")
        );
        assert_eq!(
            extract_release_tag(
                "https://github.com/larryscruff616/arcus/releases/download/v0.14.5-rc.1+build/Arcus.msi"
            )
            .as_deref(),
            Some("v0.14.5-rc.1+build")
        );
        assert_eq!(
            extract_release_tag(
                "https://github.com/larryscruff616/arcus/releases/download/../evil.exe"
            ),
            None
        );
        assert_eq!(
            extract_release_tag(
                "https://github.com/larryscruff616/arcus/releases/download/bad$tag/Arcus.exe"
            ),
            None
        );
    }

    #[test]
    fn parses_sha256sums_and_rejects_mismatches() {
        let hash_exe = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let hash_other = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let sums = format!(
            "# comment\n{hash_other}  Arcus_0.14.5_x64_en-US.msi\n{}  *nsis/Arcus_0.14.5_x64-setup.exe\n",
            hash_exe.to_ascii_uppercase()
        );
        assert_eq!(
            parse_sha256sums_for_file(&sums, "Arcus_0.14.5_x64-setup.exe").as_deref(),
            Some(hash_exe)
        );
        assert_eq!(
            parse_sha256sums_for_file(&sums, "Arcus_0.14.5_x64_en-US.msi").as_deref(),
            Some(hash_other)
        );
        assert_eq!(parse_sha256sums_for_file(&sums, "missing.exe"), None);

        let digest_ok = format!("sha256:{hash_exe}");
        let digest_bad = format!("sha256:{hash_other}");
        assert_eq!(
            resolve_expected_sha256_from_sources(
                Some(&digest_ok),
                Some(&sums),
                "Arcus_0.14.5_x64-setup.exe"
            )
            .as_deref(),
            Ok(hash_exe)
        );
        assert!(resolve_expected_sha256_from_sources(
            Some(&digest_bad),
            Some(&sums),
            "Arcus_0.14.5_x64-setup.exe"
        )
        .is_err());
        assert!(
            resolve_expected_sha256_from_sources(None, None, "Arcus_0.14.5_x64-setup.exe").is_err()
        );

        assert!(verify_sha256_digest(hash_exe, &hash_exe.to_ascii_uppercase()).is_ok());
        assert!(verify_sha256_digest(hash_exe, hash_other).is_err());
        assert!(verify_sha256_digest("short", hash_exe).is_err());
    }
}
