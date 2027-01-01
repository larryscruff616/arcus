//! Lean metadata & artwork pipeline for Arcus (`steam`, `igdb`, `launchbox`, `gog`, `steamgriddb`),
//! plus zero-key **Wikidata** (`P179`) franchise fallback and **PCGamingWiki** controller-support fallback.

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
pub use pcgw::resolve_pcgamingwiki_url_with_year;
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
    raw.map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

fn escape_igdb_query(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"").replace(['\r', '\n'], " ")
}

/// Computes the unified REQ-01 sort key for a candidate's release year:
/// - ROMs (`is_rom == true`) or unknown `target_year`: prefer the earliest known year.
/// - Store/PC games (`!is_rom`) with known `target_year`: prefer exact (0), then ±1 (1),
///   then missing year (2), then explicit conflict (3, ordered by delta then earliest).
pub fn year_match_sort_key(candidate_year: Option<i32>, is_rom: bool, target_year: Option<i32>) -> (u8, i32, i32) {
    if is_rom || target_year.is_none() {
        return (if candidate_year.is_some() { 0 } else { 1 }, 0, candidate_year.unwrap_or(i32::MAX));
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
        .min_by_key(|(_, item)| (year_match_sort_key(year_of(item), is_rom, target_year), tie_break(item)))
        .map(|(idx, _)| idx)
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Strips trademark/copyright symbols (`®`, `™`, `©`, `℠`, `(R)`, `(TM)`, `(C)`) and collapses whitespace.
pub fn strip_trademark_symbols(raw: &str) -> String {
    static TRADEMARK_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();
    let tm_re = TRADEMARK_RE.get_or_init(|| Regex::new(r"(?i)[®™©℠]|\((?:r|tm|c)\)").unwrap());
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s+").unwrap());
    multi_space_re.replace_all(tm_re.replace_all(raw, "").trim(), " ").to_string()
}

/// Cleans edition tags, trademarks, and region/dump tags from a game title before querying providers.
pub fn clean_game_title(title: &str) -> String {
    static REGION_RE: OnceLock<Regex> = OnceLock::new();
    static EDITION_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();
    let region_re = REGION_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*(\[[^\]]*\]|\((?:",
            r"usa|europe|japan|world|pal|ntsc(?:-[jue])?|",
            r"(?:en|fr|de|es|it|ja|pt|ru|zh|ko)(?:,(?:en|fr|de|es|it|ja|pt|ru|zh|ko))*|",
            r"rev\s*[\w.]+|dis[ck]\s*\d+|beta\s*\d*|demo|proto(?:type)?|",
            r"v?\d+\.\d+(?:\.\d+)?[a-z]?",
            r")\))"
        )).unwrap()
    });
    let edition_re = EDITION_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*[-:]?\s*\b(?:",
            r"game of the year edition|goty edition|goty|",
            r"definitive edition|complete edition|enhanced edition|",
            r"digital deluxe edition|deluxe edition|ultimate edition|standard edition|",
            r"collector'?s edition|special edition|gold edition|director'?s cut",
            r")\b\s*$"
        )).unwrap()
    });
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s{2,}").unwrap());
    let s = edition_re.replace_all(&region_re.replace_all(&strip_trademark_symbols(title), " "), "").into_owned();
    multi_space_re.replace_all(&s, " ").trim().trim_end_matches(&['-', ':'][..]).trim().to_string()
}

/// Strips combining diacritical marks and maps accented/extended Latin characters to plain ASCII.
pub fn fold_diacritics(s: &str) -> String {
    const MAP: &[(&str, &str)] = &[
        ("àáâãäåāăą", "a"), ("ÀÁÂÃÄÅĀĂĄ", "A"), ("èéêëēĕėęě", "e"), ("ÈÉÊËĒĔĖĘĚ", "E"),
        ("ìíîïĩīĭįı", "i"), ("ÌÍÎÏĨĪĬĮİ", "I"), ("òóôõöøōŏő", "o"), ("ÒÓÔÕÖØŌŎŐ", "O"),
        ("ùúûüũūŭůűų", "u"), ("ÙÚÛÜŨŪŬŮŰŲ", "U"), ("ýÿŷ", "y"), ("ÝŸŶ", "Y"),
        ("ñńņň", "n"), ("ÑŃŅŇ", "N"), ("çćĉċč", "c"), ("ÇĆĈĊČ", "C"),
        ("śŝşš", "s"), ("ŚŜŞŠ", "S"), ("źżž", "z"), ("ŹŻŽ", "Z"),
        ("ŕŗř", "r"), ("ŔŖŘ", "R"), ("ďđ", "d"), ("ĎĐ", "D"),
        ("ĝğġģ", "g"), ("ĜĞĠĢ", "G"), ("ĥħ", "h"), ("ĤĦ", "H"),
        ("ĵ", "j"), ("Ĵ", "J"), ("ķ", "k"), ("Ķ", "K"),
        ("ĺļľŀł", "l"), ("ĹĻĽĿŁ", "L"), ("ţťŧ", "t"), ("ŢŤŦ", "T"),
        ("ŵ", "w"), ("Ŵ", "W"),
        ("æ", "ae"), ("Æ", "AE"), ("œ", "oe"), ("Œ", "OE"),
        ("ß", "ss"), ("þ", "th"), ("Þ", "TH"),
    ];
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if ('\u{0300}'..='\u{036F}').contains(&c) {
            continue;
        }
        if c.is_ascii() {
            out.push(c);
        } else if let Some((_, rep)) = MAP.iter().find(|(chars, _)| chars.contains(c)) {
            out.push_str(rep);
        } else {
            out.push(c);
        }
    }
    out
}

fn normalize_title_common(input: &str, lowercase_and_amp: bool) -> String {
    static ACRONYM_RE: OnceLock<Regex> = OnceLock::new();
    static NON_ALNUM_RE: OnceLock<Regex> = OnceLock::new();
    let acronym_re = ACRONYM_RE.get_or_init(|| Regex::new(r"\b(?:[A-Za-z]\.){2,}[A-Za-z]?").unwrap());
    // Preserve Unicode combining marks (\p{M}) so NFD dakuten/non-Latin marks don't turn into spaces.
    let non_alnum_re = NON_ALNUM_RE.get_or_init(|| Regex::new(r"[^\p{L}\p{N}\p{M}\s]+").unwrap());

    let collapsed = acronym_re.replace_all(input, |caps: &regex::Captures| caps[0].replace('.', ""));
    let mut cleaned: String = fold_diacritics(&collapsed)
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '‘' | '`' | '´'))
        .collect();
    if lowercase_and_amp {
        cleaned = cleaned.to_lowercase().replace('&', " and ");
    }
    non_alnum_re.replace_all(&cleaned, " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Folds diacritics, strips trademark symbols and apostrophes, keeps dotted acronyms intact.
pub fn simplify_search_query(raw: &str) -> String {
    normalize_title_common(&strip_trademark_symbols(raw), false)
}

pub(super) fn simplified_fallback_query(raw: &str) -> Option<String> {
    let simplified = simplify_search_query(raw);
    (!simplified.is_empty() && !simplified.eq_ignore_ascii_case(raw.trim())).then_some(simplified)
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
        )).unwrap()
    });
    normalize_title_common(&region_dump_re.replace_all(&strip_trademark_symbols(raw), " "), true)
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
                if idx == 0
                    || matches!(
                        prev,
                        Some("and" | "or" | "with" | "to" | "for" | "am" | "if" | "that" | "when" | "as" | "like" | "than" | "but" | "so")
                    )
                {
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
            if is_roman || is_ascii_digits(tok) {
                if let Some(n) = crate::smart_match::parse_canonical_number(tok) {
                    return n.to_string();
                }
            }
            (*tok).to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns `true` when `candidate` is an exact normalized title match for `query`, with Roman↔Arabic numeral fallback.
pub fn is_title_match(query: &str, candidate: &str) -> bool {
    let (a, b) = (normalize_exact_title(query), normalize_exact_title(candidate));
    !a.is_empty() && !b.is_empty() && (a == b || canonicalize_numerals_for_match(&a) == canonicalize_numerals_for_match(&b))
}

fn read_secret_non_empty(key: &str) -> Option<String> {
    credentials::get_secret(key).ok().flatten().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub(super) fn get_igdb_credentials() -> Result<(String, String), String> {
    match (read_secret_non_empty("igdb_client_id"), read_secret_non_empty("igdb_client_secret")) {
        (Some(id), Some(secret)) => Ok((id, secret)),
        _ => Err("IGDB Client ID / Secret not configured in Settings -> Metadata".to_string()),
    }
}

pub(super) fn get_sgdb_api_key() -> Result<String, String> {
    read_secret_non_empty("steamgriddb_api_key")
        .ok_or_else(|| "SteamGridDB API key not configured in Settings -> Metadata".to_string())
}

pub(super) async fn get_json_limited<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    bearer: Option<&str>,
    label: &str,
) -> Result<T, String> {
    let resp = get_with_429_retry(client, url, bearer).await.map_err(|e| format!("{label} failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{label} returned HTTP {}", resp.status()));
    }
    crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES)
        .await
        .map_err(|e| format!("Failed to parse {label}: {e}"))
}

pub(super) async fn get_json_opt_limited<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    bearer: Option<&str>,
) -> Option<T> {
    let resp = get_with_429_retry(client, url, bearer).await.ok()?;
    if !resp.status().is_success() { return None; }
    crate::artwork::read_response_json_limited(resp, MAX_METADATA_BODY_BYTES).await.ok()
}

pub(super) async fn get_text_opt_limited(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = get_with_429_retry(client, url, None).await.ok()?;
    if !resp.status().is_success() { return None; }
    crate::artwork::read_response_text_limited(resp, MAX_METADATA_BODY_BYTES).await.ok()
}

pub(super) fn json_id_string(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string()))
}

pub(super) fn push_artwork_candidate(list: &mut Vec<ArtworkCandidate>, url: String, source: &str, prepend: bool) {
    if list.iter().any(|c| c.url == url) { return; }
    let candidate = ArtworkCandidate { url, thumb_url: None, width: None, height: None, source: source.to_string() };
    if prepend { list.insert(0, candidate); } else { list.push(candidate); }
}

/// Normalizes Steam `appdetails` JSON controller support to `"controller"` or `"km_only"`.
pub fn parse_steam_controller_support(data: &serde_json::Value) -> String {
    if let Some(cats) = data.get("categories").and_then(|v| v.as_array()) {
        for cat in cats {
            if matches!(cat.get("id").and_then(|v| v.as_u64()), Some(28) | Some(18))
                || cat.get("description").and_then(|v| v.as_str()).is_some_and(|d| d.to_ascii_lowercase().contains("controller support"))
            {
                return "controller".to_string();
            }
        }
    }
    if data.get("controller_support").and_then(|v| v.as_str()).is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "full" | "partial")) {
        return "controller".to_string();
    }
    "km_only".to_string()
}

/// Inspects GOG `/_embedded/features` and `/features` arrays for `"controller"`.
pub fn parse_gog_features_controller_support(val: &serde_json::Value) -> Option<String> {
    for ptr in ["/_embedded/features", "/features"] {
        if let Some(arr) = val.pointer(ptr).and_then(|v| v.as_array()) {
            for entry in arr {
                let hit = entry.as_str().is_some_and(|s| s.to_ascii_lowercase().contains("controller"))
                    || entry.as_object().is_some_and(|obj| {
                        ["id", "slug", "name"].iter().any(|k| obj.get(*k).and_then(|v| v.as_str()).is_some_and(|s| s.to_ascii_lowercase().contains("controller")))
                    });
                if hit { return Some("controller".to_string()); }
            }
        }
    }
    None
}

fn parse_month_name(raw: &str) -> Option<u32> {
    match raw.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1), "feb" | "february" => Some(2), "mar" | "march" => Some(3),
        "apr" | "april" => Some(4), "may" => Some(5), "jun" | "june" => Some(6),
        "jul" | "july" => Some(7), "aug" | "august" => Some(8), "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10), "nov" | "november" => Some(11), "dec" | "december" => Some(12),
        _ => None,
    }
}

/// Normalizes release date strings (`"YYYY-MM-DD..."`, `"YYYY.MM.DD"`, `"May 17, 2011"`, `"17 May 2011"`, etc.) to `"YYYY-MM-DD"`.
pub fn normalize_release_date_iso(raw: &str) -> Option<String> {
    static YMD_RE: OnceLock<Regex> = OnceLock::new();
    static MDY_RE: OnceLock<Regex> = OnceLock::new();
    static DMY_RE: OnceLock<Regex> = OnceLock::new();
    let s = raw.trim();
    if s.is_empty() { return None; }
    let fmt = |y: &str, m: u32, d: &str| chrono::NaiveDate::from_ymd_opt(y.parse().ok()?, m, d.parse().ok()?).map(|dt| dt.format("%Y-%m-%d").to_string());

    let ymd_re = YMD_RE.get_or_init(|| Regex::new(r"(?i)^(\d{4})([-./])(\d{1,2})([-./])(\d{1,2})(?:$|(?:T|\s+)\d{1,2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:\s*(?:Z|[+-]\d{2}:?\d{2}|UTC|GMT))?$)").unwrap());
    if let Some(cap) = ymd_re.captures(s) {
        return if cap[2] != cap[4] { None } else { fmt(&cap[1], cap[3].parse().ok()?, &cap[5]) };
    }
    let mdy_re = MDY_RE.get_or_init(|| Regex::new(r"(?i)^([a-z]+)\s+(\d{1,2}),?\s+(\d{4})$").unwrap());
    if let Some(cap) = mdy_re.captures(s) {
        return fmt(&cap[3], parse_month_name(&cap[1])?, &cap[2]);
    }
    let dmy_re = DMY_RE.get_or_init(|| Regex::new(r"(?i)^(\d{1,2})\s+([a-z]+),?\s+(\d{4})$").unwrap());
    dmy_re.captures(s).and_then(|cap| fmt(&cap[3], parse_month_name(&cap[2])?, &cap[1]))
}

fn initial_meta(release_year: Option<i32>, is_rom: bool) -> FetchedMetadata {
    FetchedMetadata {
        title: None,
        release_year,
        controller_support: is_rom.then(|| "controller".to_string()),
        source: "none".to_string(),
        ..Default::default()
    }
}

pub(super) fn extract_effective_ids(meta: &FetchedMetadata, steam_app_id: Option<&str>, gog_product_id: Option<&str>) -> (Option<String>, Option<String>) {
    let discovered_steam = matches!(meta.source.as_str(), "steam" | "steam_store")
        .then(|| meta.external_id.as_deref().map(str::trim).filter(|s| is_ascii_digits(s))).flatten().map(String::from);
    let discovered_gog = (meta.source == "gog").then(|| normalize_non_empty(meta.external_id.as_deref())).flatten();
    (normalize_non_empty(steam_app_id).or(discovered_steam), normalize_non_empty(gog_product_id).or(discovered_gog))
}

fn finalize_controller_support(is_rom: bool, current: Option<&str>) -> String {
    if is_rom || matches!(current, Some("controller" | "full" | "partial")) { "controller".to_string() } else { "km_only".to_string() }
}

pub(super) async fn apply_wikidata_fallback(meta: &mut FetchedMetadata, cleaned: &str, year: Option<i32>, is_rom: bool) {
    if meta.franchise_name.is_none() {
        if let Ok(Some((franchise, qid))) = fetch_wikidata_series(cleaned, year, is_rom).await {
            meta.franchise_name = Some(franchise);
            meta.external_franchise_id = Some(qid);
            if meta.source == "none" { meta.source = "wikidata".to_string(); }
        }
    }
}

pub(super) async fn apply_pcgw_controller_fallback(
    meta: &mut FetchedMetadata,
    cleaned: &str,
    year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
) {
    if !is_rom && meta.controller_support.as_deref() != Some("controller") {
        if let Ok(Some(support)) = fetch_pcgw_controller_support_with_ids(cleaned, year, steam_app_id, gog_product_id).await {
            meta.controller_support = Some(support);
        }
    }
}

/// Fetches lean metadata for a game by iterating through `enabled_sources` in priority order.
pub async fn fetch_game_metadata(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    is_rom: bool,
    enabled_sources: &[String],
) -> Result<FetchedMetadata, String> {
    let cleaned = clean_game_title(title);
    let mut meta = initial_meta(release_year, is_rom);
    let default_sources = ["steam", "igdb", "launchbox", "gog", "steamgriddb"];
    let source_iter: Vec<&str> = if enabled_sources.is_empty() {
        default_sources.to_vec()
    } else {
        enabled_sources.iter().map(String::as_str).collect()
    };

    for src in source_iter {
        if src.trim().eq_ignore_ascii_case("steamgriddb") { continue; }
        if let Some(found) = query_single_metadata_source(src, &cleaned, release_year, steam_app_id, None, is_rom).await {
            merge_missing(&mut meta, found, is_rom);
        }
    }

    let effective_year = meta.release_year.or(release_year);
    let (effective_steam, effective_gog) = extract_effective_ids(&meta, steam_app_id, None);
    apply_wikidata_fallback(&mut meta, &cleaned, effective_year, is_rom).await;
    apply_pcgw_controller_fallback(&mut meta, &cleaned, effective_year, effective_steam.as_deref(), effective_gog.as_deref(), is_rom).await;

    if meta.title.as_deref().map(str::trim).unwrap_or("").is_empty() {
        meta.title = Some(cleaned);
    }
    meta.controller_support = Some(finalize_controller_support(is_rom, meta.controller_support.as_deref()));
    Ok(meta)
}

pub(super) async fn query_single_metadata_source_with_art(
    source: &str,
    cleaned_title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
) -> Option<(FetchedMetadata, ArtworkCandidates)> {
    match source.trim().to_ascii_lowercase().as_str() {
        "igdb" => {
            let (id, secret) = get_igdb_credentials().ok()?;
            fetch_from_igdb_with_rule(&id, &secret, cleaned_title, release_year, is_rom).await.ok().flatten()
        }
        "steam" | "steam_store" => {
            let meta = if let Some(app_id) = steam_app_id.filter(|s| !s.trim().is_empty()) {
                fetch_steam_appdetails(app_id.trim()).await.ok().flatten()
            } else if !is_rom {
                match search_steam_app_id_with_year(cleaned_title, release_year, is_rom).await.ok().flatten() {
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
        "launchbox" => fetch_from_launchbox_with_year(cleaned_title, release_year, is_rom).await.ok().flatten(),
        "gog" => {
            if let Some(pid) = gog_product_id.filter(|s| !s.trim().is_empty()) {
                if let Ok(Some(pair)) = fetch_gog_product_details(pid.trim()).await {
                    return Some(pair);
                }
            }
            fetch_from_gog_with_year(cleaned_title, release_year, is_rom).await.ok().flatten()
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
    query_single_metadata_source_with_art(source, cleaned_title, release_year, steam_app_id, gog_product_id, is_rom)
        .await
        .map(|(m, _)| m)
}

fn resolve_artwork_provider(override_opt: Option<&str>, default_provider: &str, primary_key: &str) -> String {
    let raw = override_opt.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(default_provider).trim().to_ascii_lowercase();
    if raw == "same" || raw.is_empty() { primary_key.to_string() } else { raw }
}

fn resolve_artwork_field_providers(route: &crate::models::SourceMetadataRoute) -> (String, String, String) {
    let primary_key = route.primary.trim().to_ascii_lowercase();
    let base = route.artwork.trim();
    let logo_default = if base.eq_ignore_ascii_case("none") { "none" } else { "steamgriddb" };
    (
        resolve_artwork_provider(route.cover_artwork.as_deref(), base, &primary_key),
        resolve_artwork_provider(route.hero_artwork.as_deref(), base, &primary_key),
        resolve_artwork_provider(route.logo_artwork.as_deref(), logo_default, &primary_key),
    )
}

fn unique_artwork_providers_to_fetch(cover: &str, hero: &str, logo: &str, skip: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    for p in [cover, hero, logo] {
        let norm = p.trim().to_ascii_lowercase();
        if norm.is_empty() || norm == "none" || skip == Some(norm.as_str()) || out.contains(&norm) {
            continue;
        }
        out.push(norm);
    }
    out
}

/// Fetches metadata for a game using an explicit per-source routing rule.
pub async fn fetch_game_metadata_with_route(
    title: &str,
    release_year: Option<i32>,
    steam_app_id: Option<&str>,
    gog_product_id: Option<&str>,
    is_rom: bool,
    route: &crate::models::SourceMetadataRoute,
) -> Result<FetchedMetadata, String> {
    fetch_game_metadata_with_route_and_art(title, release_year, steam_app_id, gog_product_id, is_rom, route)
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
        return match get_sgdb_api_key() {
            Ok(key) => fetch_sgdb_with_key_and_year(&key, cleaned_title, steam_app_id, release_year, is_rom).await,
            Err(_) => Ok(ArtworkCandidates::default()),
        };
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
    let mut meta = initial_meta(release_year, is_rom);
    let primary_key = route.primary.trim().to_ascii_lowercase();
    let mut tried_igdb = primary_key == "igdb";
    let mut fallback_queried = false;
    let fb_key_opt = route
        .fallback
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != &primary_key);

    let mut fetched_art = std::collections::HashMap::new();
    if let Some((pm, p_art)) = query_single_metadata_source_with_art(&primary_key, &cleaned, release_year, steam_app_id, gog_product_id, is_rom).await {
        fetched_art.insert(primary_key.clone(), p_art);
        merge_missing(&mut meta, pm, is_rom);
    }

    let has_verified_poster = meta.steam_poster_url.as_deref().is_some_and(|u| !u.is_empty() && (!is_steam_cdn_url(u) || primary_key == "steam"));
    if !((meta.description.is_some() || meta.release_date.is_some()) && has_verified_poster) {
        if let Some(ref fb_key) = fb_key_opt {
            fallback_queried = true;
            if fb_key == "igdb" { tried_igdb = true; }
            if let Some((fm, f_art)) = query_single_metadata_source_with_art(fb_key, &cleaned, release_year, steam_app_id, gog_product_id, is_rom).await {
                fetched_art.insert(fb_key.clone(), f_art);
                merge_missing(&mut meta, fm, is_rom);
            }
        }
    }

    // META-22: Forward discovered Steam/GOG IDs when primary/fallback resolved them via search.
    let (effective_steam, effective_gog) = extract_effective_ids(&meta, steam_app_id, gog_product_id);
    let (eff_steam_ref, eff_gog_ref) = (effective_steam.as_deref(), effective_gog.as_deref());
    let effective_year = meta.release_year.or(release_year);

    let (cover_provider, hero_provider, logo_provider) = resolve_artwork_field_providers(route);
    let allow_sgdb_steam_fallback = matches!(primary_key.as_str(), "steam" | "steam_store");
    for provider in unique_artwork_providers_to_fetch(&cover_provider, &hero_provider, &logo_provider, Some(&primary_key)) {
        if fetched_art.contains_key(&provider) { continue; }
        if let Ok(candidates) = fetch_artwork_by_source_with_ids(&cleaned, &provider, eff_steam_ref, eff_gog_ref, allow_sgdb_steam_fallback, effective_year, is_rom).await {
            fetched_art.insert(provider, candidates);
        }
    }

    let fb_art = fb_key_opt.as_deref().and_then(|k| fetched_art.get(k));
    let pick_art = |provider: &str, field: fn(&ArtworkCandidates) -> &[ArtworkCandidate]| {
        if provider == "none" { return Vec::new(); }
        fetched_art.get(provider).map(field).filter(|s| !s.is_empty())
            .or_else(|| fb_art.map(field).filter(|s| !s.is_empty()))
            .map(|s| s.to_vec())
            .unwrap_or_default()
    };
    let combined_art = ArtworkCandidates {
        posters: pick_art(&cover_provider, |c| &c.posters),
        heroes: pick_art(&hero_provider, |c| &c.heroes),
        logos: pick_art(&logo_provider, |c| &c.logos),
        icons: Vec::new(),
    };
    let apply_art = |dst: &mut Option<String>, provider: &str, list: &[ArtworkCandidate]| {
        if provider == "none" {
            *dst = None;
        } else if provider != primary_key {
            if let Some(url) = list.first().map(|c| c.url.clone()) { *dst = Some(url); }
        }
    };
    apply_art(&mut meta.steam_poster_url, &cover_provider, &combined_art.posters);
    apply_art(&mut meta.steam_hero_url, &hero_provider, &combined_art.heroes);
    apply_art(&mut meta.steam_logo_url, &logo_provider, &combined_art.logos);

    apply_pcgw_controller_fallback(&mut meta, &cleaned, effective_year, eff_steam_ref, eff_gog_ref, is_rom).await;
    if !is_rom && meta.controller_support.is_none() {
        if let Ok(Some(found_id)) = search_steam_app_id_with_year(&cleaned, effective_year, is_rom).await {
            if let Ok(Some(sm)) = fetch_steam_appdetails(&found_id).await {
                if sm.title.as_deref().is_some_and(|t| is_title_match(&cleaned, t)) {
                    if let Some(cs) = sm.controller_support { meta.controller_support = Some(cs); }
                }
            }
        }
    }

    if meta.franchise_name.is_none() && !fallback_queried {
        if let Some(ref fb_key) = fb_key_opt {
            if fb_key == "igdb" || fb_key == "launchbox" {
                if fb_key == "igdb" { tried_igdb = true; }
                if let Some(fm) = query_single_metadata_source(fb_key, &cleaned, effective_year, eff_steam_ref, eff_gog_ref, is_rom).await {
                    merge_missing(&mut meta, fm, is_rom);
                }
            }
        }
    }
    if meta.franchise_name.is_none() && !tried_igdb {
        if let Some(igdb_meta) = query_single_metadata_source("igdb", &cleaned, effective_year, eff_steam_ref, eff_gog_ref, is_rom).await {
            merge_missing(&mut meta, igdb_meta, is_rom);
        }
    }
    apply_wikidata_fallback(&mut meta, &cleaned, effective_year, is_rom).await;

    if meta.title.as_deref().map(str::trim).unwrap_or("").is_empty() { meta.title = Some(cleaned); }
    if let Some(iso) = meta.release_date.as_deref().and_then(normalize_release_date_iso) {
        meta.release_date = Some(iso);
    }
    meta.controller_support = Some(finalize_controller_support(is_rom, meta.controller_support.as_deref()));
    Ok((meta, combined_art))
}

fn merge_missing(dst: &mut FetchedMetadata, src: FetchedMetadata, is_rom: bool) {
    macro_rules! fill {
        ($($field:ident),+ $(,)?) => {
            $(if dst.$field.is_none() { dst.$field = src.$field; })+
        };
    }
    if dst.source == "none" && src.source != "none" { dst.source = src.source; }
    if dst.title.is_none() { dst.title = src.title.filter(|s| !s.trim().is_empty()); }
    fill!(
        external_id, franchise_name, external_franchise_id, release_date, release_year,
        description, developer, publisher, steam_poster_url, steam_hero_url, steam_logo_url,
    );
    if !is_rom {
        match (dst.controller_support.as_deref(), src.controller_support.as_deref()) {
            (_, Some("controller")) => dst.controller_support = Some("controller".to_string()),
            (None, Some(other)) => {
                dst.controller_support = Some(if matches!(other, "full" | "partial") { "controller" } else { "km_only" }.to_string());
            }
            _ => {}
        }
    }
}

/// Fetches poster, hero, clear-logo, and icon candidate URLs from `source` using REQ-01 date matching.
pub async fn fetch_artwork_by_source_with_year(
    title: &str,
    source: &str,
    steam_app_id: Option<&str>,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<ArtworkCandidates, String> {
    let cleaned = clean_game_title(&strip_trademark_symbols(title));
    match source.trim().to_ascii_lowercase().as_str() {
        "steamgriddb" => fetch_steamgriddb_artwork_with_year(&cleaned, steam_app_id, release_year, is_rom).await,
        "igdb" => {
            let (id, secret) = get_igdb_credentials()?;
            Ok(fetch_from_igdb_with_rule(&id, &secret, &cleaned, release_year, is_rom).await?.map(|(_, art)| art).unwrap_or_default())
        }
        "launchbox" => Ok(fetch_from_launchbox_with_year(&cleaned, release_year, is_rom).await?.map(|(_, art)| art).unwrap_or_default()),
        "gog" => Ok(fetch_from_gog_with_year(&cleaned, release_year, is_rom).await?.map(|(_, art)| art).unwrap_or_default()),
        "steam" | "steam_store" => {
            let app_id = match steam_app_id.filter(|s| !s.trim().is_empty()) {
                Some(id) => Some(id.trim().to_string()),
                None => search_steam_app_id_with_year(&cleaned, release_year, is_rom).await?,
            };
            Ok(steam_cdn_candidates(app_id.as_deref()))
        }
        other => Err(format!("Unsupported artwork source '{other}'")),
    }
}

pub async fn fetch_artwork_by_source(title: &str, source: &str, steam_app_id: Option<&str>) -> Result<ArtworkCandidates, String> {
    fetch_artwork_by_source_with_year(title, source, steam_app_id, None, false).await
}

pub(super) fn steam_cdn_url(app_id: &str, asset: &str) -> String {
    format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/{asset}")
}

fn steam_cdn_candidates(steam_app_id: Option<&str>) -> ArtworkCandidates {
    let mut candidates = ArtworkCandidates::default();
    if let Some(id) = steam_app_id.map(str::trim).filter(|s| !s.is_empty()) {
        let cand = |asset: &str, thumb: Option<&str>, width: Option<u32>, height: Option<u32>| ArtworkCandidate {
            url: steam_cdn_url(id, asset),
            thumb_url: thumb.map(|t| steam_cdn_url(id, t)),
            width,
            height,
            source: "steam".to_string(),
        };
        candidates.posters.push(cand("library_600x900_2x.jpg", Some("library_600x900.jpg"), Some(1200), Some(1800)));
        candidates.posters.push(cand("library_600x900.jpg", Some("library_600x900.jpg"), Some(600), Some(900)));
        candidates.heroes.push(cand("library_hero.jpg", None, Some(1920), Some(620)));
        candidates.heroes.push(cand("page_bg_generated_v6b.jpg", None, Some(1438), Some(810)));
        candidates.logos.push(cand("logo.png", None, None, None));
    }
    candidates
}

/// Fetches artwork candidates from SteamGridDB using REQ-01 date matching (with Steam CDN fallback).
pub async fn fetch_steamgriddb_artwork_with_year(
    title: &str,
    steam_app_id: Option<&str>,
    release_year: Option<i32>,
    is_rom: bool,
) -> Result<ArtworkCandidates, String> {
    if let Some(key) = read_secret_non_empty("steamgriddb_api_key") {
        return fetch_sgdb_with_key_and_year(&key, title, steam_app_id, release_year, is_rom).await;
    }
    Ok(steam_cdn_candidates(steam_app_id))
}

pub async fn fetch_steamgriddb_artwork(title: &str, steam_app_id: Option<&str>) -> Result<ArtworkCandidates, String> {
    fetch_steamgriddb_artwork_with_year(title, steam_app_id, None, false).await
}

/// Tests configured IGDB (Twitch) credentials by requesting a fresh OAuth token.
pub async fn test_igdb_connection() -> Result<bool, String> {
    let client_id = credentials::get_secret("igdb_client_id")?.filter(|s| !s.trim().is_empty()).ok_or_else(|| "IGDB Client ID is not configured".to_string())?;
    let client_secret = credentials::get_secret("igdb_client_secret")?.filter(|s| !s.trim().is_empty()).ok_or_else(|| "IGDB Client Secret is not configured".to_string())?;
    Ok(!fetch_twitch_token_inner(client_id.trim(), client_secret.trim(), true).await?.is_empty())
}

/// Tests configured SteamGridDB API key against the autocomplete endpoint.
pub async fn test_steamgriddb_connection() -> Result<bool, String> {
    let api_key = credentials::get_secret("steamgriddb_api_key")?.filter(|s| !s.trim().is_empty()).ok_or_else(|| "SteamGridDB API key is not configured".to_string())?;
    let resp = http_client()?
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

fn parse_retry_after_capped(headers: &reqwest::header::HeaderMap, fallback_ms: u64) -> std::time::Duration {
    let max_delay = std::time::Duration::from_secs(5);
    if let Some(raw) = headers.get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).map(str::trim) {
        if let Ok(secs) = raw.parse::<u64>() {
            return std::time::Duration::from_secs(secs).min(max_delay);
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(raw) {
            return dt.with_timezone(&Utc).signed_duration_since(Utc::now()).to_std().map_or(std::time::Duration::ZERO, |d| d.min(max_delay));
        }
    }
    std::time::Duration::from_millis(fallback_ms).min(max_delay)
}

pub(super) async fn send_with_429_retry(
    build_req: impl Fn() -> reqwest::RequestBuilder,
    backoff_ms: &[u64],
) -> Result<reqwest::Response, reqwest::Error> {
    let mut attempt = 0usize;
    loop {
        let resp = build_req().send().await?;
        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < backoff_ms.len() {
            let delay = parse_retry_after_capped(resp.headers(), backoff_ms[attempt]);
            attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        return Ok(resp);
    }
}

async fn get_with_429_retry(client: &reqwest::Client, url: &str, bearer_auth: Option<&str>) -> Result<reqwest::Response, reqwest::Error> {
    send_with_429_retry(|| match bearer_auth { Some(key) => client.get(url).bearer_auth(key), None => client.get(url) }, &[500, 1200]).await
}

async fn get_gog_with_429_retry(client: &reqwest::Client, url: &str) -> Result<reqwest::Response, reqwest::Error> {
    send_with_429_retry(|| client.get(url).header("Cookie", "gog_lc=US_USD_en-US"), &[500, 1200]).await
}

fn strip_html_tags(raw: &str) -> String {
    static SCRIPT_STYLE_RE: OnceLock<Regex> = OnceLock::new();
    static BLOCK_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let script_style_re = SCRIPT_STYLE_RE.get_or_init(|| Regex::new(r"(?is)<(?:script|style)\b[^>]*>.*?</(?:script|style)>").unwrap());
    let block_tag_re = BLOCK_TAG_RE.get_or_init(|| Regex::new(r"(?i)</?(?:br|hr|p|div|li|ul|ol|tr|td|th|table|h[1-6]|blockquote|section|article)\b[^>]*>").unwrap());
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let no_scripts = script_style_re.replace_all(raw, " ");
    let with_spaces = block_tag_re.replace_all(&no_scripts, " ");
    let stripped = tag_re.replace_all(&with_spaces, "");
    html_unescape(&stripped).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn html_unescape(s: &str) -> String {
    static ENTITY_RE: OnceLock<Regex> = OnceLock::new();
    let entity_re = ENTITY_RE.get_or_init(|| {
        Regex::new(r"&(?:#[xX]([0-9a-fA-F]+)|#(\d+)|(amp|lt|gt|quot|apos|nbsp|rsquo|lsquo|ldquo|rdquo|ndash|mdash|hellip));").unwrap()
    });
    entity_re.replace_all(s, |caps: &regex::Captures| {
        if let Some(hex) = caps.get(1) {
            if let Some(ch) = u32::from_str_radix(hex.as_str(), 16).ok().and_then(char::from_u32) { return ch.to_string(); }
        } else if let Some(dec) = caps.get(2) {
            if let Some(ch) = dec.as_str().parse::<u32>().ok().and_then(char::from_u32) { return ch.to_string(); }
        } else if let Some(named) = caps.get(3) {
            return match named.as_str() {
                "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", "nbsp" => " ",
                "rsquo" => "\u{2019}", "lsquo" => "\u{2018}", "ldquo" => "\u{201C}", "rdquo" => "\u{201D}",
                "ndash" => "\u{2013}", "mdash" => "\u{2014}", "hellip" => "\u{2026}", other => other,
            }.to_string();
        }
        caps[0].to_string()
    }).into_owned()
}

fn extract_year_from_str(s: &str) -> Option<i32> {
    static YEAR_RE: OnceLock<Regex> = OnceLock::new();
    YEAR_RE.get_or_init(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap())
        .captures(s).and_then(|c| c.get(1)).and_then(|m| m.as_str().parse::<i32>().ok())
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
