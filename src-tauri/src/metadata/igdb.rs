use super::{
    escape_igdb_query, http_client, is_title_match, normalize_non_empty, parse_retry_after_capped,
    pick_best_by_year_rule, MAX_METADATA_BODY_BYTES,
};
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata};
use chrono::{DateTime, Datelike, Utc};
use serde::Deserialize;
use std::sync::OnceLock;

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
    if guard.as_ref().is_some_and(|t| t.client_id == client_id && t.client_secret_hash == secret_hash && t.access_token == failed_token) {
        *guard = None;
    }
}

async fn fetch_twitch_token(client_id: &str, client_secret: &str) -> Result<String, String> {
    fetch_twitch_token_inner(client_id, client_secret, false).await
}

pub(super) async fn fetch_twitch_token_inner(client_id: &str, client_secret: &str, bypass_cache: bool) -> Result<String, String> {
    let secret_hash = hash_secret(client_secret);
    if !bypass_cache {
        let guard = twitch_token_cache().lock().await;
        if let Some(c) = guard.as_ref() {
            if c.client_id == client_id && c.client_secret_hash == secret_hash && c.expires_at > std::time::Instant::now() + std::time::Duration::from_secs(60) {
                return Ok(c.access_token.clone());
            }
        }
    }
    let resp = http_client()?
        .post("https://id.twitch.tv/oauth2/token")
        .form(&[("client_id", client_id), ("client_secret", client_secret), ("grant_type", "client_credentials")])
        .send()
        .await
        .map_err(|e| format!("Twitch OAuth request failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!("Twitch OAuth returned HTTP {}", resp.status()));
    }
    let body: TwitchTokenResponse = crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES)
        .await
        .map_err(|e| format!("Failed to parse Twitch token response: {e}"))?;
    let ttl = std::time::Duration::from_secs(body.expires_in.unwrap_or(3600));
    let expires_at = std::time::Instant::now().checked_add(ttl).unwrap_or_else(|| std::time::Instant::now() + std::time::Duration::from_secs(3600));
    let token = body.access_token;
    *twitch_token_cache().lock().await = Some(CachedTwitchToken {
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
    let (mut refreshed_on_401, mut rate_limit_attempt) = (false, 0usize);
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
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS && rate_limit_attempt < BACKOFF_MS.len() {
            let delay = parse_retry_after_capped(resp.headers(), BACKOFF_MS[rate_limit_attempt]);
            rate_limit_attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        if !status.is_success() {
            return Err(format!("IGDB returned HTTP {status}"));
        }
        return crate::artwork::read_response_json_limited::<Vec<IgdbGame>>(resp, MAX_METADATA_BODY_BYTES)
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

#[derive(Deserialize)]
pub(super) struct IgdbImage { pub(super) image_id: Option<String>, pub(super) width: Option<u32>, pub(super) height: Option<u32> }
#[derive(Deserialize)]
pub(super) struct IgdbNamed { pub(super) id: u64, pub(super) name: Option<String> }
#[derive(Deserialize)]
pub(super) struct IgdbInvolvedCompany { pub(super) developer: Option<bool>, pub(super) publisher: Option<bool>, pub(super) company: Option<IgdbCompanyName> }
#[derive(Deserialize)]
pub(super) struct IgdbCompanyName { pub(super) name: Option<String> }

pub(super) fn collect_igdb_franchise_options(g: &IgdbGame) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |raw: Option<&str>| {
        if let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) {
            if seen.insert(trimmed.to_ascii_lowercase()) { out.push(trimmed.to_string()); }
        }
    };
    if let Some(c) = g.collection.as_ref() { push(c.name.as_deref()); }
    for list in [&g.collections, &g.franchises].into_iter().flatten() {
        for item in list { push(item.name.as_deref()); }
    }
    out
}

pub(super) fn extract_igdb_franchise(g: &IgdbGame) -> (Option<String>, Option<String>) {
    let fmt = |prefix: &str, c: &IgdbNamed| normalize_non_empty(c.name.as_deref()).map(|n| (Some(n), Some(format!("{prefix}_{}", c.id))));
    g.collection.as_ref().and_then(|c| fmt("igdb_col", c))
        .or_else(|| g.collections.as_ref().and_then(|cols| cols.iter().find_map(|c| fmt("igdb_col", c))))
        .or_else(|| g.franchises.as_ref().and_then(|frs| frs.iter().find_map(|f| fmt("igdb_fr", f))))
        .unwrap_or((None, None))
}

pub(super) fn extract_igdb_companies(g: &IgdbGame) -> (Option<String>, Option<String>) {
    let (mut developer, mut publisher) = (None, None);
    for ic in g.involved_companies.iter().flatten() {
        let name = ic.company.as_ref().and_then(|c| normalize_non_empty(c.name.as_deref()));
        if ic.developer == Some(true) && developer.is_none() { developer = name.clone(); }
        if ic.publisher == Some(true) && publisher.is_none() { publisher = name; }
    }
    (developer, publisher)
}

pub(super) fn clean_igdb_image_id(img: &IgdbImage) -> Option<&str> {
    img.image_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn igdb_image_url(img_id: &str, size: &str) -> String {
    format!("https://images.igdb.com/igdb/image/upload/{size}/{img_id}.jpg")
}

async fn query_igdb_matches(
    client: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    search_term: &str,
    target_title: &str,
) -> Result<Vec<IgdbGame>, String> {
    let escaped = escape_igdb_query(search_term);
    let query = format!(
        r#"search "{escaped}"; fields name,summary,first_release_date,version_parent,category,game_type,collections.name,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name,cover.image_id,cover.width,cover.height,artworks.image_id,artworks.width,artworks.height,screenshots.image_id,screenshots.width,screenshots.height; limit 50;"#
    );
    Ok(post_igdb_games_with_retry(client, client_id, client_secret, &query, "query")
        .await?
        .into_iter()
        .filter(|g| g.name.as_deref().is_some_and(|n| is_title_match(target_title, n)))
        .collect())
}

pub(super) async fn fetch_from_igdb_with_rule(
    client_id: &str,
    client_secret: &str,
    title: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let mut matched = query_igdb_matches(&client, client_id, client_secret, title, title).await?;
    if matched.is_empty() {
        if let Some(simplified) = super::simplified_fallback_query(title) {
            matched = query_igdb_matches(&client, client_id, client_secret, &simplified, title).await?;
        }
    }
    let Some(g) = pick_best_igdb_game_with_rule(&matched, release_year, is_rom) else { return Ok(None); };

    let (release_date, ryear) = g.first_release_date
        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
        .map(|dt| (Some(dt.format("%Y-%m-%d").to_string()), Some(dt.year())))
        .unwrap_or((None, None));
    let (franchise_name, external_franchise_id) = extract_igdb_franchise(g);
    let (developer, publisher) = extract_igdb_companies(g);

    let mut art = ArtworkCandidates::default();
    let mut cover_url = None;
    if let Some((cover, img_id)) = g.cover.as_ref().and_then(|c| clean_igdb_image_id(c).map(|id| (c, id))) {
        let full = igdb_image_url(img_id, "t_cover_big_2x");
        cover_url = Some(full.clone());
        art.posters.push(ArtworkCandidate {
            url: full, thumb_url: Some(igdb_image_url(img_id, "t_cover_big")),
            width: cover.width, height: cover.height, source: "igdb".to_string(),
        });
    }
    let mut hero_url = None;
    for imgs in [&g.artworks, &g.screenshots].into_iter().flatten() {
        for img in imgs.iter().take(6) {
            if let Some(img_id) = clean_igdb_image_id(img) {
                let full = igdb_image_url(img_id, "t_1080p");
                if hero_url.is_none() { hero_url = Some(full.clone()); }
                art.heroes.push(ArtworkCandidate {
                    url: full, thumb_url: Some(igdb_image_url(img_id, "t_screenshot_med")),
                    width: img.width, height: img.height, source: "igdb".to_string(),
                });
            }
        }
    }
    Ok(Some((
        FetchedMetadata {
            title: normalize_non_empty(g.name.as_deref()),
            franchise_name, external_franchise_id, release_date, release_year: ryear,
            description: normalize_non_empty(g.summary.as_deref()),
            developer, publisher, controller_support: None, is_non_numbered_mainline: false,
            source: "igdb".to_string(), external_id: Some(g.id.to_string()),
            steam_poster_url: cover_url, steam_hero_url: hero_url, steam_logo_url: None,
        },
        art,
    )))
}

fn igdb_completeness_score(g: &IgdbGame) -> u8 {
    let has_cover = g.cover.as_ref().and_then(|c| c.image_id.as_deref()).is_some_and(|s| !s.trim().is_empty());
    let has_summary = g.summary.as_deref().is_some_and(|s| !s.trim().is_empty());
    let has_companies = g.involved_companies.as_ref().is_some_and(|cs| {
        cs.iter().any(|ic| ic.company.as_ref().and_then(|c| c.name.as_deref()).is_some_and(|n| !n.trim().is_empty()))
    });
    (has_cover as u8) + (has_summary as u8) + (extract_igdb_franchise(g).0.is_some() as u8) + (has_companies as u8)
}

pub(super) fn igdb_is_non_base_game(g: &IgdbGame) -> bool {
    matches!(g.game_type.or(g.category), Some(c) if c != 0)
}

pub(super) fn pick_best_igdb_game_with_rule(games: &[IgdbGame], release_year: Option<i32>, is_rom: bool) -> Option<&IgdbGame> {
    pick_best_by_year_rule(
        games, is_rom, release_year,
        |g| g.first_release_date.and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)).map(|dt| dt.year()),
        |g| (igdb_is_non_base_game(g), g.version_parent.is_some(), g.first_release_date.unwrap_or(i64::MAX), std::cmp::Reverse(igdb_completeness_score(g))),
    ).map(|idx| &games[idx])
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn pick_best_igdb_game(games: &[IgdbGame], release_year: Option<i32>) -> Option<&IgdbGame> {
    pick_best_igdb_game_with_rule(games, release_year, false)
}
