use super::gog::{
    fetch_from_gog_with_year, fetch_gog_product_details, is_rejected_gog_icon_url,
    normalize_gog_img,
};
use super::igdb::{
    collect_igdb_franchise_options, extract_igdb_franchise, fetch_from_igdb_with_rule,
    igdb_is_non_base_game, post_igdb_games_with_retry,
};
use super::launchbox::{
    fetch_from_launchbox_with_year, parse_launchbox_detail_page, parse_launchbox_search_results,
};
use super::pcgw::fetch_pcgw_controller_support_with_ids;
use super::steam::fetch_steam_appdetails;
use super::steamgriddb::{SgdbAssetResponse, SgdbGame, SgdbSearchResponse};
use super::wikidata::fetch_wikidata_series;
use super::{
    clean_game_title, escape_igdb_query, extract_year_from_str,
    fetch_artwork_by_source_with_year, fetch_game_metadata_with_route_and_art,
    get_with_429_retry, http_client, is_ascii_digits, is_title_match, normalize_exact_title,
    normalize_non_empty, normalize_release_date_iso, parse_gog_features_controller_support,
    percent_encode, pick_best_by_year_rule, query_single_metadata_source, simplify_search_query,
    steam_cdn_candidates, strip_trademark_symbols, MAX_METADATA_BODY_BYTES,
};
use crate::credentials;
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata, MetadataSearchResult};
use chrono::{DateTime, Datelike, Utc};

// ---------------------------------------------------------------------------
// Interactive Metadata Search & Enrichment (per-source picker)
// ---------------------------------------------------------------------------

fn contains_whole_phrase(haystack: &str, needle: &str) -> bool {
    let hay_tokens: Vec<&str> = haystack.split_whitespace().collect();
    let needle_tokens: Vec<&str> = needle.split_whitespace().collect();
    if needle_tokens.is_empty() || needle_tokens.len() > hay_tokens.len() {
        return false;
    }
    hay_tokens
        .windows(needle_tokens.len())
        .any(|window| window == needle_tokens.as_slice())
}

/// Deterministically ranks interactive search results so exact matches and
/// base games from earlier releases surface above sequels, spin-offs, and editions.
pub(super) fn rank_search_results(
    query: &str,
    results: &mut [MetadataSearchResult],
    is_variant_ids: &std::collections::HashSet<String>,
) {
    let norm_query = normalize_exact_title(query);
    if norm_query.is_empty() {
        return;
    }

    results.sort_by_cached_key(|r| {
        let norm_title = normalize_exact_title(&r.title);
        let tier: u8 = if norm_title == norm_query {
            0
        } else if norm_title
            .strip_prefix(&norm_query)
            .map(|rest| rest.starts_with(' '))
            .unwrap_or(false)
        {
            1
        } else if contains_whole_phrase(&norm_title, &norm_query) {
            2
        } else {
            3
        };
        let is_variant = is_variant_ids.contains(&r.external_id);
        let parsed_year = r
            .release_year
            .or_else(|| r.release_date.as_deref().and_then(extract_year_from_str));
        let missing_year = parsed_year.is_none();
        let year = parsed_year.unwrap_or(i32::MAX);
        let date = r
            .release_date
            .as_deref()
            .unwrap_or("9999-99-99")
            .to_string();
        (tier, is_variant, missing_year, year, date, r.title.to_lowercase())
    });
}

/// Searches a single metadata provider for candidate matches without auto-applying them.
pub async fn search_metadata_by_source(
    query: &str,
    source: &str,
) -> Result<Vec<MetadataSearchResult>, String> {
    let cleaned_query = strip_trademark_symbols(query);
    let trimmed = cleaned_query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let results = search_metadata_by_source_once(trimmed, trimmed, source).await?;
    if !results.is_empty() {
        return Ok(results);
    }

    let simplified = simplify_search_query(trimmed);
    if !simplified.is_empty() && !simplified.eq_ignore_ascii_case(trimmed) {
        return search_metadata_by_source_once(&simplified, trimmed, source).await;
    }

    Ok(results)
}

async fn search_metadata_by_source_once(
    trimmed: &str,
    rank_query: &str,
    source: &str,
) -> Result<Vec<MetadataSearchResult>, String> {
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    match source.trim().to_ascii_lowercase().as_str() {
        "igdb" => {
            let client_id = credentials::get_secret("igdb_client_id")
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty());
            let client_secret = credentials::get_secret("igdb_client_secret")
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty());
            let (Some(client_id), Some(client_secret)) = (client_id, client_secret) else {
                return Err(
                    "IGDB Client ID / Secret not configured in Settings -> Metadata".to_string(),
                );
            };
            let client = http_client()?;
            let escaped = escape_igdb_query(trimmed);
            let body = format!(
                r#"search "{escaped}"; fields name,summary,first_release_date,version_parent,category,game_type,collections.name,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name,cover.image_id,cover.width,cover.height,artworks.image_id,artworks.width,artworks.height,screenshots.image_id,screenshots.width,screenshots.height; limit 150;"#
            );
            let games = post_igdb_games_with_retry(
                &client,
                client_id.trim(),
                client_secret.trim(),
                &body,
                "search",
            )
            .await?;

            let mut is_variant_ids = std::collections::HashSet::new();
            let mut results: Vec<MetadataSearchResult> = games
                .into_iter()
                .map(|g| {
                    if g.version_parent.is_some() || igdb_is_non_base_game(&g) {
                        is_variant_ids.insert(g.id.to_string());
                    }
                    let (release_date, release_year) = g
                        .first_release_date
                        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                        .map(|dt| (Some(dt.format("%Y-%m-%d").to_string()), Some(dt.year())))
                        .unwrap_or((None, None));
                    let franchise_options = collect_igdb_franchise_options(&g);
                    let (franchise_name, external_franchise_id) = extract_igdb_franchise(&g);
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
                    let (cover_url, cover_thumb_url) = g
                        .cover
                        .as_ref()
                        .and_then(|c| c.image_id.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|img_id| {
                            (
                                Some(format!(
                                    "https://images.igdb.com/igdb/image/upload/t_cover_big_2x/{img_id}.jpg"
                                )),
                                Some(format!(
                                    "https://images.igdb.com/igdb/image/upload/t_cover_big/{img_id}.jpg"
                                )),
                            )
                        })
                        .unwrap_or((None, None));
                    let hero_url = g
                        .artworks
                        .as_ref()
                        .and_then(|a| a.first())
                        .or_else(|| g.screenshots.as_ref().and_then(|s| s.first()))
                        .and_then(|img| img.image_id.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|img_id| {
                            format!(
                                "https://images.igdb.com/igdb/image/upload/t_1080p/{img_id}.jpg"
                            )
                        });

                    MetadataSearchResult {
                        source: "igdb".to_string(),
                        external_id: g.id.to_string(),
                        title: g.name.unwrap_or_default(),
                        release_date,
                        release_year,
                        developer,
                        publisher,
                        description: g.summary,
                        franchise_name,
                        external_franchise_id,
                        controller_support: None,
                        cover_url,
                        cover_thumb_url,
                        hero_url,
                        logo_url: None,
                        icon_url: None,
                        franchise_options,
                    }
                })
                .collect();
            rank_search_results(rank_query, &mut results, &is_variant_ids);
            Ok(results)
        }
        "gog" => {
            let client = http_client()?;
            let encoded = percent_encode(trimmed);
            let url = format!(
                "https://catalog.gog.com/v1/catalog?query=like:{encoded}&limit=48&productType=in:game,pack"
            );
            let resp = get_with_429_retry(&client, &url, None)
                .await
                .map_err(|e| format!("GOG catalog search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("GOG catalog returned HTTP {}", resp.status()));
            }
            let val: serde_json::Value =
                crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
            let products = val
                .get("products")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut is_variant_ids: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            let mut results: Vec<MetadataSearchResult> = products
                .into_iter()
                .map(|p| {
                    let external_id = p
                        .get("id")
                        .and_then(|v| {
                            v.as_str()
                                .map(String::from)
                                .or_else(|| v.as_u64().map(|n| n.to_string()))
                        })
                        .unwrap_or_default();
                    if !external_id.is_empty()
                        && p.get("productType").and_then(|v| v.as_str()) != Some("game")
                    {
                        is_variant_ids.insert(external_id.clone());
                    }
                    let title = p
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let release_date = p
                        .get("releaseDate")
                        .and_then(|v| v.as_str())
                        .and_then(normalize_release_date_iso);
                    let release_year = release_date.as_deref().and_then(extract_year_from_str);
                    let controller_support = parse_gog_features_controller_support(&p);
                    let cover_url = p
                        .get("coverVertical")
                        .or_else(|| p.get("boxArtImage"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                        .map(normalize_gog_img);
                    let hero_url = p
                        .get("coverHorizontal")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                        .map(normalize_gog_img);
                    let developer = normalize_non_empty(
                        p.get("developers")
                            .and_then(|v| v.as_array())
                            .and_then(|a| a.first())
                            .and_then(|v| v.as_str()),
                    );
                    let publisher = normalize_non_empty(
                        p.get("publishers")
                            .and_then(|v| v.as_array())
                            .and_then(|a| a.first())
                            .and_then(|v| v.as_str()),
                    );

                    MetadataSearchResult {
                        source: "gog".to_string(),
                        external_id,
                        title,
                        release_date,
                        release_year,
                        developer,
                        publisher,
                        description: None,
                        franchise_name: None,
                        external_franchise_id: None,
                        controller_support,
                        cover_thumb_url: cover_url.clone(),
                        cover_url,
                        hero_url,
                        logo_url: None,
                        icon_url: None,
                        franchise_options: Vec::new(),
                    }
                })
                .filter(|r| !r.external_id.is_empty())
                .collect();
            rank_search_results(rank_query, &mut results, &is_variant_ids);
            Ok(results)
        }
        "steam" | "steam_store" => {
            let client = http_client()?;
            let encoded = percent_encode(trimmed);
            let url = format!(
                "https://store.steampowered.com/api/storesearch/?term={encoded}&l=english&cc=US"
            );
            let resp = get_with_429_retry(&client, &url, None)
                .await
                .map_err(|e| format!("Steam store search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Steam storesearch returned HTTP {}", resp.status()));
            }
            let val: serde_json::Value =
                crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
            let items = val
                .get("items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            let mut results: Vec<MetadataSearchResult> = items
                .into_iter()
                .filter(|item| item.get("type").and_then(|v| v.as_str()) == Some("app"))
                .take(50)
                .filter_map(|item| {
                    let app_id = item.get("id")?.as_u64()?.to_string();
                    let title = item.get("name")?.as_str()?.to_string();
                    Some(MetadataSearchResult {
                        source: "steam".to_string(),
                        external_id: app_id.clone(),
                        title,
                        release_date: None,
                        release_year: None,
                        developer: None,
                        publisher: None,
                        description: None,
                        franchise_name: None,
                        external_franchise_id: None,
                        controller_support: None,
                        cover_url: Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_600x900_2x.jpg"
                        )),
                        cover_thumb_url: Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_600x900.jpg"
                        )),
                        hero_url: Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_hero.jpg"
                        )),
                        logo_url: Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/logo.png"
                        )),
                        icon_url: None,
                        franchise_options: Vec::new(),
                    })
                })
                .collect();
            rank_search_results(rank_query, &mut results, &std::collections::HashSet::new());
            Ok(results)
        }
        "launchbox" => {
            let client = http_client()?;
            let encoded = percent_encode(trimmed);
            let search_url = format!("https://gamesdb.launchbox-app.com/games/results/{encoded}");
            let resp = get_with_429_retry(&client, &search_url, None)
                .await
                .map_err(|e| format!("LaunchBox search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("LaunchBox returned HTTP {}", resp.status()));
            }
            let html = crate::artwork::read_response_text_limited(resp, MAX_METADATA_BODY_BYTES)
                .await
                .map_err(|e| format!("Failed to read LaunchBox search HTML: {e}"))?;
            let urls: Vec<String> = parse_launchbox_search_results(&html)
                .into_iter()
                .take(25)
                .collect();
            let total_urls = urls.len();

            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
            let mut join_set = tokio::task::JoinSet::new();
            for (idx, detail_url) in urls.into_iter().enumerate() {
                let permit_sem = std::sync::Arc::clone(&sem);
                let client_clone = client.clone();
                join_set.spawn(async move {
                    let Ok(_permit) = permit_sem.acquire_owned().await else {
                        return None;
                    };
                    let detail_resp = get_with_429_retry(&client_clone, &detail_url, None)
                        .await
                        .ok()?;
                    if !detail_resp.status().is_success() {
                        return None;
                    }
                    let detail_html = crate::artwork::read_response_text_limited(
                        detail_resp,
                        MAX_METADATA_BODY_BYTES,
                    )
                    .await
                    .ok()?;
                    let (meta, art) = parse_launchbox_detail_page(&detail_html, &detail_url);
                    let external_id = meta.external_id.unwrap_or_else(|| detail_url.clone());
                    let title = meta.title?;
                    let cover_url = art.posters.first().map(|c| c.url.clone());
                    Some((
                        idx,
                        MetadataSearchResult {
                            source: "launchbox".to_string(),
                            external_id,
                            title,
                            release_date: meta.release_date,
                            release_year: meta.release_year,
                            developer: meta.developer,
                            publisher: meta.publisher,
                            description: meta.description,
                            franchise_options: meta.franchise_name.clone().into_iter().collect(),
                            franchise_name: meta.franchise_name,
                            external_franchise_id: None,
                            controller_support: None,
                            cover_thumb_url: cover_url.clone(),
                            cover_url,
                            hero_url: art.heroes.first().map(|c| c.url.clone()),
                            logo_url: art.logos.first().map(|c| c.url.clone()),
                            icon_url: None,
                        },
                    ))
                });
            }

            let mut results: Vec<(usize, MetadataSearchResult)> = Vec::new();
            while let Some(res) = join_set.join_next().await {
                if let Ok(Some(item)) = res {
                    results.push(item);
                }
            }
            if total_urls > 0 && results.is_empty() {
                return Err("LaunchBox detail requests failed for all search results".to_string());
            }
            results.sort_by_key(|(idx, _)| *idx);
            let mut ranked: Vec<MetadataSearchResult> =
                results.into_iter().map(|(_, r)| r).collect();
            rank_search_results(rank_query, &mut ranked, &std::collections::HashSet::new());
            Ok(ranked)
        }
        "steamgriddb" => {
            let api_key = credentials::get_secret("steamgriddb_api_key")
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    "SteamGridDB API key not configured in Settings -> Metadata".to_string()
                })?;
            let client = http_client()?;
            let encoded = percent_encode(&trimmed.replace('/', " "));
            let resp = get_with_429_retry(
                &client,
                &format!("https://www.steamgriddb.com/api/v2/search/autocomplete/{encoded}"),
                Some(api_key.trim()),
            )
            .await
            .map_err(|e| format!("SteamGridDB search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("SteamGridDB returned HTTP {}", resp.status()));
            }
            let body: SgdbSearchResponse =
                crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES)
                    .await
                    .map_err(|e| format!("Failed to parse SteamGridDB search: {e}"))?;
            let games: Vec<SgdbGame> = body.data.unwrap_or_default().into_iter().take(30).collect();

            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
            let mut join_set = tokio::task::JoinSet::new();
            for (idx, g) in games.into_iter().enumerate() {
                let permit_sem = std::sync::Arc::clone(&sem);
                let client_clone = client.clone();
                let key = api_key.trim().to_string();
                join_set.spawn(async move {
                    let Ok(_permit) = permit_sem.acquire_owned().await else {
                        return None;
                    };
                    let mut cover_url = None;
                    let mut cover_thumb_url = None;
                    let preview_urls = [
                        format!(
                            "https://www.steamgriddb.com/api/v2/grids/game/{}?dimensions=600x900,342x482,660x930&types=static&humor=false&epilepsy=false&limit=1",
                            g.id
                        ),
                        format!(
                            "https://www.steamgriddb.com/api/v2/grids/game/{}?types=static&humor=false&epilepsy=false&limit=1",
                            g.id
                        ),
                    ];
                    for url in preview_urls {
                        if let Ok(gr) = get_with_429_retry(&client_clone, &url, Some(&key)).await {
                            if gr.status().is_success() {
                                if let Ok(assets) = crate::artwork::read_response_json_limited::<SgdbAssetResponse>(
                                    gr,
                                    MAX_METADATA_BODY_BYTES,
                                )
                                .await
                                {
                                    if let Some(first) =
                                        assets.data.and_then(|d| d.into_iter().next())
                                    {
                                        cover_thumb_url =
                                            first.thumb.or_else(|| Some(first.url.clone()));
                                        cover_url = Some(first.url);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let (release_date, release_year) = g
                        .release_date
                        .filter(|&ts| ts != 0)
                        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                        .map(|dt| (Some(dt.format("%Y-%m-%d").to_string()), Some(dt.year())))
                        .unwrap_or((None, None));
                    Some((
                        idx,
                        MetadataSearchResult {
                            source: "steamgriddb".to_string(),
                            external_id: g.id.to_string(),
                            title: g.name.unwrap_or_default(),
                            release_date,
                            release_year,
                            developer: None,
                            publisher: None,
                            description: None,
                            franchise_name: None,
                            external_franchise_id: None,
                            controller_support: None,
                            cover_url,
                            cover_thumb_url,
                            hero_url: None,
                            logo_url: None,
                            icon_url: None,
                            franchise_options: Vec::new(),
                        },
                    ))
                });
            }

            let mut results: Vec<(usize, MetadataSearchResult)> = Vec::new();
            while let Some(res) = join_set.join_next().await {
                if let Ok(Some(item)) = res {
                    results.push(item);
                }
            }
            results.sort_by_key(|(idx, _)| *idx);
            let mut ranked: Vec<MetadataSearchResult> =
                results.into_iter().map(|(_, r)| r).collect();
            rank_search_results(rank_query, &mut ranked, &std::collections::HashSet::new());
            Ok(ranked)
        }
        other => Err(format!("Unsupported metadata search source '{other}'")),
    }
}

/// Fetches full details and media URLs for a selected search result before applying it.
pub async fn enrich_search_result_details(result: &MetadataSearchResult) -> MetadataSearchResult {
    let mut enriched = result.clone();
    match result.source.trim().to_ascii_lowercase().as_str() {
        "steam" => {
            let sid = result.external_id.trim();
            if is_ascii_digits(sid) {
                if let Ok(Some(meta)) = fetch_steam_appdetails(sid).await {
                    if enriched.description.is_none() {
                        enriched.description = meta.description;
                    }
                    if enriched.release_date.is_none() {
                        enriched.release_date = meta.release_date;
                    }
                    if enriched.release_year.is_none() {
                        enriched.release_year = meta.release_year;
                    }
                    if enriched.developer.is_none() {
                        enriched.developer = meta.developer;
                    }
                    if enriched.publisher.is_none() {
                        enriched.publisher = meta.publisher;
                    }
                    if enriched.controller_support.is_none() {
                        enriched.controller_support = meta.controller_support;
                    }
                    if enriched.cover_url.is_none() {
                        enriched.cover_url = meta.steam_poster_url;
                    }
                    if enriched.hero_url.is_none() {
                        enriched.hero_url = meta.steam_hero_url;
                    }
                    if enriched.logo_url.is_none() {
                        enriched.logo_url = meta.steam_logo_url;
                    }
                }
            }
        }
        "gog" => {
            let pid = result.external_id.trim();
            if is_ascii_digits(pid) {
                if let Ok(Some((meta, art))) = fetch_gog_product_details(pid).await {
                    if enriched.description.is_none() {
                        enriched.description = meta.description;
                    }
                    if enriched.release_date.is_none() {
                        enriched.release_date = meta.release_date;
                    }
                    if enriched.release_year.is_none() {
                        enriched.release_year = meta.release_year;
                    }
                    if enriched.developer.is_none() {
                        enriched.developer = meta.developer;
                    }
                    if enriched.publisher.is_none() {
                        enriched.publisher = meta.publisher;
                    }
                    if enriched.controller_support.is_none() {
                        enriched.controller_support = meta.controller_support;
                    }
                    if enriched.franchise_name.is_none() {
                        enriched.franchise_name = meta.franchise_name;
                    }
                    if let Some(p) = art.posters.first() {
                        enriched.cover_url = Some(p.url.clone());
                    } else if enriched.cover_url.is_none() {
                        enriched.cover_url = meta.steam_poster_url;
                    }
                    if let Some(h) = art.heroes.first() {
                        enriched.hero_url = Some(h.url.clone());
                    } else if enriched.hero_url.is_none() {
                        enriched.hero_url = meta.steam_hero_url;
                    }
                    if enriched.logo_url.is_none() {
                        enriched.logo_url =
                            art.logos.first().map(|c| c.url.clone()).or(meta.steam_logo_url);
                    }
                    enriched.icon_url = None;
                }
            }
        }
        "steamgriddb" => {
            let gid = result.external_id.trim();
            if is_ascii_digits(gid) {
                if let Ok(Some(api_key)) = credentials::get_secret("steamgriddb_api_key") {
                    let key = api_key.trim();
                    if !key.is_empty() {
                        if let Ok(client) = http_client() {
                            let fetch_first = |endpoint: String| {
                                let client = client.clone();
                                let key = key.to_string();
                                async move {
                                    let r = get_with_429_retry(&client, &endpoint, Some(&key))
                                        .await
                                        .ok()?;
                                    if !r.status().is_success() {
                                        return None;
                                    }
                                    crate::artwork::read_response_json_limited::<SgdbAssetResponse>(
                                        r,
                                        MAX_METADATA_BODY_BYTES,
                                    )
                                    .await
                                    .ok()
                                    .and_then(|b| b.data)
                                    .and_then(|d| d.into_iter().next())
                                    .map(|a| a.url)
                                }
                            };
                            let fetch_first_portrait = |endpoint: String| {
                                let client = client.clone();
                                let key = key.to_string();
                                async move {
                                    let r = get_with_429_retry(&client, &endpoint, Some(&key))
                                        .await
                                        .ok()?;
                                    if !r.status().is_success() {
                                        return None;
                                    }
                                    crate::artwork::read_response_json_limited::<SgdbAssetResponse>(
                                        r,
                                        MAX_METADATA_BODY_BYTES,
                                    )
                                    .await
                                    .ok()
                                    .and_then(|b| b.data)
                                    .and_then(|d| {
                                        d.into_iter().find(|a| match (a.width, a.height) {
                                            (Some(w), Some(h)) if w > 0 && h > 0 => h > w,
                                            _ => false,
                                        })
                                    })
                                    .map(|a| a.url)
                                }
                            };
                            let need_cover = enriched.cover_url.is_none();
                            let need_hero = enriched.hero_url.is_none();
                            let need_logo = enriched.logo_url.is_none();
                            let fetch_cover = async {
                                if !need_cover {
                                    return None;
                                }
                                let primary = fetch_first(format!(
                                    "https://www.steamgriddb.com/api/v2/grids/game/{gid}?dimensions=600x900,342x482,660x930&types=static&humor=false&epilepsy=false&limit=1"
                                ))
                                .await;
                                if primary.is_some() {
                                    primary
                                } else {
                                    fetch_first_portrait(format!(
                                        "https://www.steamgriddb.com/api/v2/grids/game/{gid}?types=static&humor=false&epilepsy=false"
                                    ))
                                    .await
                                }
                            };
                            let fetch_hero = async {
                                if !need_hero {
                                    return None;
                                }
                                fetch_first(format!(
                                    "https://www.steamgriddb.com/api/v2/heroes/game/{gid}?types=static&humor=false&epilepsy=false&limit=1"
                                ))
                                .await
                            };
                            let fetch_logo = async {
                                if !need_logo {
                                    return None;
                                }
                                fetch_first(format!(
                                    "https://www.steamgriddb.com/api/v2/logos/game/{gid}?types=static&humor=false&epilepsy=false&limit=1"
                                ))
                                .await
                            };
                            let (cover, hero, logo) = tokio::join!(fetch_cover, fetch_hero, fetch_logo);
                            if enriched.cover_url.is_none() {
                                enriched.cover_url = cover;
                            }
                            if enriched.hero_url.is_none() {
                                enriched.hero_url = hero;
                            }
                            if enriched.logo_url.is_none() {
                                enriched.logo_url = logo;
                            }
                            enriched.icon_url = None;
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let cleaned = clean_game_title(&enriched.title);

    if enriched.controller_support.as_deref() != Some("controller") && !cleaned.is_empty() {
        let steam_id = if result.source.trim().eq_ignore_ascii_case("steam") {
            Some(result.external_id.trim())
        } else {
            None
        };
        let gog_id = if result.source.trim().eq_ignore_ascii_case("gog") {
            Some(result.external_id.trim())
        } else {
            None
        };
        if let Ok(Some(support)) =
            fetch_pcgw_controller_support_with_ids(&cleaned, enriched.release_year, steam_id, gog_id)
                .await
        {
            enriched.controller_support = Some(support);
        }
    }

    if enriched.franchise_name.is_none() && !cleaned.is_empty() {
        if result.source.trim().to_ascii_lowercase() != "igdb" {
            if let Some(igdb_meta) = query_single_metadata_source(
                "igdb",
                &cleaned,
                enriched.release_year,
                None,
                None,
                false,
            )
            .await
            {
                if enriched.franchise_name.is_none() {
                    enriched.franchise_name = igdb_meta.franchise_name;
                }
                if enriched.external_franchise_id.is_none() {
                    enriched.external_franchise_id = igdb_meta.external_franchise_id;
                }
            }
        }
        if enriched.franchise_name.is_none() {
            if let Ok(Some((franchise, qid))) =
                fetch_wikidata_series(&cleaned, enriched.release_year, false).await
            {
                enriched.franchise_name = Some(franchise);
                if enriched.external_franchise_id.is_none() {
                    enriched.external_franchise_id = Some(qid);
                }
            }
        }
    }

    if let Some(ref f) = enriched.franchise_name {
        let trimmed = f.trim();
        if !trimmed.is_empty()
            && !enriched
                .franchise_options
                .iter()
                .any(|existing| existing.trim().eq_ignore_ascii_case(trimmed))
        {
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
    let cleaned = clean_game_title(title);
    if cleaned.trim().is_empty() {
        return Ok((
            FetchedMetadata {
                source: source.trim().to_ascii_lowercase(),
                ..Default::default()
            },
            ArtworkCandidates::default(),
        ));
    }

    let source_key = source.trim().to_ascii_lowercase();
    let (mut meta, art) = match source_key.as_str() {
        "default" => {
            // META-25: fetch_game_metadata_with_route_and_art already runs Wikidata fallback.
            let (meta, art) = fetch_game_metadata_with_route_and_art(
                title,
                release_year,
                steam_app_id,
                gog_product_id,
                is_rom,
                route,
            )
            .await?;
            return Ok((
                meta,
                if need_artwork {
                    art
                } else {
                    ArtworkCandidates::default()
                },
            ));
        }
        "gog" => {
            let details = if let Some(pid) = gog_product_id.map(str::trim).filter(|s| !s.is_empty())
            {
                fetch_gog_product_details(pid).await?
            } else {
                fetch_from_gog_with_year(&cleaned, release_year, is_rom).await?
            };
            match details {
                Some((meta, art)) => (
                    meta,
                    if need_artwork {
                        art
                    } else {
                        ArtworkCandidates::default()
                    },
                ),
                None => (
                    FetchedMetadata {
                        source: "gog".to_string(),
                        ..Default::default()
                    },
                    ArtworkCandidates::default(),
                ),
            }
        }
        "steam" | "steam_store" => {
            let details = if let Some(sid) = steam_app_id.map(str::trim).filter(|s| !s.is_empty()) {
                fetch_steam_appdetails(sid).await?
            } else {
                let candidates = search_metadata_by_source(&cleaned, "steam").await?;
                let exact_matches: Vec<_> = candidates
                    .into_iter()
                    .filter(|c| is_title_match(&cleaned, &c.title))
                    .take(5)
                    .collect();
                let mut fetched: Vec<FetchedMetadata> = Vec::new();
                for cand in exact_matches {
                    if let Ok(Some(meta)) = fetch_steam_appdetails(&cand.external_id).await {
                        fetched.push(meta);
                    }
                }
                let best_idx = pick_best_by_year_rule(
                    &fetched,
                    is_rom,
                    release_year,
                    |m| m.release_year,
                    |m| {
                        m.release_date
                            .as_deref()
                            .and_then(normalize_release_date_iso)
                            .unwrap_or_else(|| "9999-99-99".to_string())
                    },
                );
                best_idx.and_then(|i| fetched.into_iter().nth(i))
            };
            match details {
                Some(meta) => {
                    let art = if need_artwork {
                        let mut art = steam_cdn_candidates(meta.external_id.as_deref());
                        if art.posters.is_empty() {
                            if let Some(ref url) = meta.steam_poster_url {
                                art.posters.push(ArtworkCandidate {
                                    url: url.clone(),
                                    thumb_url: None,
                                    width: None,
                                    height: None,
                                    source: "steam".to_string(),
                                });
                            }
                        }
                        if art.heroes.is_empty() {
                            if let Some(ref url) = meta.steam_hero_url {
                                art.heroes.push(ArtworkCandidate {
                                    url: url.clone(),
                                    thumb_url: None,
                                    width: None,
                                    height: None,
                                    source: "steam".to_string(),
                                });
                            }
                        }
                        if art.logos.is_empty() {
                            if let Some(ref url) = meta.steam_logo_url {
                                art.logos.push(ArtworkCandidate {
                                    url: url.clone(),
                                    thumb_url: None,
                                    width: None,
                                    height: None,
                                    source: "steam".to_string(),
                                });
                            }
                        }
                        art
                    } else {
                        ArtworkCandidates::default()
                    };
                    (meta, art)
                }
                None => (
                    FetchedMetadata {
                        source: "steam".to_string(),
                        ..Default::default()
                    },
                    ArtworkCandidates::default(),
                ),
            }
        }
        "igdb" => {
            let client_id = credentials::get_secret("igdb_client_id")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    "IGDB Client ID / Secret not configured in Settings -> Metadata".to_string()
                })?;
            let client_secret = credentials::get_secret("igdb_client_secret")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    "IGDB Client ID / Secret not configured in Settings -> Metadata".to_string()
                })?;
            match fetch_from_igdb_with_rule(
                client_id.trim(),
                client_secret.trim(),
                &cleaned,
                release_year,
                is_rom,
            )
            .await?
            {
                Some((meta, art)) => (
                    meta,
                    if need_artwork {
                        art
                    } else {
                        ArtworkCandidates::default()
                    },
                ),
                None => (
                    FetchedMetadata {
                        source: "igdb".to_string(),
                        ..Default::default()
                    },
                    ArtworkCandidates::default(),
                ),
            }
        }
        "launchbox" => match fetch_from_launchbox_with_year(&cleaned, release_year, is_rom).await? {
            Some((meta, art)) => (
                meta,
                if need_artwork {
                    art
                } else {
                    ArtworkCandidates::default()
                },
            ),
            None => (
                FetchedMetadata {
                    source: "launchbox".to_string(),
                    ..Default::default()
                },
                ArtworkCandidates::default(),
            ),
        },
        "steamgriddb" => {
            let art = if need_artwork {
                fetch_artwork_by_source_with_year(
                    &cleaned,
                    "steamgriddb",
                    steam_app_id,
                    release_year,
                    is_rom,
                )
                .await?
            } else {
                ArtworkCandidates::default()
            };
            (
                FetchedMetadata {
                    source: "steamgriddb".to_string(),
                    ..Default::default()
                },
                art,
            )
        }
        other => return Err(format!("Unsupported metadata source '{other}'")),
    };

    // META-25: Apply need_controller, need_franchise, and is_rom consistently across all non-default sources.
    if need_controller {
        if is_rom {
            meta.controller_support = Some("controller".to_string());
        } else if meta.controller_support.as_deref() != Some("controller") {
            let effective_steam_id = steam_app_id
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    if meta.source == "steam" {
                        meta.external_id.as_deref()
                    } else {
                        None
                    }
                });
            let effective_gog_id = gog_product_id
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    if meta.source == "gog" {
                        meta.external_id.as_deref()
                    } else {
                        None
                    }
                });
            if let Ok(Some(support)) = fetch_pcgw_controller_support_with_ids(
                &cleaned,
                meta.release_year.or(release_year),
                effective_steam_id,
                effective_gog_id,
            )
            .await
            {
                meta.controller_support = Some(support);
            }
        }
    }

    if need_franchise && meta.franchise_name.is_none() && source_key != "steamgriddb" {
        let effective_year = meta.release_year.or(release_year);
        if let Ok(Some((franchise, qid))) =
            fetch_wikidata_series(&cleaned, effective_year, is_rom).await
        {
            meta.franchise_name = Some(franchise);
            if meta.external_franchise_id.is_none() {
                meta.external_franchise_id = Some(qid);
            }
        }
    }

    Ok((meta, art))
}
