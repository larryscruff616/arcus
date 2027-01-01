use super::gog::{
    fetch_from_gog_with_year, fetch_gog_product_details, is_rejected_gog_icon_url,
    normalize_gog_img,
};
use super::igdb::{
    clean_igdb_image_id, collect_igdb_franchise_options, extract_igdb_companies,
    extract_igdb_franchise, fetch_from_igdb_with_rule, igdb_image_url, igdb_is_non_base_game,
    post_igdb_games_with_retry,
};
use super::launchbox::{
    fetch_from_launchbox_with_year, fetch_launchbox_detail, parse_launchbox_search_results,
};
use super::pcgw::fetch_pcgw_controller_support_with_ids;
use super::steam::fetch_steam_appdetails;
use super::steamgriddb::{SgdbAssetResponse, SgdbGame, SgdbSearchResponse};
use super::wikidata::fetch_wikidata_series;
use super::{
    clean_game_title, escape_igdb_query, extract_year_from_str,
    fetch_artwork_by_source_with_year, fetch_game_metadata_with_route_and_art,
    get_igdb_credentials, get_json_limited, get_json_opt_limited, get_sgdb_api_key,
    get_with_429_retry, http_client, is_ascii_digits, is_title_match, json_id_string,
    normalize_exact_title, normalize_non_empty, normalize_release_date_iso,
    parse_gog_features_controller_support, percent_encode, pick_best_by_year_rule,
    push_artwork_candidate, query_single_metadata_source, simplified_fallback_query,
    steam_cdn_candidates, steam_cdn_url, strip_trademark_symbols, MAX_METADATA_BODY_BYTES,
};
use crate::models::{ArtworkCandidates, FetchedMetadata, MetadataSearchResult};
use chrono::{DateTime, Datelike, Utc};
use std::collections::HashSet;

fn contains_whole_phrase(haystack: &str, needle: &str) -> bool {
    let hay: Vec<&str> = haystack.split_whitespace().collect();
    let pat: Vec<&str> = needle.split_whitespace().collect();
    !pat.is_empty() && pat.len() <= hay.len() && hay.windows(pat.len()).any(|w| w == pat.as_slice())
}

/// Deterministically ranks interactive search results so exact matches and earlier base games surface first.
pub(super) fn rank_search_results(query: &str, results: &mut [MetadataSearchResult], is_variant_ids: &HashSet<String>) {
    let norm_query = normalize_exact_title(query);
    if norm_query.is_empty() { return; }
    results.sort_by_cached_key(|r| {
        let norm_title = normalize_exact_title(&r.title);
        let tier: u8 = if norm_title == norm_query {
            0
        } else if norm_title.strip_prefix(&norm_query).is_some_and(|rest| rest.starts_with(' ')) {
            1
        } else if contains_whole_phrase(&norm_title, &norm_query) {
            2
        } else {
            3
        };
        let year = r.release_year.or_else(|| r.release_date.as_deref().and_then(extract_year_from_str));
        (
            tier,
            is_variant_ids.contains(&r.external_id),
            year.is_none(),
            year.unwrap_or(i32::MAX),
            r.release_date.as_deref().unwrap_or("9999-99-99").to_string(),
            r.title.to_lowercase(),
        )
    });
}

/// Searches a single metadata provider for candidate matches without auto-applying them.
pub async fn search_metadata_by_source(query: &str, source: &str) -> Result<Vec<MetadataSearchResult>, String> {
    let cleaned = strip_trademark_symbols(query);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { return Ok(Vec::new()); }
    let results = search_metadata_by_source_once(trimmed, trimmed, source).await?;
    if !results.is_empty() { return Ok(results); }
    match simplified_fallback_query(trimmed) {
        Some(simplified) => search_metadata_by_source_once(&simplified, trimmed, source).await,
        None => Ok(results),
    }
}

fn unix_ts_to_date_year(ts: i64) -> (Option<String>, Option<i32>) {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .map(|dt| (Some(dt.format("%Y-%m-%d").to_string()), Some(dt.year())))
        .unwrap_or((None, None))
}

async fn fetch_sgdb_first_asset(
    client: &reqwest::Client,
    key: &str,
    url: &str,
    portrait_only: bool,
) -> Option<(String, Option<String>)> {
    let body = get_json_opt_limited::<SgdbAssetResponse>(client, url, Some(key)).await?;
    let item = body.data?.into_iter().find(|a| {
        !portrait_only || matches!((a.width, a.height), (Some(w), Some(h)) if w > 0 && h > 0 && h > w)
    })?;
    let thumb = item.thumb.or_else(|| Some(item.url.clone()));
    Some((item.url, thumb))
}

async fn fetch_sgdb_first_grid(
    client: &reqwest::Client,
    key: &str,
    gid: u64,
    fallback_portrait_only: bool,
) -> Option<(String, Option<String>)> {
    let primary = format!(
        "https://www.steamgriddb.com/api/v2/grids/game/{gid}?dimensions=600x900,342x482,660x930&types=static&humor=false&epilepsy=false&limit=1"
    );
    if let Some(hit) = fetch_sgdb_first_asset(client, key, &primary, false).await {
        return Some(hit);
    }
    let fb = if fallback_portrait_only {
        format!("https://www.steamgriddb.com/api/v2/grids/game/{gid}?types=static&humor=false&epilepsy=false")
    } else {
        format!("https://www.steamgriddb.com/api/v2/grids/game/{gid}?types=static&humor=false&epilepsy=false&limit=1")
    };
    fetch_sgdb_first_asset(client, key, &fb, fallback_portrait_only).await
}

async fn collect_ranked(
    mut join_set: tokio::task::JoinSet<Option<(usize, MetadataSearchResult)>>,
    rank_query: &str,
) -> Vec<MetadataSearchResult> {
    let mut results = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(Some(item)) = res { results.push(item); }
    }
    results.sort_by_key(|(idx, _)| *idx);
    let mut ranked: Vec<MetadataSearchResult> = results.into_iter().map(|(_, r)| r).collect();
    rank_search_results(rank_query, &mut ranked, &HashSet::new());
    ranked
}

fn empty_meta(source: &str) -> FetchedMetadata {
    FetchedMetadata { source: source.to_string(), ..Default::default() }
}

fn maybe_art(art: ArtworkCandidates, need_artwork: bool) -> ArtworkCandidates {
    if need_artwork { art } else { ArtworkCandidates::default() }
}

fn apply_meta_to_search_result(enriched: &mut MetadataSearchResult, meta: FetchedMetadata) {
    macro_rules! fill {
        ($($dst:ident = $src:ident),+ $(,)?) => {
            $(if enriched.$dst.is_none() { enriched.$dst = meta.$src; })+
        };
    }
    fill!(
        description = description, release_date = release_date, release_year = release_year,
        developer = developer, publisher = publisher, controller_support = controller_support,
        franchise_name = franchise_name, cover_url = steam_poster_url,
        hero_url = steam_hero_url, logo_url = steam_logo_url,
    );
}

async fn search_metadata_by_source_once(
    trimmed: &str,
    rank_query: &str,
    source: &str,
) -> Result<Vec<MetadataSearchResult>, String> {
    if trimmed.is_empty() { return Ok(Vec::new()); }
    match source.trim().to_ascii_lowercase().as_str() {
        "igdb" => {
            let (client_id, client_secret) = get_igdb_credentials()?;
            let client = http_client()?;
            let escaped = escape_igdb_query(trimmed);
            let body = format!(
                r#"search "{escaped}"; fields name,summary,first_release_date,version_parent,category,game_type,collections.name,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name,cover.image_id,cover.width,cover.height,artworks.image_id,artworks.width,artworks.height,screenshots.image_id,screenshots.width,screenshots.height; limit 150;"#
            );
            let games = post_igdb_games_with_retry(&client, &client_id, &client_secret, &body, "search").await?;
            let mut is_variant_ids = HashSet::new();
            let mut results: Vec<MetadataSearchResult> = games
                .into_iter()
                .map(|g| {
                    if g.version_parent.is_some() || igdb_is_non_base_game(&g) {
                        is_variant_ids.insert(g.id.to_string());
                    }
                    let (release_date, release_year) = g.first_release_date.map(unix_ts_to_date_year).unwrap_or((None, None));
                    let franchise_options = collect_igdb_franchise_options(&g);
                    let (franchise_name, external_franchise_id) = extract_igdb_franchise(&g);
                    let (developer, publisher) = extract_igdb_companies(&g);
                    let (cover_url, cover_thumb_url) = g.cover.as_ref().and_then(clean_igdb_image_id)
                        .map(|id| (Some(igdb_image_url(id, "t_cover_big_2x")), Some(igdb_image_url(id, "t_cover_big"))))
                        .unwrap_or((None, None));
                    let hero_url = g.artworks.as_ref().and_then(|a| a.first())
                        .or_else(|| g.screenshots.as_ref().and_then(|s| s.first()))
                        .and_then(clean_igdb_image_id)
                        .map(|id| igdb_image_url(id, "t_1080p"));
                    MetadataSearchResult {
                        source: "igdb".to_string(), external_id: g.id.to_string(), title: g.name.unwrap_or_default(),
                        release_date, release_year, developer, publisher, description: g.summary,
                        franchise_name, external_franchise_id, controller_support: None,
                        cover_url, cover_thumb_url, hero_url, logo_url: None, franchise_options,
                    }
                })
                .collect();
            rank_search_results(rank_query, &mut results, &is_variant_ids);
            Ok(results)
        }
        "gog" => {
            let url = format!(
                "https://catalog.gog.com/v1/catalog?query=like:{}&limit=48&productType=in:game,pack",
                percent_encode(trimmed),
            );
            let val: serde_json::Value = get_json_limited(&http_client()?, &url, None, "GOG catalog search").await?;
            let products = val.get("products").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mut is_variant_ids = HashSet::new();
            let mut results: Vec<MetadataSearchResult> = products
                .into_iter()
                .filter_map(|p| {
                    let external_id = p.get("id").and_then(json_id_string).filter(|s| !s.is_empty())?;
                    if p.get("productType").and_then(|v| v.as_str()) != Some("game") {
                        is_variant_ids.insert(external_id.clone());
                    }
                    let release_date = p.get("releaseDate").and_then(|v| v.as_str()).and_then(normalize_release_date_iso);
                    let release_year = release_date.as_deref().and_then(extract_year_from_str);
                    let gog_img = |v: Option<&serde_json::Value>| {
                        v.and_then(|x| x.as_str()).filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s)).map(normalize_gog_img)
                    };
                    let cover_url = gog_img(p.get("coverVertical").or_else(|| p.get("boxArtImage")));
                    let hero_url = gog_img(p.get("coverHorizontal"));
                    Some(MetadataSearchResult {
                        source: "gog".to_string(),
                        external_id,
                        title: p.get("title").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                        release_date,
                        release_year,
                        developer: normalize_non_empty(p.pointer("/developers/0").and_then(|v| v.as_str())),
                        publisher: normalize_non_empty(p.pointer("/publishers/0").and_then(|v| v.as_str())),
                        description: None, franchise_name: None, external_franchise_id: None,
                        controller_support: parse_gog_features_controller_support(&p),
                        cover_thumb_url: cover_url.clone(), cover_url, hero_url, logo_url: None,
                        franchise_options: Vec::new(),
                    })
                })
                .collect();
            rank_search_results(rank_query, &mut results, &is_variant_ids);
            Ok(results)
        }
        "steam" | "steam_store" => {
            let url = format!("https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US", percent_encode(trimmed));
            let val: serde_json::Value = get_json_limited(&http_client()?, &url, None, "Steam storesearch").await?;
            let items = val.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mut results: Vec<MetadataSearchResult> = items
                .into_iter()
                .filter(|item| item.get("type").and_then(|v| v.as_str()) == Some("app"))
                .take(50)
                .filter_map(|item| {
                    let app_id = item.get("id")?.as_u64()?.to_string();
                    let title = item.get("name")?.as_str()?.to_string();
                    Some(MetadataSearchResult {
                        source: "steam".to_string(), external_id: app_id.clone(), title,
                        release_date: None, release_year: None, developer: None, publisher: None,
                        description: None, franchise_name: None, external_franchise_id: None,
                        controller_support: None,
                        cover_url: Some(steam_cdn_url(&app_id, "library_600x900_2x.jpg")),
                        cover_thumb_url: Some(steam_cdn_url(&app_id, "library_600x900.jpg")),
                        hero_url: Some(steam_cdn_url(&app_id, "library_hero.jpg")),
                        logo_url: Some(steam_cdn_url(&app_id, "logo.png")),
                        franchise_options: Vec::new(),
                    })
                })
                .collect();
            rank_search_results(rank_query, &mut results, &HashSet::new());
            Ok(results)
        }
        "launchbox" => {
            let client = http_client()?;
            let search_url = format!("https://gamesdb.launchbox-app.com/games/results/{}", percent_encode(trimmed));
            let resp = get_with_429_retry(&client, &search_url, None).await.map_err(|e| format!("LaunchBox search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("LaunchBox returned HTTP {}", resp.status()));
            }
            let html = crate::artwork::read_response_text_limited(resp, MAX_METADATA_BODY_BYTES)
                .await
                .map_err(|e| format!("Failed to read LaunchBox search HTML: {e}"))?;
            let urls: Vec<String> = parse_launchbox_search_results(&html).into_iter().take(25).collect();
            let total_urls = urls.len();
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
            let mut join_set = tokio::task::JoinSet::new();
            for (idx, detail_url) in urls.into_iter().enumerate() {
                let (permit_sem, client_clone) = (std::sync::Arc::clone(&sem), client.clone());
                join_set.spawn(async move {
                    let _permit = permit_sem.acquire_owned().await.ok()?;
                    let (meta, art) = fetch_launchbox_detail(&client_clone, &detail_url).await?;
                    let title = meta.title?;
                    let cover_url = art.posters.first().map(|c| c.url.clone());
                    Some((idx, MetadataSearchResult {
                        source: "launchbox".to_string(),
                        external_id: meta.external_id.unwrap_or(detail_url),
                        title,
                        release_date: meta.release_date, release_year: meta.release_year,
                        developer: meta.developer, publisher: meta.publisher, description: meta.description,
                        franchise_options: meta.franchise_name.clone().into_iter().collect(),
                        franchise_name: meta.franchise_name, external_franchise_id: None, controller_support: None,
                        cover_thumb_url: cover_url.clone(), cover_url,
                        hero_url: art.heroes.first().map(|c| c.url.clone()),
                        logo_url: art.logos.first().map(|c| c.url.clone()),
                    }))
                });
            }
            let ranked = collect_ranked(join_set, rank_query).await;
            if total_urls > 0 && ranked.is_empty() {
                return Err("LaunchBox detail requests failed for all search results".to_string());
            }
            Ok(ranked)
        }
        "steamgriddb" => {
            let api_key = get_sgdb_api_key()?;
            let client = http_client()?;
            let encoded = percent_encode(&trimmed.replace('/', " "));
            let body: SgdbSearchResponse = get_json_limited(
                &client,
                &format!("https://www.steamgriddb.com/api/v2/search/autocomplete/{encoded}"),
                Some(&api_key),
                "SteamGridDB search",
            ).await?;
            let games: Vec<SgdbGame> = body.data.unwrap_or_default().into_iter().take(30).collect();
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
            let mut join_set = tokio::task::JoinSet::new();
            for (idx, g) in games.into_iter().enumerate() {
                let (permit_sem, client_clone, key) = (std::sync::Arc::clone(&sem), client.clone(), api_key.clone());
                join_set.spawn(async move {
                    let _permit = permit_sem.acquire_owned().await.ok()?;
                    let (cover_url, cover_thumb_url) = match fetch_sgdb_first_grid(&client_clone, &key, g.id, false).await {
                        Some((u, t)) => (Some(u), t),
                        None => (None, None),
                    };
                    let (release_date, release_year) = g.release_date.filter(|&ts| ts != 0).map(unix_ts_to_date_year).unwrap_or((None, None));
                    Some((idx, MetadataSearchResult {
                        source: "steamgriddb".to_string(), external_id: g.id.to_string(), title: g.name.unwrap_or_default(),
                        release_date, release_year, developer: None, publisher: None, description: None,
                        franchise_name: None, external_franchise_id: None, controller_support: None,
                        cover_url, cover_thumb_url, hero_url: None, logo_url: None, franchise_options: Vec::new(),
                    }))
                });
            }
            Ok(collect_ranked(join_set, rank_query).await)
        }
        other => Err(format!("Unsupported metadata search source '{other}'")),
    }
}

/// Fetches full details and media URLs for a selected search result before applying it.
pub async fn enrich_search_result_details(result: &MetadataSearchResult) -> MetadataSearchResult {
    let mut enriched = result.clone();
    let source_key = result.source.trim().to_ascii_lowercase();
    let ext_id = result.external_id.trim();
    match source_key.as_str() {
        "steam" if is_ascii_digits(ext_id) => {
            if let Ok(Some(meta)) = fetch_steam_appdetails(ext_id).await {
                apply_meta_to_search_result(&mut enriched, meta);
            }
        }
        "gog" if is_ascii_digits(ext_id) => {
            if let Ok(Some((meta, art))) = fetch_gog_product_details(ext_id).await {
                let (poster, hero, logo) = (
                    art.posters.first().map(|c| c.url.clone()),
                    art.heroes.first().map(|c| c.url.clone()),
                    art.logos.first().map(|c| c.url.clone()),
                );
                apply_meta_to_search_result(&mut enriched, meta);
                if let Some(p) = poster { enriched.cover_url = Some(p); }
                if let Some(h) = hero { enriched.hero_url = Some(h); }
                if enriched.logo_url.is_none() { enriched.logo_url = logo; }
            }
        }
        "steamgriddb" if is_ascii_digits(ext_id) => {
            if let (Ok(key), Ok(client), Ok(gid)) = (get_sgdb_api_key(), http_client(), ext_id.parse::<u64>()) {
                let (need_cover, need_hero, need_logo) = (enriched.cover_url.is_none(), enriched.hero_url.is_none(), enriched.logo_url.is_none());
                let (cover, hero, logo) = tokio::join!(
                    async { if need_cover { fetch_sgdb_first_grid(&client, &key, gid, true).await.map(|(u, _)| u) } else { None } },
                    async {
                        if !need_hero { return None; }
                        fetch_sgdb_first_asset(&client, &key, &format!("https://www.steamgriddb.com/api/v2/heroes/game/{gid}?types=static&humor=false&epilepsy=false&limit=1"), false).await.map(|(u, _)| u)
                    },
                    async {
                        if !need_logo { return None; }
                        fetch_sgdb_first_asset(&client, &key, &format!("https://www.steamgriddb.com/api/v2/logos/game/{gid}?types=static&humor=false&epilepsy=false&limit=1"), false).await.map(|(u, _)| u)
                    },
                );
                if enriched.cover_url.is_none() { enriched.cover_url = cover; }
                if enriched.hero_url.is_none() { enriched.hero_url = hero; }
                if enriched.logo_url.is_none() { enriched.logo_url = logo; }
            }
        }
        _ => {}
    }

    let cleaned = clean_game_title(&enriched.title);
    if enriched.controller_support.as_deref() != Some("controller") && !cleaned.is_empty() {
        let steam_id = (source_key == "steam").then_some(ext_id);
        let gog_id = (source_key == "gog").then_some(ext_id);
        if let Ok(Some(support)) = fetch_pcgw_controller_support_with_ids(&cleaned, enriched.release_year, steam_id, gog_id).await {
            enriched.controller_support = Some(support);
        }
    }

    if enriched.franchise_name.is_none() && !cleaned.is_empty() {
        if source_key != "igdb" {
            if let Some(igdb_meta) = query_single_metadata_source("igdb", &cleaned, enriched.release_year, None, None, false).await {
                if enriched.franchise_name.is_none() { enriched.franchise_name = igdb_meta.franchise_name; }
                if enriched.external_franchise_id.is_none() { enriched.external_franchise_id = igdb_meta.external_franchise_id; }
            }
        }
        if enriched.franchise_name.is_none() {
            if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned, enriched.release_year, false).await {
                enriched.franchise_name = Some(franchise);
                if enriched.external_franchise_id.is_none() { enriched.external_franchise_id = Some(qid); }
            }
        }
    }

    if let Some(trimmed) = enriched.franchise_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if !enriched.franchise_options.iter().any(|e| e.trim().eq_ignore_ascii_case(trimmed)) {
            enriched.franchise_options.insert(0, trimmed.to_string());
        }
    }
    enriched
}

/// Targeted single-source / field-aware metadata fetch for Bulk Selected Metadata.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_selected_source_metadata(
    source: &str,
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
    route: &crate::models::SourceMetadataRoute,
    need_controller: bool,
    need_franchise: bool,
    need_artwork: bool,
) -> Result<(FetchedMetadata, ArtworkCandidates), String> {
    let source_key = source.trim().to_ascii_lowercase();
    let cleaned = clean_game_title(title);
    if cleaned.trim().is_empty() {
        return Ok((empty_meta(&source_key), ArtworkCandidates::default()));
    }

    let (mut meta, art) = match source_key.as_str() {
        "default" => {
            let (meta, art) = fetch_game_metadata_with_route_and_art(title, release_year, steam_app_id, gog_product_id, is_rom, route).await?;
            return Ok((meta, maybe_art(art, need_artwork)));
        }
        "gog" => {
            let details = match gog_product_id.map(str::trim).filter(|s| !s.is_empty()) {
                Some(pid) => fetch_gog_product_details(pid).await?,
                None => fetch_from_gog_with_year(&cleaned, release_year, is_rom).await?,
            };
            details.map_or_else(|| (empty_meta("gog"), ArtworkCandidates::default()), |(m, a)| (m, maybe_art(a, need_artwork)))
        }
        "steam" | "steam_store" => {
            let details = if let Some(sid) = steam_app_id.map(str::trim).filter(|s| !s.is_empty()) {
                fetch_steam_appdetails(sid).await?
            } else {
                let exact: Vec<_> = search_metadata_by_source(&cleaned, "steam").await?
                    .into_iter().filter(|c| is_title_match(&cleaned, &c.title)).take(5).collect();
                let mut fetched = Vec::new();
                for cand in exact {
                    if let Ok(Some(meta)) = fetch_steam_appdetails(&cand.external_id).await { fetched.push(meta); }
                }
                let best_idx = pick_best_by_year_rule(&fetched, is_rom, release_year, |m| m.release_year, |m| {
                    m.release_date.as_deref().and_then(normalize_release_date_iso).unwrap_or_else(|| "9999-99-99".to_string())
                });
                best_idx.and_then(|i| fetched.into_iter().nth(i))
            };
            match details {
                Some(meta) => {
                    let art = if need_artwork {
                        let mut art = steam_cdn_candidates(meta.external_id.as_deref());
                        for (list, url) in [
                            (&mut art.posters, &meta.steam_poster_url),
                            (&mut art.heroes, &meta.steam_hero_url),
                            (&mut art.logos, &meta.steam_logo_url),
                        ] {
                            if list.is_empty() {
                                if let Some(u) = url { push_artwork_candidate(list, u.clone(), "steam", false); }
                            }
                        }
                        art
                    } else {
                        ArtworkCandidates::default()
                    };
                    (meta, art)
                }
                None => (empty_meta("steam"), ArtworkCandidates::default()),
            }
        }
        "igdb" => {
            let (id, secret) = get_igdb_credentials()?;
            fetch_from_igdb_with_rule(&id, &secret, &cleaned, release_year, is_rom).await?
                .map_or_else(|| (empty_meta("igdb"), ArtworkCandidates::default()), |(m, a)| (m, maybe_art(a, need_artwork)))
        }
        "launchbox" => fetch_from_launchbox_with_year(&cleaned, release_year, is_rom).await?
            .map_or_else(|| (empty_meta("launchbox"), ArtworkCandidates::default()), |(m, a)| (m, maybe_art(a, need_artwork))),
        "steamgriddb" => {
            let art = if need_artwork {
                fetch_artwork_by_source_with_year(&cleaned, "steamgriddb", steam_app_id, release_year, is_rom).await?
            } else {
                ArtworkCandidates::default()
            };
            (empty_meta("steamgriddb"), art)
        }
        other => return Err(format!("Unsupported metadata source '{other}'")),
    };

    if need_controller {
        if is_rom {
            meta.controller_support = Some("controller".to_string());
        } else if meta.controller_support.as_deref() != Some("controller") {
            let eff_steam = steam_app_id.filter(|s| !s.trim().is_empty())
                .or_else(|| (meta.source == "steam").then_some(meta.external_id.as_deref()).flatten());
            let eff_gog = gog_product_id.filter(|s| !s.trim().is_empty())
                .or_else(|| (meta.source == "gog").then_some(meta.external_id.as_deref()).flatten());
            if let Ok(Some(support)) = fetch_pcgw_controller_support_with_ids(&cleaned, meta.release_year.or(release_year), eff_steam, eff_gog).await {
                meta.controller_support = Some(support);
            }
        }
    }
    if need_franchise && meta.franchise_name.is_none() && source_key != "steamgriddb" {
        if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned, meta.release_year.or(release_year), is_rom).await {
            meta.franchise_name = Some(franchise);
            if meta.external_franchise_id.is_none() { meta.external_franchise_id = Some(qid); }
        }
    }
    Ok((meta, art))
}
