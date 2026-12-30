use super::{
    extract_year_from_str, get_with_429_retry, http_client, is_title_match, percent_encode,
    pick_best_by_year_rule, MAX_METADATA_BODY_BYTES,
};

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

pub(super) async fn fetch_wikidata_series(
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
