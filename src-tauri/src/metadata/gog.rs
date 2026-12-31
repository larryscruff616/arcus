use super::{
    clean_game_title, extract_year_from_str, get_gog_with_429_retry, get_with_429_retry,
    http_client, is_title_match, normalize_non_empty, normalize_release_date_iso,
    parse_gog_features_controller_support, percent_encode, pick_best_by_year_rule,
    simplify_search_query, strip_html_tags, MAX_METADATA_BODY_BYTES,
};
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata};
use regex::Regex;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// 3. GOG Catalog API & Storefront Pipeline (Keyless, Playnite-grade)
// ---------------------------------------------------------------------------

/// Strips leading GOG promotional banner blocks (`<a>...</a>` or `<div>...</div>`
/// containing an `<img>` from `items.gog.com/(promobanners|autumn|fall|summer|winter)/`)
/// plus any immediately following `<hr>` / `<br>` tags before HTML stripping.
pub fn remove_gog_description_promos(html: &str) -> String {
    static PROMO_SRC_RE: OnceLock<Regex> = OnceLock::new();
    static LEADING_A_RE: OnceLock<Regex> = OnceLock::new();
    static LEADING_DIV_RE: OnceLock<Regex> = OnceLock::new();
    static LEADING_SEP_RE: OnceLock<Regex> = OnceLock::new();

    let promo_src_re = PROMO_SRC_RE.get_or_init(|| {
        Regex::new(r#"(?i)<img\b[^>]*\bsrc=["']https://items\.gog\.com/(?:promobanners|autumn|fall|summer|winter)/"#).unwrap()
    });
    let leading_a_re = LEADING_A_RE.get_or_init(|| Regex::new(r"(?is)^\s*<a\b[^>]*>.*?</a>").unwrap());
    let leading_div_re = LEADING_DIV_RE.get_or_init(|| Regex::new(r"(?is)^\s*<div\b[^>]*>.*?</div>").unwrap());
    let leading_sep_re = LEADING_SEP_RE.get_or_init(|| Regex::new(r"(?is)^\s*(?:<hr\b[^>]*/?>|<br\b[^>]*/?>)\s*").unwrap());

    let mut current = html;
    loop {
        let trimmed = current.trim_start();
        let matched_len = if let Some(m) = leading_a_re.find(trimmed) {
            if promo_src_re.is_match(m.as_str()) && strip_html_tags(m.as_str()).is_empty() {
                Some(m.end())
            } else {
                None
            }
        } else if let Some(m) = leading_div_re.find(trimmed) {
            if promo_src_re.is_match(m.as_str()) && strip_html_tags(m.as_str()).is_empty() {
                Some(m.end())
            } else {
                None
            }
        } else {
            None
        };

        let Some(len) = matched_len else {
            break;
        };
        let mut rest = &trimmed[len..];
        while let Some(sep) = leading_sep_re.find(rest) {
            rest = &rest[sep.end()..];
        }
        current = rest;
    }

    current.to_string()
}

/// Extracts `cardProduct` JSON object from a GOG store page's `window.productcardData = { ... }` script block.
pub fn parse_gog_productcard_data(html: &str) -> Option<serde_json::Value> {
    let marker = "window.productcardData";
    let start_idx = html.find(marker)?;
    let after_marker = &html[start_idx + marker.len()..];
    let eq_idx = after_marker.find('=')?;
    let after_eq = after_marker[eq_idx + 1..].trim_start();

    let json_slice = if after_eq.starts_with('{') {
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escape = false;
        let mut end_pos = None;
        for (i, ch) in after_eq.char_indices() {
            if in_string {
                if escape {
                    escape = false;
                } else if ch == '\\' {
                    escape = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end_pos = Some(i + ch.len_utf8());
                        break;
                    }
                }
                _ => {}
            }
        }
        &after_eq[..end_pos?]
    } else if let Some(end_marker) = after_eq.find("window.activeFeatures") {
        after_eq[..end_marker].trim().trim_end_matches(';').trim()
    } else {
        return None;
    };

    let val: serde_json::Value = serde_json::from_str(json_slice).ok()?;
    if let Some(cp) = val.get("cardProduct") {
        Some(cp.clone())
    } else {
        Some(val)
    }
}

pub(super) fn normalize_gog_img(s: &str) -> String {
    let base = if s.starts_with("//") {
        format!("https:{s}")
    } else {
        s.to_string()
    };
    base.replace("_{formatter}", "")
        .replace("{formatter}", "ggvgm")
        .replace("{ext}", "jpg")
}

pub(super) fn is_rejected_gog_icon_url(u: &str) -> bool {
    let lower = u.to_ascii_lowercase();
    lower.contains("_sbicon")
        || lower.contains("menu_notification_av")
        || lower.contains("_icon.")
        || lower.contains("_icon_")
        || lower.contains("/icon/")
}

pub(super) fn extract_gog_game_store_url(product_card_url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(product_card_url.trim()).ok()?;
    let segments: Vec<&str> = parsed.path_segments()?.collect();
    let game_pos = segments.iter().position(|seg| *seg == "game")?;
    let slug = segments.get(game_pos + 1).copied().filter(|s| !s.is_empty())?;
    let rest: Vec<&str> = segments[game_pos..].iter().copied().filter(|s| !s.is_empty()).collect();
    if rest.len() < 2 || slug.is_empty() {
        return None;
    }
    Some(format!("https://www.gog.com/en/{}", rest.join("/")))
}

fn push_gog_art(list: &mut Vec<ArtworkCandidate>, raw: Option<&str>, prepend: bool) {
    if let Some(s) = raw.filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s)) {
        super::push_artwork_candidate(list, normalize_gog_img(s), "gog", prepend);
    }
}

fn json_first_str(val: &serde_json::Value, ptr: &str) -> Option<String> {
    normalize_non_empty(val.pointer(ptr).and_then(|v| v.as_str()))
}

fn extract_gog_series(product: &serde_json::Value) -> Option<String> {
    product.get("series").and_then(|s| {
        s.as_str()
            .or_else(|| s.get("name").and_then(|n| n.as_str()))
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(String::from)
    })
}

async fn fetch_gog_json(client: &reqwest::Client, url: &str) -> Option<serde_json::Value> {
    let resp = get_gog_with_429_retry(client, url).await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES)
        .await
        .ok()
}

async fn fetch_gog_text(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = get_gog_with_429_retry(client, url).await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    crate::artwork::read_response_text_limited(resp, MAX_METADATA_BODY_BYTES)
        .await
        .ok()
}

fn build_gog_fetched_metadata(
    external_id: Option<String>,
    title: Option<String>,
    franchise_name: Option<String>,
    release_date: Option<String>,
    description: Option<String>,
    developer: Option<String>,
    publisher: Option<String>,
    controller_support: Option<String>,
    art: &ArtworkCandidates,
) -> FetchedMetadata {
    let release_year = release_date.as_deref().and_then(extract_year_from_str);
    FetchedMetadata {
        title,
        franchise_name,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
        developer,
        publisher,
        controller_support,
        is_non_numbered_mainline: false,
        source: "gog".to_string(),
        external_id,
        steam_poster_url: art.posters.first().map(|c| c.url.clone()),
        steam_hero_url: art.heroes.first().map(|c| c.url.clone()),
        steam_logo_url: art.logos.first().map(|c| c.url.clone()),
        icon_url: None,
    }
}

pub(super) async fn fetch_gog_product_details(
    product_id: &str,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let detail_url = format!("https://api.gog.com/products/{product_id}?expand=description&locale=en");
    let resp = get_gog_with_429_retry(&client, &detail_url)
        .await
        .map_err(|e| format!("GOG product details request failed: {e}"))?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let dv: serde_json::Value =
        crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
    let title = normalize_non_empty(dv.get("title").and_then(|v| v.as_str()));
    let clean_gog_desc = |ptr: &str| {
        dv.pointer(ptr)
            .and_then(|v| v.as_str())
            .map(remove_gog_description_promos)
            .map(|s| strip_html_tags(&s))
            .filter(|s| !s.is_empty())
    };
    let description = clean_gog_desc("/description/lead")
        .or_else(|| clean_gog_desc("/description/full"));
    let mut release_date = dv
        .get("release_date")
        .and_then(|v| v.as_str())
        .and_then(normalize_release_date_iso);
    let mut developer: Option<String> = None;
    let mut publisher: Option<String> = None;
    let mut controller_support: Option<String> = None;
    let mut franchise_name: Option<String> = None;

    let mut art = ArtworkCandidates::default();
    push_gog_art(
        &mut art.heroes,
        dv.pointer("/images/background").and_then(|v| v.as_str()),
        false,
    );
    // Do NOT put v1 images/logo2x or images/logo into art.logos (opaque rectangular box).

    // 4. Query GOG v2 games endpoint for official high-res vertical cover, hero, logo, icon, dev/pub.
    let v2_url = format!("https://api.gog.com/v2/games/{product_id}");
    if let Some(vv) = fetch_gog_json(&client, &v2_url).await {
        push_gog_art(
            &mut art.posters,
            vv.pointer("/_links/boxArtImage/href").and_then(|v| v.as_str()),
            false,
        );
        push_gog_art(
            &mut art.heroes,
            vv.pointer("/_links/backgroundImage/href").and_then(|v| v.as_str()),
            true,
        );
        push_gog_art(
            &mut art.logos,
            vv.pointer("/_links/logo/href").and_then(|v| v.as_str()),
            true,
        );
        if developer.is_none() {
            developer = json_first_str(&vv, "/_embedded/developers/0/name");
        }
        if publisher.is_none() {
            publisher = json_first_str(&vv, "/_embedded/publishers/0/name");
        }
        if controller_support.is_none() {
            controller_support = parse_gog_features_controller_support(&vv);
        }
        if release_date.is_none() {
            release_date = vv
                .pointer("/_embedded/product/globalReleaseDate")
                .or_else(|| vv.get("globalReleaseDate"))
                .or_else(|| vv.get("releaseDate"))
                .and_then(|v| v.as_str())
                .and_then(normalize_release_date_iso);
        }
        if franchise_name.is_none() {
            franchise_name = json_first_str(&vv, "/_embedded/series/name");
        }
    }

    // 5. Scrape GOG store page productcardData for vertical boxArtImage, cropped hero, and missing fields.
    if let Some(store_url) = dv
        .pointer("/links/product_card")
        .and_then(|v| v.as_str())
        .and_then(extract_gog_game_store_url)
    {
        if let Some(card) = fetch_gog_text(&client, &store_url)
            .await
            .and_then(|html| parse_gog_productcard_data(&html))
        {
            push_gog_art(
                &mut art.posters,
                card.get("boxArtImage").and_then(|v| v.as_str()),
                true,
            );
            if let Some(bg_raw) = card
                .get("galaxyBackgroundImage")
                .or_else(|| card.get("backgroundImage"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
            {
                let mut bg_url = normalize_gog_img(bg_raw);
                // META-08: Only append _bg_crop_1920x655.jpg to unformatted hash filenames.
                if bg_url.ends_with(".jpg") {
                    let filename = bg_url.rsplit('/').next().unwrap_or("");
                    let stem = filename.strip_suffix(".jpg").unwrap_or("");
                    if !stem.is_empty() && !stem.contains('_') {
                        bg_url = format!("{}_bg_crop_1920x655.jpg", &bg_url[..bg_url.len() - 4]);
                    }
                }
                super::push_artwork_candidate(&mut art.heroes, bg_url, "gog", true);
            }
            if developer.is_none() {
                developer = normalize_non_empty(
                    card.pointer("/developers/0/name")
                        .or_else(|| card.pointer("/developers/0"))
                        .and_then(|v| v.as_str()),
                );
            }
            if publisher.is_none() {
                publisher = normalize_non_empty(
                    card.pointer("/publishers/0/name")
                        .or_else(|| card.pointer("/publishers/0"))
                        .and_then(|v| v.as_str()),
                );
            }
            if release_date.is_none() {
                release_date = card
                    .get("globalReleaseDate")
                    .and_then(|v| v.as_str())
                    .and_then(normalize_release_date_iso);
            }
            if controller_support.is_none() {
                controller_support = parse_gog_features_controller_support(&card);
            }
        }
    }

    // 6. Best-effort vertical cover from catalog endpoint if still empty.
    if art.posters.is_empty() {
        if let Some(ref t) = title {
            let cleaned_t = clean_game_title(t);
            let encoded = percent_encode(&cleaned_t);
            let cat_url = format!(
                "https://catalog.gog.com/v1/catalog?query=like:{encoded}&limit=10&productType=in:game,pack"
            );
            if let Ok(cr) = get_with_429_retry(&client, &cat_url, None).await {
                if cr.status().is_success() {
                    if let Ok(cv) = crate::artwork::read_response_json_limited::<serde_json::Value>(
                        cr,
                        MAX_METADATA_BODY_BYTES,
                    )
                    .await
                    {
                        let known_year = release_date.as_deref().and_then(extract_year_from_str);
                        if let Some(prod) =
                            cv.get("products").and_then(|v| v.as_array()).and_then(|arr| {
                                // META-21: Prefer exact_id match in a first pass.
                                arr.iter()
                                    .find(|p| {
                                        p.get("id")
                                            .and_then(super::json_id_string)
                                            .as_deref()
                                            == Some(product_id)
                                    })
                                    .cloned()
                                    .or_else(|| {
                                        pick_best_gog_product(arr, &cleaned_t, known_year, false)
                                    })
                            })
                        {
                            push_gog_art(
                                &mut art.posters,
                                prod.get("coverVertical").and_then(|v| v.as_str()),
                                true,
                            );
                            // META-21: Only insert coverHorizontal if art.heroes is empty.
                            if art.heroes.is_empty() {
                                push_gog_art(
                                    &mut art.heroes,
                                    prod.get("coverHorizontal").and_then(|v| v.as_str()),
                                    false,
                                );
                            }
                            if developer.is_none() {
                                developer = json_first_str(&prod, "/developers/0");
                            }
                            if publisher.is_none() {
                                publisher = json_first_str(&prod, "/publishers/0");
                            }
                            if release_date.is_none() {
                                release_date = prod
                                    .get("releaseDate")
                                    .and_then(|v| v.as_str())
                                    .and_then(normalize_release_date_iso);
                            }
                            if controller_support.is_none() {
                                controller_support = parse_gog_features_controller_support(&prod);
                            }
                        }
                    }
                }
            }
        }
    }

    let meta = build_gog_fetched_metadata(
        Some(product_id.to_string()),
        title,
        franchise_name,
        release_date,
        description,
        developer,
        publisher,
        controller_support,
        &art,
    );
    Ok(Some((meta, art)))
}

pub(super) fn pick_best_gog_product(
    products: &[serde_json::Value],
    target_title: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Option<serde_json::Value> {
    let matches: Vec<&serde_json::Value> = products
        .iter()
        .filter(|p| {
            p.get("title")
                .and_then(|v| v.as_str())
                .map(|pt| is_title_match(target_title, pt))
                .unwrap_or(false)
        })
        .collect();
    let best_idx = pick_best_by_year_rule(
        &matches,
        is_rom,
        release_year,
        |p| {
            p.get("releaseDate")
                .and_then(|v| v.as_str())
                .and_then(normalize_release_date_iso)
                .as_deref()
                .and_then(extract_year_from_str)
        },
        |p| {
            let is_pack = p
                .get("productType")
                .and_then(|v| v.as_str())
                .map(|t| !t.eq_ignore_ascii_case("game"))
                .unwrap_or(false);
            let date_key = p
                .get("releaseDate")
                .and_then(|v| v.as_str())
                .and_then(normalize_release_date_iso)
                .unwrap_or_else(|| "9999-99-99".to_string());
            (is_pack, date_key)
        },
    )?;
    Some(matches[best_idx].clone())
}

pub(super) async fn fetch_from_gog_with_year(
    title: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let cleaned_title = clean_game_title(title);
    let find_product = |search_term: &str| {
        let encoded = percent_encode(search_term);
        let url = format!(
            "https://catalog.gog.com/v1/catalog?query=like:{encoded}&limit=15&productType=in:game,pack"
        );
        let client = client.clone();
        let target_title = cleaned_title.clone();
        async move {
            let resp = get_with_429_retry(&client, &url, None)
                .await
                .map_err(|e| format!("GOG catalog request failed: {e}"))?;
            if !resp.status().is_success() {
                return Ok::<_, String>(None);
            }

            let val: serde_json::Value =
                crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
            Ok(val
                .get("products")
                .and_then(|v| v.as_array())
                .and_then(|arr| pick_best_gog_product(arr, &target_title, release_year, is_rom)))
        }
    };

    let mut matched = find_product(&cleaned_title).await?;
    if matched.is_none() {
        let simplified = simplify_search_query(&cleaned_title);
        if !simplified.is_empty() && !simplified.eq_ignore_ascii_case(cleaned_title.trim()) {
            matched = find_product(&simplified).await?;
        }
    }
    let Some(ref product) = matched else {
        return Ok(None);
    };

    let product_id = product.get("id").and_then(super::json_id_string);
    let catalog_title = normalize_non_empty(product.get("title").and_then(|v| v.as_str()));
    let catalog_release_date = product
        .get("releaseDate")
        .and_then(|v| v.as_str())
        .and_then(normalize_release_date_iso);
    let catalog_controller_support = parse_gog_features_controller_support(product);
    let catalog_developer = json_first_str(product, "/developers/0");
    let catalog_publisher = json_first_str(product, "/publishers/0");
    let catalog_franchise_name = extract_gog_series(product);

    let cover_raw = product
        .get("coverVertical")
        .or_else(|| product.get("boxArtImage"))
        .and_then(|v| v.as_str());
    let hero_raw = product.get("coverHorizontal").and_then(|v| v.as_str());

    if let Some(ref pid) = product_id {
        if let Ok(Some((mut meta, mut art))) = fetch_gog_product_details(pid).await {
            if meta.title.is_none() {
                meta.title = catalog_title;
            }
            if meta.release_date.is_none() {
                meta.release_date = catalog_release_date;
                meta.release_year = meta
                    .release_date
                    .as_deref()
                    .and_then(extract_year_from_str);
            }
            if meta.controller_support.is_none() {
                meta.controller_support = catalog_controller_support;
            }
            if meta.developer.is_none() {
                meta.developer = catalog_developer;
            }
            if meta.publisher.is_none() {
                meta.publisher = catalog_publisher;
            }
            if meta.franchise_name.is_none() {
                meta.franchise_name = catalog_franchise_name;
            }
            if art.posters.is_empty() {
                push_gog_art(&mut art.posters, cover_raw, false);
                if meta.steam_poster_url.is_none() {
                    meta.steam_poster_url = art.posters.first().map(|c| c.url.clone());
                }
            }
            if art.heroes.is_empty() {
                push_gog_art(&mut art.heroes, hero_raw, false);
                if meta.steam_hero_url.is_none() {
                    meta.steam_hero_url = art.heroes.first().map(|c| c.url.clone());
                }
            }
            return Ok(Some((meta, art)));
        }
    }

    let mut art = ArtworkCandidates::default();
    push_gog_art(&mut art.posters, cover_raw, false);
    push_gog_art(&mut art.heroes, hero_raw, false);
    if let Some(screenshots) = product.get("screenshots").and_then(|v| v.as_array()) {
        for s in screenshots.iter().take(4) {
            if let Some(url) = s.as_str().filter(|s| !s.is_empty()) {
                super::push_artwork_candidate(&mut art.heroes, normalize_gog_img(url), "gog", false);
            }
        }
    }

    let meta = build_gog_fetched_metadata(
        product_id,
        catalog_title,
        catalog_franchise_name,
        catalog_release_date,
        None,
        catalog_developer,
        catalog_publisher,
        catalog_controller_support,
        &art,
    );
    Ok(Some((meta, art)))
}
