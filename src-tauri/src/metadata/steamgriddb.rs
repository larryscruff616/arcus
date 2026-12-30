use super::{
    clean_game_title, get_with_429_retry, http_client, is_ascii_digits, is_title_match,
    percent_encode, pick_best_by_year_rule, simplify_search_query, MAX_METADATA_BODY_BYTES,
};
use crate::credentials;
use crate::models::{ArtworkCandidate, ArtworkCandidates};
use chrono::{DateTime, Datelike, Utc};
use serde::Deserialize;

// ---------------------------------------------------------------------------
// 5. SteamGridDB v2 API
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct SgdbSearchResponse {
    pub(super) data: Option<Vec<SgdbGame>>,
}

#[derive(Deserialize)]
pub(super) struct SgdbGame {
    pub(super) id: u64,
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) release_date: Option<i64>,
}

#[derive(Deserialize)]
pub(super) struct SgdbAssetResponse {
    pub(super) data: Option<Vec<SgdbAsset>>,
}

#[derive(Deserialize)]
pub(super) struct SgdbAsset {
    pub(super) url: String,
    pub(super) thumb: Option<String>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
}

pub(super) fn is_portrait_candidate(c: &ArtworkCandidate) -> bool {
    match (c.width, c.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => h > w,
        _ => false,
    }
}

async fn fetch_sgdb_endpoint_assets(
    client: &reqwest::Client,
    api_key: &str,
    endpoint_base: String,
    limit: usize,
) -> Result<Vec<ArtworkCandidate>, String> {
    let mut out = Vec::new();
    let max_pages = 2usize;
    let sep = if endpoint_base.contains('?') { '&' } else { '?' };
    for page in 0..max_pages {
        if out.len() >= limit {
            break;
        }
        let url = format!("{endpoint_base}{sep}types=static&humor=false&epilepsy=false&page={page}");
        let r = get_with_429_retry(client, &url, Some(api_key))
            .await
            .map_err(|e| format!("SteamGridDB request failed: {e}"))?;
        let status = r.status();
        if !status.is_success() {
            if status == reqwest::StatusCode::UNAUTHORIZED
                || status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status.is_server_error()
            {
                return Err(format!("SteamGridDB returned HTTP {status}"));
            }
            break;
        }
        let page_items = crate::artwork::read_response_json_limited::<SgdbAssetResponse>(
            r,
            MAX_METADATA_BODY_BYTES,
        )
        .await
        .map_err(|e| format!("Failed to parse SteamGridDB response: {e}"))?
        .data
        .unwrap_or_default();
        if page_items.is_empty() {
            break;
        }
        let got_count = page_items.len();
        for a in page_items {
            if out.len() >= limit {
                break;
            }
            out.push(ArtworkCandidate {
                url: a.url,
                thumb_url: a.thumb,
                width: a.width,
                height: a.height,
                source: "steamgriddb".to_string(),
            });
        }
        if got_count < 50 {
            break;
        }
    }
    Ok(out)
}

async fn fetch_sgdb_assets_for_game_id(
    client: &reqwest::Client,
    api_key: &str,
    game_id: &str,
) -> Result<ArtworkCandidates, String> {
    let fetch_posters = async {
        let primary = fetch_sgdb_endpoint_assets(
            client,
            api_key,
            format!(
                "https://www.steamgriddb.com/api/v2/grids/game/{game_id}?dimensions=600x900,342x482,660x930"
            ),
            50,
        )
        .await?;
        if primary.is_empty() {
            let fallback = fetch_sgdb_endpoint_assets(
                client,
                api_key,
                format!("https://www.steamgriddb.com/api/v2/grids/game/{game_id}"),
                50,
            )
            .await?;
            Ok::<Vec<ArtworkCandidate>, String>(
                fallback
                    .into_iter()
                    .filter(is_portrait_candidate)
                    .collect(),
            )
        } else {
            Ok(primary)
        }
    };

    let (posters_res, heroes_res, logos_res) = tokio::join!(
        fetch_posters,
        fetch_sgdb_endpoint_assets(
            client,
            api_key,
            format!("https://www.steamgriddb.com/api/v2/heroes/game/{game_id}"),
            30,
        ),
        fetch_sgdb_endpoint_assets(
            client,
            api_key,
            format!("https://www.steamgriddb.com/api/v2/logos/game/{game_id}"),
            30,
        ),
    );

    Ok(ArtworkCandidates {
        posters: posters_res?,
        heroes: heroes_res?,
        logos: logos_res?,
        icons: Vec::new(),
    })
}

pub async fn fetch_steamgriddb_artwork_by_game_id(
    game_id: &str,
) -> Result<ArtworkCandidates, String> {
    let trimmed = game_id.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid SteamGridDB game ID '{game_id}'"));
    }
    let api_key = credentials::get_secret("steamgriddb_api_key")?
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| "SteamGridDB API key not configured in Settings -> Metadata".to_string())?;
    let client = http_client()?;
    fetch_sgdb_assets_for_game_id(&client, api_key.trim(), trimmed).await
}

pub(super) fn select_sgdb_match_id_with_rule(
    cleaned_query: &str,
    results: &[SgdbGame],
    release_year: Option<i32>,
    is_rom: bool,
) -> Option<u64> {
    let matches: Vec<&SgdbGame> = results
        .iter()
        .filter(|g| {
            g.name
                .as_deref()
                .map(|n| is_title_match(cleaned_query, n))
                .unwrap_or(false)
        })
        .collect();
    if matches.is_empty() {
        return None;
    }
    let best_idx = pick_best_by_year_rule(
        &matches,
        is_rom,
        release_year,
        |g| {
            g.release_date
                .filter(|&ts| ts != 0)
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                .map(|dt| dt.year())
        },
        |g| g.release_date.filter(|&ts| ts != 0).unwrap_or(i64::MAX),
    )?;
    Some(matches[best_idx].id)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn select_sgdb_match_id_with_year(
    cleaned_query: &str,
    results: &[SgdbGame],
    release_year: Option<i32>,
) -> Option<u64> {
    select_sgdb_match_id_with_rule(cleaned_query, results, release_year, false)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn select_sgdb_match_id(cleaned_query: &str, results: &[SgdbGame]) -> Option<u64> {
    select_sgdb_match_id_with_rule(cleaned_query, results, None, false)
}

pub(super) async fn fetch_sgdb_with_key_and_year(
    api_key: &str,
    title: &str,
    steam_app_id: Option<&str>,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<ArtworkCandidates, String> {
    let client = http_client()?;
    let game_id = if let Some(sid) = steam_app_id
        .map(str::trim)
        .filter(|s| is_ascii_digits(s))
    {
        let resp = get_with_429_retry(
            &client,
            &format!("https://www.steamgriddb.com/api/v2/games/steam/{sid}"),
            Some(api_key),
        )
        .await
        .ok();
        if let Some(r) = resp.filter(|r| r.status().is_success()) {
            crate::artwork::read_response_json_limited::<serde_json::Value>(
                r,
                MAX_METADATA_BODY_BYTES,
            )
            .await
            .ok()
            .and_then(|v| v.pointer("/data/id").and_then(|id| id.as_u64()))
        } else {
            None
        }
    } else {
        None
    };

    let search_sgdb = |term: &str, match_against: &str| {
        let encoded = percent_encode(&term.replace('/', " "));
        let client = client.clone();
        let match_against = match_against.to_string();
        async move {
            let resp = get_with_429_retry(
                &client,
                &format!("https://www.steamgriddb.com/api/v2/search/autocomplete/{encoded}"),
                Some(api_key),
            )
            .await
            .map_err(|e| format!("SteamGridDB search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!(
                    "SteamGridDB search returned HTTP {}",
                    resp.status()
                ));
            }
            let body: SgdbSearchResponse =
                crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES)
                    .await
                    .map_err(|e| format!("Failed to parse SteamGridDB search: {e}"))?;
            Ok(body
                .data
                .as_deref()
                .and_then(|d| select_sgdb_match_id_with_rule(&match_against, d, release_year, is_rom)))
        }
    };

    let game_id = match game_id {
        Some(id) => id,
        None => {
            let cleaned = clean_game_title(title);
            if cleaned.trim().is_empty() {
                return Ok(ArtworkCandidates::default());
            }
            let mut found = search_sgdb(&cleaned, &cleaned).await?;
            if found.is_none() {
                let simplified = simplify_search_query(&cleaned);
                if !simplified.is_empty() && !simplified.eq_ignore_ascii_case(cleaned.trim()) {
                    found = search_sgdb(&simplified, &cleaned).await?;
                }
            }
            match found {
                Some(id) => id,
                None => return Ok(ArtworkCandidates::default()),
            }
        }
    };

    fetch_sgdb_assets_for_game_id(&client, api_key, &game_id.to_string()).await
}

#[allow(dead_code)]
async fn fetch_sgdb_with_key(
    api_key: &str,
    title: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    fetch_sgdb_with_key_and_year(api_key, title, steam_app_id, None, false).await
}
