use super::{
    clean_game_title, extract_year_from_str, get_with_429_retry, http_client, is_ascii_digits,
    is_title_match, parse_retry_after_capped, percent_encode, pick_best_by_year_rule,
    MAX_METADATA_BODY_BYTES,
};
use regex::Regex;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// PCGamingWiki Cargo API (Keyless Controller Support Fallback)
// ---------------------------------------------------------------------------

pub(super) fn parse_pcgw_controller_row(row: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let full = row
        .get("Full controller support")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let partial = row
        .get("Controller support")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let is_positive = |v: &str| {
        matches!(
            v,
            "true" | "yes" | "partial" | "native" | "limited" | "full"
        )
    };
    let is_negative = |v: &str| matches!(v, "false" | "no");

    if is_positive(&full) || is_positive(&partial) {
        Some("controller".to_string())
    } else if is_negative(&full) && is_negative(&partial) {
        Some("km_only".to_string())
    } else {
        None
    }
}

async fn query_pcgw_controller_exact(
    client: &reqwest::Client,
    page_name: &str,
) -> Result<Option<String>, String> {
    let escaped = escape_cargo_value(page_name);
    let where_clause = format!("_pageName='{escaped}'");
    const BACKOFF_MS: [u64; 2] = [500, 1200];
    let mut attempt = 0usize;
    let resp = loop {
        let r = client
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
        if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < BACKOFF_MS.len() {
            let delay = parse_retry_after_capped(r.headers(), BACKOFF_MS[attempt]);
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
    let Some(row) = val
        .pointer("/cargoquery/0/title")
        .and_then(|v| v.as_object())
    else {
        return Ok(None);
    };

    Ok(parse_pcgw_controller_row(row))
}

async fn resolve_pcgamingwiki_page_name(
    client: &reqwest::Client,
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
) -> Result<Option<String>, String> {
    if let Some(sid) = steam_app_id.map(str::trim).filter(|s| is_ascii_digits(s)) {
        let escaped = escape_cargo_value(sid);
        let where_clause = format!("Steam_AppID HOLDS '{escaped}'");
        if let Some(page) =
            query_pcgw_infobox_where(client, &where_clause, release_year, is_rom).await?
        {
            return Ok(Some(page));
        }
    }
    if let Some(gid) = gog_product_id.map(str::trim).filter(|s| is_ascii_digits(s)) {
        let escaped = escape_cargo_value(gid);
        let where_clause = format!("GOGcom_ID HOLDS '{escaped}'");
        if let Some(page) =
            query_pcgw_infobox_where(client, &where_clause, release_year, is_rom).await?
        {
            return Ok(Some(page));
        }
    }
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() {
        return Ok(None);
    }
    let escaped = escape_cargo_value(trimmed_title);
    if let Some(page) =
        query_pcgw_infobox_where(client, &format!("_pageName='{escaped}'"), release_year, is_rom)
            .await?
    {
        return Ok(Some(page));
    }
    let cleaned = clean_game_title(trimmed_title);
    if !cleaned.is_empty() && cleaned != trimmed_title {
        let escaped_clean = escape_cargo_value(&cleaned);
        if let Some(page) = query_pcgw_infobox_where(
            client,
            &format!("_pageName='{escaped_clean}'"),
            release_year,
            is_rom,
        )
        .await?
        {
            return Ok(Some(page));
        }
    }
    let search_query = if cleaned.is_empty() {
        trimmed_title
    } else {
        cleaned.as_str()
    };
    let search_url = format!(
        "https://www.pcgamingwiki.com/w/api.php?action=query&list=search&srsearch={}&srlimit=10&format=json",
        percent_encode(search_query)
    );
    let resp = get_with_429_retry(client, &search_url, None)
        .await
        .map_err(|e| format!("PCGamingWiki search failed: {e}"))?;
    if resp.status().is_success() {
        let val: serde_json::Value =
            crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
        if let Some(results) = val.pointer("/query/search").and_then(|v| v.as_array()) {
            return Ok(select_pcgw_search_match_with_rule(
                trimmed_title,
                results,
                release_year,
                is_rom,
            ));
        }
    }
    Ok(None)
}

pub(super) async fn fetch_pcgw_controller_support_with_ids(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
) -> Result<Option<String>, String> {
    let client = http_client()?;
    if let Some(res) = query_pcgw_controller_exact(&client, title).await? {
        return Ok(Some(res));
    }

    let base_title = clean_game_title(title);
    if !base_title.is_empty() && base_title != title.trim() {
        if let Some(res) = query_pcgw_controller_exact(&client, &base_title).await? {
            return Ok(Some(res));
        }
    }

    if let Some(page_name) = resolve_pcgamingwiki_page_name(
        &client,
        title,
        release_year,
        steam_app_id,
        gog_product_id,
        false,
    )
    .await?
    {
        if page_name != title.trim() && page_name != base_title {
            return query_pcgw_controller_exact(&client, &page_name).await;
        }
    }

    Ok(None)
}

#[allow(dead_code)]
async fn fetch_pcgw_controller_support(title: &str) -> Result<Option<String>, String> {
    fetch_pcgw_controller_support_with_ids(title, None, None, None).await
}

pub(super) fn escape_cargo_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "''")
}


pub(super) fn format_pcgw_wiki_url(page_name: &str) -> Option<String> {
    let trimmed = page_name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let underscored = trimmed.replace(' ', "_");
    Some(format!(
        "https://www.pcgamingwiki.com/wiki/{}",
        percent_encode(&underscored)
    ))
}

fn pick_pcgw_candidate_strict(
    candidates: &[(String, Option<i32>)],
    release_year: Option<i32>,
    is_rom: bool,
    prefer_untagged_when_no_year: bool,
) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }
    if is_rom {
        let idx = pick_best_by_year_rule(candidates, true, None, |(_, y)| *y, |_| 0)?;
        return Some(candidates[idx].0.clone());
    }
    if let Some(target_year) = release_year {
        // META-10: Exact -> ±1 -> unknown year -> None (never return an explicit year conflict).
        let eligible: Vec<&(String, Option<i32>)> = candidates
            .iter()
            .filter(|(_, y)| match y {
                None => true,
                Some(got) => (*got - target_year).abs() <= 1,
            })
            .collect();
        if eligible.is_empty() {
            return None;
        }
        let idx = pick_best_by_year_rule(
            &eligible,
            false,
            Some(target_year),
            |(_, y)| *y,
            |_| 0,
        )?;
        return Some(eligible[idx].0.clone());
    }
    if prefer_untagged_when_no_year {
        if let Some((page, _)) = candidates.iter().find(|(_, y)| y.is_none()) {
            return Some(page.clone());
        }
    }
    let idx = pick_best_by_year_rule(candidates, false, None, |(_, y)| *y, |_| 0)?;
    Some(candidates[idx].0.clone())
}

pub(super) fn extract_pcgw_page_from_cargo_rows_with_rule(
    rows: &[serde_json::Value],
    release_year: Option<i32>,
    is_rom: bool,
) -> Option<String> {
    let mut candidates: Vec<(String, Option<i32>)> = Vec::new();
    for row in rows {
        let Some(obj) = row.get("title").and_then(|v| v.as_object()) else {
            continue;
        };
        let page = obj
            .get("_pageName")
            .or_else(|| obj.get("Page"))
            .or_else(|| obj.get("PageName"))
            .or_else(|| obj.get(" pageName"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(page_name) = page else {
            continue;
        };
        let row_year = obj
            .get("Released")
            .and_then(|v| v.as_str())
            .and_then(extract_year_from_str);
        candidates.push((page_name.to_string(), row_year));
    }

    pick_pcgw_candidate_strict(&candidates, release_year, is_rom, false)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn extract_pcgw_page_from_cargo_rows(
    rows: &[serde_json::Value],
    release_year: Option<i32>,
) -> Option<String> {
    extract_pcgw_page_from_cargo_rows_with_rule(rows, release_year, false)
}

fn split_trailing_year_suffix(title: &str) -> (&str, Option<i32>) {
    static YEAR_SUFFIX_RE: OnceLock<Regex> = OnceLock::new();
    let re = YEAR_SUFFIX_RE.get_or_init(|| Regex::new(r"^(.*?)\s*\((\d{4})\)\s*$").unwrap());
    if let Some(cap) = re.captures(title.trim()) {
        if let (Some(base), Some(year_m)) = (cap.get(1), cap.get(2)) {
            if let Ok(year) = year_m.as_str().parse::<i32>() {
                return (base.as_str().trim(), Some(year));
            }
        }
    }
    (title.trim(), None)
}

pub(super) fn select_pcgw_search_match_with_rule(
    query: &str,
    results: &[serde_json::Value],
    release_year: Option<i32>,
    is_rom: bool,
) -> Option<String> {
    let cleaned_query = clean_game_title(query);
    let mut exact_matches: Vec<(String, Option<i32>)> = Vec::new();
    for item in results {
        let Some(candidate_title) = item
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let (base_title, cand_year) = split_trailing_year_suffix(candidate_title);
        if is_title_match(query, candidate_title)
            || is_title_match(query, base_title)
            || (!cleaned_query.is_empty()
                && (is_title_match(&cleaned_query, candidate_title)
                    || is_title_match(&cleaned_query, base_title)))
        {
            exact_matches.push((candidate_title.to_string(), cand_year));
        }
    }

    pick_pcgw_candidate_strict(&exact_matches, release_year, is_rom, true)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn select_pcgw_search_match(
    query: &str,
    results: &[serde_json::Value],
    release_year: Option<i32>,
) -> Option<String> {
    select_pcgw_search_match_with_rule(query, results, release_year, false)
}

async fn query_pcgw_infobox_where(
    client: &reqwest::Client,
    where_clause: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<Option<String>, String> {
    const BACKOFF_MS: [u64; 2] = [500, 1200];
    let mut attempt = 0usize;
    let resp = loop {
        let r = client
            .get("https://www.pcgamingwiki.com/w/api.php")
            .query(&[
                ("action", "cargoquery"),
                ("tables", "Infobox_game"),
                ("fields", "_pageName=Page,Released"),
                ("where", where_clause),
                ("format", "json"),
                ("limit", "10"),
            ])
            .send()
            .await
            .map_err(|e| format!("PCGamingWiki Cargo request failed: {e}"))?;
        if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < BACKOFF_MS.len() {
            let delay = parse_retry_after_capped(r.headers(), BACKOFF_MS[attempt]);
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
    let Some(rows) = val.get("cargoquery").and_then(|v| v.as_array()) else {
        return Ok(None);
    };
    Ok(extract_pcgw_page_from_cargo_rows_with_rule(
        rows,
        release_year,
        is_rom,
    ))
}

/// Resolves a game's PCGamingWiki article URL via the Cargo API using the unified
/// REQ-01 release-year vs ROM-earliest matching rule.
pub async fn resolve_pcgamingwiki_url_with_year(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
) -> Result<Option<String>, String> {
    let client = http_client()?;
    let page = resolve_pcgamingwiki_page_name(
        &client,
        title,
        release_year,
        steam_app_id,
        gog_product_id,
        is_rom,
    )
    .await?;
    Ok(page.and_then(|p| format_pcgw_wiki_url(&p)))
}

/// Resolves a game's PCGamingWiki article URL via the Cargo API using
/// `Steam_AppID`, `GOGcom_ID`, exact `_pageName`, and finally normalized exact
/// title matching against MediaWiki search results.
pub async fn resolve_pcgamingwiki_url(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
) -> Result<Option<String>, String> {
    resolve_pcgamingwiki_url_with_year(title, release_year, steam_app_id, gog_product_id, false).await
}
