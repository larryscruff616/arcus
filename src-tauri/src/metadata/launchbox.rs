use super::{
    extract_year_from_str, get_with_429_retry, html_unescape, http_client, is_title_match,
    normalize_non_empty, normalize_release_date_iso, percent_encode, pick_best_by_year_rule,
    simplify_search_query, strip_html_tags, MAX_METADATA_BODY_BYTES,
};
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata};
use regex::Regex;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// 2. LaunchBox Games Database (Keyless HTML Scraper)
// ---------------------------------------------------------------------------

pub fn parse_launchbox_search_results(html: &str) -> Vec<String> {
    static RESULT_RE: OnceLock<Regex> = OnceLock::new();
    let re = RESULT_RE
        .get_or_init(|| Regex::new(r#"href="(/games/details/(\d+)[^"]*)""#).unwrap());
    let mut urls = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for cap in re.captures_iter(html) {
        if let (Some(m), Some(id_m)) = (cap.get(1), cap.get(2)) {
            if seen_ids.insert(id_m.as_str().to_string()) {
                let path = m.as_str();
                urls.push(format!("https://gamesdb.launchbox-app.com{path}"));
            }
        }
    }
    urls
}


fn extract_launchbox_overview(html: &str) -> Option<String> {
    static OPEN_OVERVIEW_RE: OnceLock<Regex> = OnceLock::new();
    let open_re = OPEN_OVERVIEW_RE.get_or_init(|| {
        Regex::new(r#"(?is)<(div|p|section|article)\b[^>]*\bclass="[^"]*overview[^"]*"[^>]*>"#)
            .unwrap()
    });
    let cap = open_re.captures(html)?;
    let tag_name = cap.get(1)?.as_str().to_ascii_lowercase();
    let content_start = cap.get(0)?.end();
    let rest = &html[content_start..];

    let tag_token_re = Regex::new(&format!(
        r"(?is)<(/?){}\b[^>]*>",
        regex::escape(&tag_name)
    ))
    .ok()?;
    let mut depth = 1usize;
    let mut end_idx = None;
    for m in tag_token_re.find_iter(rest) {
        let token = m.as_str();
        if token.starts_with("</") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                end_idx = Some(m.start());
                break;
            }
        } else if !token.ends_with("/>") {
            depth += 1;
        }
    }
    let inner = end_idx.map(|i| &rest[..i]).unwrap_or(rest);
    let cleaned = strip_html_tags(inner);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

pub fn parse_launchbox_detail_page(html: &str, page_url: &str) -> (FetchedMetadata, ArtworkCandidates) {
    static H1_RE: OnceLock<Regex> = OnceLock::new();
    static OG_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static ROW_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static ALT_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static SRC_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static ID_RE: OnceLock<Regex> = OnceLock::new();

    let h1_re = H1_RE.get_or_init(|| Regex::new(r"(?is)<h1[^>]*>(.*?)</h1>").unwrap());
    let og_title_re = OG_TITLE_RE
        .get_or_init(|| Regex::new(r#"(?is)<meta[^>]+property="og:title"[^>]+content="([^"]+)""#).unwrap());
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
                .filter(|s| !s.is_empty())
        });

    let mut release_date = None;
    let mut fallback_release_year = None;
    let mut developer = None;
    let mut publisher = None;
    let mut franchise_name = None;
    let mut description = extract_launchbox_overview(html);

    for cap in row_re.captures_iter(html) {
        let label = strip_html_tags(&cap[1]).to_ascii_lowercase();
        let value = strip_html_tags(&cap[2]);
        let Some(value) = normalize_non_empty(Some(&value)) else {
            continue;
        };
        if label.contains("release date") && release_date.is_none() {
            release_date = normalize_release_date_iso(&value);
            if release_date.is_none() && fallback_release_year.is_none() {
                fallback_release_year = extract_year_from_str(&value);
            }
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
        let alt_full = alt_attr_re
            .captures(tag)
            .and_then(|c| c.get(1))
            .map(|a| a.as_str().to_ascii_lowercase())
            .unwrap_or_default();
        // META-09: Strip leading "<game title> - " prefix so game titles containing
        // "background", "logo", or "fanart" don't misclassify artwork.
        let alt = alt_full
            .split_once(" - ")
            .map(|(_, rest)| rest)
            .unwrap_or(alt_full.as_str());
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
        } else if (alt.contains("box - front") || alt.contains("box front") || alt.contains("cover"))
            && !alt.contains("back cover")
            && !alt.contains("box - back")
            && !alt.contains("box back")
        {
            if !art.posters.iter().any(|c| c.url == cand.url) {
                art.posters.push(cand);
            }
        } else if alt.contains("fanart") || alt.contains("background") {
            if !art.heroes.iter().any(|c| c.url == cand.url) {
                art.heroes.push(cand);
            }
        }
    }

    let release_year = release_date
        .as_deref()
        .and_then(extract_year_from_str)
        .or(fallback_release_year);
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
        icon_url: None,
    };

    (meta, art)
}


fn metadata_completeness_score(m: &FetchedMetadata) -> u8 {
    (m.steam_poster_url.is_some() as u8)
        + (m.description.is_some() as u8)
        + (m.franchise_name.is_some() as u8)
        + (m.developer.is_some() as u8)
        + (m.publisher.is_some() as u8)
}

pub(super) fn pick_best_launchbox_match(
    matches: Vec<(FetchedMetadata, ArtworkCandidates)>,
    release_year: Option<i32>,
    is_rom: bool,
) -> Option<(FetchedMetadata, ArtworkCandidates)> {
    let best_idx = pick_best_by_year_rule(
        &matches,
        is_rom,
        release_year,
        |(m, _)| m.release_year,
        |(m, _)| {
            let date_key = m
                .release_date
                .as_deref()
                .and_then(normalize_release_date_iso)
                .unwrap_or_else(|| "9999-99-99".to_string());
            (date_key, std::cmp::Reverse(metadata_completeness_score(m)))
        },
    )?;
    matches.into_iter().nth(best_idx)
}

pub(super) async fn fetch_from_launchbox_with_year(
    title: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let run_query = |search_term: &str| {
        let encoded = percent_encode(search_term);
        let search_url = format!("https://gamesdb.launchbox-app.com/games/results/{encoded}");
        let client = client.clone();
        async move {
            let resp = get_with_429_retry(&client, &search_url, None)
                .await
                .map_err(|e| format!("LaunchBox search failed: {e}"))?;

            if !resp.status().is_success() {
                return Ok::<_, String>(None);
            }

            let html = crate::artwork::read_response_text_limited(resp, MAX_METADATA_BODY_BYTES)
                .await
                .map_err(|e| format!("Failed to read LaunchBox search HTML: {e}"))?;
            let candidates: Vec<String> = parse_launchbox_search_results(&html)
                .into_iter()
                .take(12)
                .collect();

            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
            let mut join_set = tokio::task::JoinSet::new();
            let target_title = title.to_string();
            for detail_url in candidates {
                let permit_sem = std::sync::Arc::clone(&sem);
                let client_clone = client.clone();
                let target_clone = target_title.clone();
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
                    if meta
                        .title
                        .as_deref()
                        .map(|t| is_title_match(&target_clone, t))
                        .unwrap_or(false)
                    {
                        Some((meta, art))
                    } else {
                        None
                    }
                });
            }

            let mut matches: Vec<(FetchedMetadata, ArtworkCandidates)> = Vec::new();
            while let Some(res) = join_set.join_next().await {
                if let Ok(Some(item)) = res {
                    matches.push(item);
                }
            }

            Ok(pick_best_launchbox_match(matches, release_year, is_rom))
        }
    };

    let mut best = run_query(title).await?;
    if best.is_none() {
        let simplified = simplify_search_query(title);
        if !simplified.is_empty() && !simplified.eq_ignore_ascii_case(title.trim()) {
            best = run_query(&simplified).await?;
        }
    }
    Ok(best)
}

#[allow(dead_code)]
async fn fetch_from_launchbox(
    title: &str,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    fetch_from_launchbox_with_year(title, None, false).await
}
