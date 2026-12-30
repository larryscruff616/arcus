use super::{
    extract_year_from_str, get_with_429_retry, http_client, is_title_match, normalize_non_empty,
    normalize_release_date_iso, parse_retry_after_capped, parse_steam_controller_support,
    percent_encode, pick_best_by_year_rule, simplify_search_query, strip_html_tags,
    MAX_METADATA_BODY_BYTES,
};
use crate::models::FetchedMetadata;

// ---------------------------------------------------------------------------
// 4. Steam Store API (Keyless)
// ---------------------------------------------------------------------------

pub(super) fn pick_best_steam_app_by_year(
    candidates: &[(String, Option<i32>, Option<String>)],
    release_year: Option<i32>,
    is_rom: bool,
) -> Option<String> {
    let best_idx = pick_best_by_year_rule(
        candidates,
        is_rom,
        release_year,
        |(_, year, _)| *year,
        |(_, _, date)| date.as_deref().unwrap_or("9999-99-99").to_string(),
    )?;
    Some(candidates[best_idx].0.clone())
}

pub(super) async fn search_steam_app_id_with_year(
    title: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<Option<String>, String> {
    let client = http_client()?;
    let run_query = |search_term: &str| {
        let client = client.clone();
        let term = search_term.to_string();
        let target = title.to_string();
        async move {
            let search_url = format!(
                "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
                percent_encode(&term)
            );
            let resp = get_with_429_retry(&client, &search_url, None)
                .await
                .map_err(|e| format!("Steam storesearch failed: {e}"))?;

            if !resp.status().is_success() {
                return Ok::<_, String>(None);
            }
            let val: serde_json::Value =
                crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
            let matched_ids: Vec<String> = val
                .get("items")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter(|item| {
                            // META-07: Only match actual Steam apps (exclude DLC/bundles/soundtracks).
                            item.get("type").and_then(|v| v.as_str()) == Some("app")
                        })
                        .filter(|item| {
                            item.get("name")
                                .and_then(|n| n.as_str())
                                .map(|name| is_title_match(&target, name))
                                .unwrap_or(false)
                        })
                        .filter_map(|item| item.get("id").and_then(|id| id.as_u64()))
                        .map(|id| id.to_string())
                        .collect()
                })
                .unwrap_or_default();

            if matched_ids.is_empty() {
                return Ok(None);
            }
            if matched_ids.len() == 1 || (release_year.is_none() && !is_rom) {
                return Ok(matched_ids.into_iter().next());
            }

            // REQ-01: Disambiguate multiple exact Steam title matches using release year rule.
            let mut dated: Vec<(String, Option<i32>, Option<String>)> = Vec::new();
            for app_id in matched_ids.into_iter().take(5) {
                if let Ok(Some(meta)) = fetch_steam_appdetails(&app_id).await {
                    dated.push((app_id, meta.release_year, meta.release_date));
                }
            }
            if dated.is_empty() {
                return Ok(None);
            }
            Ok(pick_best_steam_app_by_year(&dated, release_year, is_rom))
        }
    };

    let mut found = run_query(title).await?;
    if found.is_none() {
        let simplified = simplify_search_query(title);
        if !simplified.is_empty() && !simplified.eq_ignore_ascii_case(title.trim()) {
            found = run_query(&simplified).await?;
        }
    }
    Ok(found)
}

#[allow(dead_code)]
async fn search_steam_app_id(title: &str) -> Result<Option<String>, String> {
    search_steam_app_id_with_year(title, None, false).await
}

pub(super) async fn fetch_steam_appdetails(app_id: &str) -> Result<Option<FetchedMetadata>, String> {
    let client = http_client()?;
    let mut attempt = 0u8;
    let resp = loop {
        let r = client
            .get("https://store.steampowered.com/api/appdetails")
            .query(&[("appids", app_id), ("l", "english")])
            .send()
            .await
            .map_err(|e| format!("Steam appdetails failed: {e}"))?;

        if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < 2 {
            let delay = parse_retry_after_capped(r.headers(), 2500);
            attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        break r;
    };

    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: serde_json::Value =
        crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
    let entry = match val.get(app_id) {
        Some(e) if e.get("success").and_then(|s| s.as_bool()) == Some(true) => e,
        _ => return Ok(None),
    };
    let Some(data) = entry.get("data") else {
        return Ok(None);
    };
    if let Some(app_type) = data.get("type").and_then(|v| v.as_str()) {
        if !app_type.eq_ignore_ascii_case("game") {
            return Ok(None);
        }
    }

    let controller_support = Some(parse_steam_controller_support(data));

    // META-13: Normalize Steam release_date to strict ISO YYYY-MM-DD (None for "Coming soon"/unparseable).
    let release_date = data
        .get("release_date")
        .and_then(|r| r.get("date"))
        .and_then(|d| d.as_str())
        .and_then(normalize_release_date_iso);
    let release_year = release_date.as_deref().and_then(extract_year_from_str);
    let description = data
        .get("short_description")
        .and_then(|v| v.as_str())
        .map(|s| s.replace("%CDN_HOST_MEDIA_SSL%", "steamcdn-a.akamaihd.net"))
        .map(|s| strip_html_tags(&s))
        .filter(|s| !s.is_empty());

    let poster_candidate = format!(
        "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_600x900_2x.jpg"
    );
    let hero_candidate = format!(
        "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_hero.jpg"
    );
    let logo_candidate = format!(
        "https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/logo.png"
    );

    let verify_url = |url: String| {
        let client = client.clone();
        async move {
            let ok = client
                .head(&url)
                .timeout(std::time::Duration::from_secs(3))
                .send()
                .await
                .map(|r| r.status().is_success())
                .unwrap_or(false);
            if ok {
                Some(url)
            } else {
                None
            }
        }
    };
    let (steam_poster_url, steam_hero_url, steam_logo_url) = tokio::join!(
        verify_url(poster_candidate),
        verify_url(hero_candidate),
        verify_url(logo_candidate),
    );

    Ok(Some(FetchedMetadata {
        title: normalize_non_empty(data.get("name").and_then(|v| v.as_str())),
        franchise_name: None,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
        developer: normalize_non_empty(
            data.get("developers")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str()),
        ),
        publisher: normalize_non_empty(
            data.get("publishers")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str()),
        ),
        controller_support,
        is_non_numbered_mainline: false,
        source: "steam".to_string(),
        external_id: Some(app_id.to_string()),
        steam_poster_url,
        steam_hero_url,
        steam_logo_url,
        icon_url: None,
    }))
}

