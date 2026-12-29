//! Arcus Title Normalization & Duplicate Detection Helpers
//!
//! Provides release year extraction, title cleaning/normalization (including
//! format-agnostic Arabic/Roman/English number canonicalization), and
//! release-date-aware cross-store duplicate merging (`should_merge_as_duplicate`).

use regex::Regex;
use std::sync::OnceLock;

/// Extracts a 4-digit release year from a date string like `"2024-03-20"` or `"1992"`.
pub fn extract_release_year(release_date: Option<&str>) -> Option<i32> {
    static RE_YEAR: OnceLock<Regex> = OnceLock::new();
    let re = RE_YEAR.get_or_init(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
    let raw = release_date?;
    let cap = re.find(raw)?;
    cap.as_str().parse::<i32>().ok()
}

/// Cleans edition/region/revision tags and trademark symbols from a game or ROM title for matching.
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
    let s = s.replace(['™', '®', '©', '℠'], "");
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
    match lower.as_str() {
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
    }
}

/// Produces a normalized title key where punctuation is flattened and numbers
/// (Arabic / Roman / English words) are replaced with canonical integers.
/// e.g. `"Final Fantasy II"` === `"Final Fantasy 2"` === `"Final Fantasy Two"` -> `"final fantasy 2"`.
pub fn normalize_title_for_comparison(raw: &str) -> String {
    let cleaned = clean_title(raw);
    let folded = crate::metadata::fold_diacritics(&cleaned);
    static RE_NON_ALNUM: OnceLock<Regex> = OnceLock::new();
    let re = RE_NON_ALNUM.get_or_init(|| Regex::new(r"[^\p{L}\p{N}\s]+").unwrap());
    let flat = re.replace_all(&folded, " ");
    flat.split_whitespace()
        .map(|tok| {
            // Avoid turning standalone pronoun "I" or letter suffix "X" (e.g. "Mega Man X")
            // into a number.
            if let Some(n) = parse_canonical_number(tok) {
                if tok.eq_ignore_ascii_case("i") || tok.eq_ignore_ascii_case("x") {
                    return tok.to_lowercase();
                }
                return n.to_string();
            }
            tok.to_lowercase()
        })
        .collect::<Vec<_>>()
        .join(" ")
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn clean_title_strips_trademark_and_service_mark_symbols() {
        assert_eq!(clean_title("DOOM® Eternal™ © ℠"), "DOOM Eternal");
        assert_eq!(extract_release_year(Some("2024-03-20")), Some(2024));
        assert_eq!(extract_release_year(None), None);
    }

    #[test]
    fn unicode_diacritics_cjk_and_mega_man_x() {
        assert_eq!(
            normalize_title_for_comparison("Pokémon"),
            normalize_title_for_comparison("Pokemon")
        );
        assert_eq!(normalize_title_for_comparison("Pokémon"), "pokemon");

        let cjk = normalize_title_for_comparison("ゼルダの伝説");
        assert!(!cjk.is_empty());
        assert_eq!(cjk, "ゼルダの伝説");

        let cyrillic = normalize_title_for_comparison("Метро 2033");
        assert_eq!(cyrillic, "метро 2033");

        let mmx = normalize_title_for_comparison("Mega Man X");
        let mm10 = normalize_title_for_comparison("Mega Man 10");
        assert_ne!(mmx, mm10);
        assert_eq!(mmx, "mega man x");
        assert_eq!(mm10, "mega man 10");
    }
}
