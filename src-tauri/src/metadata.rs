//! Lean metadata & artwork pipeline for Arcus.
//!
//! Supports all 5 configurable sources in priority order:
//! - `steam` (keyless Steam Store API + official Steam CDN)
//! - `igdb` (Twitch OAuth via DPAPI + IGDB v4 API + cover/artwork URLs)
//! - `launchbox` (keyless LaunchBox Games Database HTML scraping)
//! - `gog` (keyless GOG Catalog API + product details)
//! - `steamgriddb` (user API key via DPAPI — posters, heroes, clear logos)
//!
//! Plus zero-key **Wikidata** (`P179`) franchise fallback and **PCGamingWiki**
//! Cargo API controller-support fallback.

use crate::credentials;
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata, MetadataSearchResult};
use chrono::{DateTime, Datelike, Utc};
use regex::Regex;
use serde::Deserialize;
use std::sync::OnceLock;

const DEFAULT_USER_AGENT: &str = "Arcus-Launcher/0.2.0 (+https://github.com/arcus-launcher/arcus)";

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(DEFAULT_USER_AGENT)
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Strips trademark/copyright symbols (`®`, `™`, `©`, `℠`, `(R)`, `(TM)`, `(C)`,
/// case-insensitive) and collapses whitespace.
pub fn strip_trademark_symbols(raw: &str) -> String {
    static TRADEMARK_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();

    let tm_re = TRADEMARK_RE.get_or_init(|| Regex::new(r"(?i)[®™©℠]|\((?:r|tm|c)\)").unwrap());
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

    let stripped = tm_re.replace_all(raw, "");
    multi_space_re.replace_all(stripped.trim(), " ").to_string()
}

/// Cleans edition tags, trademarks, and region/dump tags from a game title
/// before querying external metadata providers.
pub fn clean_game_title(title: &str) -> String {
    static EDITION_RE: OnceLock<Regex> = OnceLock::new();
    static REGION_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();

    let region_re = REGION_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*(\[[^\]]*\]|\((?:",
            r"usa|europe|japan|world|pal|ntsc(?:-[jue])?|",
            r"(?:en|fr|de|es|it|ja|pt|ru|zh|ko)(?:,(?:en|fr|de|es|it|ja|pt|ru|zh|ko))*|",
            r"rev\s*[\w.]+|dis[ck]\s*\d+|beta\s*\d*|demo|proto(?:type)?|",
            r"v?\d+\.\d+(?:\.\d+)?[a-z]?",
            r")\))"
        ))
        .unwrap()
    });
    let edition_re = EDITION_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*[-:]?\s*\b(?:",
            r"game of the year edition|goty edition|goty|",
            r"definitive edition|complete edition|enhanced edition|",
            r"digital deluxe edition|deluxe edition|ultimate edition|standard edition|",
            r"collector'?s edition|special edition|gold edition|director'?s cut",
            r")\b\s*$"
        ))
        .unwrap()
    });
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s{2,}").unwrap());

    let mut s = strip_trademark_symbols(title);
    s = region_re.replace_all(&s, " ").to_string();
    s = edition_re.replace_all(&s, "").to_string();
    s = multi_space_re.replace_all(&s, " ").to_string();
    s.trim().trim_end_matches(&['-', ':'][..]).trim().to_string()
}

/// Strips combining diacritical marks and maps accented/extended Latin characters
/// to plain ASCII equivalents (case-preserving).
pub fn fold_diacritics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{0300}'..='\u{036F}' => continue,
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' => out.push('A'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => out.push('E'),
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => out.push('i'),
            'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => out.push('I'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => out.push('o'),
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => out.push('O'),
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => out.push('u'),
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => out.push('U'),
            'ý' | 'ÿ' | 'ŷ' => out.push('y'),
            'Ý' | 'Ÿ' | 'Ŷ' => out.push('Y'),
            'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
            'Ñ' | 'Ń' | 'Ņ' | 'Ň' => out.push('N'),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
            'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => out.push('C'),
            'ś' | 'ŝ' | 'ş' | 'š' => out.push('s'),
            'Ś' | 'Ŝ' | 'Ş' | 'Š' => out.push('S'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'Ź' | 'Ż' | 'Ž' => out.push('Z'),
            'ŕ' | 'ŗ' | 'ř' => out.push('r'),
            'Ŕ' | 'Ŗ' | 'Ř' => out.push('R'),
            'ď' | 'đ' => out.push('d'),
            'Ď' | 'Đ' => out.push('D'),
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => out.push('g'),
            'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => out.push('G'),
            'ĥ' | 'ħ' => out.push('h'),
            'Ĥ' | 'Ħ' => out.push('H'),
            'ĵ' => out.push('j'),
            'Ĵ' => out.push('J'),
            'ķ' => out.push('k'),
            'Ķ' => out.push('K'),
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => out.push('l'),
            'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => out.push('L'),
            'ţ' | 'ť' | 'ŧ' => out.push('t'),
            'Ţ' | 'Ť' | 'Ŧ' => out.push('T'),
            'ŵ' => out.push('w'),
            'Ŵ' => out.push('W'),
            'æ' => out.push_str("ae"),
            'Æ' => out.push_str("AE"),
            'œ' => out.push_str("oe"),
            'Œ' => out.push_str("OE"),
            'ß' => out.push_str("ss"),
            'þ' => out.push_str("th"),
            'Þ' => out.push_str("TH"),
            _ => out.push(c),
        }
    }
    out
}

/// Folds diacritics, strips trademark symbols and apostrophes, keeps dotted
/// acronyms intact (`"S.T.A.L.K.E.R."` -> `"STALKER"`), and collapses special
/// punctuation into clean single spaces for fallback provider searches.
pub fn simplify_search_query(raw: &str) -> String {
    static ACRONYM_RE: OnceLock<Regex> = OnceLock::new();
    let acronym_re = ACRONYM_RE.get_or_init(|| Regex::new(r"\b(?:[A-Za-z]\.){2,}[A-Za-z]?").unwrap());

    let stripped = strip_trademark_symbols(raw);
    let collapsed_acronyms = acronym_re.replace_all(&stripped, |caps: &regex::Captures| {
        caps[0].replace('.', "")
    });
    let folded = fold_diacritics(&collapsed_acronyms);
    let mut out = String::with_capacity(folded.len());
    let mut prev_space = true;
    for c in folded.chars() {
        if matches!(c, '\'' | '’' | '‘' | '`' | '´') {
            continue;
        }
        if c.is_alphanumeric() {
            out.push(c);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

fn normalize_exact_title(raw: &str) -> String {
    static REGION_DUMP_RE: OnceLock<Regex> = OnceLock::new();
    let region_dump_re = REGION_DUMP_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*(?:\[[^\]]*\]|\((?:",
            r"usa|europe|japan|world|pal|ntsc(?:-[jue])?|",
            r"(?:en|fr|de|es|it|ja|pt|ru|zh|ko)(?:,(?:en|fr|de|es|it|ja|pt|ru|zh|ko))*|",
            r"rev\s*[\da-z.]+|dis[ck]\s*\d+|beta\s*\d*|demo|proto(?:type)?|",
            r"(?:19|20)\d{2}",
            r")[^)]*\))"
        ))
        .unwrap()
    });

    let stripped = strip_trademark_symbols(raw);
    let no_tags = region_dump_re.replace_all(&stripped, " ");
    let folded = fold_diacritics(&no_tags);
    let lowered = folded
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '‘' | '`' | '´'))
        .collect::<String>()
        .to_lowercase()
        .replace('&', " and ");

    let mut out = String::with_capacity(lowered.len());
    let mut prev_space = true;
    for c in lowered.chars() {
        if c.is_alphanumeric() {
            out.push(c);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

fn canonicalize_numerals_for_match(normalized: &str) -> String {
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    tokens
        .iter()
        .enumerate()
        .map(|(idx, tok)| {
            if *tok == "x" {
                return (*tok).to_string();
            }
            if *tok == "i" {
                let prev = idx.checked_sub(1).and_then(|i| tokens.get(i)).copied();
                let is_pronoun = idx == 0
                    || matches!(
                        prev,
                        Some("and" | "or" | "with" | "to" | "for" | "am" | "if" | "that" | "when" | "as" | "like" | "than" | "but" | "so")
                    );
                if is_pronoun {
                    return (*tok).to_string();
                }
            }
            let is_roman = matches!(
                *tok,
                "i" | "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix"
                    | "xi" | "xii" | "xiii" | "xiv" | "xv" | "xvi" | "xvii"
                    | "xviii" | "xix" | "xx" | "xxi" | "xxii" | "xxiii" | "xxiv"
                    | "xxv" | "xxvi" | "xxvii" | "xxviii" | "xxix" | "xxx"
            );
            let is_arabic = !tok.is_empty() && tok.chars().all(|c| c.is_ascii_digit());
            if is_roman || is_arabic {
                if let Some(n) = crate::smart_match::parse_canonical_number(tok) {
                    return n.to_string();
                }
            }
            (*tok).to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns `true` when `candidate` is an exact normalized title match for
/// `query` (stripping trademark symbols and region/dump tags only, never
/// subtitles or edition names), with Roman↔Arabic numeral fallback.
pub fn is_title_match(query: &str, candidate: &str) -> bool {
    let a = normalize_exact_title(query);
    let b = normalize_exact_title(candidate);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    canonicalize_numerals_for_match(&a) == canonicalize_numerals_for_match(&b)
}

#[allow(dead_code)]
fn title_similarity_score(query: &str, candidate: &str) -> f64 {
    if is_title_match(query, candidate) {
        1.0
    } else {
        0.0
    }
}


/// Normalizes Steam `appdetails` JSON controller support to Arcus's 2-value
/// taxonomy: `"controller"` (Full id 28, Partial id 18, or `"full"`/`"partial"`)
/// or `"km_only"` when absent.
pub fn parse_steam_controller_support(data: &serde_json::Value) -> String {
    if let Some(cats) = data.get("categories").and_then(|v| v.as_array()) {
        for cat in cats {
            let id = cat.get("id").and_then(|v| v.as_u64());
            if matches!(id, Some(28) | Some(18)) {
                return "controller".to_string();
            }
            if let Some(desc) = cat.get("description").and_then(|v| v.as_str()) {
                let d = desc.to_ascii_lowercase();
                if d.contains("controller support") {
                    return "controller".to_string();
                }
            }
        }
    }

    if let Some(s) = data
        .get("controller_support")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase())
    {
        if s == "full" || s == "partial" {
            return "controller".to_string();
        }
    }

    "km_only".to_string()
}

/// Inspects GOG `/_embedded/features` and `/features` arrays; returns
/// `Some("controller")` if any entry (string or object with `id`, `slug`, or `name`)
/// contains `"controller"` (case-insensitive).
pub fn parse_gog_features_controller_support(val: &serde_json::Value) -> Option<String> {
    for ptr in ["/_embedded/features", "/features"] {
        if let Some(arr) = val.pointer(ptr).and_then(|v| v.as_array()) {
            for entry in arr {
                if let Some(s) = entry.as_str() {
                    if s.to_ascii_lowercase().contains("controller") {
                        return Some("controller".to_string());
                    }
                } else if let Some(obj) = entry.as_object() {
                    for key in ["id", "slug", "name"] {
                        if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
                            if s.to_ascii_lowercase().contains("controller") {
                                return Some("controller".to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn parse_month_name(raw: &str) -> Option<u32> {
    match raw.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

/// Normalizes release date strings (`"YYYY-MM-DD..."`, `"YYYY.MM.DD"`, `"YYYY/MM/DD"`,
/// `"May 17, 2011"`, `"17 May 2011"`, and ISO timestamps) to strict `"YYYY-MM-DD"`.
/// Returns `None` for empty or unparseable values.
pub fn normalize_release_date_iso(raw: &str) -> Option<String> {
    static YMD_RE: OnceLock<Regex> = OnceLock::new();
    static MDY_RE: OnceLock<Regex> = OnceLock::new();
    static DMY_RE: OnceLock<Regex> = OnceLock::new();

    let s = raw.trim();
    if s.is_empty() {
        return None;
    }

    let ymd_re = YMD_RE.get_or_init(|| {
        Regex::new(r"^(\d{4})[-./](\d{1,2})[-./](\d{1,2})(?:$|[T\s])").unwrap()
    });
    if let Some(cap) = ymd_re.captures(s) {
        let y: i32 = cap[1].parse().ok()?;
        let m: u32 = cap[2].parse().ok()?;
        let d: u32 = cap[3].parse().ok()?;
        let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
        return Some(date.format("%Y-%m-%d").to_string());
    }

    let mdy_re = MDY_RE.get_or_init(|| {
        Regex::new(r"(?i)^([a-z]+)\s+(\d{1,2}),?\s+(\d{4})$").unwrap()
    });
    if let Some(cap) = mdy_re.captures(s) {
        let m = parse_month_name(&cap[1])?;
        let d: u32 = cap[2].parse().ok()?;
        let y: i32 = cap[3].parse().ok()?;
        let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
        return Some(date.format("%Y-%m-%d").to_string());
    }

    let dmy_re = DMY_RE.get_or_init(|| {
        Regex::new(r"(?i)^(\d{1,2})\s+([a-z]+),?\s+(\d{4})$").unwrap()
    });
    if let Some(cap) = dmy_re.captures(s) {
        let d: u32 = cap[1].parse().ok()?;
        let m = parse_month_name(&cap[2])?;
        let y: i32 = cap[3].parse().ok()?;
        let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
        return Some(date.format("%Y-%m-%d").to_string());
    }

    None
}

/// Fetches lean metadata for a game by iterating through `enabled_sources` in
/// priority order and merging missing fields cleanly, with Wikidata (`P179`)
/// and PCGamingWiki fallbacks.
pub async fn fetch_game_metadata(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    is_rom: bool,
    enabled_sources: &[String],
) -> Result<FetchedMetadata, String> {
    let cleaned = clean_game_title(title);
    let mut meta = FetchedMetadata {
        title: Some(cleaned.clone()),
        release_year,
        controller_support: if is_rom {
            Some("controller".to_string())
        } else {
            None
        },
        source: "none".to_string(),
        ..Default::default()
    };

    let default_sources = [
        "steam".to_string(),
        "igdb".to_string(),
        "launchbox".to_string(),
        "gog".to_string(),
        "steamgriddb".to_string(),
    ];
    let sources: &[String] = if enabled_sources.is_empty() {
        &default_sources
    } else {
        enabled_sources
    };

    for src in sources {
        match src.trim().to_ascii_lowercase().as_str() {
            "igdb" => {
                if let (Ok(Some(client_id)), Ok(Some(client_secret))) = (
                    credentials::get_secret("igdb_client_id"),
                    credentials::get_secret("igdb_client_secret"),
                ) {
                    if !client_id.trim().is_empty() && !client_secret.trim().is_empty() {
                        if let Ok(Some((igdb_meta, _))) = fetch_from_igdb(
                            client_id.trim(),
                            client_secret.trim(),
                            &cleaned,
                            release_year,
                        )
                        .await
                        {
                            merge_missing(&mut meta, igdb_meta, is_rom);
                        }
                    }
                }
            }
            "steam" | "steam_store" => {
                let steam_meta = if let Some(app_id) = steam_app_id.filter(|s| !s.trim().is_empty())
                {
                    fetch_steam_appdetails(app_id.trim()).await.ok().flatten()
                } else if !is_rom {
                    match search_steam_app_id(&cleaned).await.ok().flatten() {
                        Some(found_id) => fetch_steam_appdetails(&found_id).await.ok().flatten(),
                        None => None,
                    }
                } else {
                    None
                };
                if let Some(sm) = steam_meta {
                    merge_missing(&mut meta, sm, is_rom);
                }
            }
            "launchbox" => {
                if let Ok(Some((lb_meta, _))) = fetch_from_launchbox(&cleaned).await {
                    merge_missing(&mut meta, lb_meta, is_rom);
                }
            }
            "gog" => {
                if let Ok(Some((gog_meta, _))) = fetch_from_gog(&cleaned).await {
                    merge_missing(&mut meta, gog_meta, is_rom);
                }
            }
            "steamgriddb" => {
                // SteamGridDB is artwork-only; handled by fetch_artwork_by_source.
            }
            _ => {}
        }
    }

    // Wikidata franchise fallback when no enabled source supplied a franchise.
    if meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned).await {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            if meta.source == "none" {
                meta.source = "wikidata".to_string();
            }
        }
    }

    // PCGamingWiki fallback for controller support on non-ROM PC games.
    if !is_rom && meta.controller_support.as_deref() != Some("controller") {
        if let Ok(Some(support)) = fetch_pcgw_controller_support(&cleaned).await {
            meta.controller_support = Some(support);
        }
    }

    // Final canonical normalization: only "controller" or "km_only".
    meta.controller_support = Some(if is_rom {
        "controller".to_string()
    } else {
        match meta.controller_support.as_deref() {
            Some("controller") | Some("full") | Some("partial") => "controller".to_string(),
            _ => "km_only".to_string(),
        }
    });

    Ok(meta)
}

async fn query_single_metadata_source_with_art(
    source: &str,
    cleaned_title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
) -> Option<(FetchedMetadata, ArtworkCandidates)> {
    match source.trim().to_ascii_lowercase().as_str() {
        "igdb" => {
            if let (Ok(Some(client_id)), Ok(Some(client_secret))) = (
                credentials::get_secret("igdb_client_id"),
                credentials::get_secret("igdb_client_secret"),
            ) {
                if !client_id.trim().is_empty() && !client_secret.trim().is_empty() {
                    return fetch_from_igdb(
                        client_id.trim(),
                        client_secret.trim(),
                        cleaned_title,
                        release_year,
                    )
                    .await
                    .ok()
                    .flatten();
                }
            }
            None
        }
        "steam" | "steam_store" => {
            let meta = if let Some(app_id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
                fetch_steam_appdetails(app_id.trim()).await.ok().flatten()
            } else if !is_rom {
                match search_steam_app_id(cleaned_title).await.ok().flatten() {
                    Some(found_id) => fetch_steam_appdetails(&found_id).await.ok().flatten(),
                    None => None,
                }
            } else {
                None
            };
            meta.map(|m| {
                let art = steam_cdn_candidates(m.external_id.as_deref().or(steam_app_id));
                (m, art)
            })
        }
        "launchbox" => fetch_from_launchbox(cleaned_title)
            .await
            .ok()
            .flatten(),
        "gog" => {
            if let Some(pid) = gog_product_id.filter(|s| !s.trim().is_empty()) {
                if let Ok(Some(pair)) = fetch_gog_product_details(pid.trim()).await {
                    return Some(pair);
                }
            }
            fetch_from_gog(cleaned_title).await.ok().flatten()
        }
        _ => None,
    }
}

async fn query_single_metadata_source(
    source: &str,
    cleaned_title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
) -> Option<FetchedMetadata> {
    query_single_metadata_source_with_art(
        source,
        cleaned_title,
        release_year,
        steam_app_id,
        gog_product_id,
        is_rom,
    )
    .await
    .map(|(m, _)| m)
}

fn resolve_artwork_provider(
    override_opt: Option<&str>,
    default_provider: &str,
    primary_key: &str,
) -> String {
    let raw = override_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_provider)
        .trim()
        .to_ascii_lowercase();
    if raw == "same" || raw.is_empty() {
        primary_key.to_string()
    } else {
        raw
    }
}

fn resolve_artwork_field_providers(
    route: &crate::models::SourceMetadataRoute,
) -> (String, String, String) {
    let primary_key = route.primary.trim().to_ascii_lowercase();
    let base_artwork = route.artwork.trim();
    let cover = resolve_artwork_provider(route.cover_artwork.as_deref(), base_artwork, &primary_key);
    let hero = resolve_artwork_provider(route.hero_artwork.as_deref(), base_artwork, &primary_key);
    let logo = resolve_artwork_provider(route.logo_artwork.as_deref(), "steamgriddb", &primary_key);
    (cover, hero, logo)
}

fn unique_artwork_providers_to_fetch(
    cover_provider: &str,
    hero_provider: &str,
    logo_provider: &str,
    skip_provider: Option<&str>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in [cover_provider, hero_provider, logo_provider] {
        let norm = p.trim().to_ascii_lowercase();
        if norm.is_empty() || norm == "none" {
            continue;
        }
        if let Some(skip) = skip_provider {
            if norm == skip {
                continue;
            }
        }
        if !out.iter().any(|existing| existing == &norm) {
            out.push(norm);
        }
    }
    out
}

/// Fetches metadata for a game using an explicit per-source routing rule
/// (primary source, optional fallback, and per-field cover/hero/logo artwork
/// sources), with early-stop when core metadata + poster are already present.
pub async fn fetch_game_metadata_with_route(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
    route: &crate::models::SourceMetadataRoute,
) -> Result<FetchedMetadata, String> {
    fetch_game_metadata_with_route_and_art(
        title,
        release_year,
        steam_app_id,
        gog_product_id,
        is_rom,
        route,
    )
    .await
    .map(|(meta, _)| meta)
}

async fn fetch_artwork_by_source_with_ids(
    cleaned_title: &str,
    source: &str,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    allow_steam_fallback_for_sgdb: bool,
) -> Result<ArtworkCandidates, String> {
    if source.trim().eq_ignore_ascii_case("gog") {
        if let Some(pid) = gog_product_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(Some((_, art))) = fetch_gog_product_details(pid).await {
                return Ok(art);
            }
        }
    }
    if source.trim().eq_ignore_ascii_case("steamgriddb") && !allow_steam_fallback_for_sgdb {
        if let Ok(Some(api_key)) = credentials::get_secret("steamgriddb_api_key") {
            let key = api_key.trim();
            if !key.is_empty() {
                return fetch_sgdb_with_key(key, cleaned_title, steam_app_id).await;
            }
        }
        return Ok(ArtworkCandidates::default());
    }
    fetch_artwork_by_source(cleaned_title, source, steam_app_id).await
}

fn is_steam_cdn_url(url: &str) -> bool {
    url.contains("cdn.cloudflare.steamstatic.com/steam/apps/")
}

async fn fetch_game_metadata_with_route_and_art(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
    route: &crate::models::SourceMetadataRoute,
) -> Result<(FetchedMetadata, ArtworkCandidates), String> {
    let cleaned = clean_game_title(title);
    let mut meta = FetchedMetadata {
        title: Some(cleaned.clone()),
        release_year,
        controller_support: if is_rom {
            Some("controller".to_string())
        } else {
            None
        },
        source: "none".to_string(),
        ..Default::default()
    };

    let primary_key = route.primary.trim().to_ascii_lowercase();
    let mut tried_igdb = primary_key == "igdb";
    let mut fallback_queried = false;
    let fb_key_opt = route
        .fallback
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != &primary_key);

    let mut fetched_art: std::collections::HashMap<String, ArtworkCandidates> =
        std::collections::HashMap::new();

    if let Some((pm, p_art)) = query_single_metadata_source_with_art(
        &primary_key,
        &cleaned,
        release_year,
        steam_app_id,
        gog_product_id,
        is_rom,
    )
    .await
    {
        fetched_art.insert(primary_key.clone(), p_art);
        merge_missing(&mut meta, pm, is_rom);
    }

    let has_verified_poster = meta
        .steam_poster_url
        .as_deref()
        .map(|u| !u.is_empty() && (!is_steam_cdn_url(u) || primary_key == "steam"))
        .unwrap_or(false);
    let has_core_and_poster = (meta.description.is_some() || meta.release_date.is_some())
        && has_verified_poster;

    if !has_core_and_poster {
        if let Some(ref fb_key) = fb_key_opt {
            fallback_queried = true;
            if fb_key == "igdb" {
                tried_igdb = true;
            }
            if let Some((fm, f_art)) = query_single_metadata_source_with_art(
                fb_key,
                &cleaned,
                release_year,
                steam_app_id,
                gog_product_id,
                is_rom,
            )
            .await
            {
                fetched_art.insert(fb_key.clone(), f_art);
                merge_missing(&mut meta, fm, is_rom);
            }
        }
    }

    let (cover_provider, hero_provider, logo_provider) = resolve_artwork_field_providers(route);
    let providers_to_fetch = unique_artwork_providers_to_fetch(
        &cover_provider,
        &hero_provider,
        &logo_provider,
        Some(primary_key.as_str()),
    );
    let allow_sgdb_steam_fallback = primary_key == "steam" || primary_key == "steam_store";
    for provider in providers_to_fetch {
        if fetched_art.contains_key(&provider) {
            continue;
        }
        if let Ok(candidates) = fetch_artwork_by_source_with_ids(
            &cleaned,
            &provider,
            steam_app_id,
            gog_product_id,
            allow_sgdb_steam_fallback,
        )
        .await
        {
            fetched_art.insert(provider, candidates);
        }
    }

    let combined_art = ArtworkCandidates {
        posters: if cover_provider == "none" {
            Vec::new()
        } else {
            fetched_art
                .get(&cover_provider)
                .map(|c| c.posters.clone())
                .unwrap_or_default()
        },
        heroes: if hero_provider == "none" {
            Vec::new()
        } else {
            fetched_art
                .get(&hero_provider)
                .map(|c| c.heroes.clone())
                .unwrap_or_default()
        },
        logos: if logo_provider == "none" {
            Vec::new()
        } else {
            fetched_art
                .get(&logo_provider)
                .map(|c| c.logos.clone())
                .unwrap_or_default()
        },
        icons: Vec::new(),
    };

    if cover_provider == "none" {
        meta.steam_poster_url = None;
    } else if cover_provider != primary_key {
        if let Some(url) = combined_art.posters.first().map(|c| c.url.clone()) {
            meta.steam_poster_url = Some(url);
        }
    }

    if hero_provider == "none" {
        meta.steam_hero_url = None;
    } else if hero_provider != primary_key {
        if let Some(url) = combined_art.heroes.first().map(|c| c.url.clone()) {
            meta.steam_hero_url = Some(url);
        }
    }

    if logo_provider == "none" {
        meta.steam_logo_url = None;
    } else if logo_provider != primary_key {
        if let Some(url) = combined_art.logos.first().map(|c| c.url.clone()) {
            meta.steam_logo_url = Some(url);
        }
    }
    meta.icon_url = None;

    // Cross-check PCGamingWiki whenever controller support is not confirmed as "controller"
    // (matches fetch_game_metadata so Steam "km_only" defaults still get PCGW verification).
    if !is_rom && meta.controller_support.as_deref() != Some("controller") {
        if let Ok(Some(support)) = fetch_pcgw_controller_support_with_ids(
            &cleaned,
            release_year,
            steam_app_id,
            gog_product_id,
        )
        .await
        {
            meta.controller_support = Some(support);
        }
    }

    // Lightweight keyless Steam Store fallback for controller support on non-ROM PC games
    // when neither the primary provider nor PCGamingWiki returned a value.
    if !is_rom && meta.controller_support.is_none() {
        if let Ok(Some(found_id)) = search_steam_app_id(&cleaned).await {
            if let Ok(Some(sm)) = fetch_steam_appdetails(&found_id).await {
                let title_matches = sm
                    .title
                    .as_deref()
                    .map(|t| is_title_match(&cleaned, t))
                    .unwrap_or(false);
                if title_matches {
                    if let Some(cs) = sm.controller_support {
                        meta.controller_support = Some(cs);
                    }
                }
            }
        }
    }

    // Ensure franchise_name is populated even when the primary source (e.g. Steam/GOG)
    // lacks franchise data: try skipped IGDB/LaunchBox fallback, then IGDB if configured,
    // then always fall back to Wikidata (P179).
    if meta.franchise_name.is_none() && !fallback_queried {
        if let Some(ref fb_key) = fb_key_opt {
            if fb_key == "igdb" || fb_key == "launchbox" {
                if fb_key == "igdb" {
                    tried_igdb = true;
                }
                if let Some(fm) = query_single_metadata_source(
                    fb_key,
                    &cleaned,
                    release_year,
                    steam_app_id,
                    gog_product_id,
                    is_rom,
                )
                .await
                {
                    merge_missing(&mut meta, fm, is_rom);
                }
            }
        }
    }

    if meta.franchise_name.is_none() && !tried_igdb {
        if let Some(igdb_meta) = query_single_metadata_source(
            "igdb",
            &cleaned,
            release_year,
            steam_app_id,
            gog_product_id,
            is_rom,
        )
        .await
        {
            merge_missing(&mut meta, igdb_meta, is_rom);
        }
    }

    if meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned).await {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            if meta.source == "none" {
                meta.source = "wikidata".to_string();
            }
        }
    }

    // Normalize release date to strict YYYY-MM-DD when parseable (helps all providers).
    if let Some(ref rd) = meta.release_date {
        if let Some(iso) = normalize_release_date_iso(rd) {
            meta.release_date = Some(iso);
        }
    }

    // Final canonical normalization: only "controller" or "km_only".
    meta.controller_support = Some(if is_rom {
        "controller".to_string()
    } else {
        match meta.controller_support.as_deref() {
            Some("controller") | Some("full") | Some("partial") => "controller".to_string(),
            _ => "km_only".to_string(),
        }
    });

    Ok((meta, combined_art))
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
    if dst.external_franchise_id.is_none() {
        dst.external_franchise_id = src.external_franchise_id;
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
    if !is_rom {
        match (dst.controller_support.as_deref(), src.controller_support.as_deref()) {
            (_, Some("controller")) => dst.controller_support = Some("controller".to_string()),
            (None, Some(other)) => {
                dst.controller_support = Some(if other == "full" || other == "partial" {
                    "controller".to_string()
                } else {
                    "km_only".to_string()
                });
            }
            _ => {}
        }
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

/// Fetches poster, hero, clear-logo, and icon candidate URLs specifically from the
/// requested source (`"steamgriddb"`, `"igdb"`, `"launchbox"`, `"gog"`, `"steam"`).
pub async fn fetch_artwork_by_source(
    title: &str,
    source: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    let stripped = strip_trademark_symbols(title);
    let cleaned = clean_game_title(&stripped);
    match source.trim().to_ascii_lowercase().as_str() {
        "steamgriddb" => fetch_steamgriddb_artwork(&cleaned, steam_app_id).await,
        "igdb" => {
            let client_id = credentials::get_secret("igdb_client_id")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "IGDB Client ID is not configured".to_string())?;
            let client_secret = credentials::get_secret("igdb_client_secret")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "IGDB Client Secret is not configured".to_string())?;
            match fetch_from_igdb(client_id.trim(), client_secret.trim(), &cleaned, None).await? {
                Some((_, art)) => Ok(art),
                None => Ok(ArtworkCandidates::default()),
            }
        }
        "launchbox" => match fetch_from_launchbox(&cleaned).await? {
            Some((_, art)) => Ok(art),
            None => Ok(ArtworkCandidates::default()),
        },
        "gog" => match fetch_from_gog(&cleaned).await? {
            Some((_, art)) => Ok(art),
            None => Ok(ArtworkCandidates::default()),
        },
        "steam" | "steam_store" => {
            let app_id = if let Some(id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
                Some(id.trim().to_string())
            } else {
                search_steam_app_id(&cleaned).await?
            };
            Ok(steam_cdn_candidates(app_id.as_deref()))
        }
        other => Err(format!("Unsupported artwork source '{other}'")),
    }
}

fn steam_cdn_candidates(steam_app_id: Option<&str>) -> ArtworkCandidates {
    let mut candidates = ArtworkCandidates::default();
    if let Some(id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
        let id = id.trim();
        candidates.posters.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900_2x.jpg"),
            thumb_url: Some(format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg")),
            width: Some(1200),
            height: Some(1800),
            source: "steam".to_string(),
        });
        candidates.posters.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg"),
            thumb_url: Some(format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg")),
            width: Some(600),
            height: Some(900),
            source: "steam".to_string(),
        });
        candidates.heroes.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_hero.jpg"),
            thumb_url: None,
            width: Some(1920),
            height: Some(620),
            source: "steam".to_string(),
        });
        candidates.heroes.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/page_bg_generated_v6b.jpg"),
            thumb_url: None,
            width: Some(1438),
            height: Some(810),
            source: "steam".to_string(),
        });
        candidates.logos.push(ArtworkCandidate {
            url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/logo.png"),
            thumb_url: None,
            width: None,
            height: None,
            source: "steam".to_string(),
        });
    }
    candidates
}

/// Fetches poster, hero, and clear-logo candidate URLs from SteamGridDB (with
/// official Steam CDN fallback when no API key is configured).
pub async fn fetch_steamgriddb_artwork(
    title: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    if let Ok(Some(api_key)) = credentials::get_secret("steamgriddb_api_key") {
        let key = api_key.trim();
        if !key.is_empty() {
            return fetch_sgdb_with_key(key, title, steam_app_id).await;
        }
    }

    Ok(steam_cdn_candidates(steam_app_id))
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
        return Err(format!("SteamGridDB returned HTTP {}", resp.status()));
    }
    Ok(true)
}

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
    access_token: String,
    expires_at: std::time::Instant,
}

fn twitch_token_cache() -> &'static tokio::sync::Mutex<Option<CachedTwitchToken>> {
    static CACHE: OnceLock<tokio::sync::Mutex<Option<CachedTwitchToken>>> = OnceLock::new();
    CACHE.get_or_init(|| tokio::sync::Mutex::new(None))
}

async fn invalidate_twitch_token(client_id: &str, failed_token: &str) {
    let mut guard = twitch_token_cache().lock().await;
    if guard
        .as_ref()
        .map(|t| t.client_id == client_id && t.access_token == failed_token)
        .unwrap_or(false)
    {
        *guard = None;
    }
}

async fn fetch_twitch_token(client_id: &str, client_secret: &str) -> Result<String, String> {
    let refresh_margin = std::time::Duration::from_secs(60);
    {
        let guard = twitch_token_cache().lock().await;
        let now = std::time::Instant::now();
        if let Some(cached) = guard.as_ref() {
            if cached.client_id == client_id && cached.expires_at > now + refresh_margin {
                return Ok(cached.access_token.clone());
            }
        }
    }

    // Drop the cache mutex across the HTTP request so concurrent callers aren't blocked.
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
        return Err(format!("Twitch OAuth returned HTTP {}", resp.status()));
    }
    let body: TwitchTokenResponse = resp
        .json()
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
        access_token: token.clone(),
        expires_at,
    });
    Ok(token)
}

fn parse_retry_after_capped(headers: &reqwest::header::HeaderMap, fallback_ms: u64) -> std::time::Duration {
    let max_delay = std::time::Duration::from_secs(5);
    if let Some(raw) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
    {
        if let Ok(secs) = raw.parse::<u64>() {
            return std::time::Duration::from_secs(secs).min(max_delay);
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(raw) {
            let delta = dt.with_timezone(&Utc).signed_duration_since(Utc::now());
            if let Ok(std_dur) = delta.to_std() {
                return std_dur.min(max_delay);
            }
            return std::time::Duration::ZERO;
        }
    }
    std::time::Duration::from_millis(fallback_ms).min(max_delay)
}

async fn post_igdb_games_with_retry(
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
            .map_err(|e| format!("IGDB {context} failed: {e}"))?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED && !refreshed_on_401 {
            refreshed_on_401 = true;
            invalidate_twitch_token(client_id, &token).await;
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

        return resp
            .json::<Vec<IgdbGame>>()
            .await
            .map_err(|e| format!("Failed to parse IGDB {context} response: {e}"));
    }
}

#[derive(Deserialize)]
struct IgdbGame {
    id: u64,
    name: Option<String>,
    summary: Option<String>,
    first_release_date: Option<i64>,
    version_parent: Option<u64>,
    collection: Option<IgdbNamed>,
    collections: Option<Vec<IgdbNamed>>,
    franchises: Option<Vec<IgdbNamed>>,
    involved_companies: Option<Vec<IgdbInvolvedCompany>>,
    cover: Option<IgdbImage>,
    artworks: Option<Vec<IgdbImage>>,
    screenshots: Option<Vec<IgdbImage>>,
}

fn collect_igdb_franchise_options(g: &IgdbGame) -> Vec<String> {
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
struct IgdbImage {
    image_id: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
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

fn extract_igdb_franchise(g: &IgdbGame) -> (Option<String>, Option<String>) {
    if let Some(c) = g.collection.as_ref() {
        if let Some(name) = c.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return (Some(name.to_string()), Some(format!("igdb_col_{}", c.id)));
        }
    }
    if let Some(cols) = g.collections.as_ref() {
        for c in cols {
            if let Some(name) = c.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                return (Some(name.to_string()), Some(format!("igdb_col_{}", c.id)));
            }
        }
    }
    if let Some(frs) = g.franchises.as_ref() {
        for f in frs {
            if let Some(name) = f.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                return (Some(name.to_string()), Some(format!("igdb_fr_{}", f.id)));
            }
        }
    }
    (None, None)
}

async fn fetch_from_igdb(
    client_id: &str,
    client_secret: &str,
    title: &str,
    release_year: Option<i32>,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let run_query = |search_term: &str| {
        let escaped = search_term.replace('"', "\\\"");
        let query = format!(
            r#"search "{escaped}"; fields name,summary,first_release_date,version_parent,collections.name,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name,cover.image_id,cover.width,cover.height,artworks.image_id,artworks.width,artworks.height,screenshots.image_id,screenshots.width,screenshots.height; limit 50;"#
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
    let Some(g) = pick_best_igdb_game(&matched_games, release_year) else {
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
                developer = ic.company.as_ref().and_then(|c| c.name.clone());
            }
            if ic.publisher == Some(true) && publisher.is_none() {
                publisher = ic.company.as_ref().and_then(|c| c.name.clone());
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
        steam_poster_url: cover_url,
        steam_hero_url: hero_url,
        steam_logo_url: None,
        icon_url: None,
    };

    Ok(Some((meta, art)))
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

fn pick_best_igdb_game(games: &[IgdbGame], _release_year: Option<i32>) -> Option<&IgdbGame> {
    games.iter().min_by_key(|g| {
        let missing_date = g.first_release_date.is_none();
        (
            g.version_parent.is_some() && missing_date,
            g.first_release_date.unwrap_or(i64::MAX),
            g.version_parent.is_some(),
            std::cmp::Reverse(igdb_completeness_score(g)),
        )
    })
}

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

fn strip_html_tags(raw: &str) -> String {
    static SCRIPT_STYLE_RE: OnceLock<Regex> = OnceLock::new();
    static BLOCK_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();

    let script_style_re = SCRIPT_STYLE_RE
        .get_or_init(|| Regex::new(r"(?is)<(?:script|style)\b[^>]*>.*?</(?:script|style)>").unwrap());
    let block_tag_re = BLOCK_TAG_RE.get_or_init(|| {
        Regex::new(r"(?i)</?(?:br|hr|p|div|li|ul|ol|tr|td|th|table|h[1-6]|blockquote|section|article)\b[^>]*>").unwrap()
    });
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());

    let no_scripts = script_style_re.replace_all(raw, " ");
    let with_block_spaces = block_tag_re.replace_all(&no_scripts, " ");
    let stripped = tag_re.replace_all(&with_block_spaces, "");
    html_unescape(&stripped)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn html_unescape(s: &str) -> String {
    static ENTITY_RE: OnceLock<Regex> = OnceLock::new();
    let entity_re =
        ENTITY_RE.get_or_init(|| Regex::new(r"&(?:#x([0-9a-fA-F]+)|#(\d+)|(amp|lt|gt|quot|apos|nbsp));").unwrap());
    entity_re
        .replace_all(s, |caps: &regex::Captures| {
            if let Some(hex) = caps.get(1) {
                if let Ok(code) = u32::from_str_radix(hex.as_str(), 16) {
                    if let Some(ch) = char::from_u32(code) {
                        return ch.to_string();
                    }
                }
            } else if let Some(dec) = caps.get(2) {
                if let Ok(code) = dec.as_str().parse::<u32>() {
                    if let Some(ch) = char::from_u32(code) {
                        return ch.to_string();
                    }
                }
            } else if let Some(named) = caps.get(3) {
                return match named.as_str() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    "nbsp" => " ",
                    other => other,
                }
                .to_string();
            }
            caps[0].to_string()
        })
        .into_owned()
}

pub fn parse_launchbox_detail_page(html: &str, page_url: &str) -> (FetchedMetadata, ArtworkCandidates) {
    static H1_RE: OnceLock<Regex> = OnceLock::new();
    static OG_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static OVERVIEW_RE: OnceLock<Regex> = OnceLock::new();
    static ROW_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static ALT_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static SRC_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static ID_RE: OnceLock<Regex> = OnceLock::new();

    let h1_re = H1_RE.get_or_init(|| Regex::new(r"(?is)<h1[^>]*>(.*?)</h1>").unwrap());
    let og_title_re = OG_TITLE_RE
        .get_or_init(|| Regex::new(r#"(?is)<meta[^>]+property="og:title"[^>]+content="([^"]+)""#).unwrap());
    let overview_re = OVERVIEW_RE
        .get_or_init(|| Regex::new(r#"(?is)class="[^"]*overview[^"]*"[^>]*>(.*?)</(?:div|p)>"#).unwrap());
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
        });

    let mut release_date = None;
    let mut developer = None;
    let mut publisher = None;
    let mut franchise_name = None;
    let mut description = overview_re
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| strip_html_tags(m.as_str()))
        .filter(|s| !s.is_empty());

    for cap in row_re.captures_iter(html) {
        let label = strip_html_tags(&cap[1]).to_ascii_lowercase();
        let value = strip_html_tags(&cap[2]);
        if value.is_empty() {
            continue;
        }
        if label.contains("release date") && release_date.is_none() {
            release_date = Some(value);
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
        let alt = alt_attr_re
            .captures(tag)
            .and_then(|c| c.get(1))
            .map(|a| a.as_str().to_ascii_lowercase())
            .unwrap_or_default();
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
        } else if alt.contains("fanart") || alt.contains("background") {
            if !art.heroes.iter().any(|c| c.url == cand.url) {
                art.heroes.push(cand);
            }
        } else if (alt.contains("box - front") || alt.contains("box front") || alt.contains("cover"))
            && !alt.contains("back cover")
            && !alt.contains("box - back")
            && !alt.contains("box back")
        {
            if !art.posters.iter().any(|c| c.url == cand.url) {
                art.posters.push(cand);
            }
        }
    }

    let release_year = release_date.as_deref().and_then(extract_year_from_str);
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

async fn get_with_429_retry(
    client: &reqwest::Client,
    url: &str,
    bearer_auth: Option<&str>,
) -> Result<reqwest::Response, reqwest::Error> {
    const BACKOFF_MS: [u64; 2] = [500, 1200];
    let mut attempt = 0usize;
    loop {
        let mut req = client.get(url);
        if let Some(key) = bearer_auth {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await?;
        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < BACKOFF_MS.len() {
            let delay = parse_retry_after_capped(resp.headers(), BACKOFF_MS[attempt]);
            attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        return Ok(resp);
    }
}

fn metadata_completeness_score(m: &FetchedMetadata) -> u8 {
    (m.steam_poster_url.is_some() as u8)
        + (m.description.is_some() as u8)
        + (m.franchise_name.is_some() as u8)
        + (m.developer.is_some() as u8)
        + (m.publisher.is_some() as u8)
}

async fn fetch_from_launchbox(
    title: &str,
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

            let html = resp
                .text()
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
                    let detail_html = detail_resp.text().await.ok()?;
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

            Ok(matches.into_iter().min_by_key(|(m, _)| {
                let date_key = m
                    .release_date
                    .as_deref()
                    .and_then(normalize_release_date_iso)
                    .unwrap_or_else(|| "9999-99-99".to_string());
                (
                    m.release_year.unwrap_or(i32::MAX),
                    date_key,
                    std::cmp::Reverse(metadata_completeness_score(m)),
                )
            }))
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
            if promo_src_re.is_match(m.as_str()) {
                Some(m.end())
            } else {
                None
            }
        } else if let Some(m) = leading_div_re.find(trimmed) {
            if promo_src_re.is_match(m.as_str()) {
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

    let json_slice = if let Some(end_marker) = after_eq.find("window.activeFeatures") {
        after_eq[..end_marker].trim().trim_end_matches(';').trim()
    } else if after_eq.starts_with('{') {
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

fn normalize_gog_img(s: &str) -> String {
    let base = if s.starts_with("//") {
        format!("https:{s}")
    } else {
        s.to_string()
    };
    base.replace("_{formatter}", "")
        .replace("{formatter}", "ggvgm")
        .replace("{ext}", "jpg")
}

fn is_rejected_gog_icon_url(u: &str) -> bool {
    let lower = u.to_ascii_lowercase();
    lower.contains("_sbicon")
        || lower.contains("menu_notification_av")
        || lower.contains("_icon.")
        || lower.contains("_icon_")
        || lower.contains("/icon/")
}

fn extract_gog_game_store_url(product_card_url: &str) -> Option<String> {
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

async fn fetch_gog_product_details(
    product_id: &str,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    let client = http_client()?;
    let detail_url = format!("https://api.gog.com/products/{product_id}?expand=description&locale=en");
    let resp = client
        .get(&detail_url)
        .header("Cookie", "gog_lc=US_USD_en-US")
        .send()
        .await
        .map_err(|e| format!("GOG product details request failed: {e}"))?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let dv: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let title = dv.get("title").and_then(|v| v.as_str()).map(String::from);
    let description = dv
        .pointer("/description/lead")
        .or_else(|| dv.pointer("/description/full"))
        .and_then(|v| v.as_str())
        .map(remove_gog_description_promos)
        .map(|s| strip_html_tags(&s))
        .filter(|s| !s.is_empty());
    let mut release_date = dv
        .get("release_date")
        .and_then(|v| v.as_str())
        .and_then(normalize_release_date_iso);
    let mut developer: Option<String> = None;
    let mut publisher: Option<String> = None;
    let mut controller_support: Option<String> = None;
    let mut franchise_name: Option<String> = None;

    let mut art = ArtworkCandidates::default();
    if let Some(bg) = dv
        .pointer("/images/background")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
    {
        art.heroes.push(ArtworkCandidate {
            url: normalize_gog_img(bg),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }
    // Do NOT put v1 images/logo2x or images/logo into art.logos (opaque rectangular box).

    // 4. Query GOG v2 games endpoint for official high-res vertical cover, hero, logo, icon, dev/pub.
    let v2_url = format!("https://api.gog.com/v2/games/{product_id}");
    if let Ok(vr) = client
        .get(&v2_url)
        .header("Cookie", "gog_lc=US_USD_en-US")
        .send()
        .await
    {
        if vr.status().is_success() {
            if let Ok(vv) = vr.json::<serde_json::Value>().await {
                if let Some(box_art) = vv
                    .pointer("/_links/boxArtImage/href")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                {
                    let url = normalize_gog_img(box_art);
                    if !art.posters.iter().any(|c| c.url == url) {
                        art.posters.push(ArtworkCandidate {
                            url,
                            thumb_url: None,
                            width: None,
                            height: None,
                            source: "gog".to_string(),
                        });
                    }
                }
                if let Some(bg) = vv
                    .pointer("/_links/backgroundImage/href")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                {
                    let url = normalize_gog_img(bg);
                    if !art.heroes.iter().any(|c| c.url == url) {
                        art.heroes.insert(
                            0,
                            ArtworkCandidate {
                                url,
                                thumb_url: None,
                                width: None,
                                height: None,
                                source: "gog".to_string(),
                            },
                        );
                    }
                }
                if let Some(logo) = vv
                    .pointer("/_links/logo/href")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                {
                    let url = normalize_gog_img(logo);
                    if !art.logos.iter().any(|c| c.url == url) {
                        art.logos.insert(
                            0,
                            ArtworkCandidate {
                                url,
                                thumb_url: None,
                                width: None,
                                height: None,
                                source: "gog".to_string(),
                            },
                        );
                    }
                }
                if developer.is_none() {
                    developer = vv
                        .pointer("/_embedded/developers/0/name")
                        .and_then(|v| v.as_str())
                        .map(String::from);
                }
                if publisher.is_none() {
                    publisher = vv
                        .pointer("/_embedded/publishers/0/name")
                        .and_then(|v| v.as_str())
                        .map(String::from);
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
                    franchise_name = vv
                        .pointer("/_embedded/series/name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                }
            }
        }
    }

    // 5. Scrape GOG store page productcardData for vertical boxArtImage, cropped hero, and missing fields.
    if let Some(product_card_url) = dv.pointer("/links/product_card").and_then(|v| v.as_str()) {
        if let Some(store_url) = extract_gog_game_store_url(product_card_url) {
            if let Ok(sr) = client
                .get(&store_url)
                .header("Cookie", "gog_lc=US_USD_en-US")
                .send()
                .await
            {
                if sr.status().is_success() {
                    if let Ok(html) = sr.text().await {
                        if let Some(card) = parse_gog_productcard_data(&html) {
                            if let Some(box_art) = card
                                .get("boxArtImage")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                            {
                                let url = normalize_gog_img(box_art);
                                if !art.posters.iter().any(|c| c.url == url) {
                                    art.posters.insert(
                                        0,
                                        ArtworkCandidate {
                                            url,
                                            thumb_url: None,
                                            width: None,
                                            height: None,
                                            source: "gog".to_string(),
                                        },
                                    );
                                }
                            }
                            if let Some(bg_raw) = card
                                .get("galaxyBackgroundImage")
                                .or_else(|| card.get("backgroundImage"))
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                            {
                                let mut bg_url = normalize_gog_img(bg_raw);
                                if bg_url.ends_with(".jpg") && !bg_url.contains("_bg_crop_") {
                                    bg_url = format!(
                                        "{}_bg_crop_1920x655.jpg",
                                        &bg_url[..bg_url.len() - 4]
                                    );
                                }
                                if !art.heroes.iter().any(|c| c.url == bg_url) {
                                    art.heroes.insert(
                                        0,
                                        ArtworkCandidate {
                                            url: bg_url,
                                            thumb_url: None,
                                            width: None,
                                            height: None,
                                            source: "gog".to_string(),
                                        },
                                    );
                                }
                            }
                            if developer.is_none() {
                                developer = card
                                    .pointer("/developers/0/name")
                                    .or_else(|| card.pointer("/developers/0"))
                                    .and_then(|v| v.as_str())
                                    .map(String::from);
                            }
                            if publisher.is_none() {
                                publisher = card
                                    .pointer("/publishers/0/name")
                                    .or_else(|| card.pointer("/publishers/0"))
                                    .and_then(|v| v.as_str())
                                    .map(String::from);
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
                }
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
            if let Ok(cr) = client.get(&cat_url).send().await {
                if cr.status().is_success() {
                    if let Ok(cv) = cr.json::<serde_json::Value>().await {
                        if let Some(prod) = cv.get("products").and_then(|v| v.as_array()).and_then(|arr| {
                            arr.iter().find(|p| {
                                let pid = p.get("id").and_then(|v| {
                                    v.as_str()
                                        .map(String::from)
                                        .or_else(|| v.as_u64().map(|n| n.to_string()))
                                });
                                let exact_id = pid.as_deref() == Some(product_id);
                                let title_match = p
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .map(|pt| is_title_match(&cleaned_t, pt))
                                    .unwrap_or(false);
                                exact_id || title_match
                            })
                        }) {
                            if let Some(cover) = prod
                                .get("coverVertical")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                            {
                                let url = normalize_gog_img(cover);
                                if !art.posters.iter().any(|c| c.url == url) {
                                    art.posters.insert(
                                        0,
                                        ArtworkCandidate {
                                            url,
                                            thumb_url: None,
                                            width: None,
                                            height: None,
                                            source: "gog".to_string(),
                                        },
                                    );
                                }
                            }
                            if let Some(hero) = prod
                                .get("coverHorizontal")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                            {
                                let url = normalize_gog_img(hero);
                                if !art.heroes.iter().any(|c| c.url == url) {
                                    art.heroes.insert(
                                        0,
                                        ArtworkCandidate {
                                            url,
                                            thumb_url: None,
                                            width: None,
                                            height: None,
                                            source: "gog".to_string(),
                                        },
                                    );
                                }
                            }
                            if developer.is_none() {
                                developer = prod
                                    .pointer("/developers/0")
                                    .and_then(|v| v.as_str())
                                    .map(String::from);
                            }
                            if publisher.is_none() {
                                publisher = prod
                                    .pointer("/publishers/0")
                                    .and_then(|v| v.as_str())
                                    .map(String::from);
                            }
                            if release_date.is_none() {
                                release_date = prod
                                    .get("releaseDate")
                                    .and_then(|v| v.as_str())
                                    .and_then(normalize_release_date_iso);
                            }
                            if controller_support.is_none() {
                                controller_support = parse_gog_features_controller_support(prod);
                            }
                        }
                    }
                }
            }
        }
    }

    let release_year = release_date.as_deref().and_then(extract_year_from_str);

    let meta = FetchedMetadata {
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
        external_id: Some(product_id.to_string()),
        steam_poster_url: art.posters.first().map(|c| c.url.clone()),
        steam_hero_url: art.heroes.first().map(|c| c.url.clone()),
        steam_logo_url: art.logos.first().map(|c| c.url.clone()),
        icon_url: None,
    };

    Ok(Some((meta, art)))
}

async fn fetch_from_gog(
    title: &str,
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
            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("GOG catalog request failed: {e}"))?;
            if !resp.status().is_success() {
                return Ok::<_, String>(None);
            }

            let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            Ok(val
                .get("products")
                .and_then(|v| v.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .filter(|p| {
                            p.get("title")
                                .and_then(|v| v.as_str())
                                .map(|pt| is_title_match(&target_title, pt))
                                .unwrap_or(false)
                        })
                        .min_by_key(|p| {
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
                        })
                        .cloned()
                }))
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

    let product_id = product
        .get("id")
        .and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())));

    let catalog_title = product.get("title").and_then(|v| v.as_str()).map(String::from);
    let catalog_release_date = product
        .get("releaseDate")
        .and_then(|v| v.as_str())
        .and_then(normalize_release_date_iso);
    let catalog_controller_support = parse_gog_features_controller_support(product);
    let catalog_developer = product
        .get("developers")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .map(String::from);
    let catalog_publisher = product
        .get("publishers")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .map(String::from);
    let catalog_franchise_name = product.get("series").and_then(|s| {
        s.as_str()
            .or_else(|| s.get("name").and_then(|n| n.as_str()))
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(String::from)
    });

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
                if let Some(cover) = product
                    .get("coverVertical")
                    .or_else(|| product.get("boxArtImage"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                {
                    art.posters.push(ArtworkCandidate {
                        url: normalize_gog_img(cover),
                        thumb_url: None,
                        width: None,
                        height: None,
                        source: "gog".to_string(),
                    });
                    meta.steam_poster_url = art.posters.first().map(|c| c.url.clone());
                }
            }
            if art.heroes.is_empty() {
                if let Some(hero) = product
                    .get("coverHorizontal")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                {
                    art.heroes.push(ArtworkCandidate {
                        url: normalize_gog_img(hero),
                        thumb_url: None,
                        width: None,
                        height: None,
                        source: "gog".to_string(),
                    });
                    meta.steam_hero_url = art.heroes.first().map(|c| c.url.clone());
                }
            }
            return Ok(Some((meta, art)));
        }
    }

    let description = None;
    let release_date = catalog_release_date;
    let controller_support = catalog_controller_support;
    let mut art = ArtworkCandidates::default();

    let release_year = release_date.as_deref().and_then(extract_year_from_str);

    if let Some(cover) = product
        .get("coverVertical")
        .or_else(|| product.get("boxArtImage"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
    {
        art.posters.push(ArtworkCandidate {
            url: normalize_gog_img(cover),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }
    if let Some(hero) = product
        .get("coverHorizontal")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
    {
        art.heroes.push(ArtworkCandidate {
            url: normalize_gog_img(hero),
            thumb_url: None,
            width: None,
            height: None,
            source: "gog".to_string(),
        });
    }
    if let Some(screenshots) = product.get("screenshots").and_then(|v| v.as_array()) {
        for s in screenshots.iter().take(4) {
            if let Some(url) = s.as_str().filter(|s| !s.is_empty()) {
                let normalized = url.replace("{formatter}", "ggvgm");
                art.heroes.push(ArtworkCandidate {
                    url: normalized,
                    thumb_url: None,
                    width: None,
                    height: None,
                    source: "gog".to_string(),
                });
            }
        }
    }

    let franchise_name = product.get("series").and_then(|s| {
        s.as_str()
            .or_else(|| s.get("name").and_then(|n| n.as_str()))
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(String::from)
    });

    let meta = FetchedMetadata {
        title: product.get("title").and_then(|v| v.as_str()).map(String::from),
        franchise_name,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
        developer: product
            .get("developers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .map(String::from),
        publisher: product
            .get("publishers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .map(String::from),
        controller_support,
        is_non_numbered_mainline: false,
        source: "gog".to_string(),
        external_id: product_id,
        steam_poster_url: art.posters.first().map(|c| c.url.clone()),
        steam_hero_url: art.heroes.first().map(|c| c.url.clone()),
        steam_logo_url: art.logos.first().map(|c| c.url.clone()),
        icon_url: None,
    };

    Ok(Some((meta, art)))
}

// ---------------------------------------------------------------------------
// 4. Steam Store API (Keyless)
// ---------------------------------------------------------------------------

async fn search_steam_app_id(title: &str) -> Result<Option<String>, String> {
    let client = http_client()?;
    let run_query = |search_term: &str| {
        let client = client.clone();
        let term = search_term.to_string();
        let target = title.to_string();
        async move {
            let resp = client
                .get("https://store.steampowered.com/api/storesearch/")
                .query(&[("term", term.as_str()), ("l", "english"), ("cc", "US")])
                .send()
                .await
                .map_err(|e| format!("Steam storesearch failed: {e}"))?;

            if !resp.status().is_success() {
                return Ok::<_, String>(None);
            }
            let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            Ok(val
                .get("items")
                .and_then(|v| v.as_array())
                .and_then(|arr| {
                    arr.iter().find(|item| {
                        item.get("name")
                            .and_then(|n| n.as_str())
                            .map(|name| is_title_match(&target, name))
                            .unwrap_or(false)
                    })
                })
                .and_then(|item| item.get("id"))
                .and_then(|id| id.as_u64())
                .map(|id| id.to_string()))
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

async fn fetch_steam_appdetails(app_id: &str) -> Result<Option<FetchedMetadata>, String> {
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
            attempt += 1;
            tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
            continue;
        }
        break r;
    };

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
    if let Some(app_type) = data.get("type").and_then(|v| v.as_str()) {
        if !app_type.eq_ignore_ascii_case("game") {
            return Ok(None);
        }
    }

    let controller_support = Some(parse_steam_controller_support(data));

    let release_date = data
        .get("release_date")
        .and_then(|r| r.get("date"))
        .and_then(|d| d.as_str())
        .map(|s| s.to_string());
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
        title: data.get("name").and_then(|v| v.as_str()).map(String::from),
        franchise_name: None,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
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
        source: "steam".to_string(),
        external_id: Some(app_id.to_string()),
        steam_poster_url,
        steam_hero_url,
        steam_logo_url,
        icon_url: None,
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
// 5. SteamGridDB v2 API
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct SgdbSearchResponse {
    data: Option<Vec<SgdbGame>>,
}

#[derive(Deserialize)]
struct SgdbGame {
    id: u64,
    name: Option<String>,
    #[serde(default)]
    release_date: Option<i64>,
}

#[derive(Deserialize)]
struct SgdbAssetResponse {
    data: Option<Vec<SgdbAsset>>,
}

#[derive(Deserialize)]
struct SgdbAsset {
    url: String,
    thumb: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

fn is_portrait_candidate(c: &ArtworkCandidate) -> bool {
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
) -> Vec<ArtworkCandidate> {
    let mut out = Vec::new();
    let max_pages = 2usize;
    let sep = if endpoint_base.contains('?') { '&' } else { '?' };
    for page in 0..max_pages {
        if out.len() >= limit {
            break;
        }
        let url = format!("{endpoint_base}{sep}types=static&humor=false&epilepsy=false&page={page}");
        let resp = get_with_429_retry(client, &url, Some(api_key)).await;
        let Ok(r) = resp else {
            break;
        };
        if !r.status().is_success() {
            break;
        }
        let page_items = r
            .json::<SgdbAssetResponse>()
            .await
            .ok()
            .and_then(|b| b.data)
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
    out
}

async fn fetch_sgdb_assets_for_game_id(
    client: &reqwest::Client,
    api_key: &str,
    game_id: &str,
) -> ArtworkCandidates {
    let fetch_posters = async {
        let primary = fetch_sgdb_endpoint_assets(
            client,
            api_key,
            format!(
                "https://www.steamgriddb.com/api/v2/grids/game/{game_id}?dimensions=600x900,342x482,660x930"
            ),
            50,
        )
        .await;
        if primary.is_empty() {
            fetch_sgdb_endpoint_assets(
                client,
                api_key,
                format!("https://www.steamgriddb.com/api/v2/grids/game/{game_id}"),
                50,
            )
            .await
            .into_iter()
            .filter(is_portrait_candidate)
            .collect()
        } else {
            primary
        }
    };

    let (posters, heroes, logos) = tokio::join!(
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

    ArtworkCandidates {
        posters,
        heroes,
        logos,
        icons: Vec::new(),
    }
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
    Ok(fetch_sgdb_assets_for_game_id(&client, api_key.trim(), trimmed).await)
}

fn select_sgdb_match_id_with_year(
    cleaned_query: &str,
    results: &[SgdbGame],
    release_year: Option<i32>,
) -> Option<u64> {
    let mut matches: Vec<&SgdbGame> = results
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
    if let Some(target_year) = release_year {
        if let Some(exact_year) = matches.iter().find(|g| {
            g.release_date
                .filter(|&ts| ts > 0)
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                .map(|dt| dt.year() == target_year)
                .unwrap_or(false)
        }) {
            return Some(exact_year.id);
        }
    }
    matches.sort_by_key(|g| g.release_date.filter(|&ts| ts > 0).unwrap_or(i64::MAX));
    matches.first().map(|g| g.id)
}

fn select_sgdb_match_id(cleaned_query: &str, results: &[SgdbGame]) -> Option<u64> {
    select_sgdb_match_id_with_year(cleaned_query, results, None)
}

async fn fetch_sgdb_with_key(
    api_key: &str,
    title: &str,
    steam_app_id: Option<&str>,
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
            if cleaned.trim().is_empty() {
                return Ok(ArtworkCandidates::default());
            }
            let encoded = percent_encode(&cleaned.replace('/', " "));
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
            let body: SgdbSearchResponse = resp
                .json()
                .await
                .map_err(|e| format!("Failed to parse SteamGridDB search: {e}"))?;
            match body
                .data
                .as_deref()
                .and_then(|d| select_sgdb_match_id(&cleaned, d))
            {
                Some(id) => id,
                None => return Ok(ArtworkCandidates::default()),
            }
        }
    };

    Ok(fetch_sgdb_assets_for_game_id(&client, api_key, &game_id.to_string()).await)
}

// ---------------------------------------------------------------------------
// Wikidata (Keyless Franchise Lookup — P179)
// ---------------------------------------------------------------------------

fn is_valid_wikidata_qid(qid: &str) -> bool {
    let mut chars = qid.chars();
    matches!(chars.next(), Some('Q')) && chars.clone().count() > 0 && chars.all(|c| c.is_ascii_digit())
}

async fn fetch_wikidata_series(title: &str) -> Result<Option<(String, String)>, String> {
    if title.trim().is_empty() {
        return Ok(None);
    }
    let client = http_client()?;
    let resp = client
        .get("https://www.wikidata.org/w/api.php")
        .query(&[
            ("action", "wbsearchentities"),
            ("search", title),
            ("language", "en"),
            ("format", "json"),
            ("limit", "10"),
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
        let Some(qid) = item.get("id").and_then(|i| i.as_str()).filter(|q| is_valid_wikidata_qid(q)) else {
            continue;
        };
        let entity_url = format!("https://www.wikidata.org/wiki/Special:EntityData/{qid}.json");
        let Ok(er) = client.get(&entity_url).send().await else {
            continue;
        };
        let Ok(ev) = er.json::<serde_json::Value>().await else {
            continue;
        };
        if let Some(series_qid) = ev
            .pointer(&format!("/entities/{qid}/claims/P179/0/mainsnak/datavalue/value/id"))
            .and_then(|v| v.as_str())
            .filter(|q| is_valid_wikidata_qid(q))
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
// PCGamingWiki Cargo API (Keyless Controller Support Fallback)
// ---------------------------------------------------------------------------

fn parse_pcgw_controller_row(row: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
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
    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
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
) -> Result<Option<String>, String> {
    if let Some(sid) = steam_app_id.map(str::trim).filter(|s| is_ascii_digits(s)) {
        let escaped = escape_cargo_value(sid);
        let where_clause = format!("Steam_AppID HOLDS '{escaped}'");
        if let Some(page) = query_pcgw_infobox_where(client, &where_clause, release_year).await? {
            return Ok(Some(page));
        }
    }
    if let Some(gid) = gog_product_id.map(str::trim).filter(|s| is_ascii_digits(s)) {
        let escaped = escape_cargo_value(gid);
        let where_clause = format!("GOGcom_ID HOLDS '{escaped}'");
        if let Some(page) = query_pcgw_infobox_where(client, &where_clause, release_year).await? {
            return Ok(Some(page));
        }
    }
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() {
        return Ok(None);
    }
    let escaped = escape_cargo_value(trimmed_title);
    if let Some(page) =
        query_pcgw_infobox_where(client, &format!("_pageName='{escaped}'"), release_year).await?
    {
        return Ok(Some(page));
    }
    let cleaned = clean_game_title(trimmed_title);
    if !cleaned.is_empty() && cleaned != trimmed_title {
        let escaped_clean = escape_cargo_value(&cleaned);
        if let Some(page) =
            query_pcgw_infobox_where(client, &format!("_pageName='{escaped_clean}'"), release_year)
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
    let resp = client
        .get("https://www.pcgamingwiki.com/w/api.php")
        .query(&[
            ("action", "query"),
            ("list", "search"),
            ("srsearch", search_query),
            ("srlimit", "10"),
            ("format", "json"),
        ])
        .send()
        .await
        .map_err(|e| format!("PCGamingWiki search failed: {e}"))?;
    if resp.status().is_success() {
        let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        if let Some(results) = val.pointer("/query/search").and_then(|v| v.as_array()) {
            return Ok(select_pcgw_search_match(trimmed_title, results, release_year));
        }
    }
    Ok(None)
}

async fn fetch_pcgw_controller_support_with_ids(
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

    if let Some(page_name) =
        resolve_pcgamingwiki_page_name(&client, title, release_year, steam_app_id, gog_product_id)
            .await?
    {
        if page_name != title.trim() && page_name != base_title {
            return query_pcgw_controller_exact(&client, &page_name).await;
        }
    }

    Ok(None)
}

async fn fetch_pcgw_controller_support(title: &str) -> Result<Option<String>, String> {
    fetch_pcgw_controller_support_with_ids(title, None, None, None).await
}

fn escape_cargo_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "''")
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn format_pcgw_wiki_url(page_name: &str) -> Option<String> {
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

fn extract_pcgw_page_from_cargo_rows(
    rows: &[serde_json::Value],
    release_year: Option<i32>,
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

    if candidates.is_empty() {
        return None;
    }
    if let Some(target_year) = release_year {
        if let Some((page, _)) = candidates.iter().find(|(_, y)| *y == Some(target_year)) {
            return Some(page.clone());
        }
    }
    Some(candidates.remove(0).0)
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

fn select_pcgw_search_match(
    query: &str,
    results: &[serde_json::Value],
    release_year: Option<i32>,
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

    if exact_matches.is_empty() {
        return None;
    }
    if let Some(target_year) = release_year {
        if let Some((page, _)) = exact_matches.iter().find(|(_, y)| *y == Some(target_year)) {
            return Some(page.clone());
        }
        if exact_matches.len() == 1 {
            return Some(exact_matches.remove(0).0);
        }
        return None;
    }
    if let Some((page, _)) = exact_matches.iter().find(|(_, y)| y.is_none()) {
        return Some(page.clone());
    }
    Some(exact_matches.remove(0).0)
}

async fn query_pcgw_infobox_where(
    client: &reqwest::Client,
    where_clause: &str,
    release_year: Option<i32>,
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
    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(rows) = val.get("cargoquery").and_then(|v| v.as_array()) else {
        return Ok(None);
    };
    Ok(extract_pcgw_page_from_cargo_rows(rows, release_year))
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
    let client = http_client()?;
    let page =
        resolve_pcgamingwiki_page_name(&client, title, release_year, steam_app_id, gog_product_id)
            .await?;
    Ok(page.and_then(|p| format_pcgw_wiki_url(&p)))
}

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
fn rank_search_results(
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
            let escaped = trimmed.replace('"', "\\\"");
            let body = format!(
                r#"search "{escaped}"; fields name,summary,first_release_date,version_parent,collections.name,collection.name,franchises.name,involved_companies.developer,involved_companies.publisher,involved_companies.company.name,cover.image_id,cover.width,cover.height,artworks.image_id,artworks.width,artworks.height,screenshots.image_id,screenshots.width,screenshots.height; limit 150;"#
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
                    if g.version_parent.is_some() {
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
                                developer = ic.company.as_ref().and_then(|c| c.name.clone());
                            }
                            if ic.publisher == Some(true) && publisher.is_none() {
                                publisher = ic.company.as_ref().and_then(|c| c.name.clone());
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
            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("GOG catalog search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("GOG catalog returned HTTP {}", resp.status()));
            }
            let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            let products = val
                .get("products")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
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
                    let developer = p
                        .get("developers")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.first())
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    let publisher = p
                        .get("publishers")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.first())
                        .and_then(|v| v.as_str())
                        .map(String::from);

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
            rank_search_results(rank_query, &mut results, &std::collections::HashSet::new());
            Ok(results)
        }
        "steam" | "steam_store" => {
            let client = http_client()?;
            let encoded = percent_encode(trimmed);
            let url = format!(
                "https://store.steampowered.com/api/storesearch/?term={encoded}&l=english&cc=US"
            );
            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("Steam store search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Steam storesearch returned HTTP {}", resp.status()));
            }
            let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            let items = val
                .get("items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            let mut results: Vec<MetadataSearchResult> = items
                .into_iter()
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
            let resp = client
                .get(&search_url)
                .send()
                .await
                .map_err(|e| format!("LaunchBox search failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("LaunchBox returned HTTP {}", resp.status()));
            }
            let html = resp
                .text()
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
                    let detail_html = detail_resp.text().await.ok()?;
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
            Ok(results.into_iter().map(|(_, r)| r).collect())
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
            let body: SgdbSearchResponse = resp
                .json()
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
                                if let Ok(assets) = gr.json::<SgdbAssetResponse>().await {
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
                        .filter(|&ts| ts > 0)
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
            Ok(results.into_iter().map(|(_, r)| r).collect())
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
                    if enriched.hero_url.is_none() {
                        enriched.hero_url =
                            art.heroes.first().map(|c| c.url.clone()).or(meta.steam_hero_url);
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
                                    r.json::<SgdbAssetResponse>()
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
                                    r.json::<SgdbAssetResponse>()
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
                            let fetch_cover = async {
                                let primary = fetch_first(format!(
                                    "https://www.steamgriddb.com/api/v2/grids/game/{gid}?dimensions=600x900,342x482,660x930&types=static&humor=false&epilepsy=false&limit=1"
                                ))
                                .await;
                                if primary.is_some() {
                                    primary
                                } else {
                                    fetch_first_portrait(format!(
                                        "https://www.steamgriddb.com/api/v2/grids/game/{gid}?types=static&humor=false&epilepsy=false&limit=1"
                                    ))
                                    .await
                                }
                            };
                            let (cover, hero, logo) = tokio::join!(
                                fetch_cover,
                                fetch_first(format!(
                                    "https://www.steamgriddb.com/api/v2/heroes/game/{gid}?types=static&humor=false&epilepsy=false&limit=1"
                                )),
                                fetch_first(format!(
                                    "https://www.steamgriddb.com/api/v2/logos/game/{gid}?types=static&humor=false&epilepsy=false&limit=1"
                                ))
                            );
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

    if enriched.controller_support.is_none() && !cleaned.is_empty() {
        if let Ok(Some(support)) = fetch_pcgw_controller_support(&cleaned).await {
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
            if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned).await {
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

    match source.trim().to_ascii_lowercase().as_str() {
        "default" => {
            let (mut meta, art) = fetch_game_metadata_with_route_and_art(
                title,
                release_year,
                steam_app_id,
                gog_product_id,
                is_rom,
                route,
            )
            .await?;
            if need_franchise && meta.franchise_name.is_none() && !cleaned.is_empty() {
                if let Ok(Some((franchise, qid))) = fetch_wikidata_series(&cleaned).await {
                    meta.franchise_name = Some(franchise);
                    if meta.external_franchise_id.is_none() {
                        meta.external_franchise_id = Some(qid);
                    }
                }
            }
            Ok((
                meta,
                if need_artwork {
                    art
                } else {
                    ArtworkCandidates::default()
                },
            ))
        }
        "gog" => {
            let details = if let Some(pid) = gog_product_id.map(str::trim).filter(|s| !s.is_empty())
            {
                fetch_gog_product_details(pid).await?
            } else {
                let candidates = search_metadata_by_source(&cleaned, "gog").await?;
                let best = candidates
                    .into_iter()
                    .filter(|c| is_title_match(&cleaned, &c.title))
                    .min_by_key(|c| {
                        let date_key = c
                            .release_date
                            .as_deref()
                            .and_then(normalize_release_date_iso)
                            .unwrap_or_else(|| "9999-99-99".to_string());
                        (c.release_year.unwrap_or(i32::MAX), date_key)
                    });
                if let Some(best) = best {
                    fetch_gog_product_details(&best.external_id).await?
                } else {
                    None
                }
            };
            match details {
                Some((meta, art)) => Ok((
                    meta,
                    if need_artwork {
                        art
                    } else {
                        ArtworkCandidates::default()
                    },
                )),
                None => Ok((
                    FetchedMetadata {
                        source: "gog".to_string(),
                        ..Default::default()
                    },
                    ArtworkCandidates::default(),
                )),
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
                    .take(3)
                    .collect();
                let mut fetched: Vec<FetchedMetadata> = Vec::new();
                for cand in exact_matches {
                    if let Ok(Some(meta)) = fetch_steam_appdetails(&cand.external_id).await {
                        fetched.push(meta);
                    }
                }
                fetched.into_iter().min_by_key(|m| {
                    let year_mismatch = match (release_year, m.release_year) {
                        (Some(want), Some(got)) => (want - got).abs(),
                        _ => i32::MAX / 2,
                    };
                    let date_key = m
                        .release_date
                        .as_deref()
                        .and_then(normalize_release_date_iso)
                        .unwrap_or_else(|| "9999-99-99".to_string());
                    (
                        if release_year.is_some() {
                            year_mismatch
                        } else {
                            0
                        },
                        m.release_year.unwrap_or(i32::MAX),
                        date_key,
                    )
                })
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
                    Ok((meta, art))
                }
                None => Ok((
                    FetchedMetadata {
                        source: "steam".to_string(),
                        ..Default::default()
                    },
                    ArtworkCandidates::default(),
                )),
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
            match fetch_from_igdb(client_id.trim(), client_secret.trim(), &cleaned, release_year)
                .await?
            {
                Some((mut meta, mut art)) => {
                    if need_controller && !is_rom && meta.controller_support.is_none() {
                        if let Ok(Some(support)) = fetch_pcgw_controller_support(&cleaned).await {
                            meta.controller_support = Some(support);
                        }
                    }
                    if !need_artwork {
                        art = ArtworkCandidates::default();
                    }
                    Ok((meta, art))
                }
                None => Ok((
                    FetchedMetadata {
                        source: "igdb".to_string(),
                        ..Default::default()
                    },
                    ArtworkCandidates::default(),
                )),
            }
        }
        "launchbox" => match fetch_from_launchbox(&cleaned).await? {
            Some((mut meta, mut art)) => {
                if need_controller && !is_rom && meta.controller_support.is_none() {
                    if let Ok(Some(support)) = fetch_pcgw_controller_support(&cleaned).await {
                        meta.controller_support = Some(support);
                    }
                }
                if !need_artwork {
                    art = ArtworkCandidates::default();
                }
                Ok((meta, art))
            }
            None => Ok((
                FetchedMetadata {
                    source: "launchbox".to_string(),
                    ..Default::default()
                },
                ArtworkCandidates::default(),
            )),
        },
        "steamgriddb" => {
            let art = if need_artwork {
                fetch_artwork_by_source(&cleaned, "steamgriddb", steam_app_id)
                    .await
                    .unwrap_or_default()
            } else {
                ArtworkCandidates::default()
            };
            Ok((
                FetchedMetadata {
                    source: "steamgriddb".to_string(),
                    ..Default::default()
                },
                art,
            ))
        }
        other => Err(format!("Unsupported metadata source '{other}'")),
    }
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
        assert_eq!(clean_game_title("Control Ultimate Edition"), "Control");
        assert_eq!(
            clean_game_title("Resident Evil 2 (USA) [!]"),
            "Resident Evil 2"
        );
        assert_eq!(clean_game_title("Alone in the Dark"), "Alone in the Dark");
    }

    #[test]
    fn extracts_release_year() {
        assert_eq!(extract_year_from_str("Apr 10, 2020"), Some(2020));
        assert_eq!(extract_year_from_str("1992-05-01"), Some(1992));
        assert_eq!(extract_year_from_str("Coming soon"), None);
    }

    #[test]
    fn normalizes_steam_controller_support_to_two_values() {
        let full_cat = serde_json::json!({
            "categories": [{ "id": 28, "description": "Full controller support" }]
        });
        assert_eq!(parse_steam_controller_support(&full_cat), "controller");

        let partial_cat = serde_json::json!({
            "categories": [{ "id": 18, "description": "Partial Controller Support" }]
        });
        assert_eq!(parse_steam_controller_support(&partial_cat), "controller");

        let legacy_full = serde_json::json!({ "controller_support": "full" });
        assert_eq!(parse_steam_controller_support(&legacy_full), "controller");

        let legacy_partial = serde_json::json!({ "controller_support": "partial" });
        assert_eq!(parse_steam_controller_support(&legacy_partial), "controller");

        let none_cat = serde_json::json!({
            "categories": [{ "id": 2, "description": "Single-player" }]
        });
        assert_eq!(parse_steam_controller_support(&none_cat), "km_only");

        let empty = serde_json::json!({});
        assert_eq!(parse_steam_controller_support(&empty), "km_only");
    }

    #[test]
    fn parses_launchbox_search_and_detail_html() {
        let search_html = r#"
            <div class="games-grid">
                <a class="list-item" href="/games/details/12345-hollow-knight">Hollow Knight</a>
                <a class="list-item" href="/games/details/12345-hollow-knight">Duplicate</a>
                <a class="list-item" href="/games/details/99999-silksong">Silksong</a>
            </div>
        "#;
        let urls = parse_launchbox_search_results(search_html);
        assert_eq!(urls.len(), 2);
        assert_eq!(
            urls[0],
            "https://gamesdb.launchbox-app.com/games/details/12345-hollow-knight"
        );

        let detail_html = r#"
            <html>
                <head><meta property="og:title" content="Hollow Knight" /></head>
                <body>
                    <h1>Hollow Knight</h1>
                    <div class="overview">Forge your own path in Hollow Knight!</div>
                    <table>
                        <tr><td class="row-header">Release Date</td><td>February 24, 2017</td></tr>
                        <tr><td class="row-header">Developers</td><td>Team Cherry</td></tr>
                        <tr><td class="row-header">Publishers</td><td>Team Cherry</td></tr>
                        <tr><td class="row-header">Series</td><td>Hollow Knight</td></tr>
                    </table>
                    <img alt="Hollow Knight - Box - Front" src="https://images.launchbox-app.com/poster-1.jpg" />
                    <img alt="Hollow Knight - Fanart - Background" src="https://images.launchbox-app.com/hero-1.jpg" />
                    <img alt="Hollow Knight - Clear Logo" src="https://images.launchbox-app.com/logo-1.png" />
                    <img alt="Hollow Knight - Icon" src="https://images.launchbox-app.com/icon-1.png" />
                </body>
            </html>
        "#;
        let (meta, art) = parse_launchbox_detail_page(detail_html, &urls[0]);
        assert_eq!(meta.title.as_deref(), Some("Hollow Knight"));
        assert_eq!(meta.source, "launchbox");
        assert_eq!(meta.external_id.as_deref(), Some("12345"));
        assert_eq!(meta.release_year, Some(2017));
        assert_eq!(meta.developer.as_deref(), Some("Team Cherry"));
        assert_eq!(meta.publisher.as_deref(), Some("Team Cherry"));
        assert_eq!(meta.franchise_name.as_deref(), Some("Hollow Knight"));
        assert_eq!(
            meta.description.as_deref(),
            Some("Forge your own path in Hollow Knight!")
        );
        assert_eq!(art.posters.len(), 1);
        assert_eq!(art.posters[0].source, "launchbox");
        assert_eq!(art.heroes.len(), 1);
        assert_eq!(art.logos.len(), 1);
        assert!(art.icons.is_empty());
        assert_eq!(meta.icon_url, None);
    }

    #[test]
    fn matches_titles_strictly() {
        assert!(is_title_match("Fallout New Vegas", "Fallout: New Vegas"));
        assert!(is_title_match("Ratchet & Clank", "Ratchet and Clank"));
        assert!(is_title_match("Resident Evil 2 (USA) [!]", "Resident Evil 2"));
        assert!(is_title_match("Batman™: Arkham City", "Batman: Arkham City"));

        assert!(!is_title_match("Silent Hill 2", "Silent Hill 3"));
        assert!(!is_title_match("God of War", "God of War II"));
        assert!(!is_title_match("Metal Gear Solid 2", "Metal Gear Solid 3"));
        assert!(!is_title_match("Persona 3", "Persona 3 Reload"));
        assert!(!is_title_match("Resident Evil 2", "Resident Evil 2 Remake"));
        assert!(!is_title_match("The Witcher 3 Wild Hunt", "The Witcher 3"));
        assert!(!is_title_match(
            "Batman™: Arkham City - Game of the Year Edition",
            "Batman: Arkham City"
        ));
        assert!(!is_title_match("Control Ultimate Edition", "Control"));
        assert!(!is_title_match("Xbox360BackwardCompat", "Caromble!"));
        assert!(!is_title_match("Deus Ex", "Caromble!"));
        assert!(!is_title_match("Fallout", "Fallout Shelter"));
        assert!(!is_title_match("", "Hades"));
        assert!(!is_title_match("Hades", ""));
    }

    #[test]
    fn removes_gog_description_promo_banners() {
        let html = r#"
            <a href="https://gog.com/promo"><img src="https://items.gog.com/promobanners/banner.jpg" /></a>
            <hr/>
            <br>
            <p>Actual game description here.</p>
        "#;
        let cleaned = strip_html_tags(&remove_gog_description_promos(html));
        assert_eq!(cleaned, "Actual game description here.");

        let winter = r#"<div><img src="https://items.gog.com/winter/sale.png"></div><p>Winter RPG.</p>"#;
        assert_eq!(strip_html_tags(&remove_gog_description_promos(winter)), "Winter RPG.");

        let normal = r#"<a href="https://example.com"><img src="https://example.com/art.jpg"></a><p>Keep me.</p>"#;
        assert!(strip_html_tags(&remove_gog_description_promos(normal)).contains("Keep me."));
    }

    #[test]
    fn parses_gog_productcard_data_block() {
        let html_with_marker = r#"
            <script>
                window.productcardData = {
                    "cardProduct": {
                        "id": 1207658886,
                        "boxArtImage": "https://images.gog-statics.com/boxart.jpg",
                        "galaxyBackgroundImage": "https://images.gog-statics.com/bg.jpg",
                        "developers": [{"name": "BioWare"}]
                    }
                };
                window.activeFeatures = [];
            </script>
        "#;
        let parsed = parse_gog_productcard_data(html_with_marker).expect("should parse cardProduct");
        assert_eq!(
            parsed.get("boxArtImage").and_then(|v| v.as_str()),
            Some("https://images.gog-statics.com/boxart.jpg")
        );
        assert_eq!(
            parsed.pointer("/developers/0/name").and_then(|v| v.as_str()),
            Some("BioWare")
        );

        let html_balanced = r#"
            <script>
                window.productcardData = {"cardProduct": {"title": "Test {Game}", "boxArtImage": "https://example.com/box.jpg"}};
            </script>
        "#;
        let parsed2 = parse_gog_productcard_data(html_balanced).expect("should parse balanced JSON");
        assert_eq!(parsed2.get("title").and_then(|v| v.as_str()), Some("Test {Game}"));
    }

    #[test]
    fn strips_trademark_and_copyright_symbols() {
        assert_eq!(strip_trademark_symbols("DOOM® Eternal™"), "DOOM Eternal");
        assert_eq!(strip_trademark_symbols("Game© 2024℠"), "Game 2024");
        assert_eq!(
            strip_trademark_symbols("Title (TM)   Edition (r)  (C)"),
            "Title Edition"
        );
        assert_eq!(strip_trademark_symbols("  Hollow   Knight  "), "Hollow Knight");
        assert_eq!(strip_trademark_symbols("(tm)(R)(c)"), "");
    }

    #[test]
    fn parses_gog_features_for_controller_support() {
        let embedded_obj = serde_json::json!({
            "_embedded": {
                "features": [
                    { "id": "single", "name": "Single-player" },
                    { "id": "controller_support", "name": "Controller support" }
                ]
            }
        });
        assert_eq!(
            parse_gog_features_controller_support(&embedded_obj),
            Some("controller".to_string())
        );

        let top_level_slug = serde_json::json!({
            "features": [{ "slug": "full-controller-support", "name": "Gamepad" }]
        });
        assert_eq!(
            parse_gog_features_controller_support(&top_level_slug),
            Some("controller".to_string())
        );

        let string_arr = serde_json::json!({
            "features": ["single_player", "Controller Support"]
        });
        assert_eq!(
            parse_gog_features_controller_support(&string_arr),
            Some("controller".to_string())
        );

        let no_controller = serde_json::json!({
            "_embedded": {
                "features": [{ "id": "cloud_saves", "name": "Cloud saves" }]
            }
        });
        assert_eq!(parse_gog_features_controller_support(&no_controller), None);
        assert_eq!(parse_gog_features_controller_support(&serde_json::json!({})), None);
    }

    #[test]
    fn normalizes_release_dates_to_iso() {
        assert_eq!(
            normalize_release_date_iso("2011-05-17T00:00:00+02:00"),
            Some("2011-05-17".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("2011-05-17"),
            Some("2011-05-17".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("2011.05.17"),
            Some("2011-05-17".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("2011/5/7"),
            Some("2011-05-07".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("May 17, 2011"),
            Some("2011-05-17".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("17 May 2011"),
            Some("2011-05-17".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("Apr 10, 2020"),
            Some("2020-04-10".to_string())
        );
        assert_eq!(normalize_release_date_iso(""), None);
        assert_eq!(normalize_release_date_iso("Coming soon"), None);
        assert_eq!(normalize_release_date_iso("2011-13-01"), None);
        assert_eq!(normalize_release_date_iso("2011-05-32"), None);
    }

    #[test]
    fn parses_pcgw_controller_support_values() {
        for positive in ["true", "yes", "partial", "native", "limited", "full", "Full", "YES"] {
            let mut m = serde_json::Map::new();
            m.insert("Controller support".to_string(), serde_json::json!(positive));
            assert_eq!(parse_pcgw_controller_row(&m), Some("controller".to_string()));
        }

        let mut neg = serde_json::Map::new();
        neg.insert("Full controller support".to_string(), serde_json::json!("false"));
        neg.insert("Controller support".to_string(), serde_json::json!("no"));
        assert_eq!(parse_pcgw_controller_row(&neg), Some("km_only".to_string()));

        let empty = serde_json::Map::new();
        assert_eq!(parse_pcgw_controller_row(&empty), None);
    }

    #[test]
    fn collect_igdb_franchise_options_deduplicates() {
        let g = IgdbGame {
            id: 42,
            name: Some("Batman: Arkham City".to_string()),
            summary: None,
            first_release_date: None,
            collection: Some(IgdbNamed {
                id: 1,
                name: Some("  Batman: Arkham ".to_string()),
            }),
            collections: Some(vec![
                IgdbNamed {
                    id: 1,
                    name: Some("batman: arkham".to_string()),
                },
                IgdbNamed {
                    id: 2,
                    name: Some("   ".to_string()),
                },
                IgdbNamed {
                    id: 3,
                    name: Some("DC Superheroes".to_string()),
                },
            ]),
            franchises: Some(vec![
                IgdbNamed {
                    id: 10,
                    name: Some("Batman".to_string()),
                },
                IgdbNamed {
                    id: 11,
                    name: Some("BATMAN".to_string()),
                },
                IgdbNamed {
                    id: 12,
                    name: None,
                },
            ]),
            involved_companies: None,
            cover: None,
            artworks: None,
            screenshots: None,
            version_parent: None,
        };
        assert_eq!(
            collect_igdb_franchise_options(&g),
            vec![
                "Batman: Arkham".to_string(),
                "DC Superheroes".to_string(),
                "Batman".to_string(),
            ]
        );
    }

    #[test]
    fn pick_best_igdb_game_prefers_earliest_release_and_base_entry() {
        let make_game = |id: u64, ts: Option<i64>, version_parent: Option<u64>| IgdbGame {
            id,
            name: Some("Silent Hill 2".to_string()),
            summary: None,
            first_release_date: ts,
            collection: None,
            collections: None,
            franchises: None,
            involved_companies: None,
            cover: None,
            artworks: None,
            screenshots: None,
            version_parent,
        };

        // 2024-10-08 vs 2001-09-24
        let remake_2024 = make_game(2024, Some(1_728_345_600), None);
        let original_2001_port = make_game(2002, Some(1_001_289_600), Some(2001));
        let original_2001 = make_game(2001, Some(1_001_289_600), None);
        let undated = make_game(9999, None, None);

        let games = vec![undated, remake_2024, original_2001_port, original_2001];
        assert_eq!(pick_best_igdb_game(&games, Some(2024)).map(|g| g.id), Some(2001));
        assert_eq!(pick_best_igdb_game(&games, None).map(|g| g.id), Some(2001));
    }

    #[test]
    fn rank_search_results_prioritizes_exact_base_earliest_match() {
        let make = |id: &str, title: &str, date: Option<&str>, year: Option<i32>| {
            MetadataSearchResult {
                source: "igdb".to_string(),
                external_id: id.to_string(),
                title: title.to_string(),
                release_date: date.map(String::from),
                release_year: year,
                developer: None,
                publisher: None,
                description: None,
                franchise_name: None,
                external_franchise_id: None,
                controller_support: None,
                cover_url: None,
                cover_thumb_url: None,
                hero_url: None,
                logo_url: None,
                icon_url: None,
                franchise_options: Vec::new(),
            }
        };

        let mut results = vec![
            make("other", "Welcome to Silent Hill", Some("2005-01-01"), Some(2005)),
            make("downpour", "Silent Hill: Downpour", Some("2012-03-13"), Some(2012)),
            make("mobile2", "Silent Hill: Mobile 2", Some("2008-09-01"), Some(2008)),
            make("remake", "Silent Hill", Some("2025-05-01"), Some(2025)),
            make("variant", "Silent Hill", Some("1999-01-31"), Some(1999)),
            make("orig", "Silent Hill", Some("1999-01-31"), Some(1999)),
        ];
        let mut is_variant_ids = std::collections::HashSet::new();
        is_variant_ids.insert("variant".to_string());

        rank_search_results("Silent Hill", &mut results, &is_variant_ids);
        let ids: Vec<&str> = results.iter().map(|r| r.external_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["orig", "remake", "variant", "mobile2", "downpour", "other"]
        );
    }

    #[test]
    fn matches_titles_ignoring_diacritics_and_special_characters() {
        assert!(is_title_match("Pokemon", "Pokémon"));
        assert!(is_title_match("Pokemon Emerald", "Pokémon: Emerald"));
        assert!(is_title_match("Okami", "Ōkami"));
        assert!(is_title_match("Brutal Legend", "Brütal Legend"));
        assert!(is_title_match("Assassins Creed", "Assassin's Creed"));
        assert!(is_title_match("Assassins Creed", "Assassin’s Creed"));
        assert!(is_title_match("Silent Hill Downpour", "Silent Hill: Downpour"));
        assert!(!is_title_match("Resident Evil 2", "Resident Evil 3"));

        assert_eq!(fold_diacritics("Café Ōkami Brütal æ Æ œ Œ ß þ Þ"), "Cafe Okami Brutal ae AE oe OE ss th TH");
        assert_eq!(
            simplify_search_query("Tom Clancy's Splinter Cell: Chaos Theory!"),
            "Tom Clancys Splinter Cell Chaos Theory"
        );
        assert_eq!(simplify_search_query("Pokémon™: Emerald"), "Pokemon Emerald");
    }

    #[test]
    fn rank_search_results_places_accented_exact_match_first() {
        let make = |id: &str, title: &str, year: Option<i32>| MetadataSearchResult {
            source: "igdb".to_string(),
            external_id: id.to_string(),
            title: title.to_string(),
            release_date: None,
            release_year: year,
            developer: None,
            publisher: None,
            description: None,
            franchise_name: None,
            external_franchise_id: None,
            controller_support: None,
            cover_url: None,
            cover_thumb_url: None,
            hero_url: None,
            logo_url: None,
            icon_url: None,
            franchise_options: Vec::new(),
        };

        let mut results = vec![
            make("other", "Learn to Play Pokémon", Some(2015)),
            make("spinoff", "Pokémon Snap", Some(1999)),
            make("exact", "Pokémon", Some(1996)),
        ];

        rank_search_results("pokemon", &mut results, &std::collections::HashSet::new());
        let ids: Vec<&str> = results.iter().map(|r| r.external_id.as_str()).collect();
        assert_eq!(ids, vec!["exact", "spinoff", "other"]);
    }

    #[test]
    fn sgdb_game_deserializes_with_and_without_release_date() {
        let with_date: SgdbGame = serde_json::from_str(
            r#"{"id": 12345, "name": "Resident Evil 2", "release_date": 1548374400}"#,
        )
        .expect("deserialize with release_date");
        assert_eq!(with_date.id, 12345);
        assert_eq!(with_date.name.as_deref(), Some("Resident Evil 2"));
        assert_eq!(with_date.release_date, Some(1548374400));
        let year = with_date
            .release_date
            .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
            .map(|dt| dt.year());
        assert_eq!(year, Some(2019));

        let without_date: SgdbGame =
            serde_json::from_str(r#"{"id": 67890, "name": "Resident Evil 2"}"#)
                .expect("deserialize without release_date");
        assert_eq!(without_date.id, 67890);
        assert_eq!(without_date.release_date, None);
    }

    #[tokio::test]
    async fn fetch_steamgriddb_artwork_rejects_invalid_game_ids() {
        assert!(fetch_steamgriddb_artwork_by_game_id("").await.is_err());
        assert!(fetch_steamgriddb_artwork_by_game_id("   ").await.is_err());
        assert!(fetch_steamgriddb_artwork_by_game_id("abc").await.is_err());
        assert!(fetch_steamgriddb_artwork_by_game_id("123abc").await.is_err());
        assert!(fetch_steamgriddb_artwork_by_game_id("-42").await.is_err());
    }

    #[test]
    fn resolves_per_field_artwork_providers_and_deduplicates() {
        let route = crate::models::SourceMetadataRoute {
            primary: "steam".to_string(),
            fallback: Some("igdb".to_string()),
            artwork: "same".to_string(),
            cover_artwork: Some("steamgriddb".to_string()),
            hero_artwork: Some("steamgriddb".to_string()),
            logo_artwork: None,
        };
        let (cover, hero, logo) = resolve_artwork_field_providers(&route);
        assert_eq!(cover, "steamgriddb");
        assert_eq!(hero, "steamgriddb");
        assert_eq!(logo, "steamgriddb");
        assert_eq!(
            unique_artwork_providers_to_fetch(&cover, &hero, &logo, Some("steam")),
            vec!["steamgriddb".to_string()]
        );

        let route_none_logo = crate::models::SourceMetadataRoute {
            primary: "gog".to_string(),
            fallback: Some("steam".to_string()),
            artwork: "gog".to_string(),
            cover_artwork: None,
            hero_artwork: Some("igdb".to_string()),
            logo_artwork: Some("none".to_string()),
        };
        let (cover2, hero2, logo2) = resolve_artwork_field_providers(&route_none_logo);
        assert_eq!(cover2, "gog");
        assert_eq!(hero2, "igdb");
        assert_eq!(logo2, "none");
        assert_eq!(
            unique_artwork_providers_to_fetch(&cover2, &hero2, &logo2, Some("gog")),
            vec!["igdb".to_string()]
        );
    }

    #[test]
    fn pcgw_escapes_cargo_values_and_formats_wiki_urls() {
        assert_eq!(
            escape_cargo_value(r"Assassin's Creed\Test"),
            r"Assassin''s Creed\\Test"
        );
        assert_eq!(
            format_pcgw_wiki_url("The Witcher 3: Wild Hunt"),
            Some("https://www.pcgamingwiki.com/wiki/The_Witcher_3%3A_Wild_Hunt".to_string())
        );
        assert_eq!(
            format_pcgw_wiki_url("Assassin's Creed II"),
            Some("https://www.pcgamingwiki.com/wiki/Assassin%27s_Creed_II".to_string())
        );
        assert_eq!(format_pcgw_wiki_url("   "), None);
    }

    #[test]
    fn pcgw_cargo_rows_and_search_match_disambiguate_by_year() {
        let rows = vec![
            serde_json::json!({
                "title": {
                    "_pageName": "Prey (2006)",
                    "Released": "July 11, 2006"
                }
            }),
            serde_json::json!({
                "title": {
                    "_pageName": "Prey (2017)",
                    "Released": "May 5, 2017"
                }
            }),
        ];
        assert_eq!(
            extract_pcgw_page_from_cargo_rows(&rows, Some(2017)),
            Some("Prey (2017)".to_string())
        );
        assert_eq!(
            extract_pcgw_page_from_cargo_rows(&rows, Some(2006)),
            Some("Prey (2006)".to_string())
        );
        assert_eq!(
            extract_pcgw_page_from_cargo_rows(&rows, None),
            Some("Prey (2006)".to_string())
        );

        let search_results = vec![
            serde_json::json!({ "title": "Resident Evil 2 Remake" }),
            serde_json::json!({ "title": "Resident Evil 3" }),
            serde_json::json!({ "title": "Resident Evil 2 (1998)" }),
            serde_json::json!({ "title": "Resident Evil 2 (2019)" }),
        ];
        assert_eq!(
            select_pcgw_search_match("Resident Evil 2", &search_results, Some(2019)),
            Some("Resident Evil 2 (2019)".to_string())
        );
        assert_eq!(
            select_pcgw_search_match("Resident Evil 2", &search_results, Some(1998)),
            Some("Resident Evil 2 (1998)".to_string())
        );

        let unrelated = vec![
            serde_json::json!({ "title": "Doom II" }),
            serde_json::json!({ "title": "Doom Eternal" }),
        ];
        assert_eq!(select_pcgw_search_match("Doom", &unrelated, None), None);

        let accented = vec![serde_json::json!({ "title": "Ōkami" })];
        assert_eq!(
            select_pcgw_search_match("Okami", &accented, None),
            Some("Ōkami".to_string())
        );
    }

    #[test]
    fn pcgw_extracts_spaced_page_name_and_sgdb_rejects_unrelated_hits() {
        let rows = vec![serde_json::json!({
            "title": {
                " pageName": "Hades II",
                "Released": "September 25, 2025"
            }
        })];
        assert_eq!(
            extract_pcgw_page_from_cargo_rows(&rows, Some(2025)),
            Some("Hades II".to_string())
        );

        let unrelated_sgdb = vec![
            SgdbGame {
                id: 1001,
                name: Some("Completely Different Game".to_string()),
                release_date: None,
            },
            SgdbGame {
                id: 1002,
                name: Some("Hades II".to_string()),
                release_date: None,
            },
        ];
        assert_eq!(select_sgdb_match_id("Hades", &unrelated_sgdb), None);

        let matching_sgdb = vec![
            SgdbGame {
                id: 2001,
                name: Some("Hades: Soundtrack".to_string()),
                release_date: None,
            },
            SgdbGame {
                id: 2002,
                name: Some("Hades".to_string()),
                release_date: None,
            },
        ];
        assert_eq!(select_sgdb_match_id("Hades", &matching_sgdb), Some(2002));
    }

    #[test]
    fn validates_calendar_dates_in_normalize_release_date_iso() {
        assert_eq!(normalize_release_date_iso("2024-02-29"), Some("2024-02-29".to_string()));
        assert_eq!(normalize_release_date_iso("2023-02-29"), None);
        assert_eq!(normalize_release_date_iso("2024-02-31"), None);
        assert_eq!(normalize_release_date_iso("2024-04-31"), None);
        assert_eq!(normalize_release_date_iso("April 31, 2024"), None);
        assert_eq!(normalize_release_date_iso("29 Feb 2023"), None);
    }

    #[test]
    fn html_unescape_and_strip_html_tags_handle_entities_and_blocks() {
        assert_eq!(html_unescape("It&#8217;s &#x2019;cool&#x2019; &amp; &apos;ok&apos;"), "It\u{2019}s \u{2019}cool\u{2019} & 'ok'");
        let raw = r#"<style>body{color:red}</style><script>alert(1)</script><p><b>S</b>uper<br>Mario</p>"#;
        assert_eq!(strip_html_tags(raw), "Super Mario");
    }

    #[test]
    fn is_title_match_supports_roman_arabic_and_year_tags() {
        assert!(is_title_match("DOOM 2", "DOOM II"));
        assert!(is_title_match("Final Fantasy 7", "Final Fantasy VII"));
        assert!(is_title_match("Resident Evil 2", "Resident Evil 2 (2019)"));
        assert!(!is_title_match("DOOM 2", "DOOM III"));
        assert!(!is_title_match("God of War", "God of War II"));
        assert_eq!(simplify_search_query("S.T.A.L.K.E.R.: Shadow of Chernobyl"), "STALKER Shadow of Chernobyl");
        assert_eq!(
            clean_game_title("Game (Rev A) (En,Fr,De) (Beta) (Demo) (NTSC-U) - Digital Deluxe Edition"),
            "Game"
        );
    }

    #[test]
    fn gog_game_store_url_requires_segment_boundary() {
        assert_eq!(
            extract_gog_game_store_url("https://www.gog.com/en/game/the_witcher_3"),
            Some("https://www.gog.com/en/game/the_witcher_3".to_string())
        );
        assert_eq!(
            extract_gog_game_store_url("https://www.gog.com/endgame/foo"),
            None
        );
        assert_eq!(extract_gog_game_store_url("not-a-url"), None);
        assert_eq!(
            normalize_gog_img("//images.gog-statics.com/abc_{formatter}.{ext}"),
            "https://images.gog-statics.com/abc.jpg"
        );
        assert!(is_rejected_gog_icon_url("https://images.gog-statics.com/game_icon.png"));
    }

    #[test]
    fn igdb_empty_franchise_falls_through_to_valid_collection_or_franchise() {
        let g = IgdbGame {
            id: 7,
            name: Some("Test Game".to_string()),
            summary: None,
            first_release_date: None,
            version_parent: None,
            collection: Some(IgdbNamed {
                id: 1,
                name: Some("   ".to_string()),
            }),
            collections: Some(vec![
                IgdbNamed {
                    id: 2,
                    name: Some("".to_string()),
                },
                IgdbNamed {
                    id: 3,
                    name: Some("Valid Collection".to_string()),
                },
            ]),
            franchises: Some(vec![IgdbNamed {
                id: 9,
                name: Some("Valid Franchise".to_string()),
            }]),
            involved_companies: None,
            cover: None,
            artworks: None,
            screenshots: None,
        };
        assert_eq!(
            extract_igdb_franchise(&g),
            (Some("Valid Collection".to_string()), Some("igdb_col_3".to_string()))
        );
    }

    #[test]
    fn sgdb_portrait_filter_and_year_selection() {
        let portrait = ArtworkCandidate {
            url: "https://example.com/p.jpg".to_string(),
            thumb_url: None,
            width: Some(600),
            height: Some(900),
            source: "steamgriddb".to_string(),
        };
        let landscape = ArtworkCandidate {
            url: "https://example.com/l.jpg".to_string(),
            thumb_url: None,
            width: Some(920),
            height: Some(430),
            source: "steamgriddb".to_string(),
        };
        let unknown = ArtworkCandidate {
            url: "https://example.com/u.jpg".to_string(),
            thumb_url: None,
            width: None,
            height: None,
            source: "steamgriddb".to_string(),
        };
        assert!(is_portrait_candidate(&portrait));
        assert!(!is_portrait_candidate(&landscape));
        assert!(!is_portrait_candidate(&unknown));

        let sgdb_games = vec![
            SgdbGame {
                id: 10,
                name: Some("Resident Evil 2".to_string()),
                release_date: Some(1_548_374_400), // 2019
            },
            SgdbGame {
                id: 20,
                name: Some("Resident Evil 2".to_string()),
                release_date: Some(885_340_800), // 1998
            },
        ];
        assert_eq!(select_sgdb_match_id_with_year("Resident Evil 2", &sgdb_games, Some(2019)), Some(10));
        assert_eq!(select_sgdb_match_id_with_year("Resident Evil 2", &sgdb_games, None), Some(20));
    }

    #[test]
    fn rank_search_results_tier2_uses_word_boundaries() {
        let make = |id: &str, title: &str, year: Option<i32>| MetadataSearchResult {
            source: "igdb".to_string(),
            external_id: id.to_string(),
            title: title.to_string(),
            release_date: None,
            release_year: year,
            developer: None,
            publisher: None,
            description: None,
            franchise_name: None,
            external_franchise_id: None,
            controller_support: None,
            cover_url: None,
            cover_thumb_url: None,
            hero_url: None,
            logo_url: None,
            icon_url: None,
            franchise_options: Vec::new(),
        };

        let mut results = vec![
            make("witcher", "The Witcher 3", Some(2015)),
            make("take_it", "Take It Easy", Some(2020)),
            make("exact", "It", Some(2017)),
        ];
        rank_search_results("It", &mut results, &std::collections::HashSet::new());
        let ids: Vec<&str> = results.iter().map(|r| r.external_id.as_str()).collect();
        assert_eq!(ids, vec!["exact", "take_it", "witcher"]);
    }

    #[test]
    fn launchbox_dedups_by_numeric_id_and_excludes_back_cover() {
        let html = r#"
            <a href="/games/details/12345-hollow-knight">A</a>
            <a href="/games/details/12345-hollow-knight-alt">B</a>
            <a href="/games/details/67890-other">C</a>
        "#;
        let urls = parse_launchbox_search_results(html);
        assert_eq!(urls.len(), 2);

        let detail = r#"
            <h1>Test Game</h1>
            <img alt="Test Game - Back Cover" src="https://images.launchbox-app.com/back.jpg" />
            <img alt="Test Game - Box - Front" src="https://images.launchbox-app.com/front.jpg" />
        "#;
        let (_meta, art) = parse_launchbox_detail_page(detail, "https://gamesdb.launchbox-app.com/games/details/1");
        assert_eq!(art.posters.len(), 1);
        assert_eq!(art.posters[0].url, "https://images.launchbox-app.com/front.jpg");
    }
}
