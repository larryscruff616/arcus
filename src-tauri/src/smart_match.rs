//! Arcus Smart Match Engine
//!
//! Two-stage series resolution:
//! - Stage A (Membership): Metadata franchise/series first (`FetchedMetadata.franchise_name`),
//!   falling back to normalized title-prefix grouping when metadata lacks franchise info.
//! - Stage B (Placement):
//!   1. Format-agnostic number normalization (Arabic 0..50, Roman I..XXX, English words zero..twenty).
//!   2. Numbered series -> pure base title (1) + pure numbered entries go to Main Series;
//!      both non-numbered entries (e.g. *Final Fantasy Tactics*) AND numbered entries with
//!      subtitles/sub-designations (e.g. *Final Fantasy VII Remake*, *Final Fantasy X-2*)
//!      go to the auto sub-group (`Spin-offs & Subtitled Titles`).
//!   3. Non-numbered mainline series (e.g. *Batman: Arkham*, *A Plague Tale*) confirmed by
//!      metadata + no-numbers check keep all mainline subtitle entries in Main Series sorted
//!      by release date.
//!   4. Release-date-aware identity: `should_merge_as_duplicate` never merges entries whose
//!      release years differ by more than 2 years.

use crate::models::SmartMatchResult;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

pub const DEFAULT_SUB_GROUP_NAME: &str = "Spin-offs & Subtitled Titles";

/// Lightweight input record representing a game being evaluated by Smart Match.
#[derive(Debug, Clone)]
pub struct MatchCandidate {
    pub game_id: String,
    pub title: String,
    pub release_date: Option<String>,
    pub franchise_name: Option<String>,
    pub external_franchise_id: Option<String>,
    pub is_non_numbered_mainline: bool,
    pub is_manual_override: bool,
    pub existing_series_id: Option<String>,
    pub source_kind: String, // "igdb" | "wikidata" | "steam_store" | "none"
}

/// Output of parsing a title for series prefix, canonical number, and subtitle/sub-designation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTitle {
    pub cleaned_title: String,
    pub base_prefix: String,
    pub canonical_number: Option<i32>,
    pub has_subtitle_or_suffix: bool,
    pub subtitle: Option<String>,
}

/// Extracts a 4-digit release year from a date string like `"2024-03-20"` or `"1992"`.
pub fn extract_release_year(release_date: Option<&str>) -> Option<i32> {
    static RE_YEAR: OnceLock<Regex> = OnceLock::new();
    let re = RE_YEAR.get_or_init(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
    let raw = release_date?;
    let cap = re.find(raw)?;
    cap.as_str().parse::<i32>().ok()
}

/// Cleans edition/region/revision tags from a game or ROM title for matching.
pub fn clean_title(raw: &str) -> String {
    static RE_PARENS: OnceLock<Regex> = OnceLock::new();
    static RE_BRACKETS: OnceLock<Regex> = OnceLock::new();
    static RE_EDITIONS: OnceLock<Regex> = OnceLock::new();
    static RE_SPACES: OnceLock<Regex> = OnceLock::new();

    let re_parens = RE_PARENS.get_or_init(|| {
        Regex::new(r"(?i)\s*\((?:USA|Europe|Japan|World|En|Fr|De|Es|It|Rev\s*\w+|Disc\s*\d+|v?\d+\.\d+|GOTY|Game of the Year(?: Edition)?|Definitive Edition|Complete Edition|Enhanced Edition|Director'?s Cut|Deluxe Edition|Ultimate Edition|Standard Edition|\d{4})\)").unwrap()
    });
    let re_brackets = RE_BRACKETS.get_or_init(|| Regex::new(r"\s*\[[^\]]*\]").unwrap());
    let re_editions = RE_EDITIONS.get_or_init(|| {
        Regex::new(r"(?i)(?:\s*[-:]\s*|\s+)(?:GOTY|Game of the Year Edition|Definitive Edition|Complete Edition|Enhanced Edition|Ultimate Edition|Digital Deluxe Edition|Deluxe Edition|Collector'?s Edition|Standard Edition)\s*$").unwrap()
    });
    let re_spaces = RE_SPACES.get_or_init(|| Regex::new(r"\s+").unwrap());

    let s = re_brackets.replace_all(raw, "");
    let s = re_parens.replace_all(&s, "");
    let s = re_editions.replace_all(&s, "");
    let s = s.replace(['™', '®', '©'], "");
    re_spaces.replace_all(s.trim(), " ").to_string()
}

/// Normalizes a token representing a number in Arabic (`0`..`50`), Roman (`I`..`XXX`),
/// or English word (`zero`..`twenty`) into a canonical `i32`.
pub fn parse_canonical_number(token: &str) -> Option<i32> {
    let lower = token.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    // 1. Arabic numerals (0..=50)
    if lower.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(n) = lower.parse::<i32>() {
            if (0..=50).contains(&n) {
                return Some(n);
            }
        }
        return None;
    }

    // 2. English number words (zero..twenty)
    let word_num = match lower.as_str() {
        "zero" => Some(0),
        "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        "ten" => Some(10),
        "eleven" => Some(11),
        "twelve" => Some(12),
        "thirteen" => Some(13),
        "fourteen" => Some(14),
        "fifteen" => Some(15),
        "sixteen" => Some(16),
        "seventeen" => Some(17),
        "eighteen" => Some(18),
        "nineteen" => Some(19),
        "twenty" => Some(20),
        _ => None,
    };
    if word_num.is_some() {
        return word_num;
    }

    // 3. Roman numerals (I..=XXX) — strict match to avoid false positives on words
    let roman_num = match lower.as_str() {
        "i" => Some(1),
        "ii" => Some(2),
        "iii" => Some(3),
        "iv" => Some(4),
        "v" => Some(5),
        "vi" => Some(6),
        "vii" => Some(7),
        "viii" => Some(8),
        "ix" => Some(9),
        "x" => Some(10),
        "xi" => Some(11),
        "xii" => Some(12),
        "xiii" => Some(13),
        "xiv" => Some(14),
        "xv" => Some(15),
        "xvi" => Some(16),
        "xvii" => Some(17),
        "xviii" => Some(18),
        "xix" => Some(19),
        "xx" => Some(20),
        "xxi" => Some(21),
        "xxii" => Some(22),
        "xxiii" => Some(23),
        "xxiv" => Some(24),
        "xxv" => Some(25),
        "xxvi" => Some(26),
        "xxvii" => Some(27),
        "xxviii" => Some(28),
        "xxix" => Some(29),
        "xxx" => Some(30),
        _ => None,
    };
    roman_num
}

/// Produces a normalized title key where punctuation is flattened and numbers
/// (Arabic / Roman / English words) are replaced with canonical integers.
/// e.g. `"Final Fantasy II"` === `"Final Fantasy 2"` === `"Final Fantasy Two"` -> `"final fantasy 2"`.
pub fn normalize_title_for_comparison(raw: &str) -> String {
    let cleaned = clean_title(raw);
    static RE_NON_ALNUM: OnceLock<Regex> = OnceLock::new();
    let re = RE_NON_ALNUM.get_or_init(|| Regex::new(r"[^a-zA-Z0-9\s]+").unwrap());
    let flat = re.replace_all(&cleaned, " ");
    flat.split_whitespace()
        .map(|tok| {
            // Avoid turning standalone pronoun "I" at start or inside non-number phrases;
            // only convert "i" as a number when it's not the very first word.
            if let Some(n) = parse_canonical_number(tok) {
                if tok.eq_ignore_ascii_case("i") {
                    return tok.to_ascii_lowercase();
                }
                return n.to_string();
            }
            tok.to_ascii_lowercase()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parses a title relative to an optional known series/franchise name.
pub fn parse_title_for_series(title: &str, known_series: Option<&str>) -> ParsedTitle {
    let cleaned = clean_title(title);

    // If we know the franchise name, check if the title starts with it.
    if let Some(series) = known_series {
        let series_clean = clean_title(series);
        let title_lower = cleaned.to_ascii_lowercase();
        let series_lower = series_clean.to_ascii_lowercase();

        if title_lower == series_lower {
            return ParsedTitle {
                cleaned_title: cleaned,
                base_prefix: series_clean,
                canonical_number: Some(1),
                has_subtitle_or_suffix: false,
                subtitle: None,
            };
        }

        if let Some(rest_raw) = strip_prefix_ci(&cleaned, &series_clean) {
            let rest = rest_raw.trim_start_matches([':', '-', '—', '–', ' ']).trim();
            if rest.is_empty() {
                return ParsedTitle {
                    cleaned_title: cleaned,
                    base_prefix: series_clean,
                    canonical_number: Some(1),
                    has_subtitle_or_suffix: false,
                    subtitle: None,
                };
            }

            // Check if the remainder starts with a number token
            let (first_tok, after_first) = split_first_token(rest);
            // Strip trailing punctuation on first token for checking e.g. "VII:" or "X-2"
            let first_clean = first_tok.trim_end_matches([':', ',', ';']);

            // Handle sub-designation like "X-2", "XIII-2", "7-2", "IV: The After Years"
            if let Some((num_part, sub_part)) = first_clean.split_once('-') {
                if let Some(n) = parse_canonical_number(num_part) {
                    let sub = format!("-{}{}", sub_part, if after_first.is_empty() { String::new() } else { format!(" {}", after_first) });
                    return ParsedTitle {
                        cleaned_title: cleaned,
                        base_prefix: series_clean,
                        canonical_number: Some(n),
                        has_subtitle_or_suffix: true,
                        subtitle: Some(sub.trim().to_string()),
                    };
                }
            }

            if let Some(n) = parse_canonical_number(first_clean) {
                let trailing = after_first.trim_start_matches([':', '-', '—', '–', ' ']).trim();
                if trailing.is_empty() {
                    return ParsedTitle {
                        cleaned_title: cleaned,
                        base_prefix: series_clean,
                        canonical_number: Some(n),
                        has_subtitle_or_suffix: false,
                        subtitle: None,
                    };
                } else {
                    let sub = trailing.to_string();
                    return ParsedTitle {
                        cleaned_title: cleaned,
                        base_prefix: series_clean,
                        canonical_number: Some(n),
                        has_subtitle_or_suffix: true,
                        subtitle: Some(sub),
                    };
                }
            }

            // No leading number -> pure subtitle / spin-off
            let sub = rest.to_string();
            return ParsedTitle {
                cleaned_title: cleaned,
                base_prefix: series_clean,
                canonical_number: None,
                has_subtitle_or_suffix: true,
                subtitle: Some(sub),
            };
        }
    }

    // Fallback parsing without known series name (e.g. for title-prefix grouping).
    // 1. If there is a colon `:` (e.g. "Batman: Arkham Asylum"), prefix is before colon.
    if let Some((left, right)) = cleaned.split_once(':') {
        let prefix = left.trim();
        let rest = right.trim();
        let (first_tok, after_first) = split_first_token(rest);
        if let Some(n) = parse_canonical_number(first_tok.trim_end_matches([':', ',', ';'])) {
            let trailing = after_first.trim();
            return ParsedTitle {
                cleaned_title: cleaned.clone(),
                base_prefix: prefix.to_string(),
                canonical_number: Some(n),
                has_subtitle_or_suffix: !trailing.is_empty(),
                subtitle: if trailing.is_empty() { None } else { Some(trailing.to_string()) },
            };
        }
        return ParsedTitle {
            cleaned_title: cleaned.clone(),
            base_prefix: prefix.to_string(),
            canonical_number: None,
            has_subtitle_or_suffix: true,
            subtitle: Some(rest.to_string()),
        };
    }

    // 2. Scan tokens for the first number token after index 0.
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    if tokens.len() >= 2 {
        for i in 1..tokens.len() {
            let tok = tokens[i].trim_end_matches([':', ',', ';']);
            if let Some((num_part, sub_part)) = tok.split_once('-') {
                if let Some(n) = parse_canonical_number(num_part) {
                    let prefix = tokens[..i].join(" ");
                    let mut sub = format!("-{}", sub_part);
                    if i + 1 < tokens.len() {
                        sub.push(' ');
                        sub.push_str(&tokens[i + 1..].join(" "));
                    }
                    return ParsedTitle {
                        cleaned_title: cleaned.clone(),
                        base_prefix: prefix,
                        canonical_number: Some(n),
                        has_subtitle_or_suffix: true,
                        subtitle: Some(sub),
                    };
                }
            }
            if let Some(n) = parse_canonical_number(tok) {
                // Skip standalone lowercase "i" as ambiguous
                if tok == "i" {
                    continue;
                }
                let prefix = tokens[..i].join(" ");
                let trailing = tokens[i + 1..].join(" ");
                return ParsedTitle {
                    cleaned_title: cleaned.clone(),
                    base_prefix: prefix,
                    canonical_number: Some(n),
                    has_subtitle_or_suffix: !trailing.is_empty(),
                    subtitle: if trailing.is_empty() { None } else { Some(trailing) },
                };
            }
        }
    }

    ParsedTitle {
        cleaned_title: cleaned.clone(),
        base_prefix: cleaned,
        canonical_number: None,
        has_subtitle_or_suffix: false,
        subtitle: None,
    }
}

/// Release-date-aware duplicate merge check.
/// Returns `true` only if both titles normalize identically AND their release years
/// are within ±2 years of each other (when both years are known).
/// Prevents merging *Alone in the Dark (1992)* with *Alone in the Dark (2024)*,
/// *DOOM (1993)* with *DOOM (2016)*, *Resident Evil 2 (1998)* with *Resident Evil 2 (2019)*, etc.
pub fn should_merge_as_duplicate(
    title_a: &str,
    release_date_a: Option<&str>,
    title_b: &str,
    release_date_b: Option<&str>,
) -> bool {
    let norm_a = normalize_title_for_comparison(title_a);
    let norm_b = normalize_title_for_comparison(title_b);
    if norm_a.is_empty() || norm_a != norm_b {
        return false;
    }

    let year_a = extract_release_year(release_date_a);
    let year_b = extract_release_year(release_date_b);

    match (year_a, year_b) {
        (Some(ya), Some(yb)) => (ya - yb).abs() <= 2,
        _ => true,
    }
}

/// Runs the two-stage Smart Match engine over a batch of candidates.
/// Respects `is_manual_override = true` (never overrides manual user placement).
pub fn resolve_series_batch(candidates: &[MatchCandidate]) -> Vec<SmartMatchResult> {
    let mut results_by_id: HashMap<String, SmartMatchResult> = HashMap::new();

    // Stage A: Group non-manual candidates by series key.
    // Metadata franchise_name is primary; normalized title-prefix is fallback when >=2 games share it.
    let mut group_members: HashMap<String, Vec<(usize, String)>> = HashMap::new();
    let mut prefix_counts: HashMap<String, Vec<usize>> = HashMap::new();

    for (idx, c) in candidates.iter().enumerate() {
        if c.is_manual_override {
            let year = extract_release_year(c.release_date.as_deref());
            results_by_id.insert(
                c.game_id.clone(),
                SmartMatchResult {
                    game_id: c.game_id.clone(),
                    matched_series_id: c.existing_series_id.clone(),
                    matched_series_name: None,
                    is_sub_group: false,
                    suggested_sub_group_name: None,
                    canonical_number: None,
                    confidence: 1.0,
                    source: "manual_override".to_string(),
                    release_year: year,
                },
            );
            continue;
        }

        if let Some(franchise) = c
            .franchise_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let key = normalize_title_for_comparison(franchise);
            group_members
                .entry(key)
                .or_default()
                .push((idx, franchise.to_string()));
        } else {
            let parsed = parse_title_for_series(&c.title, None);
            let pkey = normalize_title_for_comparison(&parsed.base_prefix);
            if !pkey.is_empty() {
                prefix_counts.entry(pkey).or_default().push(idx);
            }
        }
    }

    // Add title-prefix fallback groups when at least 2 games share the same prefix.
    // Also attach single un-metadata'd games to an existing metadata franchise if prefix matches.
    for (pkey, idxs) in prefix_counts {
        if let Some(members) = group_members.get_mut(&pkey) {
            let canonical_name = members[0].1.clone();
            for idx in idxs {
                members.push((idx, canonical_name.clone()));
            }
        } else if idxs.len() >= 2 {
            // Choose the shortest clean prefix as display name
            let display_name = parse_title_for_series(&candidates[idxs[0]].title, None).base_prefix;
            let entry = group_members.entry(pkey).or_default();
            for idx in idxs {
                entry.push((idx, display_name.clone()));
            }
        }
    }

    // Stage B: Placement inside each resolved group.
    for (_key, members) in group_members {
        let series_name = members[0].1.clone();

        // Parse each member relative to the series name.
        let parsed_list: Vec<(usize, ParsedTitle)> = members
            .iter()
            .map(|(idx, _)| {
                let p = parse_title_for_series(&candidates[*idx].title, Some(&series_name));
                (*idx, p)
            })
            .collect();

        // Determine if this is a numbered series or a non-numbered mainline series.
        let any_pure_numbered = parsed_list
            .iter()
            .any(|(_, p)| p.canonical_number.is_some() && !p.has_subtitle_or_suffix);
        let any_numbered = parsed_list.iter().any(|(_, p)| p.canonical_number.is_some());
        let all_metadata_non_numbered_mainline = members
            .iter()
            .any(|(idx, _)| candidates[*idx].is_non_numbered_mainline);

        let is_numbered_series = any_pure_numbered || (any_numbered && !all_metadata_non_numbered_mainline);
        let is_non_numbered_mainline = !any_numbered && all_metadata_non_numbered_mainline;

        for (idx, parsed) in parsed_list {
            let c = &candidates[idx];
            let release_year = extract_release_year(c.release_date.as_deref());
            let source = if c.franchise_name.is_some() {
                match c.source_kind.as_str() {
                    "igdb" => "igdb",
                    "wikidata" => "wikidata",
                    _ => "igdb",
                }
            } else {
                "title_prefix"
            };

            let (is_sub_group, suggested_sub_group_name) = if is_numbered_series {
                // Pure base title (1) and pure numbered entries -> Main Series.
                // Non-numbered entries AND numbered entries with subtitles/sub-designations -> Sub-Group.
                let is_pure_main = parsed.canonical_number.is_some() && !parsed.has_subtitle_or_suffix;
                if is_pure_main {
                    (false, None)
                } else {
                    (true, Some(DEFAULT_SUB_GROUP_NAME.to_string()))
                }
            } else if is_non_numbered_mainline {
                // Non-numbered mainline series (e.g. Batman: Arkham, A Plague Tale):
                // Keep all mainline subtitle entries in Main Series sorted by release date.
                (false, None)
            } else {
                // Fallback multi-game prefix group with no numbers: keep together in Main Series.
                (false, None)
            };

            let confidence = if source == "igdb" || source == "wikidata" {
                0.95
            } else {
                0.72
            };

            results_by_id.insert(
                c.game_id.clone(),
                SmartMatchResult {
                    game_id: c.game_id.clone(),
                    matched_series_id: None, // Filled in by DB reconciliation when creating/finding series rows
                    matched_series_name: Some(series_name.clone()),
                    is_sub_group,
                    suggested_sub_group_name,
                    canonical_number: parsed.canonical_number,
                    confidence,
                    source: source.to_string(),
                    release_year,
                },
            );
        }
    }

    // Preserve input order and emit "none" for unmatched standalone games.
    candidates
        .iter()
        .map(|c| {
            results_by_id.remove(&c.game_id).unwrap_or_else(|| SmartMatchResult {
                game_id: c.game_id.clone(),
                matched_series_id: c.existing_series_id.clone(),
                matched_series_name: None,
                is_sub_group: false,
                suggested_sub_group_name: None,
                canonical_number: None,
                confidence: 0.0,
                source: "none".to_string(),
                release_year: extract_release_year(c.release_date.as_deref()),
            })
        })
        .collect()
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() < prefix.len() {
        return None;
    }
    let head = &text[..prefix.len()];
    if !head.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = &text[prefix.len()..];
    if rest.is_empty() {
        return Some(rest);
    }
    let first = rest.chars().next()?;
    if first.is_alphanumeric() {
        // Avoid matching "Dark" as prefix of "Darkness"
        return None;
    }
    Some(rest)
}

fn split_first_token(s: &str) -> (&str, &str) {
    let trimmed = s.trim();
    match trimmed.find(char::is_whitespace) {
        Some(pos) => (&trimmed[..pos], trimmed[pos..].trim()),
        None => (trimmed, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(
        id: &str,
        title: &str,
        year: Option<&str>,
        franchise: Option<&str>,
        non_numbered_mainline: bool,
    ) -> MatchCandidate {
        MatchCandidate {
            game_id: id.to_string(),
            title: title.to_string(),
            release_date: year.map(|s| s.to_string()),
            franchise_name: franchise.map(|s| s.to_string()),
            external_franchise_id: None,
            is_non_numbered_mainline: non_numbered_mainline,
            is_manual_override: false,
            existing_series_id: None,
            source_kind: if franchise.is_some() { "igdb" } else { "none" }.to_string(),
        }
    }

    #[test]
    fn number_normalization_formats_are_identical() {
        let a = normalize_title_for_comparison("Final Fantasy II");
        let b = normalize_title_for_comparison("Final Fantasy 2");
        let c = normalize_title_for_comparison("Final Fantasy Two");
        assert_eq!(a, b);
        assert_eq!(b, c);
        assert_eq!(a, "final fantasy 2");

        assert_eq!(parse_canonical_number("0"), Some(0));
        assert_eq!(parse_canonical_number("zero"), Some(0));
        assert_eq!(parse_canonical_number("XIV"), Some(14));
        assert_eq!(parse_canonical_number("fourteen"), Some(14));
        assert_eq!(parse_canonical_number("XXX"), Some(30));
        assert_eq!(parse_canonical_number("50"), Some(50));
        assert_eq!(parse_canonical_number("51"), None);
    }

    #[test]
    fn final_fantasy_numbered_vs_sub_group_placement() {
        let inputs = vec![
            cand("ff1", "Final Fantasy", Some("1987-12-18"), Some("Final Fantasy"), false),
            cand("ff2", "Final Fantasy II", Some("1988-12-17"), Some("Final Fantasy"), false),
            cand("ff3", "Final Fantasy 3", Some("1990-04-27"), Some("Final Fantasy"), false),
            cand("ff4", "Final Fantasy Four", Some("1991-07-19"), Some("Final Fantasy"), false),
            cand("ff7", "Final Fantasy VII", Some("1997-01-31"), Some("Final Fantasy"), false),
            cand("ff7r", "Final Fantasy VII Remake", Some("2020-04-10"), Some("Final Fantasy"), false),
            cand("ffx2", "Final Fantasy X-2", Some("2003-03-13"), Some("Final Fantasy"), false),
            cand("ff13_2", "Final Fantasy XIII-2", Some("2011-12-15"), Some("Final Fantasy"), false),
            cand("fft", "Final Fantasy Tactics", Some("1997-06-20"), Some("Final Fantasy"), false),
        ];

        let results = resolve_series_batch(&inputs);
        let by_id: HashMap<&str, &SmartMatchResult> = results.iter().map(|r| (r.game_id.as_str(), r)).collect();

        // Main series pure entries
        for (id, expected_num) in [("ff1", 1), ("ff2", 2), ("ff3", 3), ("ff4", 4), ("ff7", 7)] {
            let r = by_id[id];
            assert_eq!(r.matched_series_name.as_deref(), Some("Final Fantasy"));
            assert!(!r.is_sub_group, "{} should be in Main Series", id);
            assert_eq!(r.canonical_number, Some(expected_num));
        }

        // Sub-group: non-numbered & numbered with subtitle / sub-designation
        for id in ["ff7r", "ffx2", "ff13_2", "fft"] {
            let r = by_id[id];
            assert_eq!(r.matched_series_name.as_deref(), Some("Final Fantasy"));
            assert!(r.is_sub_group, "{} should be routed to auto sub-group", id);
            assert_eq!(r.suggested_sub_group_name.as_deref(), Some(DEFAULT_SUB_GROUP_NAME));
        }
    }

    #[test]
    fn non_numbered_mainline_series_stay_in_main_series() {
        let inputs = vec![
            cand("ba1", "Batman: Arkham Asylum", Some("2009-08-25"), Some("Batman: Arkham"), true),
            cand("ba2", "Batman: Arkham City", Some("2011-10-18"), Some("Batman: Arkham"), true),
            cand("ba3", "Batman: Arkham Origins", Some("2013-10-25"), Some("Batman: Arkham"), true),
            cand("ba4", "Batman: Arkham Knight", Some("2015-06-23"), Some("Batman: Arkham"), true),
            cand("pt1", "A Plague Tale: Innocence", Some("2019-05-14"), Some("A Plague Tale"), true),
            cand("pt2", "A Plague Tale: Requiem", Some("2022-10-18"), Some("A Plague Tale"), true),
        ];

        let results = resolve_series_batch(&inputs);
        for r in &results {
            assert!(!r.is_sub_group, "{} should stay in Main Series", r.game_id);
            assert_eq!(r.suggested_sub_group_name, None);
        }
    }

    #[test]
    fn release_date_aware_duplicate_prevention() {
        // Alone in the Dark 1992 vs 2024 MUST NOT merge
        assert!(!should_merge_as_duplicate(
            "Alone in the Dark",
            Some("1992-06-01"),
            "Alone in the Dark",
            Some("2024-03-20"),
        ));

        // DOOM 1993 vs 2016 MUST NOT merge
        assert!(!should_merge_as_duplicate(
            "DOOM",
            Some("1993-12-10"),
            "DOOM",
            Some("2016-05-13"),
        ));

        // Resident Evil 2 1998 vs 2019 MUST NOT merge
        assert!(!should_merge_as_duplicate(
            "Resident Evil 2",
            Some("1998-01-21"),
            "Resident Evil II",
            Some("2019-01-25"),
        ));

        // Same game staggered port (Control 2019 Epic vs 2020 Steam) SHOULD merge
        assert!(should_merge_as_duplicate(
            "Control",
            Some("2019-08-27"),
            "Control: Ultimate Edition",
            Some("2020-08-27"),
        ));

        // Same title where one store lacks release date (Steam + GOG Fallout: New Vegas) SHOULD merge
        assert!(should_merge_as_duplicate(
            "Fallout: New Vegas",
            Some("2010-10-19"),
            "Fallout: New Vegas",
            None,
        ));
    }

    #[test]
    fn manual_override_is_never_overwritten() {
        let mut c = cand("ff7r", "Final Fantasy VII Remake", Some("2020-04-10"), Some("Final Fantasy"), false);
        c.is_manual_override = true;
        c.existing_series_id = Some("custom-user-series".to_string());

        let results = resolve_series_batch(&[c]);
        assert_eq!(results[0].source, "manual_override");
        assert_eq!(results[0].matched_series_id.as_deref(), Some("custom-user-series"));
    }

    #[test]
    fn title_prefix_fallback_when_no_metadata() {
        let inputs = vec![
            cand("h1", "Hollow Knight", None, None, false),
            cand("h2", "Hollow Knight: Silksong", None, None, false),
        ];
        let results = resolve_series_batch(&inputs);
        assert_eq!(results[0].source, "title_prefix");
        assert_eq!(results[0].matched_series_name.as_deref(), Some("Hollow Knight"));
        assert_eq!(results[1].matched_series_name.as_deref(), Some("Hollow Knight"));
    }
}
