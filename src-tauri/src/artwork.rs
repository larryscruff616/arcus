//! Arcus Artwork Pipeline
//!
//! - Two-tier local WebP cache under `%LOCALAPPDATA%\Arcus\cache\artwork\`
//!   (`thumb/` 300x450 WebP + `full/` 600x900 poster / 16:9 hero / transparent logo WebP).
//! - Plex-style 2x2 collage compositor for Series, Sub-Series, and Categories.
//! - Custom artwork import from local file or HTTP/HTTPS URL (max 15 MB, decoded & re-encoded as WebP).
//! - Banner Depot manifest loader & non-blocking GitHub commit update check.

use crate::db::app_data_dir;
use crate::models::{
    ArtworkPaths, BannerManifest, BannerManifestSummary, BannerUpdateStatus, BannerVariant,
    PlatformBannerEntry,
};
use chrono::Utc;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImage, ImageDecoder, RgbaImage};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;
use uuid::Uuid;

pub const MAX_ARTWORK_BYTES: usize = 15 * 1024 * 1024; // 15 MB
pub const POSTER_FULL_W: u32 = 600;
pub const POSTER_FULL_H: u32 = 900;
pub const POSTER_THUMB_W: u32 = 300;
pub const POSTER_THUMB_H: u32 = 450;
pub const HERO_MAX_W: u32 = 1920;
pub const HERO_MAX_H: u32 = 1080;
const LOGO_BANNER_MAX_DIM: u32 = 4096;
const WEBP_MAX_DIM: u32 = 16383;
const MAX_IMAGE_DIM: u32 = 8192;
const MAX_IMAGE_ALLOC_BYTES: u64 = 64 * 1024 * 1024; // 64 MB

pub fn artwork_cache_dir() -> PathBuf {
    app_data_dir().join("cache").join("artwork")
}

pub fn ensure_cache_dirs() -> Result<(PathBuf, PathBuf), String> {
    let base = artwork_cache_dir();
    let full = base.join("full");
    let thumb = base.join("thumb");
    std::fs::create_dir_all(&full).map_err(|e| format!("Failed to create full artwork dir: {}", e))?;
    std::fs::create_dir_all(&thumb).map_err(|e| format!("Failed to create thumb artwork dir: {}", e))?;
    Ok((full, thumb))
}

fn normalize_for_webp(img: &DynamicImage) -> Cow<'_, DynamicImage> {
    let clamped: Cow<'_, DynamicImage> = if img.width() > WEBP_MAX_DIM || img.height() > WEBP_MAX_DIM {
        Cow::Owned(img.resize(WEBP_MAX_DIM, WEBP_MAX_DIM, FilterType::Lanczos3))
    } else {
        Cow::Borrowed(img)
    };
    match clamped.as_ref() {
        DynamicImage::ImageRgb8(_) | DynamicImage::ImageRgba8(_) => clamped,
        other if other.color().has_alpha() => Cow::Owned(DynamicImage::ImageRgba8(other.to_rgba8())),
        other => Cow::Owned(DynamicImage::ImageRgb8(other.to_rgb8())),
    }
}

fn encode_webp(img: &DynamicImage, path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Invalid artwork output path: {}", path.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("artwork.webp");
    let tmp_path = parent.join(format!(".{}.{}.tmp", file_name, Uuid::new_v4()));
    let webp_ready = normalize_for_webp(img);
    if let Err(e) = webp_ready.save_with_format(&tmp_path, image::ImageFormat::WebP) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to save WebP image to {}: {}", path.display(), e));
    }
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to atomically move WebP image to {}: {}",
            path.display(),
            e
        ));
    }
    Ok(())
}

/// Best-effort cleanup helper for superseded full/thumb cached WebP artwork files.
#[allow(dead_code)]
pub fn remove_artwork_pair(full_path: Option<&str>, thumb_path: Option<&str>) {
    for p in [full_path, thumb_path].into_iter().flatten() {
        if p.trim().is_empty() {
            continue;
        }
        match std::fs::remove_file(p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                eprintln!("[artwork] Failed to remove superseded artwork file '{p}': {e}");
            }
        }
    }
}

fn save_two_tier(img: DynamicImage, kind: &str, stem: &str) -> Result<ArtworkPaths, String> {
    if !matches!(kind, "poster" | "hero" | "logo" | "icon" | "banner" | "collage") {
        return Err(format!("Invalid artwork kind: {kind}"));
    }
    let (full_dir, thumb_dir) = ensure_cache_dirs()?;
    let full_path = full_dir.join(format!("{}-{}.webp", kind, stem));
    let thumb_path = thumb_dir.join(format!("{}-{}.webp", kind, stem));

    match kind {
        "poster" => {
            let full_img = if img.width() > POSTER_FULL_H || img.height() > POSTER_FULL_H {
                img.resize(POSTER_FULL_H, POSTER_FULL_H, FilterType::Lanczos3)
            } else {
                img
            };
            let thumb_img = if full_img.width() > POSTER_THUMB_H || full_img.height() > POSTER_THUMB_H {
                full_img.resize(POSTER_THUMB_H, POSTER_THUMB_H, FilterType::Lanczos3)
            } else {
                full_img.clone()
            };
            encode_webp(&full_img, &full_path)?;
            encode_webp(&thumb_img, &thumb_path)?;
        }
        "collage" => {
            let full_img = img.resize_to_fill(POSTER_FULL_W, POSTER_FULL_H, FilterType::Lanczos3);
            let thumb_img = full_img.resize_exact(POSTER_THUMB_W, POSTER_THUMB_H, FilterType::Lanczos3);
            encode_webp(&full_img, &full_path)?;
            encode_webp(&thumb_img, &thumb_path)?;
        }
        "hero" => {
            let full_img = if img.width() > HERO_MAX_W || img.height() > HERO_MAX_H {
                img.resize(HERO_MAX_W, HERO_MAX_H, FilterType::Lanczos3)
            } else {
                img
            };
            let thumb_img = full_img.resize(640, 360, FilterType::Triangle);
            encode_webp(&full_img, &full_path)?;
            encode_webp(&thumb_img, &thumb_path)?;
        }
        "icon" => {
            let full_img = img.resize(256, 256, FilterType::Lanczos3);
            let thumb_img = full_img.resize(96, 96, FilterType::Triangle);
            encode_webp(&full_img, &full_path)?;
            encode_webp(&thumb_img, &thumb_path)?;
        }
        _ => {
            // logos / banners: preserve aspect ratio and alpha channel, clamped to safe WebP bounds
            let full_img = if img.width() > LOGO_BANNER_MAX_DIM || img.height() > LOGO_BANNER_MAX_DIM {
                img.resize(LOGO_BANNER_MAX_DIM, LOGO_BANNER_MAX_DIM, FilterType::Lanczos3)
            } else {
                img
            };
            let thumb_img = full_img.resize(480, 240, FilterType::Triangle);
            encode_webp(&full_img, &full_path)?;
            encode_webp(&thumb_img, &thumb_path)?;
        }
    }

    Ok(ArtworkPaths {
        full_path: full_path.to_string_lossy().to_string(),
        thumb_path: thumb_path.to_string_lossy().to_string(),
    })
}

/// Returns `true` if the image at `path` has transparent inset corners,
/// which indicates a circular icon (e.g., GOG `sidebarIcon2x`) rather than
/// opaque rectangular box art.
pub fn is_likely_circular_icon_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() as usize > MAX_ARTWORK_BYTES {
        return false;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Ok(img) = decode_image_with_limits(&bytes) else {
        return false;
    };
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    if w < 16 || h < 16 {
        return false;
    }
    let corners = [(2, 2), (w - 3, 2), (2, h - 3), (w - 3, h - 3)];
    corners.iter().all(|&(x, y)| rgba.get_pixel(x, y)[3] < 32)
}

/// Imports artwork from a local file path, validates decoding, and caches as WebP (full + thumb).
pub fn import_artwork_from_local_file(
    source_path: &Path,
    kind: &str,
    entity_id: &str,
) -> Result<ArtworkPaths, String> {
    let meta = std::fs::metadata(source_path)
        .map_err(|e| format!("Failed to stat local image {}: {}", source_path.display(), e))?;
    if meta.len() as usize > MAX_ARTWORK_BYTES {
        return Err("Image exceeds maximum allowed size of 15 MB".to_string());
    }
    let bytes = std::fs::read(source_path)
        .map_err(|e| format!("Failed to read local image {}: {}", source_path.display(), e))?;
    if bytes.len() > MAX_ARTWORK_BYTES {
        return Err("Image exceeds maximum allowed size of 15 MB".to_string());
    }
    let img = decode_image_with_limits(&bytes)
        .map_err(|e| format!("Failed to decode image file: {}", e))?;
    let stem = format!("{}-{}", sanitize_id(entity_id), &Uuid::new_v4().to_string()[..8]);
    save_two_tier(img, kind, &stem)
}

fn decode_image_with_limits(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect image format: {}", e))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM);
    limits.max_image_height = Some(MAX_IMAGE_DIM);
    limits.max_alloc = Some(MAX_IMAGE_ALLOC_BYTES);
    reader.limits(limits);

    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Failed to initialize image decoder: {}", e))?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return Err(format!(
            "Image dimensions {}x{} exceed maximum allowed {}x{}",
            w, h, MAX_IMAGE_DIM, MAX_IMAGE_DIM
        ));
    }
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("Failed to decode image: {}", e))?;
    img.apply_orientation(orientation);
    Ok(img)
}

fn is_disallowed_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    let is_cgnat = a == 100 && (b & 0b1100_0000) == 64;
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || is_cgnat
}

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                if is_disallowed_ipv4(mapped) {
                    return true;
                }
            }
            if let Some(compat) = v6.to_ipv4() {
                if is_disallowed_ipv4(compat) {
                    return true;
                }
            }
            let seg0 = v6.segments()[0];
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local
                || is_link_local
        }
    }
}

struct SafeArtworkDnsResolver;

impl reqwest::dns::Resolve for SafeArtworkDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("Failed to resolve artwork host '{host}': {e}"),
                    ))
                })?
                .collect();
            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("Artwork host '{host}' resolved to no addresses"),
                )) as Box<dyn std::error::Error + Send + Sync>);
            }
            if let Some(blocked) = addrs.iter().find(|addr| is_disallowed_ip(addr.ip())) {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Refusing to connect to disallowed IP {} for artwork host '{host}'",
                        blocked.ip()
                    ),
                )) as Box<dyn std::error::Error + Send + Sync>);
            }
            let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

fn validate_parsed_artwork_url(parsed: &reqwest::Url) -> Result<(), String> {
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http:// and https:// artwork URLs are allowed".to_string());
    }
    let Some(host) = parsed.host_str() else {
        return Err("Artwork URL is missing a host".to_string());
    };
    let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
    if host_lower == "localhost" || host_lower.ends_with(".localhost") {
        return Err("Refusing to download artwork from localhost".to_string());
    }
    let bare_host = host_lower
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&host_lower);
    if let Ok(ip) = bare_host.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err(format!(
                "Refusing to download artwork from private or loopback IP: {ip}"
            ));
        }
    }
    Ok(())
}

fn validate_artwork_url(url: &str) -> Result<reqwest::Url, String> {
    let trimmed = url.trim();
    let scheme_lower = trimmed.to_ascii_lowercase();
    if !scheme_lower.starts_with("http://") && !scheme_lower.starts_with("https://") {
        return Err("Only http:// and https:// artwork URLs are allowed".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| format!("Invalid artwork URL: {}", e))?;
    validate_parsed_artwork_url(&parsed)?;
    Ok(parsed)
}

fn build_artwork_http_client() -> Result<reqwest::Client, String> {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many redirects while downloading artwork");
        }
        if let Err(msg) = validate_parsed_artwork_url(attempt.url()) {
            return attempt.error(msg);
        }
        attempt.follow()
    });
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(redirect_policy)
        .dns_resolver(std::sync::Arc::new(SafeArtworkDnsResolver))
        .build()
        .map_err(|e| e.to_string())
}

/// Reads an HTTP response body into memory with a strict maximum byte cap (SEC-06).
async fn read_response_bytes_limited(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(format!(
                "Response body exceeds maximum allowed size of {} bytes",
                max_bytes
            ));
        }
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed to read response body: {}", e.without_url()))?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!(
                "Response body exceeds maximum allowed size of {} bytes",
                max_bytes
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Reads an HTTP response body as UTF-8 text with a strict maximum byte cap (SEC-06).
#[allow(dead_code)]
pub(crate) async fn read_response_text_limited(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<String, String> {
    let bytes = read_response_bytes_limited(resp, max_bytes).await?;
    String::from_utf8(bytes).map_err(|e| format!("Response body is not valid UTF-8: {}", e))
}

/// Reads and deserializes a JSON HTTP response body with a strict maximum byte cap (SEC-06).
#[allow(dead_code)]
pub(crate) async fn read_response_json_limited<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    let bytes = read_response_bytes_limited(resp, max_bytes).await?;
    serde_json::from_slice(&bytes).map_err(|e| format!("Failed to parse JSON response: {}", e))
}

/// Downloads artwork from an HTTP/HTTPS URL (max 15 MB), verifies image decoding,
/// and saves to the two-tier local WebP cache.
pub async fn import_artwork_from_url(
    url: &str,
    kind: &str,
    entity_id: &str,
) -> Result<ArtworkPaths, String> {
    let parsed = validate_artwork_url(url)?;
    let client = build_artwork_http_client()?;

    let mut resp = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| format!("Failed to download artwork: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Artwork download returned HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_ARTWORK_BYTES {
            return Err("Remote image exceeds maximum allowed size of 15 MB".to_string());
        }
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed to read artwork bytes: {}", e))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_ARTWORK_BYTES {
            return Err("Remote image exceeds maximum allowed size of 15 MB".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }

    let img = decode_image_with_limits(&bytes)
        .map_err(|e| format!("Downloaded data is not a valid image: {}", e))?;
    let stem = format!("{}-{}", sanitize_id(entity_id), &Uuid::new_v4().to_string()[..8]);
    save_two_tier(img, kind, &stem)
}

/// Validates that an auto-fetched poster image is genuinely vertical box art
/// rather than a tiny or square/landscape store icon.
pub fn is_valid_vertical_poster_dimensions(width: u32, height: u32) -> bool {
    width >= 150 && height >= 200 && (width as f32 / height as f32) <= 0.92
}

/// Downloads a poster from an HTTP/HTTPS URL for automatic caching (sync / re-fetch),
/// rejecting square, landscape, or tiny icon images before saving.
pub async fn import_auto_poster_from_url(
    url: &str,
    entity_id: &str,
) -> Result<ArtworkPaths, String> {
    let parsed = validate_artwork_url(url)?;
    let client = build_artwork_http_client()?;

    let mut resp = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| format!("Failed to download poster: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Poster download returned HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_ARTWORK_BYTES {
            return Err("Remote image exceeds maximum allowed size of 15 MB".to_string());
        }
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed to read poster bytes: {}", e))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_ARTWORK_BYTES {
            return Err("Remote image exceeds maximum allowed size of 15 MB".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }

    let img = decode_image_with_limits(&bytes)
        .map_err(|e| format!("Downloaded data is not a valid image: {}", e))?;
    if !is_valid_vertical_poster_dimensions(img.width(), img.height()) {
        return Err(format!(
            "Rejected non-vertical or tiny poster image ({}x{})",
            img.width(),
            img.height()
        ));
    }
    let stem = format!("{}-{}", sanitize_id(entity_id), &Uuid::new_v4().to_string()[..8]);
    save_two_tier(img, "poster", &stem)
}

/// Plex-style 2x2 collage compositor for Series, Sub-Series, and Categories.
/// Composites up to 4 member poster image paths into a crisp 600x900 WebP (and 300x450 thumb).
pub fn composite_collage_poster(
    poster_paths: &[String],
    entity_id: &str,
) -> Result<ArtworkPaths, String> {
    let valid_imgs: Vec<DynamicImage> = poster_paths
        .iter()
        .filter_map(|p| {
            let meta = std::fs::metadata(p).ok()?;
            if meta.len() as usize > MAX_ARTWORK_BYTES {
                return None;
            }
            let bytes = std::fs::read(p).ok()?;
            decode_image_with_limits(&bytes).ok()
        })
        .take(4)
        .collect();

    if valid_imgs.is_empty() {
        return Err("No readable member posters available for collage".to_string());
    }

    let mut canvas = RgbaImage::new(POSTER_FULL_W, POSTER_FULL_H);
    // Dark obsidian background #0E1015
    for px in canvas.pixels_mut() {
        *px = image::Rgba([14, 16, 21, 255]);
    }

    match valid_imgs.len() {
        1 => {
            let tile = valid_imgs[0].resize_to_fill(POSTER_FULL_W, POSTER_FULL_H, FilterType::Lanczos3).to_rgba8();
            let _ = canvas.copy_from(&tile, 0, 0);
        }
        2 => {
            let half_w = POSTER_FULL_W / 2;
            let left = valid_imgs[0].resize_to_fill(half_w, POSTER_FULL_H, FilterType::Lanczos3).to_rgba8();
            let right = valid_imgs[1].resize_to_fill(half_w, POSTER_FULL_H, FilterType::Lanczos3).to_rgba8();
            let _ = canvas.copy_from(&left, 0, 0);
            let _ = canvas.copy_from(&right, half_w, 0);
        }
        3 => {
            let half_w = POSTER_FULL_W / 2;
            let half_h = POSTER_FULL_H / 2;
            let top = valid_imgs[0].resize_to_fill(POSTER_FULL_W, half_h, FilterType::Lanczos3).to_rgba8();
            let bl = valid_imgs[1].resize_to_fill(half_w, half_h, FilterType::Lanczos3).to_rgba8();
            let br = valid_imgs[2].resize_to_fill(half_w, half_h, FilterType::Lanczos3).to_rgba8();
            let _ = canvas.copy_from(&top, 0, 0);
            let _ = canvas.copy_from(&bl, 0, half_h);
            let _ = canvas.copy_from(&br, half_w, half_h);
        }
        _ => {
            let gap = 4u32;
            let cell_w = (POSTER_FULL_W - gap) / 2;
            let cell_h = (POSTER_FULL_H - gap) / 2;
            let positions = [
                (0, 0),
                (cell_w + gap, 0),
                (0, cell_h + gap),
                (cell_w + gap, cell_h + gap),
            ];
            for (img, (x, y)) in valid_imgs.iter().take(4).zip(positions.iter()) {
                let tile = img.resize_to_fill(cell_w, cell_h, FilterType::Lanczos3).to_rgba8();
                let _ = canvas.copy_from(&tile, *x, *y);
            }
        }
    }

    let full_img = DynamicImage::ImageRgba8(canvas);
    let stem = format!("{}-{}", sanitize_id(entity_id), &Uuid::new_v4().to_string()[..8]);
    save_two_tier(full_img, "collage", &stem)
}

fn sanitize_id(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

// ---------------------------------------------------------------------------
// Banner Depot Manifest Loader & Periodic Update Check
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawBannerVariant {
    file: String,
    label: String,
    region: String,
    #[serde(default)]
    source_path: Option<String>,
    #[serde(default)]
    artist: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawPlatformBanner {
    id: String,
    name: String,
    #[serde(default)]
    category: String,
    default_banner: String,
    #[serde(default)]
    aliases: Vec<String>,
    variants: Vec<RawBannerVariant>,
}

#[derive(Debug, Deserialize)]
struct RawBannerManifest {
    source_url: String,
    #[serde(default)]
    repo_url: String,
    repo_commit: String,
    default_region: String,
    #[serde(default)]
    format: String,
    platform_count: usize,
    banner_count: usize,
    platforms: Vec<RawPlatformBanner>,
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\`, `//?/`, `\\?\UNC\`)
/// and normalizes separators to `/` so Tauri's `convertFileSrc` works cleanly in WebView2.
pub fn normalize_asset_path(raw: &str) -> String {
    let forward = raw.replace('\\', "/");
    if let Some(rest) = forward.strip_prefix("//?/UNC/") {
        format!("//{}", rest)
    } else if let Some(rest) = forward.strip_prefix("//?/") {
        rest.to_string()
    } else {
        forward
    }
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\`, `//?/`, `\\?\UNC\`, `//?/UNC/`)
/// while keeping `\` separators so Windows shell tools (e.g. `explorer.exe /select,`) work cleanly.
#[allow(dead_code)]
pub(crate) fn normalize_windows_shell_path(raw: &str) -> String {
    let backslashes = raw.replace('/', "\\");
    if let Some(rest) = backslashes.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest)
    } else if let Some(rest) = backslashes.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        backslashes
    }
}

fn resolve_banner_path(manifest_dir: &Path, rel: &str) -> Result<String, String> {
    if rel.trim().is_empty() || rel.contains('\0') {
        return Err("Banner path cannot be empty or contain NUL bytes".to_string());
    }
    let normalized = rel.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("Banner path must be relative: {rel}"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!("Banner path must be relative: {rel}"));
    }
    let rel_path = Path::new(&normalized);
    for comp in rel_path.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Banner path escapes manifest directory: {rel}"));
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    let joined = manifest_dir.join(rel_path);
    Ok(normalize_asset_path(&joined.to_string_lossy()))
}

pub fn load_banner_manifest(manifest_path: &Path) -> Result<BannerManifest, String> {
    let raw_str = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("Failed to read banner manifest {}: {}", manifest_path.display(), e))?;
    let raw: RawBannerManifest = serde_json::from_str(&raw_str)
        .map_err(|e| format!("Failed to parse banner manifest: {}", e))?;

    let manifest_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));

    let platforms = raw
        .platforms
        .into_iter()
        .map(|p| {
            let resolved_default_path = resolve_banner_path(manifest_dir, &p.default_banner)?;
            let variants = p
                .variants
                .into_iter()
                .map(|v| {
                    let resolved_file_path = resolve_banner_path(manifest_dir, &v.file)?;
                    Ok(BannerVariant {
                        file: v.file,
                        label: v.label,
                        region: v.region,
                        source_path: v.source_path,
                        artist: v.artist,
                        resolved_file_path,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(PlatformBannerEntry {
                id: p.id,
                name: p.name,
                category: p.category,
                default_banner: p.default_banner,
                aliases: p.aliases,
                variants,
                resolved_default_path,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    Ok(BannerManifest {
        source_url: raw.source_url,
        repo_url: raw.repo_url,
        repo_commit: raw.repo_commit,
        default_region: raw.default_region,
        format: if raw.format.is_empty() {
            "webp".to_string()
        } else {
            raw.format
        },
        platform_count: raw.platform_count,
        banner_count: raw.banner_count,
        platforms,
    })
}

#[derive(Debug, Deserialize)]
struct RawBannerManifestSummary {
    source_url: String,
    repo_commit: String,
    default_region: String,
    platform_count: usize,
    banner_count: usize,
}

type BannerSummaryCacheKey = (PathBuf, Option<SystemTime>, u64);

fn banner_summary_cache() -> &'static Mutex<HashMap<BannerSummaryCacheKey, BannerManifestSummary>> {
    static CACHE: OnceLock<Mutex<HashMap<BannerSummaryCacheKey, BannerManifestSummary>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn load_banner_summary(manifest_path: &Path) -> Option<BannerManifestSummary> {
    let meta = std::fs::metadata(manifest_path).ok()?;
    let cache_key = (
        manifest_path.to_path_buf(),
        meta.modified().ok(),
        meta.len(),
    );
    if let Some(cached) = banner_summary_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&cache_key)
        .cloned()
    {
        return Some(cached);
    }

    let raw_str = std::fs::read_to_string(manifest_path).ok()?;
    let raw: RawBannerManifestSummary = serde_json::from_str(&raw_str).ok()?;
    let summary = BannerManifestSummary {
        version: raw.repo_commit.chars().take(7).collect(),
        source: raw.source_url,
        repo_commit: raw.repo_commit,
        platform_count: raw.platform_count,
        banner_count: raw.banner_count,
        default_region: raw.default_region,
    };
    banner_summary_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(cache_key, summary.clone());
    Some(summary)
}

pub async fn check_banner_depot_updates(manifest_path: &Path) -> BannerUpdateStatus {
    let current_commit = load_banner_summary(manifest_path)
        .map(|s| s.repo_commit)
        .unwrap_or_default();
    let checked_at = Utc::now().to_rfc3339();

    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Arcus-Launcher/0.2")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return BannerUpdateStatus {
                current_commit,
                latest_commit: None,
                update_available: false,
                checked_at,
                error: Some(e.to_string()),
            };
        }
    };

    let url = "https://api.github.com/repos/famicomrade/famicomrade.github.io/commits/main";
    match client.get(url).send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                let latest = json
                    .get("sha")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let update_available = match &latest {
                    Some(l) if !current_commit.is_empty() => l != &current_commit,
                    _ => false,
                };
                return BannerUpdateStatus {
                    current_commit,
                    latest_commit: latest,
                    update_available,
                    checked_at,
                    error: None,
                };
            }
            BannerUpdateStatus {
                current_commit,
                latest_commit: None,
                update_available: false,
                checked_at,
                error: Some("Unexpected GitHub API response format".to_string()),
            }
        }
        Ok(resp) => BannerUpdateStatus {
            current_commit,
            latest_commit: None,
            update_available: false,
            checked_at,
            error: Some(format!("GitHub API returned HTTP {}", resp.status())),
        },
        Err(e) => BannerUpdateStatus {
            current_commit,
            latest_commit: None,
            update_available: false,
            checked_at,
            error: Some(e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_bundled_banner_manifest() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources/banners/manifest.json");
        let summary = load_banner_summary(&path).expect("manifest summary should load");
        assert_eq!(summary.platform_count, 52);
        assert_eq!(summary.default_region, "EU");

        let manifest = load_banner_manifest(&path).expect("full manifest should load");
        assert_eq!(manifest.platforms.len(), manifest.platform_count);
        assert_eq!(manifest.format, "webp");
        let first = &manifest.platforms[0];
        assert!(!first.resolved_default_path.is_empty());
        assert!(
            Path::new(&first.resolved_default_path).exists(),
            "resolved default banner path should exist: {}",
            first.resolved_default_path
        );
        assert!(!first.variants.is_empty());
        assert!(!first.variants[0].resolved_file_path.is_empty());
        assert!(
            Path::new(&first.variants[0].resolved_file_path).exists(),
            "resolved variant path should exist: {}",
            first.variants[0].resolved_file_path
        );
    }

    #[test]
    fn validates_vertical_poster_dimensions() {
        // Reject tiny / square / landscape store icons
        assert!(!is_valid_vertical_poster_dimensions(128, 128));
        assert!(!is_valid_vertical_poster_dimensions(256, 256));
        assert!(!is_valid_vertical_poster_dimensions(400, 200));
        assert!(!is_valid_vertical_poster_dimensions(100, 180));
        // Accept vertical box art posters
        assert!(is_valid_vertical_poster_dimensions(342, 482));
        assert!(is_valid_vertical_poster_dimensions(600, 900));
    }

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            normalize_asset_path(r"\\?\C:\Program Files\Arcus\resources\banners\images\3do\3do-jib.webp"),
            "C:/Program Files/Arcus/resources/banners/images/3do/3do-jib.webp"
        );
        assert_eq!(
            normalize_asset_path("//?/C:/Users/Test/Arcus/banners/nes.webp"),
            "C:/Users/Test/Arcus/banners/nes.webp"
        );
        assert_eq!(
            normalize_asset_path(r"\\?\UNC\server\share\arcus\banner.webp"),
            "//server/share/arcus/banner.webp"
        );
        assert_eq!(
            normalize_asset_path("/home/antigravity/arcus/banner.webp"),
            "/home/antigravity/arcus/banner.webp"
        );
    }

    #[test]
    fn saves_two_tier_icon_preserving_aspect_and_bounds() {
        let mut rgba = RgbaImage::new(512, 384);
        for px in rgba.pixels_mut() {
            *px = image::Rgba([20, 120, 220, 200]);
        }
        let stem = format!("test-{}", &Uuid::new_v4().to_string()[..8]);
        let paths = save_two_tier(DynamicImage::ImageRgba8(rgba), "icon", &stem)
            .expect("icon two-tier save should succeed");

        let full = image::open(&paths.full_path).expect("full icon should decode");
        let thumb = image::open(&paths.thumb_path).expect("thumb icon should decode");
        assert_eq!((full.width(), full.height()), (256, 192));
        assert_eq!((thumb.width(), thumb.height()), (96, 72));

        let _ = std::fs::remove_file(&paths.full_path);
        let _ = std::fs::remove_file(&paths.thumb_path);
    }

    #[test]
    fn detects_circular_transparent_icon_vs_opaque_poster() {
        let tmp = std::env::temp_dir().join(format!("arcus_icon_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let circle_path = tmp.join("circle.png");
        let mut circle = RgbaImage::new(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let dx = x as f32 - 31.5;
                let dy = y as f32 - 31.5;
                let alpha = if dx * dx + dy * dy <= 28.0 * 28.0 { 255 } else { 0 };
                circle.put_pixel(x, y, image::Rgba([200, 100, 50, alpha]));
            }
        }
        DynamicImage::ImageRgba8(circle)
            .save_with_format(&circle_path, image::ImageFormat::Png)
            .unwrap();

        let rect_path = tmp.join("rect.png");
        let mut rect = RgbaImage::new(64, 96);
        for px in rect.pixels_mut() {
            *px = image::Rgba([100, 150, 200, 255]);
        }
        DynamicImage::ImageRgba8(rect)
            .save_with_format(&rect_path, image::ImageFormat::Png)
            .unwrap();

        assert!(is_likely_circular_icon_file(&circle_path));
        assert!(!is_likely_circular_icon_file(&rect_path));
        assert!(!is_likely_circular_icon_file(&tmp.join("missing.png")));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn saves_two_tier_poster_preserving_native_aspect_ratio() {
        // 3:4 IGDB cover (528x704) -> full 528x704, thumb 338x450
        let rgba_3_4 = RgbaImage::from_pixel(528, 704, image::Rgba([40, 80, 160, 255]));
        let stem_3_4 = format!("test-3x4-{}", &Uuid::new_v4().to_string()[..8]);
        let paths_3_4 = save_two_tier(DynamicImage::ImageRgba8(rgba_3_4), "poster", &stem_3_4)
            .expect("3:4 poster two-tier save should succeed");
        let full_3_4 = image::open(&paths_3_4.full_path).expect("full 3:4 poster should decode");
        let thumb_3_4 = image::open(&paths_3_4.thumb_path).expect("thumb 3:4 poster should decode");
        assert_eq!((full_3_4.width(), full_3_4.height()), (528, 704));
        assert_eq!((thumb_3_4.width(), thumb_3_4.height()), (338, 450));
        let _ = std::fs::remove_file(&paths_3_4.full_path);
        let _ = std::fs::remove_file(&paths_3_4.thumb_path);

        // 2:3 Steam poster (600x900) -> full 600x900, thumb 300x450
        let rgba_2_3 = RgbaImage::from_pixel(600, 900, image::Rgba([160, 80, 40, 255]));
        let stem_2_3 = format!("test-2x3-{}", &Uuid::new_v4().to_string()[..8]);
        let paths_2_3 = save_two_tier(DynamicImage::ImageRgba8(rgba_2_3), "poster", &stem_2_3)
            .expect("2:3 poster two-tier save should succeed");
        let full_2_3 = image::open(&paths_2_3.full_path).expect("full 2:3 poster should decode");
        let thumb_2_3 = image::open(&paths_2_3.thumb_path).expect("thumb 2:3 poster should decode");
        assert_eq!((full_2_3.width(), full_2_3.height()), (600, 900));
        assert_eq!((thumb_2_3.width(), thumb_2_3.height()), (300, 450));
        let _ = std::fs::remove_file(&paths_2_3.full_path);
        let _ = std::fs::remove_file(&paths_2_3.thumb_path);
    }

    #[test]
    fn save_two_tier_rejects_path_traversal_kind() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 255])));
        let err = save_two_tier(img, "../../evil", "test-stem").unwrap_err();
        assert!(
            err.contains("Invalid artwork kind"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn composite_collage_skips_unreadable_before_take_four() {
        let tmp = std::env::temp_dir().join(format!("arcus_collage_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let colors = [
            [255u8, 0, 0, 255],
            [0u8, 255, 0, 255],
            [0u8, 0, 255, 255],
            [255u8, 255, 0, 255],
        ];
        let mut poster_paths = vec![tmp.join("missing.png").to_string_lossy().to_string()];
        for (idx, rgba) in colors.iter().enumerate() {
            let p = tmp.join(format!("p{idx}.png"));
            let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 96, image::Rgba(*rgba)));
            img.save_with_format(&p, image::ImageFormat::Png).unwrap();
            poster_paths.push(p.to_string_lossy().to_string());
        }

        let entity_id = format!("collage-skip-{}", &Uuid::new_v4().to_string()[..8]);
        let paths = composite_collage_poster(&poster_paths, &entity_id)
            .expect("collage should skip missing file and use 4 valid images");
        let full = image::open(&paths.full_path).unwrap().to_rgba8();
        assert_eq!((full.width(), full.height()), (POSTER_FULL_W, POSTER_FULL_H));
        // Bottom-right quadrant should be filled with the 4th valid image (yellow), not dark bg.
        let br = full.get_pixel(POSTER_FULL_W - 20, POSTER_FULL_H - 20);
        assert!(br[0] > 200 && br[1] > 200 && br[2] < 80, "expected yellow quadrant, got {:?}", br);

        let _ = std::fs::remove_file(&paths.full_path);
        let _ = std::fs::remove_file(&paths.thumb_path);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn validates_artwork_url_scheme_and_ssrf_guard() {
        assert!(validate_artwork_url("https://images.igdb.com/cover.jpg").is_ok());
        assert!(validate_artwork_url("HTTPS://IMAGES.IGDB.COM/cover.jpg").is_ok());
        assert!(validate_artwork_url("Http://example.com/poster.png").is_ok());

        assert!(validate_artwork_url("file:///etc/passwd").is_err());
        assert!(validate_artwork_url("ftp://example.com/a.png").is_err());
        assert!(validate_artwork_url("http://localhost/cover.png").is_err());
        assert!(validate_artwork_url("https://sub.localhost/cover.png").is_err());
        assert!(validate_artwork_url("http://127.0.0.1/cover.png").is_err());
        assert!(validate_artwork_url("http://10.0.0.5/cover.png").is_err());
        assert!(validate_artwork_url("http://172.16.1.2/cover.png").is_err());
        assert!(validate_artwork_url("http://192.168.1.10/cover.png").is_err());
        assert!(validate_artwork_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_artwork_url("http://0.0.0.0/cover.png").is_err());
        assert!(validate_artwork_url("http://[::1]/cover.png").is_err());
        assert!(validate_artwork_url("http://[fc00::1]/cover.png").is_err());
        assert!(validate_artwork_url("http://[fe80::1]/cover.png").is_err());
        assert!(validate_artwork_url("http://[::ffff:127.0.0.1]/cover.png").is_err());
    }

    #[test]
    fn resolve_banner_path_rejects_traversal_and_absolute_paths() {
        let base = Path::new("/tmp/arcus-manifest");
        assert!(resolve_banner_path(base, "images/nes/nes.webp").is_ok());
        assert!(resolve_banner_path(base, "images\\nes\\nes.webp").is_ok());
        assert!(resolve_banner_path(base, "./images/nes/nes.webp").is_ok());

        assert!(resolve_banner_path(base, "../secret.webp").is_err());
        assert!(resolve_banner_path(base, "images/../../secret.webp").is_err());
        assert!(resolve_banner_path(base, r"images\..\..\secret.webp").is_err());
        assert!(resolve_banner_path(base, "/etc/passwd").is_err());
        assert!(resolve_banner_path(base, r"\windows\system32\file").is_err());
        assert!(resolve_banner_path(base, r"C:\Windows\win.ini").is_err());
        assert!(resolve_banner_path(base, "").is_err());
        assert!(resolve_banner_path(base, "images/a\0b.webp").is_err());
    }

    #[test]
    fn encode_webp_converts_non_8bit_and_clamps_banner_dimensions() {
        let tmp = std::env::temp_dir().join(format!("arcus_webp_16bit_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let rgba16 = image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(
            32,
            24,
            image::Rgba([40000, 20000, 10000, 65535]),
        );
        let out_path = tmp.join("from16.webp");
        encode_webp(&DynamicImage::ImageRgba16(rgba16), &out_path)
            .expect("16-bit RGBA image should convert and encode to WebP");
        let decoded = image::open(&out_path).expect("saved WebP should decode");
        assert_eq!((decoded.width(), decoded.height()), (32, 24));

        // Logo/banner wider than LOGO_BANNER_MAX_DIM should be clamped.
        let wide = image::RgbImage::from_pixel(LOGO_BANNER_MAX_DIM + 200, 128, image::Rgb([10, 20, 30]));
        let stem = format!("clamp-{}", &Uuid::new_v4().to_string()[..8]);
        let paths = save_two_tier(DynamicImage::ImageRgb8(wide), "banner", &stem)
            .expect("oversized banner should be clamped and saved");
        let full = image::open(&paths.full_path).expect("clamped banner should decode");
        assert!(full.width() <= LOGO_BANNER_MAX_DIM && full.height() <= LOGO_BANNER_MAX_DIM);

        remove_artwork_pair(Some(&paths.full_path), Some(&paths.thumb_path));
        assert!(!Path::new(&paths.full_path).exists());
        assert!(!Path::new(&paths.thumb_path).exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn decode_image_with_limits_rejects_oversized_dimensions() {
        // Craft a minimal valid PNG header with width = 9000, height = 100 (exceeds MAX_IMAGE_DIM=8192).
        let mut png = Vec::new();
        png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature
        let ihdr_len: u32 = 13;
        png.extend_from_slice(&ihdr_len.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&9000u32.to_be_bytes()); // width
        ihdr.extend_from_slice(&100u32.to_be_bytes()); // height
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // bit depth, color type RGBA, compression, filter, interlace
        png.extend_from_slice(&ihdr);
        // Compute IEEE CRC-32 over chunk type ("IHDR") + payload so decoder passes CRC validation.
        let mut crc: u32 = 0xffff_ffff;
        for &b in b"IHDR".iter().chain(ihdr.iter()) {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        png.extend_from_slice(&(!crc).to_be_bytes());

        let err = decode_image_with_limits(&png).unwrap_err();
        assert!(
            err.contains("exceed") || err.contains("limit") || err.contains("dimension"),
            "expected dimension limit error, got: {err}"
        );
    }

    #[test]
    fn load_banner_summary_handles_multibyte_utf8_commit() {
        let tmp = std::env::temp_dir().join(format!("arcus_summary_utf8_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let manifest = tmp.join("manifest.json");
        std::fs::write(
            &manifest,
            r#"{"source_url":"https://example.com","repo_commit":"ééééééééé","default_region":"EU","platform_count":0,"banner_count":0}"#,
        )
        .unwrap();
        let summary = load_banner_summary(&manifest).expect("summary should parse");
        assert_eq!(summary.version.chars().count(), 7);
        assert_eq!(summary.version, "ééééééé");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn import_artwork_from_local_file_rejects_oversized_before_read() {
        let tmp = std::env::temp_dir().join(format!("arcus_oversized_local_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let big = tmp.join("big.png");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len((MAX_ARTWORK_BYTES as u64) + 1).unwrap();
        let err = import_artwork_from_local_file(&big, "poster", "big-test").unwrap_err();
        assert!(err.contains("15 MB"), "unexpected error: {err}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn composite_collage_uses_unique_uuid_filenames() {
        let tmp = std::env::temp_dir().join(format!("arcus_collage_uuid_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let p = tmp.join("p0.png");
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 96, image::Rgba([20, 100, 200, 255])))
            .save_with_format(&p, image::ImageFormat::Png)
            .unwrap();
        let paths_in = vec![p.to_string_lossy().to_string()];
        let entity_id = format!("collage-uuid-{}", &Uuid::new_v4().to_string()[..8]);
        let a = composite_collage_poster(&paths_in, &entity_id).unwrap();
        let b = composite_collage_poster(&paths_in, &entity_id).unwrap();
        assert_ne!(a.full_path, b.full_path);
        assert_ne!(a.thumb_path, b.thumb_path);
        remove_artwork_pair(Some(&a.full_path), Some(&a.thumb_path));
        remove_artwork_pair(Some(&b.full_path), Some(&b.thumb_path));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn decode_image_with_limits_decodes_orientation_without_error() {
        let tmp = std::env::temp_dir().join(format!("arcus_orient_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let p = tmp.join("img.png");
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(40, 20, image::Rgba([10, 200, 30, 255])));
        img.save_with_format(&p, image::ImageFormat::Png).unwrap();
        let bytes = std::fs::read(&p).unwrap();
        let decoded = decode_image_with_limits(&bytes).expect("valid PNG should decode");
        assert_eq!((decoded.width(), decoded.height()), (40, 20));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn blocks_cgnat_and_ipv4_compatible_ipv6_addresses() {
        // CGNAT 100.64.0.0/10
        assert!(validate_artwork_url("http://100.64.0.1/cover.png").is_err());
        assert!(validate_artwork_url("http://100.127.255.254/cover.png").is_err());
        assert!(validate_artwork_url("http://100.63.255.255/cover.png").is_ok());
        assert!(validate_artwork_url("http://100.128.0.0/cover.png").is_ok());

        // IPv4-compatible IPv6 (deprecated RFC 4291 form)
        assert!(validate_artwork_url("http://[::127.0.0.1]/cover.png").is_err());
        assert!(validate_artwork_url("http://[::10.0.0.1]/cover.png").is_err());
        assert!(validate_artwork_url("http://[::100.64.0.1]/cover.png").is_err());
        assert!(validate_artwork_url("http://[::192.168.1.1]/cover.png").is_err());
        assert!(validate_artwork_url("http://[::169.254.169.254]/cover.png").is_err());
        assert!(validate_artwork_url("http://[::8.8.8.8]/cover.png").is_ok());

        // DNS resolver blocks loopback / localhost resolution
        let rt = tokio::runtime::Runtime::new().unwrap();
        let res = rt.block_on(async {
            let name: reqwest::dns::Name = "127.0.0.1".parse().unwrap();
            let resolver = SafeArtworkDnsResolver;
            reqwest::dns::Resolve::resolve(&resolver, name).await
        });
        assert!(res.is_err());
    }

    #[test]
    fn normalizes_windows_shell_paths_preserving_backslashes() {
        assert_eq!(
            normalize_windows_shell_path(r"\\?\C:\Games\Halo\halo.exe"),
            r"C:\Games\Halo\halo.exe"
        );
        assert_eq!(
            normalize_windows_shell_path(r"\\?\UNC\server\share\Games\halo.exe"),
            r"\\server\share\Games\halo.exe"
        );
        assert_eq!(
            normalize_windows_shell_path("//?/C:/Games/Halo/halo.exe"),
            r"C:\Games\Halo\halo.exe"
        );
        assert_eq!(
            normalize_windows_shell_path("//?/UNC/server/share/halo.exe"),
            r"\\server\share\halo.exe"
        );
        assert_eq!(
            normalize_windows_shell_path("C:/Games/Halo/halo.exe"),
            r"C:\Games\Halo\halo.exe"
        );
        assert_eq!(
            normalize_windows_shell_path(r"C:\Games\Halo\halo.exe"),
            r"C:\Games\Halo\halo.exe"
        );
    }
}
