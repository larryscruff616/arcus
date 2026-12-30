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
const MAX_METADATA_BODY_BYTES: usize = 16 * 1024 * 1024;

fn http_client() -> Result<reqwest::Client, String> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(DEFAULT_USER_AGENT)
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

fn normalize_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn escape_igdb_query(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ")
}

/// Computes the unified REQ-01 sort key for a candidate's release year:
/// - ROMs (`is_rom == true`) or unknown `target_year`: prefer the earliest known year.
/// - Store/PC games (`!is_rom`) with known `target_year`: prefer exact (0), then ±1 (1),
///   then missing year (2), then explicit conflict (3, ordered by delta then earliest).
pub fn year_match_sort_key(
    candidate_year: Option<i32>,
    is_rom: bool,
    target_year: Option<i32>,
) -> (u8, i32, i32) {
    if is_rom || target_year.is_none() {
        let missing = if candidate_year.is_some() { 0 } else { 1 };
        return (missing, 0, candidate_year.unwrap_or(i32::MAX));
    }
    let want = target_year.unwrap();
    match candidate_year {
        Some(got) if got == want => (0, 0, got),
        Some(got) if (got - want).abs() == 1 => (1, 1, got),
        None => (2, i32::MAX / 2, i32::MAX),
        Some(got) => (3, (got - want).abs(), got),
    }
}

/// Picks the best candidate index under the unified REQ-01 release-year vs ROM-earliest rule.
pub fn pick_best_by_year_rule<T, K: Ord>(
    candidates: &[T],
    is_rom: bool,
    target_year: Option<i32>,
    year_of: impl Fn(&T) -> Option<i32>,
    tie_break: impl Fn(&T) -> K,
) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .min_by_key(|(_, item)| {
            (
                year_match_sort_key(year_of(item), is_rom, target_year),
                tie_break(item),
            )
        })
        .map(|(idx, _)| idx)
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
    static NON_ALNUM_RE: OnceLock<Regex> = OnceLock::new();
    let acronym_re = ACRONYM_RE.get_or_init(|| Regex::new(r"\b(?:[A-Za-z]\.){2,}[A-Za-z]?").unwrap());
    // Preserve Unicode combining marks (\p{M}) so NFD dakuten/non-Latin marks don't turn into spaces.
    let non_alnum_re = NON_ALNUM_RE.get_or_init(|| Regex::new(r"[^\p{L}\p{N}\p{M}\s]+").unwrap());

    let stripped = strip_trademark_symbols(raw);
    let collapsed_acronyms = acronym_re.replace_all(&stripped, |caps: &regex::Captures| {
        caps[0].replace('.', "")
    });
    let folded = fold_diacritics(&collapsed_acronyms);
    let no_apostrophes: String = folded
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '‘' | '`' | '´'))
        .collect();
    non_alnum_re
        .replace_all(&no_apostrophes, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_exact_title(raw: &str) -> String {
    static REGION_DUMP_RE: OnceLock<Regex> = OnceLock::new();
    static ACRONYM_RE: OnceLock<Regex> = OnceLock::new();
    static NON_ALNUM_RE: OnceLock<Regex> = OnceLock::new();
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
    let acronym_re = ACRONYM_RE.get_or_init(|| Regex::new(r"\b(?:[A-Za-z]\.){2,}[A-Za-z]?").unwrap());
    // Preserve Unicode combining marks (\p{M}) so NFD dakuten/non-Latin marks don't turn into spaces.
    let non_alnum_re = NON_ALNUM_RE.get_or_init(|| Regex::new(r"[^\p{L}\p{N}\p{M}\s]+").unwrap());

    let stripped = strip_trademark_symbols(raw);
    let no_tags = region_dump_re.replace_all(&stripped, " ");
    let collapsed_acronyms = acronym_re.replace_all(&no_tags, |caps: &regex::Captures| {
        caps[0].replace('.', "")
    });
    let folded = fold_diacritics(&collapsed_acronyms);
    let lowered = folded
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '‘' | '`' | '´'))
        .collect::<String>()
        .to_lowercase()
        .replace('&', " and ");

    non_alnum_re
        .replace_all(&lowered, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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
        Regex::new(r"(?i)^(\d{4})([-./])(\d{1,2})([-./])(\d{1,2})(?:$|(?:T|\s+)\d{1,2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:\s*(?:Z|[+-]\d{2}:?\d{2}|UTC|GMT))?$)").unwrap()
    });
    if let Some(cap) = ymd_re.captures(s) {
        if cap[2] != cap[4] {
            return None;
        }
        let y: i32 = cap[1].parse().ok()?;
        let m: u32 = cap[3].parse().ok()?;
        let d: u32 = cap[5].parse().ok()?;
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
        title: None,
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
                        if let Ok(Some((igdb_meta, _))) = fetch_from_igdb_with_rule(
                            client_id.trim(),
                            client_secret.trim(),
                            &cleaned,
                            release_year,
                            is_rom,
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
                    match search_steam_app_id_with_year(&cleaned, release_year, is_rom)
                        .await
                        .ok()
                        .flatten()
                    {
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
                if let Ok(Some((lb_meta, _))) =
                    fetch_from_launchbox_with_year(&cleaned, release_year, is_rom).await
                {
                    merge_missing(&mut meta, lb_meta, is_rom);
                }
            }
            "gog" => {
                if let Ok(Some((gog_meta, _))) =
                    fetch_from_gog_with_year(&cleaned, release_year, is_rom).await
                {
                    merge_missing(&mut meta, gog_meta, is_rom);
                }
            }
            "steamgriddb" => {
                // SteamGridDB is artwork-only; handled by fetch_artwork_by_source.
            }
            _ => {}
        }
    }

    let effective_year = meta.release_year.or(release_year);
    let discovered_steam_id: Option<String> = if meta.source == "steam" || meta.source == "steam_store"
    {
        meta.external_id
            .as_deref()
            .filter(|s| is_ascii_digits(s.trim()))
            .map(|s| s.trim().to_string())
    } else {
        None
    };
    let effective_steam_app_id: Option<String> = steam_app_id
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .or(discovered_steam_id);
    let effective_gog_product_id: Option<String> = if meta.source == "gog" {
        meta.external_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
    } else {
        None
    };

    // Wikidata franchise fallback when no enabled source supplied a franchise.
    if meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) =
            fetch_wikidata_series(&cleaned, effective_year, is_rom).await
        {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            if meta.source == "none" {
                meta.source = "wikidata".to_string();
            }
        }
    }

    // PCGamingWiki fallback for controller support on non-ROM PC games.
    if !is_rom && meta.controller_support.as_deref() != Some("controller") {
        if let Ok(Some(support)) = fetch_pcgw_controller_support_with_ids(
            &cleaned,
            effective_year,
            effective_steam_app_id.as_deref(),
            effective_gog_product_id.as_deref(),
        )
        .await
        {
            meta.controller_support = Some(support);
        }
    }

    // META-03: Fall back to cleaned title only if no provider supplied a canonical title.
    if meta.title.as_deref().map(str::trim).unwrap_or("").is_empty() {
        meta.title = Some(cleaned);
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
                    return fetch_from_igdb_with_rule(
                        client_id.trim(),
                        client_secret.trim(),
                        cleaned_title,
                        release_year,
                        is_rom,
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
                match search_steam_app_id_with_year(cleaned_title, release_year, is_rom)
                    .await
                    .ok()
                    .flatten()
                {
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
        "launchbox" => fetch_from_launchbox_with_year(cleaned_title, release_year, is_rom)
            .await
            .ok()
            .flatten(),
        "gog" => {
            if let Some(pid) = gog_product_id.filter(|s| !s.trim().is_empty()) {
                if let Ok(Some(pair)) = fetch_gog_product_details(pid.trim()).await {
                    return Some(pair);
                }
            }
            fetch_from_gog_with_year(cleaned_title, release_year, is_rom)
                .await
                .ok()
                .flatten()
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
    let logo_default = if base_artwork.eq_ignore_ascii_case("none") {
        "none"
    } else {
        "steamgriddb"
    };
    let logo = resolve_artwork_provider(route.logo_artwork.as_deref(), logo_default, &primary_key);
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
    release_year: Option<i32>,
    is_rom: bool,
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
                return fetch_sgdb_with_key_and_year(key, cleaned_title, steam_app_id, release_year, is_rom)
                    .await;
            }
        }
        return Ok(ArtworkCandidates::default());
    }
    fetch_artwork_by_source_with_year(cleaned_title, source, steam_app_id, release_year, is_rom).await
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
        title: None,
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

    // META-22: Forward discovered Steam App ID when primary/fallback resolved it via Steam search.
    let discovered_steam_id: Option<String> = if meta.source == "steam" || meta.source == "steam_store"
    {
        meta.external_id
            .as_deref()
            .filter(|s| is_ascii_digits(s.trim()))
            .map(|s| s.trim().to_string())
    } else {
        None
    };
    let effective_steam_app_id: Option<String> = steam_app_id
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .or(discovered_steam_id);
    let effective_steam_app_id_ref = effective_steam_app_id.as_deref();
    let effective_year = meta.release_year.or(release_year);
    let discovered_gog_id: Option<String> = if meta.source == "gog" {
        meta.external_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
    } else {
        None
    };
    let effective_gog_product_id: Option<String> = gog_product_id
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .or(discovered_gog_id);
    let effective_gog_product_id_ref = effective_gog_product_id.as_deref();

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
            effective_steam_app_id_ref,
            effective_gog_product_id_ref,
            allow_sgdb_steam_fallback,
            effective_year,
            is_rom,
        )
        .await
        {
            fetched_art.insert(provider, candidates);
        }
    }

    // META-22: Fall back to fb_key_opt in fetched_art when the chosen provider returned no candidates.
    let fb_art = fb_key_opt.as_deref().and_then(|k| fetched_art.get(k));
    let combined_art = ArtworkCandidates {
        posters: if cover_provider == "none" {
            Vec::new()
        } else {
            fetched_art
                .get(&cover_provider)
                .filter(|c| !c.posters.is_empty())
                .or_else(|| fb_art.filter(|c| !c.posters.is_empty()))
                .map(|c| c.posters.clone())
                .unwrap_or_default()
        },
        heroes: if hero_provider == "none" {
            Vec::new()
        } else {
            fetched_art
                .get(&hero_provider)
                .filter(|c| !c.heroes.is_empty())
                .or_else(|| fb_art.filter(|c| !c.heroes.is_empty()))
                .map(|c| c.heroes.clone())
                .unwrap_or_default()
        },
        logos: if logo_provider == "none" {
            Vec::new()
        } else {
            fetched_art
                .get(&logo_provider)
                .filter(|c| !c.logos.is_empty())
                .or_else(|| fb_art.filter(|c| !c.logos.is_empty()))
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
            effective_year,
            effective_steam_app_id_ref,
            effective_gog_product_id_ref,
        )
        .await
        {
            meta.controller_support = Some(support);
        }
    }

    // Lightweight keyless Steam Store fallback for controller support on non-ROM PC games
    // when neither the primary provider nor PCGamingWiki returned a value.
    if !is_rom && meta.controller_support.is_none() {
        if let Ok(Some(found_id)) =
            search_steam_app_id_with_year(&cleaned, effective_year, is_rom).await
        {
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
                    effective_year,
                    effective_steam_app_id_ref,
                    effective_gog_product_id_ref,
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
            effective_year,
            effective_steam_app_id_ref,
            effective_gog_product_id_ref,
            is_rom,
        )
        .await
        {
            merge_missing(&mut meta, igdb_meta, is_rom);
        }
    }

    if meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) =
            fetch_wikidata_series(&cleaned, effective_year, is_rom).await
        {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            if meta.source == "none" {
                meta.source = "wikidata".to_string();
            }
        }
    }

    // META-03: Fall back to cleaned title only if no provider supplied a canonical title.
    if meta.title.as_deref().map(str::trim).unwrap_or("").is_empty() {
        meta.title = Some(cleaned);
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
        dst.title = src.title.filter(|s| !s.trim().is_empty());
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
/// requested source (`"steamgriddb"`, `"igdb"`, `"launchbox"`, `"gog"`, `"steam"`),
/// applying the REQ-01 release-year vs ROM-earliest matching rule.
pub async fn fetch_artwork_by_source_with_year(
    title: &str,
    source: &str,
    steam_app_id: Option<&str>,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<ArtworkCandidates, String> {
    let stripped = strip_trademark_symbols(title);
    let cleaned = clean_game_title(&stripped);
    match source.trim().to_ascii_lowercase().as_str() {
        "steamgriddb" => {
            fetch_steamgriddb_artwork_with_year(&cleaned, steam_app_id, release_year, is_rom).await
        }
        "igdb" => {
            let client_id = credentials::get_secret("igdb_client_id")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "IGDB Client ID is not configured".to_string())?;
            let client_secret = credentials::get_secret("igdb_client_secret")?
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "IGDB Client Secret is not configured".to_string())?;
            match fetch_from_igdb_with_rule(
                client_id.trim(),
                client_secret.trim(),
                &cleaned,
                release_year,
                is_rom,
            )
            .await?
            {
                Some((_, art)) => Ok(art),
                None => Ok(ArtworkCandidates::default()),
            }
        }
        "launchbox" => {
            match fetch_from_launchbox_with_year(&cleaned, release_year, is_rom).await? {
                Some((_, art)) => Ok(art),
                None => Ok(ArtworkCandidates::default()),
            }
        }
        "gog" => match fetch_from_gog_with_year(&cleaned, release_year, is_rom).await? {
            Some((_, art)) => Ok(art),
            None => Ok(ArtworkCandidates::default()),
        },
        "steam" | "steam_store" => {
            let app_id = if let Some(id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
                Some(id.trim().to_string())
            } else {
                search_steam_app_id_with_year(&cleaned, release_year, is_rom).await?
            };
            Ok(steam_cdn_candidates(app_id.as_deref()))
        }
        other => Err(format!("Unsupported artwork source '{other}'")),
    }
}

/// Fetches poster, hero, clear-logo, and icon candidate URLs specifically from the
/// requested source (`"steamgriddb"`, `"igdb"`, `"launchbox"`, `"gog"`, `"steam"`).
pub async fn fetch_artwork_by_source(
    title: &str,
    source: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    fetch_artwork_by_source_with_year(title, source, steam_app_id, None, false).await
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

/// Fetches poster, hero, and clear-logo candidate URLs from SteamGridDB using the
/// REQ-01 release-year vs ROM-earliest matching rule (with Steam CDN fallback when
/// no API key is configured).
pub async fn fetch_steamgriddb_artwork_with_year(
    title: &str,
    steam_app_id: Option<&str>,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<ArtworkCandidates, String> {
    if let Ok(Some(api_key)) = credentials::get_secret("steamgriddb_api_key") {
        let key = api_key.trim();
        if !key.is_empty() {
            return fetch_sgdb_with_key_and_year(key, title, steam_app_id, release_year, is_rom)
                .await;
        }
    }

    Ok(steam_cdn_candidates(steam_app_id))
}

/// Fetches poster, hero, and clear-logo candidate URLs from SteamGridDB (with
/// official Steam CDN fallback when no API key is configured).
pub async fn fetch_steamgriddb_artwork(
    title: &str,
    steam_app_id: Option<&str>,
) -> Result<ArtworkCandidates, String> {
    fetch_steamgriddb_artwork_with_year(title, steam_app_id, None, false).await
}

/// Tests configured IGDB (Twitch) credentials by requesting a fresh OAuth token
/// (bypassing the in-memory token cache).
pub async fn test_igdb_connection() -> Result<bool, String> {
    let client_id = credentials::get_secret("igdb_client_id")?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "IGDB Client ID is not configured".to_string())?;
    let client_secret = credentials::get_secret("igdb_client_secret")?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "IGDB Client Secret is not configured".to_string())?;

    let token = fetch_twitch_token_inner(client_id.trim(), client_secret.trim(), true).await?;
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
        .map_err(|e| format!("SteamGridDB request failed: {}", e.without_url()))?;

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
    client_secret_hash: u64,
    access_token: String,
    expires_at: std::time::Instant,
}

fn hash_secret(secret: &str) -> u64 {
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

async fn fetch_twitch_token_inner(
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
struct IgdbGame {
    id: u64,
    name: Option<String>,
    summary: Option<String>,
    first_release_date: Option<i64>,
    version_parent: Option<u64>,
    #[serde(default)]
    category: Option<u8>,
    #[serde(default)]
    game_type: Option<u8>,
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

async fn fetch_from_igdb_with_rule(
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

fn igdb_is_non_base_game(g: &IgdbGame) -> bool {
    let cat = g.game_type.or(g.category);
    matches!(cat, Some(c) if c != 0)
}

fn pick_best_igdb_game_with_rule(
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
fn pick_best_igdb_game(games: &[IgdbGame], release_year: Option<i32>) -> Option<&IgdbGame> {
    pick_best_igdb_game_with_rule(games, release_year, false)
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
    let entity_re = ENTITY_RE.get_or_init(|| {
        Regex::new(
            r"&(?:#[xX]([0-9a-fA-F]+)|#(\d+)|(amp|lt|gt|quot|apos|nbsp|rsquo|lsquo|ldquo|rdquo|ndash|mdash|hellip));",
        )
        .unwrap()
    });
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
                    "rsquo" => "\u{2019}",
                    "lsquo" => "\u{2018}",
                    "ldquo" => "\u{201C}",
                    "rdquo" => "\u{201D}",
                    "ndash" => "\u{2013}",
                    "mdash" => "\u{2014}",
                    "hellip" => "\u{2026}",
                    other => other,
                }
                .to_string();
            }
            caps[0].to_string()
        })
        .into_owned()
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

async fn get_gog_with_429_retry(
    client: &reqwest::Client,
    url: &str,
) -> Result<reqwest::Response, reqwest::Error> {
    const BACKOFF_MS: [u64; 2] = [500, 1200];
    let mut attempt = 0usize;
    loop {
        let resp = client
            .get(url)
            .header("Cookie", "gog_lc=US_USD_en-US")
            .send()
            .await?;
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

fn pick_best_launchbox_match(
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

async fn fetch_from_launchbox_with_year(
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
    if let Ok(vr) = get_gog_with_429_retry(&client, &v2_url).await {
        if vr.status().is_success() {
            if let Ok(vv) = crate::artwork::read_response_json_limited::<serde_json::Value>(
                vr,
                MAX_METADATA_BODY_BYTES,
            )
            .await
            {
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
                    developer = normalize_non_empty(
                        vv.pointer("/_embedded/developers/0/name")
                            .and_then(|v| v.as_str()),
                    );
                }
                if publisher.is_none() {
                    publisher = normalize_non_empty(
                        vv.pointer("/_embedded/publishers/0/name")
                            .and_then(|v| v.as_str()),
                    );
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
            if let Ok(sr) = get_gog_with_429_retry(&client, &store_url).await {
                if sr.status().is_success() {
                    if let Ok(html) =
                        crate::artwork::read_response_text_limited(sr, MAX_METADATA_BODY_BYTES)
                            .await
                    {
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
                                // META-08: Only append _bg_crop_1920x655.jpg to unformatted hash filenames.
                                if bg_url.ends_with(".jpg") {
                                    let filename = bg_url.rsplit('/').next().unwrap_or("");
                                    let stem = filename.strip_suffix(".jpg").unwrap_or("");
                                    if !stem.is_empty() && !stem.contains('_') {
                                        bg_url = format!(
                                            "{}_bg_crop_1920x655.jpg",
                                            &bg_url[..bg_url.len() - 4]
                                        );
                                    }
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
                                        let pid = p.get("id").and_then(|v| {
                                            v.as_str()
                                                .map(String::from)
                                                .or_else(|| v.as_u64().map(|n| n.to_string()))
                                        });
                                        pid.as_deref() == Some(product_id)
                                    })
                                    .cloned()
                                    .or_else(|| {
                                        pick_best_gog_product(arr, &cleaned_t, known_year, false)
                                    })
                            })
                        {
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
                            // META-21: Only insert coverHorizontal if art.heroes is empty.
                            if art.heroes.is_empty() {
                                if let Some(hero) = prod
                                    .get("coverHorizontal")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.is_empty() && !is_rejected_gog_icon_url(s))
                                {
                                    let url = normalize_gog_img(hero);
                                    art.heroes.push(ArtworkCandidate {
                                        url,
                                        thumb_url: None,
                                        width: None,
                                        height: None,
                                        source: "gog".to_string(),
                                    });
                                }
                            }
                            if developer.is_none() {
                                developer = normalize_non_empty(
                                    prod.pointer("/developers/0").and_then(|v| v.as_str()),
                                );
                            }
                            if publisher.is_none() {
                                publisher = normalize_non_empty(
                                    prod.pointer("/publishers/0").and_then(|v| v.as_str()),
                                );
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

fn pick_best_gog_product(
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

async fn fetch_from_gog_with_year(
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

    let product_id = product
        .get("id")
        .and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())));

    let catalog_title = normalize_non_empty(product.get("title").and_then(|v| v.as_str()));
    let catalog_release_date = product
        .get("releaseDate")
        .and_then(|v| v.as_str())
        .and_then(normalize_release_date_iso);
    let catalog_controller_support = parse_gog_features_controller_support(product);
    let catalog_developer = normalize_non_empty(
        product
            .get("developers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str()),
    );
    let catalog_publisher = normalize_non_empty(
        product
            .get("publishers")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str()),
    );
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
                let normalized = normalize_gog_img(url);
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
        title: catalog_title,
        franchise_name,
        external_franchise_id: None,
        release_date,
        release_year,
        description,
        developer: catalog_developer,
        publisher: catalog_publisher,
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

#[allow(dead_code)]
async fn fetch_from_gog(
    title: &str,
) -> Result<Option<(FetchedMetadata, ArtworkCandidates)>, String> {
    fetch_from_gog_with_year(title, None, false).await
}

// ---------------------------------------------------------------------------
// 4. Steam Store API (Keyless)
// ---------------------------------------------------------------------------

fn pick_best_steam_app_by_year(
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

async fn search_steam_app_id_with_year(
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

fn select_sgdb_match_id_with_rule(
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
fn select_sgdb_match_id_with_year(
    cleaned_query: &str,
    results: &[SgdbGame],
    release_year: Option<i32>,
) -> Option<u64> {
    select_sgdb_match_id_with_rule(cleaned_query, results, release_year, false)
}

#[cfg_attr(not(test), allow(dead_code))]
fn select_sgdb_match_id(cleaned_query: &str, results: &[SgdbGame]) -> Option<u64> {
    select_sgdb_match_id_with_rule(cleaned_query, results, None, false)
}

async fn fetch_sgdb_with_key_and_year(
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

// ---------------------------------------------------------------------------
// Wikidata (Keyless Franchise Lookup — P179)
// ---------------------------------------------------------------------------

fn is_valid_wikidata_qid(qid: &str) -> bool {
    let mut chars = qid.chars();
    matches!(chars.next(), Some('Q')) && chars.clone().count() > 0 && chars.all(|c| c.is_ascii_digit())
}

fn extract_wikidata_p577_year(ev: &serde_json::Value, qid: &str) -> Option<i32> {
    let claims = ev
        .pointer(&format!("/entities/{qid}/claims/P577"))
        .and_then(|v| v.as_array())?;
    claims
        .iter()
        .filter(|claim| claim.get("rank").and_then(|r| r.as_str()) != Some("deprecated"))
        .filter_map(|claim| {
            let time = claim
                .pointer("/mainsnak/datavalue/value/time")
                .and_then(|v| v.as_str())?;
            let trimmed = time.trim_start_matches('+');
            if trimmed.starts_with('-') {
                return None;
            }
            let year_str = trimmed.get(..4)?;
            year_str.parse::<i32>().ok().filter(|&y| (1950..=2100).contains(&y))
        })
        .min()
}

async fn fetch_wikidata_series(
    title: &str,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<Option<(String, String)>, String> {
    if title.trim().is_empty() {
        return Ok(None);
    }
    let client = http_client()?;
    let search_url = format!(
        "https://www.wikidata.org/w/api.php?action=wbsearchentities&search={}&language=en&format=json&limit=10",
        percent_encode(title)
    );
    let resp = get_with_429_retry(&client, &search_url, None)
        .await
        .map_err(|e| format!("Wikidata search failed: {e}"))?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: serde_json::Value =
        crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await?;
    let Some(items) = val.get("search").and_then(|v| v.as_array()) else {
        return Ok(None);
    };

    let mut candidates: Vec<(Option<i32>, String, serde_json::Value)> = Vec::new();
    for item in items {
        let label = item.get("label").and_then(|l| l.as_str()).unwrap_or("");
        let match_text = item
            .pointer("/match/text")
            .and_then(|m| m.as_str())
            .unwrap_or("");
        if !is_title_match(title, label) && !is_title_match(title, match_text) {
            continue;
        }
        let desc = item
            .get("description")
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !desc.contains("video game") {
            continue;
        }
        if desc.contains("character")
            || desc.contains("series")
            || desc.contains("soundtrack")
            || desc.contains("developer")
            || desc.contains("album")
            || desc.contains("film")
            || desc.contains("movie")
        {
            continue;
        }
        let Some(qid) = item.get("id").and_then(|i| i.as_str()).filter(|q| is_valid_wikidata_qid(q)) else {
            continue;
        };
        let entity_url = format!("https://www.wikidata.org/wiki/Special:EntityData/{qid}.json");
        let Ok(er) = get_with_429_retry(&client, &entity_url, None).await else {
            continue;
        };
        if !er.status().is_success() {
            continue;
        }
        let Ok(ev) =
            crate::artwork::read_response_json_limited::<serde_json::Value>(er, MAX_METADATA_BODY_BYTES)
                .await
        else {
            continue;
        };
        let cand_year = extract_wikidata_p577_year(&ev, qid).or_else(|| extract_year_from_str(&desc));
        candidates.push((cand_year, qid.to_string(), ev));
    }

    let Some(best_idx) = pick_best_by_year_rule(
        &candidates,
        is_rom,
        release_year,
        |c| c.0,
        |c| c.0.unwrap_or(9999),
    ) else {
        return Ok(None);
    };
    let (_, ref qid, ref ev) = candidates[best_idx];
    let Some(claims) = ev
        .pointer(&format!("/entities/{qid}/claims/P179"))
        .and_then(|v| v.as_array())
    else {
        return Ok(None);
    };
    for claim in claims {
        if claim.get("rank").and_then(|r| r.as_str()) == Some("deprecated") {
            continue;
        }
        let Some(series_qid) = claim
            .pointer("/mainsnak/datavalue/value/id")
            .and_then(|v| v.as_str())
            .filter(|q| is_valid_wikidata_qid(q))
        else {
            continue;
        };
        let series_url =
            format!("https://www.wikidata.org/wiki/Special:EntityData/{series_qid}.json");
        if let Ok(sr) = get_with_429_retry(&client, &series_url, None).await {
            if !sr.status().is_success() {
                continue;
            }
            if let Ok(sv) = crate::artwork::read_response_json_limited::<serde_json::Value>(
                sr,
                MAX_METADATA_BODY_BYTES,
            )
            .await
            {
                if let Some(series_label) = sv
                    .pointer(&format!("/entities/{series_qid}/labels/en/value"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Ok(Some((series_label.to_string(), series_qid.to_string())));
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

fn extract_pcgw_page_from_cargo_rows_with_rule(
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
fn extract_pcgw_page_from_cargo_rows(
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

fn select_pcgw_search_match_with_rule(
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
fn select_pcgw_search_match(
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
            category: None,
            game_type: None,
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
            category: None,
            game_type: None,
        };

        // 2024-10-08 vs 2001-09-24
        let remake_2024 = make_game(2024, Some(1_728_345_600), None);
        let original_2001_port = make_game(2002, Some(1_001_289_600), Some(2001));
        let original_2001 = make_game(2001, Some(1_001_289_600), None);
        let undated = make_game(9999, None, None);

        let games = vec![undated, remake_2024, original_2001_port, original_2001];
        // REQ-01: Store/PC game matches release_year first; ROM / unknown year picks earliest base entry.
        assert_eq!(pick_best_igdb_game(&games, Some(2024)).map(|g| g.id), Some(2024));
        assert_eq!(
            pick_best_igdb_game_with_rule(&games, Some(2024), true).map(|g| g.id),
            Some(2001)
        );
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
            category: None,
            game_type: None,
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

    #[test]
    fn req01_year_match_rule_across_all_6_providers() {
        // 1. Shared helper semantics
        assert!(year_match_sort_key(Some(2016), false, Some(2016))
            < year_match_sort_key(Some(2017), false, Some(2016)));
        assert!(year_match_sort_key(Some(2017), false, Some(2016))
            < year_match_sort_key(None, false, Some(2016)));
        assert!(year_match_sort_key(None, false, Some(2016))
            < year_match_sort_key(Some(1993), false, Some(2016)));
        // ROMs always prefer earliest release regardless of target_year
        assert!(year_match_sort_key(Some(1993), true, Some(2016))
            < year_match_sort_key(Some(2016), true, Some(2016)));
        assert!(year_match_sort_key(Some(1993), true, None)
            < year_match_sort_key(None, true, None));

        // 2. IGDB
        let igdb_games = vec![
            IgdbGame {
                id: 1993,
                name: Some("DOOM".to_string()),
                summary: None,
                first_release_date: Some(755_481_600), // 1993-12-10
                version_parent: None,
                category: Some(0),
                game_type: None,
                collection: None,
                collections: None,
                franchises: None,
                involved_companies: None,
                cover: None,
                artworks: None,
                screenshots: None,
            },
            IgdbGame {
                id: 2016,
                name: Some("DOOM".to_string()),
                summary: None,
                first_release_date: Some(1_463_097_600), // 2016-05-13
                version_parent: None,
                category: Some(0),
                game_type: None,
                collection: None,
                collections: None,
                franchises: None,
                involved_companies: None,
                cover: None,
                artworks: None,
                screenshots: None,
            },
            IgdbGame {
                id: 2016_99,
                name: Some("DOOM".to_string()),
                summary: None,
                first_release_date: Some(1_463_097_600), // 2016-05-13 DLC
                version_parent: None,
                category: Some(1),
                game_type: None,
                collection: None,
                collections: None,
                franchises: None,
                involved_companies: None,
                cover: None,
                artworks: None,
                screenshots: None,
            },
        ];
        assert_eq!(pick_best_igdb_game_with_rule(&igdb_games, Some(2016), false).map(|g| g.id), Some(2016));
        assert_eq!(pick_best_igdb_game_with_rule(&igdb_games, Some(2016), true).map(|g| g.id), Some(1993));
        assert_eq!(pick_best_igdb_game_with_rule(&igdb_games, None, false).map(|g| g.id), Some(1993));

        // 3. LaunchBox
        let make_lb = |id: &str, year: i32, date: &str| {
            (
                FetchedMetadata {
                    title: Some("DOOM".to_string()),
                    external_id: Some(id.to_string()),
                    release_year: Some(year),
                    release_date: Some(date.to_string()),
                    source: "launchbox".to_string(),
                    ..Default::default()
                },
                ArtworkCandidates::default(),
            )
        };
        let lb_matches = vec![make_lb("old", 1993, "1993-12-10"), make_lb("new", 2016, "2016-05-13")];
        assert_eq!(
            pick_best_launchbox_match(lb_matches.clone(), Some(2016), false)
                .and_then(|(m, _)| m.external_id),
            Some("new".to_string())
        );
        assert_eq!(
            pick_best_launchbox_match(lb_matches, Some(2016), true)
                .and_then(|(m, _)| m.external_id),
            Some("old".to_string())
        );

        // 4. GOG
        let gog_products = vec![
            serde_json::json!({"id": "1", "title": "DOOM", "productType": "game", "releaseDate": "1993-12-10"}),
            serde_json::json!({"id": "2", "title": "DOOM", "productType": "game", "releaseDate": "2016-05-13"}),
        ];
        assert_eq!(
            pick_best_gog_product(&gog_products, "DOOM", Some(2016), false)
                .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(String::from)),
            Some("2".to_string())
        );
        assert_eq!(
            pick_best_gog_product(&gog_products, "DOOM", Some(2016), true)
                .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(String::from)),
            Some("1".to_string())
        );

        // 5. SteamGridDB
        let sgdb_games = vec![
            SgdbGame { id: 1, name: Some("Silent Hill 2".to_string()), release_date: Some(1_001_289_600) }, // 2001
            SgdbGame { id: 2, name: Some("Silent Hill 2".to_string()), release_date: Some(1_728_345_600) }, // 2024
        ];
        assert_eq!(select_sgdb_match_id_with_rule("Silent Hill 2", &sgdb_games, Some(2024), false), Some(2));
        assert_eq!(select_sgdb_match_id_with_rule("Silent Hill 2", &sgdb_games, Some(2024), true), Some(1));

        // 6. Steam title fallback
        let steam_cands = vec![
            ("2280".to_string(), Some(1993), Some("1993-12-10".to_string())),
            ("379720".to_string(), Some(2016), Some("2016-05-13".to_string())),
        ];
        assert_eq!(pick_best_steam_app_by_year(&steam_cands, Some(2016), false), Some("379720".to_string()));
        assert_eq!(pick_best_steam_app_by_year(&steam_cands, Some(2016), true), Some("2280".to_string()));

        // 7. PCGamingWiki (META-10 strict conflict rejection + REQ-01 ROM earliest)
        let pcgw_search = vec![
            serde_json::json!({"title": "DOOM (1993)"}),
            serde_json::json!({"title": "DOOM (2016)"}),
        ];
        assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2016), false), Some("DOOM (2016)".to_string()));
        assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2015), false), Some("DOOM (2016)".to_string())); // ±1 allowed
        assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2024), false), None); // explicit conflict rejected
        assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2016), true), Some("DOOM (1993)".to_string())); // ROM earliest

        let pcgw_rows = vec![
            serde_json::json!({"title": {"Page": "Alone in the Dark (1992)", "Released": "1992-06-01"}}),
        ];
        assert_eq!(extract_pcgw_page_from_cargo_rows_with_rule(&pcgw_rows, Some(2024), false), None);
        assert_eq!(extract_pcgw_page_from_cargo_rows_with_rule(&pcgw_rows, Some(1993), false), Some("Alone in the Dark (1992)".to_string()));
        assert_eq!(extract_pcgw_page_from_cargo_rows_with_rule(&pcgw_rows, Some(2024), true), Some("Alone in the Dark (1992)".to_string()));
    }

    #[test]
    fn meta02_06_09_11_13_14_15_18_27_and_emu20_regressions() {
        // META-02: escape backslash first, then quotes, replace CR/LF with spaces
        assert_eq!(
            escape_igdb_query("A\\B \"C\"\r\nD"),
            "A\\\\B \\\"C\\\"  D"
        );

        // META-06: keep leading <a>/<div> with promo img when it also has non-tag text
        let mixed = r#"<div><img src="https://items.gog.com/promobanners/x.jpg"/>Important game text!</div>"#;
        assert_eq!(strip_html_tags(&remove_gog_description_promos(mixed)), "Important game text!");

        // META-09: strip "<game title> - " prefix and prefer box-front before fanart
        let detail = r#"
            <h1>Background Wars</h1>
            <img alt="Background Wars - Box - Front" src="https://images.launchbox-app.com/box.jpg" />
            <img alt="Background Wars - Fanart - Background" src="https://images.launchbox-app.com/fan.jpg" />
            <div class="overview"><div class="inner">Nested paragraph</div> trailing text.</div>
            <table><tr><td class="row-header">Release Date</td><td>Coming soon</td></tr>
            <tr><td class="row-header">Developers</td><td>   </td></tr></table>
        "#;
        let (meta, art) = parse_launchbox_detail_page(detail, "https://gamesdb.launchbox-app.com/games/details/99");
        assert_eq!(art.posters.len(), 1);
        assert_eq!(art.posters[0].url, "https://images.launchbox-app.com/box.jpg");
        assert_eq!(art.heroes.len(), 1);
        assert_eq!(art.heroes[0].url, "https://images.launchbox-app.com/fan.jpg");
        // META-15: balanced nested div overview
        assert_eq!(meta.description.as_deref(), Some("Nested paragraph trailing text."));
        // META-13: unparseable release date normalized to None
        assert_eq!(meta.release_date, None);
        // META-18: whitespace-only developer normalized to None
        assert_eq!(meta.developer, None);

        // META-14: brace-balanced extraction runs before window.activeFeatures search
        let card_html = r#"<script>window.productcardData = {"cardProduct":{"id":42,"title":"Test"}}; var note = "window.activeFeatures";</script>"#;
        let parsed = parse_gog_productcard_data(card_html).expect("should parse despite trailing marker string");
        assert_eq!(parsed.get("id").and_then(|v| v.as_i64()), Some(42));

        // META-11: secret hash differentiates secrets
        assert_ne!(hash_secret("secret_a"), hash_secret("secret_b"));

        // META-27b: &amp; is decoded in single pass without double-unescaping
        assert_eq!(html_unescape("&amp;lt;tag&amp;gt; &apos;hi&apos;"), "&lt;tag&gt; 'hi'");

        // EMU-20: metadata.rs must NOT strip (Deluxe), (Enhanced Edition), (World Warrior), (Pt. 2)
        assert_eq!(clean_game_title("Game (Deluxe)"), "Game (Deluxe)");
        assert_eq!(clean_game_title("Game (Enhanced Edition)"), "Game (Enhanced Edition)");
        assert_eq!(clean_game_title("Street Fighter (World Warrior)"), "Street Fighter (World Warrior)");
        assert_eq!(clean_game_title("Story (Pt. 2)"), "Story (Pt. 2)");
    }

    #[test]
    fn meta02_normalize_exact_title_collapses_dotted_acronyms() {
        assert_eq!(
            normalize_exact_title("S.T.A.L.K.E.R.: Shadow of Chernobyl"),
            "stalker shadow of chernobyl"
        );
        assert_eq!(
            simplify_search_query("S.T.A.L.K.E.R.: Call of Pripyat"),
            "STALKER Call of Pripyat"
        );
        assert_eq!(
            normalize_exact_title("S.T.A.L.K.E.R."),
            normalize_exact_title("STALKER")
        );
    }

    #[test]
    fn meta03_preserves_unicode_combining_marks() {
        // Japanese NFD katakana "ガ" = U+30AB ('カ') + U+3099 (combining dakuten, \p{M}).
        let nfd_ga = "カ\u{3099}";
        assert_eq!(simplify_search_query(nfd_ga), nfd_ga);
        assert_eq!(normalize_exact_title(nfd_ga), nfd_ga);
    }

    #[test]
    fn meta09_launchbox_year_only_and_month_year_fallback() {
        let html_year = r#"
            <h1>Old Game</h1>
            <table><tr><td class="row-header">Release Date</td><td>1998</td></tr></table>
        "#;
        let (meta_year, _) =
            parse_launchbox_detail_page(html_year, "https://gamesdb.launchbox-app.com/games/details/10");
        assert_eq!(meta_year.release_date, None);
        assert_eq!(meta_year.release_year, Some(1998));

        let html_month_year = r#"
            <h1>Old Game</h1>
            <table><tr><td class="row-header">Release Date</td><td>May 1998</td></tr></table>
        "#;
        let (meta_my, _) =
            parse_launchbox_detail_page(html_month_year, "https://gamesdb.launchbox-app.com/games/details/11");
        assert_eq!(meta_my.release_date, None);
        assert_eq!(meta_my.release_year, Some(1998));
    }

    #[test]
    fn meta10_gog_screenshot_url_normalization() {
        assert_eq!(
            normalize_gog_img("//images.gog-statics.com/shot_{formatter}.{ext}"),
            "https://images.gog-statics.com/shot.jpg"
        );
        assert_eq!(
            normalize_gog_img("https://images.gog-statics.com/shot/{formatter}.{ext}"),
            "https://images.gog-statics.com/shot/ggvgm.jpg"
        );
    }

    #[test]
    fn meta13_resolve_artwork_field_providers_honors_none_for_logo() {
        let route = crate::models::SourceMetadataRoute {
            primary: "steam".to_string(),
            fallback: None,
            artwork: "none".to_string(),
            cover_artwork: None,
            hero_artwork: None,
            logo_artwork: None,
        };
        let (cover, hero, logo) = resolve_artwork_field_providers(&route);
        assert_eq!(cover, "none");
        assert_eq!(hero, "none");
        assert_eq!(logo, "none");

        // Explicit logo override still wins over route.artwork == "none".
        let route_override = crate::models::SourceMetadataRoute {
            logo_artwork: Some("steamgriddb".to_string()),
            ..route
        };
        let (_, _, logo2) = resolve_artwork_field_providers(&route_override);
        assert_eq!(logo2, "steamgriddb");
    }

    #[test]
    fn meta14_normalize_release_date_iso_strict_separators_and_trailing_text() {
        assert_eq!(normalize_release_date_iso("2020-05-17"), Some("2020-05-17".to_string()));
        assert_eq!(normalize_release_date_iso("2020/05/17"), Some("2020-05-17".to_string()));
        assert_eq!(normalize_release_date_iso("2020.05.17"), Some("2020-05-17".to_string()));
        assert_eq!(normalize_release_date_iso("2020-05/17"), None);
        assert_eq!(normalize_release_date_iso("2024-03-15 garbage"), None);
        assert_eq!(
            normalize_release_date_iso("2024-03-15T12:30:00Z"),
            Some("2024-03-15".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("2024-03-15 12:30:00+00:00"),
            Some("2024-03-15".to_string())
        );
        assert_eq!(
            normalize_release_date_iso("2024-03-15 12:30:00 UTC"),
            Some("2024-03-15".to_string())
        );
    }

    #[test]
    fn meta15_html_unescape_uppercase_hex_and_typographic_entities() {
        assert_eq!(html_unescape("&#X41;&#x42;"), "AB");
        assert_eq!(
            html_unescape("&lsquo;a&rsquo; &ldquo;b&rdquo; &ndash; &mdash; &hellip;"),
            "\u{2018}a\u{2019} \u{201C}b\u{201D} \u{2013} \u{2014} \u{2026}"
        );
    }
}
