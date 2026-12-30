use super::{
    escape_igdb_query, http_client, is_title_match, normalize_non_empty, parse_retry_after_capped,
    pick_best_by_year_rule, simplify_search_query, MAX_METADATA_BODY_BYTES,
};
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata};
use chrono::{DateTime, Datelike, Utc};
use serde::Deserialize;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// 1. IGDB (Twitch OAuth + v4 API)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct TwitchTokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
}

struct CachedTwitchToken {
    client_id: String,
    client_secret_hash: u64,
    access_token: String,
    expires_at: std::time::Instant,
}

pub(super) fn hash_secret(secret: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    secret.hash(&mut hasher);
    hasher.finish()
}

fn twitch_token_cache() -> &'static tokio::sync::Mutex<Option<CachedTwitchToken>> {
    static CACHE: OnceLock<tokio::sync::Mutex<Option<CachedTwitchToken>>> = OnceLock::new();
    CACHE.get_or_init(|| tokio::sync::Mutex::new(None))
}

async fn invalidate_twitch_token(client_id: &str, client_secret: &str, failed_token: &str) {
    let secret_hash = hash_secret(client_secret);
    let mut guard = twitch_token_cache().lock().await;
    if guard
        .as_ref()
        .map(|t| {
            t.client_id == client_id
                && t.client_secret_hash == secret_hash
                && t.access_token == failed_token
        })
        .unwrap_or(false)
    {
        *guard = None;
    }
}

async fn fetch_twitch_token(client_id: &str, client_secret: &str) -> Result<String, String> {
    fetch_twitch_token_inner(client_id, client_secret, false).await
}

pub(super) async fn fetch_twitch_token_inner(
    client_id: &str,
    client_secret: &str,
    bypass_cache: bool,
) -> Result<String, String> {
    let secret_hash = hash_secret(client_secret);
    let refresh_margin = std::time::Duration::from_secs(60);
    if !bypass_cache {
        let guard = twitch_token_cache().lock().await;
        let now = std::time::Instant::now();
        if let Some(cached) = guard.as_ref() {
            if cached.client_id == client_id
                && cached.client_secret_hash == secret_hash
                && cached.expires_at > now + refresh_margin
            {
                return Ok(cached.access_token.clone());
            }
        }
    }

    // Drop the cache mutex across the HTTP request so concurrent callers aren't blocked.
    let client = http_client()?;
    let resp = client
        .post("https://id.twitch.tv/oauth2/token")
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("grant_type", "client_credentials"),
        ])
        .send()
        .await
        .map_err(|e| format!("Twitch OAuth request failed: {}", e.without_url()))?;

    if !resp.status().is_success() {
        return Err(format!("Twitch OAuth returned HTTP {}", resp.status()));
    }
    let body: TwitchTokenResponse =
        crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES)
            .await
            .map_err(|e| format!("Failed to parse Twitch token response: {e}"))?;
    let ttl_secs = body.expires_in.unwrap_or(3600);
    let expires_at = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(ttl_secs))
        .unwrap_or_else(|| std::time::Instant::now() + std::time::Duration::from_secs(3600));
    let token = body.access_token;

    let mut guard = twitch_token_cache().lock().await;
    *guard = Some(CachedTwitchToken {
        client_id: client_id.to_string(),
        client_secret_hash: secret_hash,
        access_token: token.clone(),
        expires_at,
    });
    Ok(token)
}


pub(super) async fn post_igdb_games_with_retry(
    client: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    query: &str,
    context: &str,
) -> Result<Vec<IgdbGame>, String> {
    const BACKOFF_MS: [u64; 3] = [350, 700, 1400];
    let mut token = fetch_twitch_token(client_id, client_secret).await?;
    let mut refreshed_on_401 = false;
    let mut rate_limit_attempt = 0usize;

    loop {
        let resp = client
            .post("https://api.igdb.com/v4/games")
            .header("Client-ID", client_id)
            .bearer_auth(&token)
            .body(query.to_string())
            .send()
            .await
            .map_err(|e| format!("IGDB {context} failed: {}", e.without_url()))?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED && !refreshed_on_401 {
            refreshed_on_401 = true;
            invalidate_twitch_token(client_id, client_secret, &token).await;
            token = fetch_twitch_token(client_id, client_secret).await?;
            continue;
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS && rate_limit_attempt < BACKOFF_MS.len()
        {
            let delay = parse_retry_after_capped(resp.headers(), BACKOFF_MS[rate_limit_attempt]);
            rate_limit_attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        if !status.is_success() {
            return Err(format!("IGDB returned HTTP {status}"));
        }

        return crate::artwork::read_response_json_limited::<Vec<IgdbGame>>(
            resp,
            MAX_METADATA_BODY_BYTES,
        )
        .await
        .map_err(|e| format!("Failed to parse IGDB {context} response: {e}"));
    }
}

#[derive(Deserialize)]
pub(super) struct IgdbGame {
    pub(super) id: u64,
    pub(super) name: Option<String>,
    pub(super) summary: Option<String>,
    pub(super) first_release_date: Option<i64>,
    pub(super) version_parent: Option<u64>,
    #[serde(default)]
    pub(super) category: Option<u8>,
    #[serde(default)]
    pub(super) game_type: Option<u8>,
    pub(super) collection: Option<IgdbNamed>,
    pub(super) collections: Option<Vec<IgdbNamed>>,
    pub(super) franchises: Option<Vec<IgdbNamed>>,
    pub(super) involved_companies: Option<Vec<IgdbInvolvedCompany>>,
    pub(super) cover: Option<IgdbImage>,
    pub(super) artworks: Option<Vec<IgdbImage>>,
    pub(super) screenshots: Option<Vec<IgdbImage>>,
}

pub(super) fn collect_igdb_franchise_options(g: &IgdbGame) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = trimmed.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    };
    if let Some(c) = g.collection.as_ref() {
        if let Some(name) = c.name.as_deref() {
            push(name);
        }
    }
    if let Some(cols) = g.collections.as_ref() {
        for c in cols {
            if let Some(name) = c.name.as_deref() {
                push(name);
            }
        }
    }
    if let Some(frs) = g.franchises.as_ref() {
        for f in frs {
            if let Some(name) = f.name.as_deref() {
                push(name);
            }
        }
    }
    out
}

#[derive(Deserialize)]
pub(super) struct IgdbImage {
    pub(super) image_id: Option<String>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
}

#[derive(Deserialize)]
pub(super) struct IgdbNamed {
    pub(super) id: u64,
    pub(super) name: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct IgdbInvolvedCompany {
    pub(super) developer: Option<bool>,
    pub(super) publisher: Option<bool>,
    pub(super) company: Option<IgdbCompanyName>,
}

#[derive(Deserialize)]
pub(super) struct IgdbCompanyName {
    pub(super) name: Option<String>,
}

pub(super) fn extract_igdb_franchise(g: &IgdbGame) -> (Option<String>, Option<String>) {
    if let Some(pair) = g
        .collection
        .as_ref()
        .and_then(|c| normalize_non_empty(c.name.as_deref()).map(|n| (n, format!("igdb_col_{}", c.id))))
    {
        return (Some(pair.0), Some(pair.1));
    }
    if let Some(pair) = g.collections.as_ref().and_then(|cols| {
        cols.iter().find_map(|c| {
            normalize_non_empty(c.name.as_deref()).map(|n| (n, format!("igdb_col_{}", c.id)))
        })
    }) {
        return (Some(pair.0), Some(pair.1));
    }
    if let Some(pair) = g.franchises.as_ref().and_then(|frs| {
        frs.iter().find_map(|f| {
            normalize_non_empty(f.name.as_deref()).map(|n| (n, format!("igdb_fr_{}", f.id)))
        })
    }) {
        return (Some(pair.0), Some(pair.1));
    }
    (None, None)
}

pub(super) async fn fetch_from_igdb_with_rule(
    client_id: &str,
    client_secret: &str,
    title: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let run_query = |search_term: &str| {
        let escaped = escape_igdb_query(search_term);
        let query = format!(
            r#"search "{escaped}"; fields name,summary,first_release_date,version_parent,category,game_type,collections.name,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name,cover.image_id,cover.width,cover.height,artworks.image_id,artworks.width,artworks.height,screenshots.image_id,screenshots.width,screenshots.height; limit 50;"#
        );
        let client = client.clone();
        async move {
            post_igdb_games_with_retry(&client, client_id, client_secret, &query, "query").await
        }
    };

    let mut games = run_query(title).await?;
    let mut matched_games: Vec<IgdbGame> = games
        .into_iter()
        .filter(|g| g.name.as_deref().map(|n| is_title_match(title, n)).unwrap_or(false))
        .collect();
    if matched_games.is_empty() {
        let simplified = simplify_search_query(title);
        if !simplified.is_empty() && !simplified.eq_ignore_ascii_case(title.trim()) {
            games = run_query(&simplified).await?;
            matched_games = games
                .into_iter()
                .filter(|g| g.name.as_deref().map(|n| is_title_match(title, n)).unwrap_or(false))
                .collect();
        }
    }
    let Some(g) = pick_best_igdb_game_with_rule(&matched_games, release_year, is_rom) else {
        return Ok(None);
    };

    let (release_date, ryear) = g
        .first_release_date
        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
        .map(|dt| (Some(dt.format("%Y-%m-%d").to_string()), Some(dt.year())))
        .unwrap_or((None, None));

    let (franchise_name, external_franchise_id) = extract_igdb_franchise(g);

    let mut developer = None;
    let mut publisher = None;
    if let Some(companies) = &g.involved_companies {
        for ic in companies {
            if ic.developer == Some(true) && developer.is_none() {
                developer = ic
                    .company
                    .as_ref()
                    .and_then(|c| normalize_non_empty(c.name.as_deref()));
            }
            if ic.publisher == Some(true) && publisher.is_none() {
                publisher = ic
                    .company
                    .as_ref()
                    .and_then(|c| normalize_non_empty(c.name.as_deref()));
            }
        }
    }

    let mut art = ArtworkCandidates::default();
    let mut cover_url = None;
    if let Some(img_id) = g
        .cover
        .as_ref()
        .and_then(|c| c.image_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let full = format!("https://images.igdb.com/igdb/image/upload/t_cover_big_2x/{img_id}.jpg");
        let thumb = format!("https://images.igdb.com/igdb/image/upload/t_cover_big/{img_id}.jpg");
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
                if let Some(img_id) = img
                    .image_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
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
        title: normalize_non_empty(g.name.as_deref()),
        franchise_name,
        external_franchise_id,
        release_date,
        release_year: ryear,
        description: normalize_non_empty(g.summary.as_deref()),
        developer,
        publisher,
        controller_support: None,
        is_non_numbered_mainline: false,
        source: "igdb".to_string(),
        external_id: Some(g.id.to_string()),
        steam_poster_url: cover_url,
        steam_hero_url: hero_url,
        steam_logo_url: None,
        icon_url: None,
    };

    Ok(Some((meta, art)))
}

#[allow(dead_code)]
async fn fetch_from_igdb(
    client_id: &str,
    client_secret: &str,
    title: &str,
    release_year: Option<i32>,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    fetch_from_igdb_with_rule(client_id, client_secret, title, release_year, false).await
}

fn igdb_completeness_score(g: &IgdbGame) -> u8 {
    let has_cover = g
        .cover
        .as_ref()
        .and_then(|c| c.image_id.as_deref())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_summary = g
        .summary
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let (fr, _) = extract_igdb_franchise(g);
    let has_companies = g
        .involved_companies
        .as_ref()
        .map(|cs| {
            cs.iter().any(|ic| {
                ic.company
                    .as_ref()
                    .and_then(|c| c.name.as_deref())
                    .map(|n| !n.trim().is_empty())
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    (has_cover as u8) + (has_summary as u8) + (fr.is_some() as u8) + (has_companies as u8)
}

pub(super) fn igdb_is_non_base_game(g: &IgdbGame) -> bool {
    let cat = g.game_type.or(g.category);
    matches!(cat, Some(c) if c != 0)
}

pub(super) fn pick_best_igdb_game_with_rule(
    games: &[IgdbGame],
    release_year: Option<i32>,
    is_rom: bool,
) -> Option<&IgdbGame> {
    pick_best_by_year_rule(
        games,
        is_rom,
        release_year,
        |g| {
            g.first_release_date
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                .map(|dt| dt.year())
        },
        |g| {
            (
                igdb_is_non_base_game(g),
                g.version_parent.is_some(),
                g.first_release_date.unwrap_or(i64::MAX),
                std::cmp::Reverse(igdb_completeness_score(g)),
            )
        },
    )
    .map(|idx| &games[idx])
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn pick_best_igdb_game(games: &[IgdbGame], release_year: Option<i32>) -> Option<&IgdbGame> {
    pick_best_igdb_game_with_rule(games, release_year, false)
}
