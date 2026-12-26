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
use image::{DynamicImage, GenericImage, RgbaImage};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const MAX_ARTWORK_BYTES: usize = 15 * 1024 * 1024; // 15 MB
pub const POSTER_FULL_W: u32 = 600;
pub const POSTER_FULL_H: u32 = 900;
pub const POSTER_THUMB_W: u32 = 300;
pub const POSTER_THUMB_H: u32 = 450;
pub const HERO_MAX_W: u32 = 1920;
pub const HERO_MAX_H: u32 = 1080;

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

fn encode_webp(img: &DynamicImage, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    img.save_with_format(path, image::ImageFormat::WebP)
        .map_err(|e| format!("Failed to save WebP image to {}: {}", path.display(), e))
}

fn save_two_tier(img: DynamicImage, kind: &str, stem: &str) -> Result<ArtworkPaths, String> {
    let (full_dir, thumb_dir) = ensure_cache_dirs()?;
    let full_path = full_dir.join(format!("{}-{}.webp", kind, stem));
    let thumb_path = thumb_dir.join(format!("{}-{}.webp", kind, stem));

    match kind {
        "poster" | "collage" => {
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
        _ => {
            // logos / banners: preserve aspect ratio and alpha channel
            let thumb_img = img.resize(480, 240, FilterType::Triangle);
            encode_webp(&img, &full_path)?;
            encode_webp(&thumb_img, &thumb_path)?;
        }
    }

    Ok(ArtworkPaths {
        full_path: full_path.to_string_lossy().to_string(),
        thumb_path: thumb_path.to_string_lossy().to_string(),
    })
}

/// Imports artwork from a local file path, validates decoding, and caches as WebP (full + thumb).
pub fn import_artwork_from_local_file(
    source_path: &Path,
    kind: &str,
    entity_id: &str,
) -> Result<ArtworkPaths, String> {
    let bytes = std::fs::read(source_path)
        .map_err(|e| format!("Failed to read local image {}: {}", source_path.display(), e))?;
    if bytes.len() > MAX_ARTWORK_BYTES {
        return Err("Image exceeds maximum allowed size of 15 MB".to_string());
    }
    let img = image::load_from_memory(&bytes)
        .map_err(|e| format!("Failed to decode image file: {}", e))?;
    let stem = format!("{}-{}", sanitize_id(entity_id), &Uuid::new_v4().to_string()[..8]);
    save_two_tier(img, kind, &stem)
}

/// Downloads artwork from an HTTP/HTTPS URL (max 15 MB), verifies image decoding,
/// and saves to the two-tier local WebP cache.
pub async fn import_artwork_from_url(
    url: &str,
    kind: &str,
    entity_id: &str,
) -> Result<ArtworkPaths, String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("Only http:// and https:// artwork URLs are allowed".to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(trimmed)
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

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed to read artwork bytes: {}", e))?;
    if bytes.len() > MAX_ARTWORK_BYTES {
        return Err("Remote image exceeds maximum allowed size of 15 MB".to_string());
    }

    let img = image::load_from_memory(&bytes)
        .map_err(|e| format!("Downloaded data is not a valid image: {}", e))?;
    let stem = format!("{}-{}", sanitize_id(entity_id), &Uuid::new_v4().to_string()[..8]);
    save_two_tier(img, kind, &stem)
}

/// Plex-style 2x2 collage compositor for Series, Sub-Series, and Categories.
/// Composites up to 4 member poster image paths into a crisp 600x900 WebP (and 300x450 thumb).
pub fn composite_collage_poster(
    poster_paths: &[String],
    entity_id: &str,
) -> Result<ArtworkPaths, String> {
    let valid_imgs: Vec<DynamicImage> = poster_paths
        .iter()
        .take(4)
        .filter_map(|p| {
            let bytes = std::fs::read(p).ok()?;
            image::load_from_memory(&bytes).ok()
        })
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
    let stem = sanitize_id(entity_id);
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
}

#[derive(Debug, Deserialize)]
struct RawPlatformBanner {
    id: String,
    name: String,
    default_banner: String,
    variants: Vec<RawBannerVariant>,
}

#[derive(Debug, Deserialize)]
struct RawBannerManifest {
    source_url: String,
    repo_commit: String,
    default_region: String,
    platform_count: usize,
    banner_count: usize,
    platforms: Vec<RawPlatformBanner>,
}

pub fn load_banner_manifest(manifest_path: &Path) -> Result<BannerManifest, String> {
    let raw_str = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("Failed to read banner manifest {}: {}", manifest_path.display(), e))?;
    let raw: RawBannerManifest = serde_json::from_str(&raw_str)
        .map_err(|e| format!("Failed to parse banner manifest: {}", e))?;

    let mut platforms = HashMap::new();
    for p in raw.platforms {
        let default_file = p.default_banner.clone();
        let variants = p
            .variants
            .into_iter()
            .enumerate()
            .map(|(idx, v)| BannerVariant {
                id: format!("{}-{}", p.id, idx),
                region: v.region,
                label: v.label,
                is_default: v.file == default_file,
                file_path: v.file,
            })
            .collect();
        platforms.insert(
            p.id.clone(),
            PlatformBannerEntry {
                platform_id: p.id,
                display_name: p.name,
                default_banner: default_file,
                variants,
            },
        );
    }

    Ok(BannerManifest {
        version: raw.repo_commit[..raw.repo_commit.len().min(7)].to_string(),
        source: raw.source_url,
        updated_at: Utc::now().to_rfc3339(),
        platforms,
    })
}

pub fn load_banner_summary(manifest_path: &Path) -> Option<BannerManifestSummary> {
    let raw_str = std::fs::read_to_string(manifest_path).ok()?;
    let raw: RawBannerManifest = serde_json::from_str(&raw_str).ok()?;
    Some(BannerManifestSummary {
        version: raw.repo_commit[..raw.repo_commit.len().min(7)].to_string(),
        source: raw.source_url,
        repo_commit: raw.repo_commit,
        platform_count: raw.platform_count,
        banner_count: raw.banner_count,
        default_region: raw.default_region,
    })
}

pub async fn check_banner_depot_updates(manifest_path: &Path) -> BannerUpdateStatus {
    let current_commit = load_banner_summary(manifest_path)
        .map(|s| s.repo_commit)
        .unwrap_or_default();
    let checked_at = Utc::now().to_rfc3339();

    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Arcus-Launcher/0.1")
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
        assert!(summary.platform_count > 100);
        assert_eq!(summary.default_region, "EU");

        let manifest = load_banner_manifest(&path).expect("full manifest should load");
        assert!(!manifest.platforms.is_empty());
    }
}
