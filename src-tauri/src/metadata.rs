//! Lean metadata & artwork pipeline for Arcus.
//!
//! Fetches only the locked metadata fields (title, franchise/series, release
//! date, short synopsis, developer, publisher, controller support) and artwork
//! candidates from IGDB, SteamGridDB, Steam Store API, Wikidata, and
//! PCGamingWiki — with zero-key fallback when API keys are not configured.

use crate::credentials;
use crate::models::{ArtworkCandidates, FetchedMetadata};
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Deserialize;
use std::sync::OnceLock;

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Arcus-Launcher/0.1")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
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

/// Fetches lean metadata for a game using IGDB (if configured) with Steam
/// Store, Wikidata, and PCGamingWiki zero-key fallbacks.
pub async fn fetch_game_metadata(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    is_rom: bool,
) -> Result<FetchedMetadata, String> {
    let cleaned = clean_game_title(title);
    let mut meta = FetchedMetadata {
        title: Some(cleaned.clone()),
        release_year,
        controller_support: if is_rom {
            Some("full".to_string())
        } else {
            None
        },
        source: "none".to_string(),
        ..Default::default()
    };

    // 1. Primary: IGDB (if Twitch credentials are configured).
    if let (Ok(Some(client_id)), Ok(Some(client_secret))) = (
        credentials::get_secret("igdb_client_id"),
        credentials::get_secret("igdb_client_secret"),
    ) {
        if !client_id.trim().is_empty() && !client_secret.trim().is_empty() {
            if let Ok(Some(igdb_meta)) =
                fetch_from_igdb(client_id.trim(), client_secret.trim(), &cleaned, release_year)
                    .await
            {
                meta = igdb_meta;
                if is_rom && meta.controller_support.is_none() {
                    meta.controller_support = Some("full".to_string());
                }
            }
        }
    }

    // 2. Steam Store API (zero-key fallback + official artwork URLs + controller support).
    if let Some(app_id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
        if let Ok(Some(steam_meta)) = fetch_steam_appdetails(app_id.trim()).await {
            merge_missing(&mut meta, steam_meta, is_rom);
        }
    } else if !is_rom && (meta.description.is_none() || meta.controller_support.is_none()) {
        if let Ok(Some(found_id)) = search_steam_app_id(&cleaned).await {
            if let Ok(Some(steam_meta)) = fetch_steam_appdetails(&found_id).await {
                merge_missing(&mut meta, steam_meta, is_rom);
            }
        }
    }

    // 3. Wikidata franchise fallback when IGDB had no franchise info.
    if meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned).await {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            if meta.source == "none" {
                meta.source = "wikidata".to_string();
            }
        }
    }

    // 4. PCGamingWiki fallback for controller support on non-ROM PC games.
    if !is_rom && meta.controller_support.is_none() {
        if let Ok(Some(support)) = fetch_pcgw_controller_support(&cleaned).await {
            meta.controller_support = Some(support);
        }
    }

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
    if !is_rom && dst.controller_support.is_none() {
        dst.controller_support = src.controller_support;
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

/// Fetches poster, hero, and clear-logo candidate URLs from SteamGridDB (or
/// official Steam CDN URLs as a zero-key fallback when no SGDB key is set).
pub async fn fetch_steamgriddb_artwork(
    title: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    let mut candidates = ArtworkCandidates::default();

    if let Ok(Some(api_key)) = credentials::get_secret("steamgriddb_api_key") {
        let key = api_key.trim();
        if !key.is_empty() {
            if let Ok(sgdb) = fetch_sgdb_with_key(key, title, steam_app_id).await {
                return Ok(sgdb);
            }
        }
    }

    // Zero-key fallback: official Steam CDN library art.
    if let Some(app_id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
        let id = app_id.trim();
        candidates.posters.push(format!(
            "https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900_2x.jpg"
        ));
        candidates.heroes.push(format!(
            "https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_hero.jpg"
        ));
        candidates.logos.push(format!(
            "https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/logo.png"
        ));
    }

    Ok(candidates)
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
        return Err(format!(
            "SteamGridDB returned HTTP {}",
            resp.status()
        ));
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// IGDB (Twitch OAuth + v4 API)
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
        return Err(format!(
            "Twitch OAuth returned HTTP {}",
            resp.status()
        ));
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
) -> Result<Option<FetchedMetadata>, String> {
    let token = fetch_twitch_token(client_id, client_secret).await?;
    let client = http_client()?;
    let escaped = title.replace('"', "\\\"");
    let query = format!(
        r#"search "{escaped}"; fields name,summary,first_release_date,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name; limit 5;"#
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

    let chosen = pick_best_igdb_game(&games, release_year);
    let Some(g) = chosen else {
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

    Ok(Some(FetchedMetadata {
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
        steam_poster_url: None,
        steam_hero_url: None,
        steam_logo_url: None,
    }))
}

use chrono::Datelike;

fn pick_best_igdb_game(games: &[IgdbGame], release_year: Option<i32>) -> Option<&IgdbGame> {
    if games.is_empty() {
        return None;
    }
    if let Some(target_year) = release_year {
        games
            .iter()
            .min_by_key(|g| {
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
// Steam Store API (Zero-Key)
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
        .and_then(|arr| arr.first())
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

    let controller_support = match data
        .get("controller_support")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase())
    {
        Some(s) if s == "full" => Some("full".to_string()),
        Some(s) if s == "partial" => Some("partial".to_string()),
        _ => None,
    };

    let release_date = data
        .get("release_date")
        .and_then(|r| r.get("date"))
        .and_then(|d| d.as_str())
        .map(|s| s.to_string());
    let release_year = release_date
        .as_deref()
        .and_then(extract_year_from_str);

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
        source: "steam_store".to_string(),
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
// Wikidata (Zero-Key Franchise Lookup)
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
        // P179 = "part of the series"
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
// PCGamingWiki Cargo API (Zero-Key Controller Support Fallback)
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

    if full == "true" {
        Ok(Some("full".to_string()))
    } else if partial == "true" {
        Ok(Some("partial".to_string()))
    } else if full == "false" && partial == "false" {
        Ok(Some("km_only".to_string()))
    } else {
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// SteamGridDB v2 API
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct SgdbSearchResponse {
    data: Option<Vec<SgdbGame>>,
}

#[derive(Deserialize)]
struct SgdbGame {
    id: u64,
}

#[derive(Deserialize)]
struct SgdbAssetResponse {
    data: Option<Vec<SgdbAsset>>,
}

#[derive(Deserialize)]
struct SgdbAsset {
    url: String,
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
            let resp = client
                .get(format!(
                    "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
                    cleaned.replace('/', " ")
                ))
                .bearer_auth(api_key)
                .send()
                .await
                .map_err(|e| format!("SteamGridDB search failed: {e}"))?;
            let body: SgdbSearchResponse = resp
                .json()
                .await
                .map_err(|e| format!("Failed to parse SteamGridDB search: {e}"))?;
            match body.data.and_then(|d| d.into_iter().next()) {
                Some(g) => g.id,
                None => return Ok(ArtworkCandidates::default()),
            }
        }
    };

    let fetch_urls = |endpoint: String| async {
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
                .map(|a| a.url)
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        }
    };

    let posters = fetch_urls(format!(
        "https://www.steamgriddb.com/api/v2/grids/game/{game_id}?dimensions=600x900"
    ))
    .await;
    let heroes = fetch_urls(format!(
        "https://www.steamgriddb.com/api/v2/heroes/game/{game_id}"
    ))
    .await;
    let logos = fetch_urls(format!(
        "https://www.steamgriddb.com/api/v2/logos/game/{game_id}"
    ))
    .await;

    Ok(ArtworkCandidates {
        posters,
        heroes,
        logos,
    })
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
        assert_eq!(
            clean_game_title("Control Ultimate Edition"),
            "Control"
        );
        assert_eq!(
            clean_game_title("Resident Evil 2 (USA) [!]"),
            "Resident Evil 2"
        );
        assert_eq!(
            clean_game_title("Alone in the Dark"),
            "Alone in the Dark"
        );
    }

    #[test]
    fn extracts_release_year() {
        assert_eq!(extract_year_from_str("Apr 10, 2020"), Some(2020));
        assert_eq!(extract_year_from_str("1992-05-01"), Some(1992));
        assert_eq!(extract_year_from_str("Coming soon"), None);
    }
}
