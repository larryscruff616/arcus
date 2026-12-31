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
use crate::models::{ArtworkCandidate, ArtworkCandidates, FetchedMetadata};
#[cfg(test)]
use crate::models::MetadataSearchResult;
use chrono::Utc;
#[cfg(test)]
use chrono::{DateTime, Datelike};
use regex::Regex;
use std::sync::OnceLock;

mod gog;
mod igdb;
mod launchbox;
mod pcgw;
mod search;
mod steam;
mod steamgriddb;
mod wikidata;

#[cfg(test)]
mod tests;

pub use gog::{parse_gog_productcard_data, remove_gog_description_promos};
pub use launchbox::{parse_launchbox_detail_page, parse_launchbox_search_results};
pub use pcgw::{resolve_pcgamingwiki_url, resolve_pcgamingwiki_url_with_year};
pub use search::{
    enrich_search_result_details, fetch_selected_source_metadata, search_metadata_by_source,
};
pub use steamgriddb::fetch_steamgriddb_artwork_by_game_id;

use gog::{fetch_from_gog_with_year, fetch_gog_product_details};
use igdb::{fetch_from_igdb_with_rule, fetch_twitch_token_inner};
use launchbox::fetch_from_launchbox_with_year;
use pcgw::fetch_pcgw_controller_support_with_ids;
use steam::{fetch_steam_appdetails, search_steam_app_id_with_year};
use steamgriddb::fetch_sgdb_with_key_and_year;
use wikidata::fetch_wikidata_series;

#[cfg(test)]
use gog::{extract_gog_game_store_url, is_rejected_gog_icon_url, normalize_gog_img, pick_best_gog_product};
#[cfg(test)]
use igdb::{
    collect_igdb_franchise_options, extract_igdb_franchise, hash_secret, pick_best_igdb_game,
    pick_best_igdb_game_with_rule, IgdbGame, IgdbNamed,
};
#[cfg(test)]
use launchbox::pick_best_launchbox_match;
#[cfg(test)]
use pcgw::{
    escape_cargo_value, extract_pcgw_page_from_cargo_rows,
    extract_pcgw_page_from_cargo_rows_with_rule, format_pcgw_wiki_url, parse_pcgw_controller_row,
    select_pcgw_search_match, select_pcgw_search_match_with_rule,
};
#[cfg(test)]
use search::rank_search_results;
#[cfg(test)]
use steam::pick_best_steam_app_by_year;
#[cfg(test)]
use steamgriddb::{
    is_portrait_candidate, select_sgdb_match_id, select_sgdb_match_id_with_rule,
    select_sgdb_match_id_with_year, SgdbGame,
};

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

pub(super) fn get_igdb_credentials() -> Result<(String, String), String> {
    let read_non_empty = |key: &str| {
        credentials::get_secret(key)
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    match (
        read_non_empty("igdb_client_id"),
        read_non_empty("igdb_client_secret"),
    ) {
        (Some(id), Some(secret)) => Ok((id, secret)),
        _ => Err("IGDB Client ID / Secret not configured in Settings -> Metadata".to_string()),
    }
}

pub(super) fn get_sgdb_api_key() -> Result<String, String> {
    credentials::get_secret("steamgriddb_api_key")
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "SteamGridDB API key not configured in Settings -> Metadata".to_string())
}

pub(super) async fn get_json_limited<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    bearer: Option<&str>,
    label: &str,
) -> Result<T, String> {
    let resp = get_with_429_retry(client, url, bearer)
        .await
        .map_err(|e| format!("{label} failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{label} returned HTTP {}", resp.status()));
    }
    crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES)
        .await
        .map_err(|e| format!("Failed to parse {label}: {e}"))
}

pub(super) fn json_id_string(v: &serde_json::Value) -> Option<String> {
    v.as_str()
        .map(String::from)
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}

pub(super) fn push_artwork_candidate(
    list: &mut Vec<ArtworkCandidate>,
    url: String,
    source: &str,
    prepend: bool,
) {
    if list.iter().any(|c| c.url == url) {
        return;
    }
    let candidate = ArtworkCandidate {
        url,
        thumb_url: None,
        width: None,
        height: None,
        source: source.to_string(),
    };
    if prepend {
        list.insert(0, candidate);
    } else {
        list.push(candidate);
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
                if let Ok((client_id, client_secret)) = get_igdb_credentials() {
                    if let Ok(Some((igdb_meta, _))) = fetch_from_igdb_with_rule(
                        &client_id,
                        &client_secret,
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
            if let Ok((client_id, client_secret)) = get_igdb_credentials() {
                return fetch_from_igdb_with_rule(
                    &client_id,
                    &client_secret,
                    cleaned_title,
                    release_year,
                    is_rom,
                )
                .await
                .ok()
                .flatten();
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
        if let Ok(key) = get_sgdb_api_key() {
            return fetch_sgdb_with_key_and_year(&key, cleaned_title, steam_app_id, release_year, is_rom)
                .await;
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
            let (client_id, client_secret) = get_igdb_credentials()?;
            Ok(fetch_from_igdb_with_rule(
                &client_id,
                &client_secret,
                &cleaned,
                release_year,
                is_rom,
            )
            .await?
            .map(|(_, art)| art)
            .unwrap_or_default())
        }
        "launchbox" => Ok(
            fetch_from_launchbox_with_year(&cleaned, release_year, is_rom)
                .await?
                .map(|(_, art)| art)
                .unwrap_or_default(),
        ),
        "gog" => Ok(fetch_from_gog_with_year(&cleaned, release_year, is_rom)
            .await?
            .map(|(_, art)| art)
            .unwrap_or_default()),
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
// Shared HTTP Retry, HTML & Parsing Helpers
// ---------------------------------------------------------------------------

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

fn extract_year_from_str(s: &str) -> Option<i32> {
    static YEAR_RE: OnceLock<Regex> = OnceLock::new();
    let re = YEAR_RE.get_or_init(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
    re.captures(s)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i32>().ok())
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
