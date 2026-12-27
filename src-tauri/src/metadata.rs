//! Lean metadata & artwork pipeline for Arcus.
//!
//! Supports all 5 configurable sources in priority order:
//! - `steam` (keyless Steam Store API + official Steam CDN)
//! - `igdb` (Twitch OAuth via DPAPI + IGDB v4 API + cover/artwork URLs)
//! - `launchbox` (keyless LaunchBox Games Database HTML scraping)
//! - `gog` (keyless GOG Catalog API + product details)
//! - `steamgriddb` (user API key via DPAPI — posters, heroes, clear logos)
//!
//! Plus zero-key **Wikidata** (`P179`) franchise fallback and **PCGamingWiki**
//! Cargo API controller-support fallback.

use crate::credentials;
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata};
use chrono::{DateTime, Datelike, Utc};
use regex::Regex;
use serde::Deserialize;
use std::sync::OnceLock;

const DEFAULT_USER_AGENT: &str = "Arcus-Launcher/0.2.0 (+https://github.com/arcus-launcher/arcus)";

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(DEFAULT_USER_AGENT)
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Cleans edition tags, trademarks, and region/dump tags from a game title
/// before querying external metadata providers.
pub fn clean_game_title(title: &str) -> String {
    static TRADEMARK_RE: OnceLock<Regex> = OnceLock::new();
    static EDITION_RE: OnceLock<Regex> = OnceLock::new();
    static REGION_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();

    let tm_re = TRADEMARK_RE.get_or_init(|| Regex::new(r"[™®©]").unwrap());
    let region_re = REGION_RE.get_or_init(|| {
        Regex::new(r"(?i)\s*(\[[^\]]*\]|\((?:usa|europe|japan|world|pal|ntsc|rev\s*\d+|disc\s*\d+)\))")
            .unwrap()
    });
    let edition_re = EDITION_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*[-:]?\s*\b(?:",
            r"game of the year edition|goty edition|goty|",
            r"definitive edition|complete edition|enhanced edition|",
            r"deluxe edition|ultimate edition|standard edition|",
            r"special edition|gold edition|director'?s cut",
            r")\b\s*$"
        ))
        .unwrap()
    });
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s{2,}").unwrap());

    let mut s = tm_re.replace_all(title, "").to_string();
    s = region_re.replace_all(&s, " ").to_string();
    s = edition_re.replace_all(&s, "").to_string();
    s = multi_space_re.replace_all(&s, " ").to_string();
    s.trim().trim_end_matches(&['-', ':'][..]).trim().to_string()
}

fn normalize_title_for_match(raw: &str) -> String {
    let cleaned = clean_game_title(raw).to_ascii_lowercase();
    let mut out = String::with_capacity(cleaned.len());
    let mut prev_space = true;
    for c in cleaned.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

/// Returns `true` when `candidate` is a reliable title match for `query`,
/// preventing garbage matches like `"Xbox360BackwardCompat"` -> `"Caromble!"`
/// or `"Fallout"` -> `"Fallout Shelter"`.
pub fn is_title_match(query: &str, candidate: &str) -> bool {
    let a = normalize_title_for_match(query);
    let b = normalize_title_for_match(candidate);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }

    let tokens_a: Vec<&str> = a.split_whitespace().collect();
    let tokens_b: Vec<&str> = b.split_whitespace().collect();
    if tokens_a.is_empty() || tokens_b.is_empty() {
        return false;
    }

    // Count shared unique tokens (Dice coefficient).
    let mut set_a = std::collections::HashSet::new();
    for t in &tokens_a {
        set_a.insert(*t);
    }
    let mut set_b = std::collections::HashSet::new();
    for t in &tokens_b {
        set_b.insert(*t);
    }
    let shared_count = set_a.intersection(&set_b).count();
    let dice = (2.0 * shared_count as f64) / (set_a.len() + set_b.len()) as f64;
    if dice >= 0.65 && (shared_count >= 2 || set_a.len() == set_b.len()) {
        return true;
    }

    // Containment fallback with a strict length ratio so single-word titles
    // do not match unrelated subtitles/spin-offs (e.g. "Fallout" vs "Fallout Shelter").
    if a.contains(&b) || b.contains(&a) {
        let shorter = a.chars().count().min(b.chars().count()) as f64;
        let longer = a.chars().count().max(b.chars().count()) as f64;
        if longer > 0.0 && (shorter / longer) >= 0.55 {
            return true;
        }
    }

    false
}

/// Normalizes Steam `appdetails` JSON controller support to Arcus's 2-value
/// taxonomy: `"controller"` (Full id 28, Partial id 18, or `"full"`/`"partial"`)
/// or `"km_only"` when absent.
pub fn parse_steam_controller_support(data: &serde_json::Value) -> String {
    if let Some(cats) = data.get("categories").and_then(|v| v.as_array()) {
        for cat in cats {
            let id = cat.get("id").and_then(|v| v.as_u64());
            if matches!(id, Some(28) | Some(18)) {
                return "controller".to_string();
            }
            if let Some(desc) = cat.get("description").and_then(|v| v.as_str()) {
                let d = desc.to_ascii_lowercase();
                if d.contains("controller support") {
                    return "controller".to_string();
                }
            }
        }
    }

    if let Some(s) = data
        .get("controller_support")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase())
    {
        if s == "full" || s == "partial" {
            return "controller".to_string();
        }
    }

    "km_only".to_string()
}

/// Fetches lean metadata for a game by iterating through `enabled_sources` in
/// priority order and merging missing fields cleanly, with Wikidata (`P179`)
/// and PCGamingWiki fallbacks.
pub async fn fetch_game_metadata(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    is_rom: bool,
    enabled_sources: &[String],
) -> Result<FetchedMetadata, String> {
    let cleaned = clean_game_title(title);
    let mut meta = FetchedMetadata {
        title: Some(cleaned.clone()),
        release_year,
        controller_support: if is_rom {
            Some("controller".to_string())
        } else {
            None
        },
        source: "none".to_string(),
        ..Default::default()
    };

    let default_sources = [
        "steam".to_string(),
        "igdb".to_string(),
        "launchbox".to_string(),
        "gog".to_string(),
        "steamgriddb".to_string(),
    ];
    let sources: &[String] = if enabled_sources.is_empty() {
        &default_sources
    } else {
        enabled_sources
    };

    for src in sources {
        match src.trim().to_ascii_lowercase().as_str() {
            "igdb" => {
                if let (Ok(Some(client_id)), Ok(Some(client_secret))) = (
                    credentials::get_secret("igdb_client_id"),
                    credentials::get_secret("igdb_client_secret"),
                ) {
                    if !client_id.trim().is_empty() && !client_secret.trim().is_empty() {
                        if let Ok(Some((igdb_meta, _))) = fetch_from_igdb(
                            client_id.trim(),
                            client_secret.trim(),
                            &cleaned,
                            release_year,
                        )
                        .await
                        {
                            merge_missing(&mut meta, igdb_meta, is_rom);
                        }
                    }
                }
            }
            "steam" | "steam_store" => {
                let steam_meta = if let Some(app_id) = steam_app_id.filter(|s| !s.trim().is_empty())
                {
                    fetch_steam_appdetails(app_id.trim()).await.ok().flatten()
                } else if !is_rom {
                    match search_steam_app_id(&cleaned).await.ok().flatten() {
                        Some(found_id) => fetch_steam_appdetails(&found_id).await.ok().flatten(),
                        None => None,
                    }
                } else {
                    None
                };
                if let Some(sm) = steam_meta {
                    merge_missing(&mut meta, sm, is_rom);
                }
            }
            "launchbox" => {
                if let Ok(Some((lb_meta, _))) = fetch_from_launchbox(&cleaned).await {
                    merge_missing(&mut meta, lb_meta, is_rom);
                }
            }
            "gog" => {
                if let Ok(Some((gog_meta, _))) = fetch_from_gog(&cleaned).await {
                    merge_missing(&mut meta, gog_meta, is_rom);
                }
            }
            "steamgriddb" => {
                // SteamGridDB is artwork-only; handled by fetch_artwork_by_source.
            }
            _ => {}
        }
    }

    // Wikidata franchise fallback when no enabled source supplied a franchise.
    if meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned).await {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            if meta.source == "none" {
                meta.source = "wikidata".to_string();
            }
        }
    }

    // PCGamingWiki fallback for controller support on non-ROM PC games.
    if !is_rom && meta.controller_support.as_deref() != Some("controller") {
        if let Ok(Some(support)) = fetch_pcgw_controller_support(&cleaned).await {
            meta.controller_support = Some(support);
        }
    }

    // Final canonical normalization: only "controller" or "km_only".
    meta.controller_support = Some(if is_rom {
        "controller".to_string()
    } else {
        match meta.controller_support.as_deref() {
            Some("controller") | Some("full") | Some("partial") => "controller".to_string(),
            _ => "km_only".to_string(),
        }
    });

    Ok(meta)
}

async fn query_single_metadata_source(
    source: &str,
    cleaned_title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
) -> Option<FetchedMetadata> {
    match source.trim().to_ascii_lowercase().as_str() {
        "igdb" => {
            if let (Ok(Some(client_id)), Ok(Some(client_secret))) = (
                credentials::get_secret("igdb_client_id"),
                credentials::get_secret("igdb_client_secret"),
            ) {
                if !client_id.trim().is_empty() && !client_secret.trim().is_empty() {
                    return fetch_from_igdb(
                        client_id.trim(),
                        client_secret.trim(),
                        cleaned_title,
                        release_year,
                    )
                    .await
                    .ok()
                    .flatten()
                    .map(|(m, _)| m);
                }
            }
            None
        }
        "steam" | "steam_store" => {
            if let Some(app_id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
                fetch_steam_appdetails(app_id.trim()).await.ok().flatten()
            } else if !is_rom {
                match search_steam_app_id(cleaned_title).await.ok().flatten() {
                    Some(found_id) => fetch_steam_appdetails(&found_id).await.ok().flatten(),
                    None => None,
                }
            } else {
                None
            }
        }
        "launchbox" => fetch_from_launchbox(cleaned_title)
            .await
            .ok()
            .flatten()
            .map(|(m, _)| m),
        "gog" => {
            if let Some(pid) = gog_product_id.filter(|s| !s.trim().is_empty()) {
                if let Ok(Some((m, _))) = fetch_gog_product_details(pid.trim()).await {
                    return Some(m);
                }
            }
            fetch_from_gog(cleaned_title)
                .await
                .ok()
                .flatten()
                .map(|(m, _)| m)
        }
        _ => None,
    }
}

/// Fetches metadata for a game using an explicit per-source routing rule
/// (primary source, optional fallback, and optional separate artwork source),
/// with early-stop when core metadata + poster are already present.
pub async fn fetch_game_metadata_with_route(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
    route: &crate::models::SourceMetadataRoute,
) -> Result<FetchedMetadata, String> {
    let cleaned = clean_game_title(title);
    let mut meta = FetchedMetadata {
        title: Some(cleaned.clone()),
        release_year,
        controller_support: if is_rom {
            Some("controller".to_string())
        } else {
            None
        },
        source: "none".to_string(),
        ..Default::default()
    };

    let primary_key = route.primary.trim().to_ascii_lowercase();
    if let Some(pm) = query_single_metadata_source(
        &primary_key,
        &cleaned,
        release_year,
        steam_app_id,
        gog_product_id,
        is_rom,
    )
    .await
    {
        merge_missing(&mut meta, pm, is_rom);
    }

    let has_core_and_poster = (meta.description.is_some() || meta.release_date.is_some())
        && meta.steam_poster_url.is_some();

    if !has_core_and_poster {
        if let Some(fb) = route.fallback.as_deref() {
            let fb_key = fb.trim().to_ascii_lowercase();
            if !fb_key.is_empty() && fb_key != primary_key {
                if let Some(fm) = query_single_metadata_source(
                    &fb_key,
                    &cleaned,
                    release_year,
                    steam_app_id,
                    gog_product_id,
                    is_rom,
                )
                .await
                {
                    merge_missing(&mut meta, fm, is_rom);
                }
            }
        }
    }

    let art_key = route.artwork.trim().to_ascii_lowercase();
    if !art_key.is_empty() && art_key != "same" && art_key != primary_key {
        if let Ok(candidates) = fetch_artwork_by_source(&cleaned, &art_key, steam_app_id).await {
            if meta.steam_poster_url.is_none() {
                meta.steam_poster_url = candidates.posters.first().map(|c| c.url.clone());
            }
            if meta.steam_hero_url.is_none() {
                meta.steam_hero_url = candidates.heroes.first().map(|c| c.url.clone());
            }
            if meta.steam_logo_url.is_none() {
                meta.steam_logo_url = candidates.logos.first().map(|c| c.url.clone());
            }
        }
    }

    // Only call PCGamingWiki when controller support is completely missing.
    if !is_rom && meta.controller_support.is_none() {
        if let Ok(Some(support)) = fetch_pcgw_controller_support(&cleaned).await {
            meta.controller_support = Some(support);
        }
    }

    // Skip Wikidata during routed sync unless primary + fallback found nothing at all.
    if meta.source == "none" && meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned).await {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            meta.source = "wikidata".to_string();
        }
    }

    // Final canonical normalization: only "controller" or "km_only".
    meta.controller_support = Some(if is_rom {
        "controller".to_string()
    } else {
        match meta.controller_support.as_deref() {
            Some("controller") | Some("full") | Some("partial") => "controller".to_string(),
            _ => "km_only".to_string(),
        }
    });

    Ok(meta)
}

fn merge_missing(dst: &mut FetchedMetadata, src: FetchedMetadata, is_rom: bool) {
    if dst.source == "none" && src.source != "none" {
        dst.source = src.source;
    }
    if dst.external_id.is_none() {
        dst.external_id = src.external_id;
    }
    if dst.title.is_none() {
        dst.title = src.title;
    }
    if dst.franchise_name.is_none() {
        dst.franchise_name = src.franchise_name;
    }
    if dst.external_franchise_id.is_none() {
        dst.external_franchise_id = src.external_franchise_id;
    }
    if dst.release_date.is_none() {
        dst.release_date = src.release_date;
    }
    if dst.release_year.is_none() {
        dst.release_year = src.release_year;
    }
    if dst.description.is_none() {
        dst.description = src.description;
    }
    if dst.developer.is_none() {
        dst.developer = src.developer;
    }
    if dst.publisher.is_none() {
        dst.publisher = src.publisher;
    }
    if !is_rom {
        match (dst.controller_support.as_deref(), src.controller_support.as_deref()) {
            (_, Some("controller")) => dst.controller_support = Some("controller".to_string()),
            (None, Some(other)) => {
                dst.controller_support = Some(if other == "full" || other == "partial" {
                    "controller".to_string()
                } else {
                    "km_only".to_string()
                });
            }
            _ => {}
        }
    }
    if dst.steam_poster_url.is_none() {
        dst.steam_poster_url = src.steam_poster_url;
    }
    if dst.steam_hero_url.is_none() {
        dst.steam_hero_url = src.steam_hero_url;
    }
    if dst.steam_logo_url.is_none() {
        dst.steam_logo_url = src.steam_logo_url;
    }
}

/// Fetches poster, hero, and clear-logo candidate URLs specifically from the
/// requested source (`"steamgriddb"`, `"igdb"`, `"launchbox"`, `"gog"`, `"steam"`).
pub async fn fetch_artwork_by_source(
    title: &str,
    source: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    let cleaned = clean_game_title(title);
    match source.trim().to_ascii_lowercase().as_str() {
        "steamgriddb" => fetch_steamgriddb_artwork(&cleaned, steam_app_id).await,
        "igdb" => {
            let client_id = credentials::get_secret("igdb_client_id")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "IGDB Client ID is not configured".to_string())?;
            let client_secret = credentials::get_secret("igdb_client_secret")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "IGDB Client Secret is not configured".to_string())?;
            match fetch_from_igdb(client_id.trim(), client_secret.trim(), &cleaned, None).await? {
                Some((_, art)) => Ok(art),
                None => Ok(ArtworkCandidates::default()),
            }
        }
        "launchbox" => match fetch_from_launchbox(&cleaned).await? {
            Some((_, art)) => Ok(art),
            None => Ok(ArtworkCandidates::default()),
        },
        "gog" => match fetch_from_gog(&cleaned).await? {
            Some((_, art)) => Ok(art),
            None => Ok(ArtworkCandidates::default()),
        },
        "steam" | "steam_store" => {
            let app_id = if let Some(id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
                Some(id.trim().to_string())
            } else {
                search_steam_app_id(&cleaned).await?
            };
            Ok(steam_cdn_candidates(app_id.as_deref()))
        }
        other => Err(format!("Unsupported artwork source '{other}'")),
    }
}

fn steam_cdn_candidates(steam_app_id: Option<&str>) -> ArtworkCandidates {
    let mut candidates = ArtworkCandidates::default();
    if let Some(id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
        let id = id.trim();
        candidates.posters.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900_2x.jpg"),
            thumb_url: Some(format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg")),
            width: Some(600),
            height: Some(900),
            source: "steam".to_string(),
        });
        candidates.heroes.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_hero.jpg"),
            thumb_url: None,
            width: Some(1920),
            height: Some(620),
            source: "steam".to_string(),
        });
        candidates.logos.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/logo.png"),
            thumb_url: None,
            width: None,
            height: None,
            source: "steam".to_string(),
        });
    }
    candidates
}

/// Fetches poster, hero, and clear-logo candidate URLs from SteamGridDB (with
/// official Steam CDN fallback when no API key is configured).
pub async fn fetch_steamgriddb_artwork(
    title: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    if let Ok(Some(api_key)) = credentials::get_secret("steamgriddb_api_key") {
        let key = api_key.trim();
        if !key.is_empty() {
            return fetch_sgdb_with_key(key, title, steam_app_id).await;
        }
    }

    Ok(steam_cdn_candidates(steam_app_id))
}

/// Tests configured IGDB (Twitch) credentials by requesting an OAuth token.
pub async fn test_igdb_connection() -> Result<bool, String> {
    let client_id = credentials::get_secret("igdb_client_id")?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "IGDB Client ID is not configured".to_string())?;
    let client_secret = credentials::get_secret("igdb_client_secret")?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "IGDB Client Secret is not configured".to_string())?;

    let token = fetch_twitch_token(client_id.trim(), client_secret.trim()).await?;
    Ok(!token.is_empty())
}

/// Tests configured SteamGridDB API key against the autocomplete endpoint.
pub async fn test_steamgriddb_connection() -> Result<bool, String> {
    let api_key = credentials::get_secret("steamgriddb_api_key")?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "SteamGridDB API key is not configured".to_string())?;

    let client = http_client()?;
    let resp = client
        .get("https://www.steamgriddb.com/api/v2/search/autocomplete/hades")
        .bearer_auth(api_key.trim())
        .send()
        .await
        .map_err(|e| format!("SteamGridDB request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("SteamGridDB returned HTTP {}", resp.status()));
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// 1. IGDB (Twitch OAuth + v4 API)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct TwitchTokenResponse {
    access_token: String,
}

async fn fetch_twitch_token(client_id: &str, client_secret: &str) -> Result<String, String> {
    let client = http_client()?;
    let resp = client
        .post("https://id.twitch.tv/oauth2/token")
        .query(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("grant_type", "client_credentials"),
        ])
        .send()
        .await
        .map_err(|e| format!("Twitch OAuth request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Twitch OAuth returned HTTP {}", resp.status()));
    }
    let body: TwitchTokenResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse Twitch token response: {e}"))?;
    Ok(body.access_token)
}

#[derive(Deserialize)]
struct IgdbGame {
    id: u64,
    name: Option<String>,
    summary: Option<String>,
    first_release_date: Option<i64>,
    collection: Option<IgdbNamed>,
    franchises: Option<Vec<IgdbNamed>>,
    involved_companies: Option<Vec<IgdbInvolvedCompany>>,
    cover: Option<IgdbImage>,
    artworks: Option<Vec<IgdbImage>>,
    screenshots: Option<Vec<IgdbImage>>,
}

#[derive(Deserialize)]
struct IgdbImage {
    image_id: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

#[derive(Deserialize)]
struct IgdbNamed {
    id: u64,
    name: Option<String>,
}

#[derive(Deserialize)]
struct IgdbInvolvedCompany {
    developer: Option<bool>,
    publisher: Option<bool>,
    company: Option<IgdbCompanyName>,
}

#[derive(Deserialize)]
struct IgdbCompanyName {
    name: Option<String>,
}

async fn fetch_from_igdb(
    client_id: &str,
    client_secret: &str,
    title: &str,
    release_year: Option<i32>,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let token = fetch_twitch_token(client_id, client_secret).await?;
    let client = http_client()?;
    let escaped = title.replace('"', "\\\"");
    let query = format!(
        r#"search "{escaped}"; fields name,summary,first_release_date,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name,cover.image_id,cover.width,cover.height,artworks.image_id,artworks.width,artworks.height,screenshots.image_id,screenshots.width,screenshots.height; limit 5;"#
    );

    let resp = client
        .post("https://api.igdb.com/v4/games")
        .header("Client-ID", client_id)
        .bearer_auth(token)
        .body(query)
        .send()
        .await
        .map_err(|e| format!("IGDB query failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("IGDB returned HTTP {}", resp.status()));
    }

    let games: Vec<IgdbGame> = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse IGDB response: {e}"))?;

    let matched_games: Vec<IgdbGame> = games
        .into_iter()
        .filter(|g| g.name.as_deref().map(|n| is_title_match(title, n)).unwrap_or(false))
        .collect();
    let Some(g) = pick_best_igdb_game(&matched_games, release_year) else {
        return Ok(None);
    };

    let (release_date, ryear) = g
        .first_release_date
        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
        .map(|dt| (Some(dt.format("%Y-%m-%d").to_string()), Some(dt.year())))
        .unwrap_or((None, None));

    let (franchise_name, external_franchise_id) = g
        .collection
        .as_ref()
        .and_then(|c| c.name.clone().map(|n| (Some(n), Some(format!("igdb_col_{}", c.id)))))
        .or_else(|| {
            g.franchises
                .as_ref()
                .and_then(|fs| fs.first())
                .and_then(|f| f.name.clone().map(|n| (Some(n), Some(format!("igdb_fr_{}", f.id)))))
        })
        .unwrap_or((None, None));

    let mut developer = None;
    let mut publisher = None;
    if let Some(companies) = &g.involved_companies {
        for ic in companies {
            if ic.developer == Some(true) && developer.is_none() {
                developer = ic.company.as_ref().and_then(|c| c.name.clone());
            }
            if ic.publisher == Some(true) && publisher.is_none() {
                publisher = ic.company.as_ref().and_then(|c| c.name.clone());
            }
        }
    }

    let mut art = ArtworkCandidates::default();
    let mut cover_url = None;
    if let Some(img_id) = g.cover.as_ref().and_then(|c| c.image_id.as_deref()) {
        let full = format!("https://images.igdb.com/igdb/image/upload/t_cover_big/{img_id}.jpg");
        let thumb = format!("https://images.igdb.com/igdb/image/upload/t_cover_small/{img_id}.jpg");
        cover_url = Some(full.clone());
        art.posters.push(ArtworkCandidate {
            url: full,
            thumb_url: Some(thumb),
            width: g.cover.as_ref().and_then(|c| c.width),
            height: g.cover.as_ref().and_then(|c| c.height),
            source: "igdb".to_string(),
        });
    }

    let mut hero_url = None;
    for list in [&g.artworks, &g.screenshots] {
        if let Some(imgs) = list {
            for img in imgs.iter().take(6) {
                if let Some(img_id) = img.image_id.as_deref() {
                    let full =
                        format!("https://images.igdb.com/igdb/image/upload/t_1080p/{img_id}.jpg");
                    let thumb = format!(
                        "https://images.igdb.com/igdb/image/upload/t_screenshot_med/{img_id}.jpg"
                    );
                    if hero_url.is_none() {
                        hero_url = Some(full.clone());
                    }
                    art.heroes.push(ArtworkCandidate {
                        url: full,
                        thumb_url: Some(thumb),
                        width: img.width,
                        height: img.height,
                        source: "igdb".to_string(),
                    });
                }
            }
        }
    }

    let meta = FetchedMetadata {
        title: g.name.clone(),
        franchise_name,
        external_franchise_id,
        release_date,
        release_year: ryear,
        description: g.summary.clone(),
        developer,
        publisher,
        controller_support: None,
        is_non_numbered_mainline: false,
        source: "igdb".to_string(),
        external_id: Some(g.id.to_string()),
        steam_poster_url: cover_url,
        steam_hero_url: hero_url,
        steam_logo_url: None,
    };

    Ok(Some((meta, art)))
}

fn pick_best_igdb_game(games: &[IgdbGame], release_year: Option<i32>) -> Option<&IgdbGame> {
    if games.is_empty() {
        return None;
    }
    if let Some(target_year) = release_year {
        games.iter().min_by_key(|g| {
            let y = g
                .first_release_date
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                .map(|dt| dt.year())
                .unwrap_or(0);
            (y - target_year).abs()
        })
    } else {
        games.first()
    }
}

// ---------------------------------------------------------------------------
// 2. LaunchBox Games Database (Keyless HTML Scraper)
// ---------------------------------------------------------------------------

pub fn parse_launchbox_search_results(html: &str) -> Vec<String> {
    static RESULT_RE: OnceLock<Regex> = OnceLock::new();
    let re = RESULT_RE
        .get_or_init(|| Regex::new(r#"href="(/games/details/\d+[^"]*)""#).unwrap());
    let mut urls = Vec::new();
    for cap in re.captures_iter(html) {
        if let Some(m) = cap.get(1) {
            let path = m.as_str();
            let full = format!("https://gamesdb.launchbox-app.com{path}");
            if !urls.contains(&full) {
                urls.push(full);
            }
        }
    }
    urls
}

fn strip_html_tags(raw: &str) -> String {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let re = TAG_RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let stripped = re.replace_all(raw, " ");
    html_unescape(&stripped)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}

pub fn parse_launchbox_detail_page(html: &str, page_url: &str) -> (FetchedMetadata, ArtworkCandidates) {
    static H1_RE: OnceLock<Regex> = OnceLock::new();
    static OG_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static OVERVIEW_RE: OnceLock<Regex> = OnceLock::new();
    static ROW_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static ALT_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static SRC_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static ID_RE: OnceLock<Regex> = OnceLock::new();

    let h1_re = H1_RE.get_or_init(|| Regex::new(r"(?is)<h1[^>]*>(.*?)</h1>").unwrap());
    let og_title_re = OG_TITLE_RE
        .get_or_init(|| Regex::new(r#"(?is)<meta[^>]+property="og:title"[^>]+content="([^"]+)""#).unwrap());
    let overview_re = OVERVIEW_RE
        .get_or_init(|| Regex::new(r#"(?is)class="[^"]*overview[^"]*"[^>]*>(.*?)</(?:div|p)>"#).unwrap());
    let row_re = ROW_RE.get_or_init(|| {
        Regex::new(r"(?is)<td[^>]*class=[^>]*row-header[^>]*>(.*?)</td>\s*<td[^>]*>(.*?)</td>")
            .unwrap()
    });
    let img_tag_re = IMG_TAG_RE.get_or_init(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());
    let alt_attr_re = ALT_ATTR_RE.get_or_init(|| Regex::new(r#"(?is)\balt="([^"]*)""#).unwrap());
    let src_attr_re = SRC_ATTR_RE.get_or_init(|| {
        Regex::new(r#"(?is)\bsrc="(https://images\.launchbox-app\.com/[^"]+)""#).unwrap()
    });
    let id_re = ID_RE.get_or_init(|| Regex::new(r"/games/details/(\d+)").unwrap());

    let title = h1_re
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| strip_html_tags(m.as_str()))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            og_title_re
                .captures(html)
                .and_then(|c| c.get(1))
                .map(|m| html_unescape(m.as_str()).trim().to_string())
        });

    let mut release_date = None;
    let mut developer = None;
    let mut publisher = None;
    let mut franchise_name = None;
    let mut description = overview_re
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| strip_html_tags(m.as_str()))
        .filter(|s| !s.is_empty());

    for cap in row_re.captures_iter(html) {
        let label = strip_html_tags(&cap[1]).to_ascii_lowercase();
        let value = strip_html_tags(&cap[2]);
        if value.is_empty() {
            continue;
        }
        if label.contains("release date") && release_date.is_none() {
            release_date = Some(value);
        } else if label.contains("developer") && developer.is_none() {
            developer = Some(value);
        } else if label.contains("publisher") && publisher.is_none() {
            publisher = Some(value);
        } else if (label.contains("series") || label.contains("franchise"))
            && franchise_name.is_none()
        {
            franchise_name = Some(value);
        } else if label.contains("overview") && description.is_none() {
            description = Some(value);
        }
    }

    let mut art = ArtworkCandidates::default();
    for m in img_tag_re.find_iter(html) {
        let tag = m.as_str();
        let Some(url) = src_attr_re
            .captures(tag)
            .and_then(|c| c.get(1))
            .map(|u| u.as_str().to_string())
        else {
            continue;
        };
        let alt = alt_attr_re
            .captures(tag)
            .and_then(|c| c.get(1))
            .map(|a| a.as_str().to_ascii_lowercase())
            .unwrap_or_default();
        let cand = ArtworkCandidate {
            url,
            thumb_url: None,
            width: None,
            height: None,
            source: "launchbox".to_string(),
        };
        if alt.contains("clear logo") || alt.contains("logo") {
            if !art.logos.iter().any(|c| c.url == cand.url) {
                art.logos.push(cand);
            }
        } else if alt.contains("fanart") || alt.contains("background") {
            if !art.heroes.iter().any(|c| c.url == cand.url) {
                art.heroes.push(cand);
            }
        } else if alt.contains("box - front") || alt.contains("box front") || alt.contains("cover") {
            if !art.posters.iter().any(|c| c.url == cand.url) {
                art.posters.push(cand);
            }
        }
    }

    let release_year = release_date.as_deref().and_then(extract_year_from_str);
    let external_id = id_re
        .captures(page_url)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string());

    let meta = FetchedMetadata {
        title,
        franchise_name,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
        developer,
        publisher,
        controller_support: None,
        is_non_numbered_mainline: false,
        source: "launchbox".to_string(),
        external_id,
        steam_poster_url: art.posters.first().map(|c| c.url.clone()),
        steam_hero_url: art.heroes.first().map(|c| c.url.clone()),
        steam_logo_url: art.logos.first().map(|c| c.url.clone()),
    };

    (meta, art)
}

async fn fetch_from_launchbox(
    title: &str,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let encoded = percent_encode(title);
    let search_url = format!("https://gamesdb.launchbox-app.com/games/results/{encoded}");
    let resp = client
        .get(&search_url)
        .send()
        .await
        .map_err(|e| format!("LaunchBox search failed: {e}"))?;

    if !resp.status().is_success() {
        return Ok(None);
    }

    let html = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read LaunchBox search HTML: {e}"))?;
    let candidates = parse_launchbox_search_results(&html);
    for detail_url in candidates.into_iter().take(3) {
        let Ok(detail_resp) = client.get(&detail_url).send().await else {
            continue;
        };
        if !detail_resp.status().is_success() {
            continue;
        }
        let Ok(detail_html) = detail_resp.text().await else {
            continue;
        };
        let (meta, art) = parse_launchbox_detail_page(&detail_html, &detail_url);
        if meta
            .title
            .as_deref()
            .map(|t| is_title_match(title, t))
            .unwrap_or(false)
        {
            return Ok(Some((meta, art)));
        }
    }

    Ok(None)
}

// ---------------------------------------------------------------------------
// 3. GOG Catalog API (Keyless)
// ---------------------------------------------------------------------------

async fn fetch_gog_product_details(
    product_id: &str,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let detail_url = format!("https://api.gog.com/products/{product_id}?expand=description");
    let resp = client
        .get(&detail_url)
        .send()
        .await
        .map_err(|e| format!("GOG product details request failed: {e}"))?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let dv: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let title = dv.get("title").and_then(|v| v.as_str()).map(String::from);
    let description = dv
        .pointer("/description/lead")
        .or_else(|| dv.pointer("/description/full"))
        .and_then(|v| v.as_str())
        .map(strip_html_tags)
        .filter(|s| !s.is_empty());
    let release_date = dv
        .get("release_date")
        .and_then(|v| v.as_str())
        .map(|s| s.split('T').next().unwrap_or(s).to_string())
        .filter(|s| !s.is_empty());
    let release_year = release_date.as_deref().and_then(extract_year_from_str);

    let norm_img = |s: &str| {
        if s.starts_with("//") {
            format!("https:{s}")
        } else {
            s.to_string()
        }
    };

    let is_rejected_icon_url = |u: &str| {
        let lower = u.to_ascii_lowercase();
        lower.contains("_sbicon") || lower.contains("menu_notification_av")
    };

    let mut art = ArtworkCandidates::default();
    if let Some(bg) = dv
        .pointer("/images/background")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
    {
        art.heroes.push(ArtworkCandidate {
            url: norm_img(bg),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }
    if let Some(logo) = dv
        .pointer("/images/logo2x")
        .or_else(|| dv.pointer("/images/logo"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
    {
        art.logos.push(ArtworkCandidate {
            url: norm_img(logo),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }
    // NOTE: Never push sidebarIcon2x / sidebarIcon / icon / menuNotificationAv into art.posters.

    // Query GOG v2 games endpoint for official high-res vertical cover, hero, and logo.
    let v2_url = format!("https://api.gog.com/v2/games/{product_id}");
    if let Ok(vr) = client.get(&v2_url).send().await {
        if vr.status().is_success() {
            if let Ok(vv) = vr.json::<serde_json::Value>().await {
                if let Some(box_art) = vv
                    .pointer("/_links/boxArtImage/href")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
                {
                    art.posters.push(ArtworkCandidate {
                        url: norm_img(box_art),
                        thumb_url: None,
                        width: None,
                        height: None,
                        source: "gog".to_string(),
                    });
                }
                if let Some(bg) = vv
                    .pointer("/_links/backgroundImage/href")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
                {
                    art.heroes.insert(
                        0,
                        ArtworkCandidate {
                            url: norm_img(bg),
                            thumb_url: None,
                            width: None,
                            height: None,
                            source: "gog".to_string(),
                        },
                    );
                }
                if let Some(logo) = vv
                    .pointer("/_links/logo/href")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
                {
                    art.logos.insert(
                        0,
                        ArtworkCandidate {
                            url: norm_img(logo),
                            thumb_url: None,
                            width: None,
                            height: None,
                            source: "gog".to_string(),
                        },
                    );
                }
            }
        }
    }

    // Best-effort vertical cover from catalog endpoint if v2 did not provide one.
    if art.posters.is_empty() {
        if let Some(ref t) = title {
            let cleaned_t = clean_game_title(t);
            let encoded = percent_encode(&cleaned_t);
            let cat_url = format!(
                "https://catalog.gog.com/v1/catalog?query=like:{encoded}&limit=5&productType=in:game,pack"
            );
            if let Ok(cr) = client.get(&cat_url).send().await {
                if cr.status().is_success() {
                    if let Ok(cv) = cr.json::<serde_json::Value>().await {
                        if let Some(prod) = cv.get("products").and_then(|v| v.as_array()).and_then(|arr| {
                            arr.iter().find(|p| {
                                let pid = p.get("id").and_then(|v| {
                                    v.as_str()
                                        .map(String::from)
                                        .or_else(|| v.as_u64().map(|n| n.to_string()))
                                });
                                let exact_id = pid.as_deref() == Some(product_id);
                                let title_match = p
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .map(|pt| is_title_match(&cleaned_t, pt))
                                    .unwrap_or(false);
                                exact_id || title_match
                            })
                        }) {
                            if let Some(cover) = prod
                                .get("coverVertical")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
                            {
                                art.posters.insert(
                                    0,
                                    ArtworkCandidate {
                                        url: norm_img(cover),
                                        thumb_url: None,
                                        width: None,
                                        height: None,
                                        source: "gog".to_string(),
                                    },
                                );
                            }
                            if let Some(hero) = prod
                                .get("coverHorizontal")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
                            {
                                art.heroes.insert(
                                    0,
                                    ArtworkCandidate {
                                        url: norm_img(hero),
                                        thumb_url: None,
                                        width: None,
                                        height: None,
                                        source: "gog".to_string(),
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    let meta = FetchedMetadata {
        title,
        franchise_name: None,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
        developer: None,
        publisher: None,
        controller_support: None,
        is_non_numbered_mainline: false,
        source: "gog".to_string(),
        external_id: Some(product_id.to_string()),
        steam_poster_url: art.posters.first().map(|c| c.url.clone()),
        steam_hero_url: art.heroes.first().map(|c| c.url.clone()),
        steam_logo_url: art.logos.first().map(|c| c.url.clone()),
    };

    Ok(Some((meta, art)))
}

async fn fetch_from_gog(
    title: &str,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let cleaned_title = clean_game_title(title);
    let encoded = percent_encode(&cleaned_title);
    let url = format!(
        "https://catalog.gog.com/v1/catalog?query=like:{encoded}&limit=5&productType=in:game,pack"
    );
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("GOG catalog request failed: {e}"))?;
    if !resp.status().is_success() {
        return Ok(None);
    }

    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(product) = val
        .get("products")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find(|p| {
                p.get("title")
                    .and_then(|v| v.as_str())
                    .map(|pt| is_title_match(&cleaned_title, pt))
                    .unwrap_or(false)
            })
        })
    else {
        return Ok(None);
    };

    let product_id = product
        .get("id")
        .and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())));

    let norm_img = |s: &str| {
        if s.starts_with("//") {
            format!("https:{s}")
        } else {
            s.to_string()
        }
    };
    let is_rejected_icon_url = |s: &str| {
        let lower = s.to_ascii_lowercase();
        lower.contains("_sbicon") || lower.contains("menu_notification_av")
    };

    let mut description = None;
    let mut logo_url = None;
    if let Some(ref pid) = product_id {
        let detail_url = format!("https://api.gog.com/products/{pid}?expand=description");
        if let Ok(dr) = client.get(&detail_url).send().await {
            if dr.status().is_success() {
                if let Ok(dv) = dr.json::<serde_json::Value>().await {
                    description = dv
                        .pointer("/description/lead")
                        .or_else(|| dv.pointer("/description/full"))
                        .and_then(|v| v.as_str())
                        .map(strip_html_tags)
                        .filter(|s| !s.is_empty());
                    logo_url = dv
                        .pointer("/images/logo2x")
                        .or_else(|| dv.pointer("/images/logo"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
                        .map(norm_img);
                }
            }
        }
    }

    let release_date = product
        .get("releaseDate")
        .and_then(|v| v.as_str())
        .map(String::from);
    let release_year = release_date.as_deref().and_then(extract_year_from_str);

    let mut art = ArtworkCandidates::default();
    if let Some(cover) = product
        .get("coverVertical")
        .or_else(|| product.get("boxArtImage"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
    {
        art.posters.push(ArtworkCandidate {
            url: norm_img(cover),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }
    if let Some(hero) = product
        .get("coverHorizontal")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !is_rejected_icon_url(s))
    {
        art.heroes.push(ArtworkCandidate {
            url: norm_img(hero),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }
    if let Some(screenshots) = product.get("screenshots").and_then(|v| v.as_array()) {
        for s in screenshots.iter().take(4) {
            if let Some(url) = s.as_str().filter(|s| !s.is_empty()) {
                let normalized = url.replace("{formatter}", "ggvgm");
                art.heroes.push(ArtworkCandidate {
                    url: normalized,
                    thumb_url: None,
                    width: None,
                    height: None,
                    source: "gog".to_string(),
                });
            }
        }
    }
    if let Some(ref logo) = logo_url {
        art.logos.push(ArtworkCandidate {
            url: logo.clone(),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }

    let meta = FetchedMetadata {
        title: product.get("title").and_then(|v| v.as_str()).map(String::from),
        franchise_name: None,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
        developer: product
            .get("developers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .map(String::from),
        publisher: product
            .get("publishers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .map(String::from),
        controller_support: None,
        is_non_numbered_mainline: false,
        source: "gog".to_string(),
        external_id: product_id,
        steam_poster_url: art.posters.first().map(|c| c.url.clone()),
        steam_hero_url: art.heroes.first().map(|c| c.url.clone()),
        steam_logo_url: art.logos.first().map(|c| c.url.clone()),
    };

    Ok(Some((meta, art)))
}

// ---------------------------------------------------------------------------
// 4. Steam Store API (Keyless)
// ---------------------------------------------------------------------------

async fn search_steam_app_id(title: &str) -> Result<Option<String>, String> {
    let client = http_client()?;
    let resp = client
        .get("https://store.steampowered.com/api/storesearch/")
        .query(&[("term", title), ("l", "english"), ("cc", "US")])
        .send()
        .await
        .map_err(|e| format!("Steam storesearch failed: {e}"))?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(val
        .get("items")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find(|item| {
                item.get("name")
                    .and_then(|n| n.as_str())
                    .map(|name| is_title_match(title, name))
                    .unwrap_or(false)
            })
        })
        .and_then(|item| item.get("id"))
        .and_then(|id| id.as_u64())
        .map(|id| id.to_string()))
}

async fn fetch_steam_appdetails(app_id: &str) -> Result<Option<FetchedMetadata>, String> {
    let client = http_client()?;
    let resp = client
        .get("https://store.steampowered.com/api/appdetails")
        .query(&[("appids", app_id), ("l", "english")])
        .send()
        .await
        .map_err(|e| format!("Steam appdetails failed: {e}"))?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let entry = match val.get(app_id) {
        Some(e) if e.get("success").and_then(|s| s.as_bool()) == Some(true) => e,
        _ => return Ok(None),
    };
    let Some(data) = entry.get("data") else {
        return Ok(None);
    };

    let controller_support = Some(parse_steam_controller_support(data));

    let release_date = data
        .get("release_date")
        .and_then(|r| r.get("date"))
        .and_then(|d| d.as_str())
        .map(|s| s.to_string());
    let release_year = release_date.as_deref().and_then(extract_year_from_str);

    Ok(Some(FetchedMetadata {
        title: data.get("name").and_then(|v| v.as_str()).map(String::from),
        franchise_name: None,
        external_franchise_id: None,
        release_date,
        release_year,
        description: data
            .get("short_description")
            .and_then(|v| v.as_str())
            .map(String::from),
        developer: data
            .get("developers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .map(String::from),
        publisher: data
            .get("publishers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .map(String::from),
        controller_support,
        is_non_numbered_mainline: false,
        source: "steam".to_string(),
        external_id: Some(app_id.to_string()),
        steam_poster_url: Some(format!(
            "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_600x900_2x.jpg"
        )),
        steam_hero_url: Some(format!(
            "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_hero.jpg"
        )),
        steam_logo_url: Some(format!(
            "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/logo.png"
        )),
    }))
}

fn extract_year_from_str(s: &str) -> Option<i32> {
    static YEAR_RE: OnceLock<Regex> = OnceLock::new();
    let re = YEAR_RE.get_or_init(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
    re.captures(s)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i32>().ok())
}

// ---------------------------------------------------------------------------
// 5. SteamGridDB v2 API
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct SgdbSearchResponse {
    data: Option<Vec<SgdbGame>>,
}

#[derive(Deserialize)]
struct SgdbGame {
    id: u64,
    name: Option<String>,
}

#[derive(Deserialize)]
struct SgdbAssetResponse {
    data: Option<Vec<SgdbAsset>>,
}

#[derive(Deserialize)]
struct SgdbAsset {
    url: String,
    thumb: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

async fn fetch_sgdb_with_key(
    api_key: &str,
    title: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    let client = http_client()?;
    let game_id = if let Some(sid) = steam_app_id.filter(|s| !s.trim().is_empty()) {
        let resp = client
            .get(format!("https://www.steamgriddb.com/api/v2/games/steam/{sid}"))
            .bearer_auth(api_key)
            .send()
            .await
            .ok();
        if let Some(r) = resp {
            r.json::<serde_json::Value>()
                .await
                .ok()
                .and_then(|v| v.pointer("/data/id").and_then(|id| id.as_u64()))
        } else {
            None
        }
    } else {
        None
    };

    let game_id = match game_id {
        Some(id) => id,
        None => {
            let cleaned = clean_game_title(title);
            let encoded = percent_encode(&cleaned.replace('/', " "));
            let resp = client
                .get(format!(
                    "https://www.steamgriddb.com/api/v2/search/autocomplete/{encoded}"
                ))
                .bearer_auth(api_key)
                .send()
                .await
                .map_err(|e| format!("SteamGridDB search failed: {e}"))?;
            let body: SgdbSearchResponse = resp
                .json()
                .await
                .map_err(|e| format!("Failed to parse SteamGridDB search: {e}"))?;
            match body.data.and_then(|d| {
                d.into_iter().find(|g| {
                    g.name
                        .as_deref()
                        .map(|n| is_title_match(&cleaned, n))
                        .unwrap_or(false)
                })
            }) {
                Some(g) => g.id,
                None => return Ok(ArtworkCandidates::default()),
            }
        }
    };

    let fetch_assets = |endpoint: String| async {
        let resp = client.get(endpoint).bearer_auth(api_key).send().await;
        match resp {
            Ok(r) if r.status().is_success() => r
                .json::<SgdbAssetResponse>()
                .await
                .ok()
                .and_then(|b| b.data)
                .unwrap_or_default()
                .into_iter()
                .take(8)
                .map(|a| ArtworkCandidate {
                    url: a.url,
                    thumb_url: a.thumb,
                    width: a.width,
                    height: a.height,
                    source: "steamgriddb".to_string(),
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        }
    };

    let posters = fetch_assets(format!(
        "https://www.steamgriddb.com/api/v2/grids/game/{game_id}?dimensions=600x900"
    ))
    .await;
    let heroes = fetch_assets(format!(
        "https://www.steamgriddb.com/api/v2/heroes/game/{game_id}"
    ))
    .await;
    let logos = fetch_assets(format!(
        "https://www.steamgriddb.com/api/v2/logos/game/{game_id}"
    ))
    .await;

    Ok(ArtworkCandidates {
        posters,
        heroes,
        logos,
    })
}

// ---------------------------------------------------------------------------
// Wikidata (Keyless Franchise Lookup — P179)
// ---------------------------------------------------------------------------

async fn fetch_wikidata_series(title: &str) -> Result<Option<(String, String)>, String> {
    let client = http_client()?;
    let resp = client
        .get("https://www.wikidata.org/w/api.php")
        .query(&[
            ("action", "wbsearchentities"),
            ("search", title),
            ("language", "en"),
            ("format", "json"),
            ("limit", "3"),
        ])
        .send()
        .await
        .map_err(|e| format!("Wikidata search failed: {e}"))?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(items) = val.get("search").and_then(|v| v.as_array()) else {
        return Ok(None);
    };

    for item in items {
        let desc = item
            .get("description")
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !desc.contains("video game") {
            continue;
        }
        let Some(qid) = item.get("id").and_then(|i| i.as_str()) else {
            continue;
        };
        let entity_url = format!("https://www.wikidata.org/wiki/Special:EntityData/{qid}.json");
        let Ok(er) = client.get(&entity_url).send().await else {
            continue;
        };
        let Ok(ev) = er.json::<serde_json::Value>().await else {
            continue;
        };
        if let Some(series_qid) = ev
            .pointer(&format!("/entities/{qid}/claims/P179/0/mainsnak/datavalue/value/id"))
            .and_then(|v| v.as_str())
        {
            let series_url =
                format!("https://www.wikidata.org/wiki/Special:EntityData/{series_qid}.json");
            if let Ok(sr) = client.get(&series_url).send().await {
                if let Ok(sv) = sr.json::<serde_json::Value>().await {
                    if let Some(label) = sv
                        .pointer(&format!("/entities/{series_qid}/labels/en/value"))
                        .and_then(|v| v.as_str())
                    {
                        return Ok(Some((label.to_string(), series_qid.to_string())));
                    }
                }
            }
        }
    }

    Ok(None)
}

// ---------------------------------------------------------------------------
// PCGamingWiki Cargo API (Keyless Controller Support Fallback)
// ---------------------------------------------------------------------------

async fn fetch_pcgw_controller_support(title: &str) -> Result<Option<String>, String> {
    let client = http_client()?;
    let escaped = title.replace('\'', "''");
    let where_clause = format!("_pageName='{escaped}'");
    let resp = client
        .get("https://www.pcgamingwiki.com/w/api.php")
        .query(&[
            ("action", "cargoquery"),
            ("tables", "Input"),
            ("fields", "Full_controller_support,Controller_support"),
            ("where", &where_clause),
            ("format", "json"),
            ("limit", "1"),
        ])
        .send()
        .await
        .map_err(|e| format!("PCGamingWiki request failed: {e}"))?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(row) = val
        .pointer("/cargoquery/0/title")
        .and_then(|v| v.as_object())
    else {
        return Ok(None);
    };

    let full = row
        .get("Full controller support")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let partial = row
        .get("Controller support")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if full == "true" || partial == "true" {
        Ok(Some("controller".to_string()))
    } else if full == "false" && partial == "false" {
        Ok(Some("km_only".to_string()))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_game_titles() {
        assert_eq!(
            clean_game_title("Batman™: Arkham City - Game of the Year Edition"),
            "Batman: Arkham City"
        );
        assert_eq!(clean_game_title("Control Ultimate Edition"), "Control");
        assert_eq!(
            clean_game_title("Resident Evil 2 (USA) [!]"),
            "Resident Evil 2"
        );
        assert_eq!(clean_game_title("Alone in the Dark"), "Alone in the Dark");
    }

    #[test]
    fn extracts_release_year() {
        assert_eq!(extract_year_from_str("Apr 10, 2020"), Some(2020));
        assert_eq!(extract_year_from_str("1992-05-01"), Some(1992));
        assert_eq!(extract_year_from_str("Coming soon"), None);
    }

    #[test]
    fn normalizes_steam_controller_support_to_two_values() {
        let full_cat = serde_json::json!({
            "categories": [{ "id": 28, "description": "Full controller support" }]
        });
        assert_eq!(parse_steam_controller_support(&full_cat), "controller");

        let partial_cat = serde_json::json!({
            "categories": [{ "id": 18, "description": "Partial Controller Support" }]
        });
        assert_eq!(parse_steam_controller_support(&partial_cat), "controller");

        let legacy_full = serde_json::json!({ "controller_support": "full" });
        assert_eq!(parse_steam_controller_support(&legacy_full), "controller");

        let legacy_partial = serde_json::json!({ "controller_support": "partial" });
        assert_eq!(parse_steam_controller_support(&legacy_partial), "controller");

        let none_cat = serde_json::json!({
            "categories": [{ "id": 2, "description": "Single-player" }]
        });
        assert_eq!(parse_steam_controller_support(&none_cat), "km_only");

        let empty = serde_json::json!({});
        assert_eq!(parse_steam_controller_support(&empty), "km_only");
    }

    #[test]
    fn parses_launchbox_search_and_detail_html() {
        let search_html = r#"
            <div class="games-grid">
                <a class="list-item" href="/games/details/12345-hollow-knight">Hollow Knight</a>
                <a class="list-item" href="/games/details/12345-hollow-knight">Duplicate</a>
                <a class="list-item" href="/games/details/99999-silksong">Silksong</a>
            </div>
        "#;
        let urls = parse_launchbox_search_results(search_html);
        assert_eq!(urls.len(), 2);
        assert_eq!(
            urls[0],
            "https://gamesdb.launchbox-app.com/games/details/12345-hollow-knight"
        );

        let detail_html = r#"
            <html>
                <head><meta property="og:title" content="Hollow Knight" /></head>
                <body>
                    <h1>Hollow Knight</h1>
                    <div class="overview">Forge your own path in Hollow Knight!</div>
                    <table>
                        <tr><td class="row-header">Release Date</td><td>February 24, 2017</td></tr>
                        <tr><td class="row-header">Developers</td><td>Team Cherry</td></tr>
                        <tr><td class="row-header">Publishers</td><td>Team Cherry</td></tr>
                        <tr><td class="row-header">Series</td><td>Hollow Knight</td></tr>
                    </table>
                    <img alt="Hollow Knight - Box - Front" src="https://images.launchbox-app.com/poster-1.jpg" />
                    <img alt="Hollow Knight - Fanart - Background" src="https://images.launchbox-app.com/hero-1.jpg" />
                    <img alt="Hollow Knight - Clear Logo" src="https://images.launchbox-app.com/logo-1.png" />
                </body>
            </html>
        "#;
        let (meta, art) = parse_launchbox_detail_page(detail_html, &urls[0]);
        assert_eq!(meta.title.as_deref(), Some("Hollow Knight"));
        assert_eq!(meta.source, "launchbox");
        assert_eq!(meta.external_id.as_deref(), Some("12345"));
        assert_eq!(meta.release_year, Some(2017));
        assert_eq!(meta.developer.as_deref(), Some("Team Cherry"));
        assert_eq!(meta.publisher.as_deref(), Some("Team Cherry"));
        assert_eq!(meta.franchise_name.as_deref(), Some("Hollow Knight"));
        assert_eq!(
            meta.description.as_deref(),
            Some("Forge your own path in Hollow Knight!")
        );
        assert_eq!(art.posters.len(), 1);
        assert_eq!(art.posters[0].source, "launchbox");
        assert_eq!(art.heroes.len(), 1);
        assert_eq!(art.logos.len(), 1);
    }

    #[test]
    fn matches_titles_strictly() {
        assert!(is_title_match("Fallout New Vegas", "Fallout: New Vegas"));
        assert!(is_title_match("The Witcher 3 Wild Hunt", "The Witcher 3"));
        assert!(is_title_match(
            "Batman™: Arkham City - Game of the Year Edition",
            "Batman: Arkham City"
        ));
        assert!(is_title_match("Control Ultimate Edition", "Control"));

        assert!(!is_title_match("Xbox360BackwardCompat", "Caromble!"));
        assert!(!is_title_match("Deus Ex", "Caromble!"));
        assert!(!is_title_match("Fallout", "Fallout Shelter"));
        assert!(!is_title_match("", "Hades"));
        assert!(!is_title_match("Hades", ""));
    }
}
