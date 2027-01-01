use crate::models::Series;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;
use super::{ensure_collection_suffix, make_sort_title, map_series_row, normalize_optional_trimmed, query_all, sanitize_title, with_immediate_tx};

const SERIES_COLS: &str = "id, parent_series_id, name, sort_title, overview, display_mode, sort_mode, sort_position, poster_path, hero_path, logo_path, external_franchise_id, is_manual_override, collapse_in_library, custom_sub_order";

pub fn list_series(conn: &Connection) -> Result<Vec<Series>, String> {
    query_all(conn, &format!("SELECT {SERIES_COLS} FROM series ORDER BY LOWER(name) ASC, name ASC"), [], map_series_row)
}

pub fn create_series(
    conn: &Connection,
    name: &str,
    parent_series_id: Option<&str>,
    display_mode: Option<&str>,
    sort_mode: Option<&str>,
    is_manual_override: bool,
) -> Result<Series, String> {
    let clean_name = sanitize_title(name);
    if clean_name.is_empty() {
        return Err("Series name cannot be empty".to_string());
    }
    let parent_series_id = parent_series_id.map(str::trim).filter(|s| !s.is_empty());
    let id = Uuid::new_v4().to_string();
    let final_name = if parent_series_id.is_none() { ensure_collection_suffix(&clean_name) } else { clean_name };
    let sort_title = make_sort_title(&final_name);
    let display_mode = display_mode.unwrap_or("sections");
    let sort_mode = sort_mode.unwrap_or("release_date");
    let sort_position: i32 = conn
        .query_row("SELECT COALESCE(MAX(sort_position), -1) + 1 FROM series", [], |r| r.get(0))
        .unwrap_or(0);

    conn.execute(
        "INSERT INTO series (
            id, parent_series_id, name, sort_title, display_mode, sort_mode,
            sort_position, is_manual_override, collapse_in_library, custom_sub_order
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 0)",
        params![id, parent_series_id, final_name, sort_title, display_mode, sort_mode, sort_position, i32::from(is_manual_override)],
    )
    .map_err(|e| format!("Failed to create series: {e}"))?;

    Ok(Series {
        id,
        parent_series_id: parent_series_id.map(str::to_string),
        name: final_name,
        sort_title,
        overview: None,
        display_mode: display_mode.to_string(),
        sort_mode: sort_mode.to_string(),
        sort_position,
        poster_path: None,
        hero_path: None,
        logo_path: None,
        external_franchise_id: None,
        is_manual_override,
        collapse_in_library: true,
        custom_sub_order: false,
    })
}

pub fn update_series(conn: &Connection, series: &Series) -> Result<(), String> {
    let clean_name = sanitize_title(&series.name);
    if clean_name.is_empty() {
        return Err("Series name cannot be empty".to_string());
    }
    let parent_series_id = normalize_optional_trimmed(series.parent_series_id.as_deref());
    if parent_series_id.as_deref() == Some(series.id.as_str()) {
        return Err("A series cannot be its own parent".to_string());
    }
    let clean_sort_raw = sanitize_title(&series.sort_title);
    let clean_sort = if clean_sort_raw.is_empty() { make_sort_title(&clean_name) } else { clean_sort_raw };

    with_immediate_tx(conn, "update_series", || {
        if let Some(ref pid) = parent_series_id {
            let creates_cycle: bool = conn
                .query_row(
                    "WITH RECURSIVE ancestors(id) AS (
                         SELECT id FROM series WHERE id = ?1
                         UNION
                         SELECT s.parent_series_id FROM series s
                         INNER JOIN ancestors a ON s.id = a.id
                         WHERE s.parent_series_id IS NOT NULL
                     )
                     SELECT EXISTS(SELECT 1 FROM ancestors WHERE id = ?2)",
                    params![pid, series.id],
                    |r| r.get(0),
                )
                .map_err(|e| format!("Failed to validate series hierarchy: {e}"))?;
            if creates_cycle {
                return Err("Cannot set parent series: would create a cycle".to_string());
            }
        }
        let affected = conn
            .execute(
                "UPDATE series SET
                    parent_series_id = ?2, name = ?3, sort_title = ?4, overview = ?5,
                    display_mode = ?6, sort_mode = ?7, sort_position = ?8, poster_path = ?9,
                    hero_path = ?10, logo_path = ?11, external_franchise_id = ?12,
                    is_manual_override = ?13, collapse_in_library = ?14, custom_sub_order = ?15
                 WHERE id = ?1",
                params![
                    series.id, parent_series_id, clean_name, clean_sort, series.overview,
                    series.display_mode, series.sort_mode, series.sort_position, series.poster_path,
                    series.hero_path, series.logo_path, series.external_franchise_id,
                    i32::from(series.is_manual_override), i32::from(series.collapse_in_library), i32::from(series.custom_sub_order),
                ],
            )
            .map_err(|e| format!("Failed to update series: {e}"))?;
        if affected == 0 {
            return Err(format!("Series not found: {}", series.id));
        }
        Ok(())
    })
}

/// Updates only `poster_path` (and optionally `is_manual_override`) for a series (CONF-13).
pub fn set_series_poster(
    conn: &Connection,
    series_id: &str,
    poster_path: Option<&str>,
    manual_override: bool,
) -> Result<(), String> {
    let affected = conn
        .execute(
            "UPDATE series SET poster_path = ?2, is_manual_override = CASE WHEN ?3 THEN 1 ELSE is_manual_override END WHERE id = ?1",
            params![series_id, poster_path, manual_override],
        )
        .map_err(|e| format!("Failed to update series poster: {e}"))?;
    if affected == 0 {
        return Err(format!("Series not found: {series_id}"));
    }
    Ok(())
}

/// Promotes a Sub-Series out of its parent Main Series into an independent top-level Series card.
pub fn unmerge_sub_series(conn: &Connection, series_id: &str) -> Result<(), String> {
    let Some(name): Option<String> = conn
        .query_row("SELECT name FROM series WHERE id = ?1", params![series_id], |r| r.get(0))
        .optional()
        .map_err(|e| format!("Failed to load sub-series: {e}"))?
    else {
        return Err(format!("Series not found: {series_id}"));
    };
    let next_name = ensure_collection_suffix(&sanitize_title(&name));
    let next_sort = make_sort_title(&next_name);
    conn.execute(
        "UPDATE series SET parent_series_id = NULL, name = ?2, sort_title = ?3, is_manual_override = 1 WHERE id = ?1",
        params![series_id, next_name, next_sort],
    )
    .map_err(|e| format!("Failed to unmerge sub-series: {e}"))?;
    Ok(())
}

pub fn delete_series(conn: &Connection, series_id: &str) -> Result<(), String> {
    with_immediate_tx(conn, "delete_series", || {
        let parent_id: Option<String> = conn
            .query_row("SELECT parent_series_id FROM series WHERE id = ?1", params![series_id], |r| r.get(0))
            .optional()
            .map_err(|e| format!("Failed to read series parent: {e}"))?
            .ok_or_else(|| format!("Series not found: {series_id}"))?;
        conn.execute("UPDATE series SET parent_series_id = ?2 WHERE parent_series_id = ?1", params![series_id, parent_id])
            .map_err(|e| e.to_string())?;
        conn.execute("UPDATE games SET series_id = NULL WHERE series_id = ?1", params![series_id])
            .map_err(|e| e.to_string())?;
        let affected = conn
            .execute("DELETE FROM series WHERE id = ?1", params![series_id])
            .map_err(|e| format!("Failed to delete series: {e}"))?;
        if affected == 0 {
            return Err(format!("Series not found: {series_id}"));
        }
        Ok(())
    })
}

/// Deletes unused top-level collections whose total game count across the collection
/// and all descendant sub-collections is `<= 1`, plus any descendant sub-collections of
/// those deleted collections and any sub-collections whose entire subtree has `0` games.
/// Never touches `games.franchise` and never deletes any games.
pub fn delete_unused_series(conn: &Connection) -> Result<usize, String> {
    with_immediate_tx(conn, "delete_unused_series", || {
        let unused_top_ids = query_all(
            conn,
            "WITH RECURSIVE tree(root_id, id) AS (
                 SELECT id, id FROM series WHERE parent_series_id IS NULL
                 UNION
                 SELECT t.root_id, s.id FROM series s INNER JOIN tree t ON s.parent_series_id = t.id
             )
             SELECT s.id FROM series s
             WHERE s.parent_series_id IS NULL
               AND (SELECT COUNT(*) FROM games g WHERE g.series_id IN (SELECT t.id FROM tree t WHERE t.root_id = s.id)) <= 1",
            [],
            |r| r.get::<_, String>(0),
        )?;

        let mut deleted_count = 0usize;
        for top_id in &unused_top_ids {
            let descendant_ids = query_all(
                conn,
                "WITH RECURSIVE desc_tree(id, depth) AS (
                     SELECT id, 0 FROM series WHERE id = ?1
                     UNION
                     SELECT s.id, d.depth + 1 FROM series s INNER JOIN desc_tree d ON s.parent_series_id = d.id
                 )
                 SELECT id FROM desc_tree ORDER BY depth DESC",
                params![top_id],
                |r| r.get::<_, String>(0),
            )?;
            for sid in descendant_ids {
                conn.execute("UPDATE games SET series_id = NULL WHERE series_id = ?1", params![sid])
                    .map_err(|e| e.to_string())?;
                deleted_count += conn
                    .execute("DELETE FROM series WHERE id = ?1", params![sid])
                    .map_err(|e| e.to_string())?;
            }
        }

        // Delete sub-collections whose entire subtree has 0 games (deepest first).
        let empty_sub_ids = query_all(
            conn,
            "WITH RECURSIVE subtree(root_id, id) AS (
                 SELECT id, id FROM series WHERE parent_series_id IS NOT NULL
                 UNION
                 SELECT st.root_id, s.id FROM series s INNER JOIN subtree st ON s.parent_series_id = st.id
             ),
             depths(id, depth) AS (
                 SELECT id, 0 FROM series WHERE parent_series_id IS NULL
                 UNION ALL
                 SELECT s.id, d.depth + 1 FROM series s INNER JOIN depths d ON s.parent_series_id = d.id
             )
             SELECT c.id FROM series c LEFT JOIN depths d ON d.id = c.id
             WHERE c.parent_series_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM games g WHERE g.series_id IN (SELECT st.id FROM subtree st WHERE st.root_id = c.id))
             ORDER BY COALESCE(d.depth, 0) DESC",
            [],
            |r| r.get::<_, String>(0),
        )?;
        for sub_id in empty_sub_ids {
            deleted_count += conn
                .execute("DELETE FROM series WHERE id = ?1", params![sub_id])
                .map_err(|e| e.to_string())?;
        }
        Ok(deleted_count)
    })
}

pub fn get_series_member_posters(conn: &Connection, series_id: &str, limit: usize) -> Result<Vec<String>, String> {
    query_all(
        conn,
        "WITH RECURSIVE descendants(id) AS (
             SELECT id FROM series WHERE id = ?1
             UNION
             SELECT s.id FROM series s JOIN descendants d ON s.parent_series_id = d.id
         )
         SELECT g.poster_path FROM games g
         WHERE g.series_id IN (SELECT id FROM descendants)
           AND g.is_hidden = 0 AND g.poster_path IS NOT NULL AND g.poster_path != ''
         ORDER BY CASE WHEN g.release_date IS NULL OR TRIM(g.release_date) = '' THEN 1 ELSE 0 END ASC,
                  g.release_date ASC, g.series_position ASC
         LIMIT ?2",
        params![series_id, limit as i64],
        |r| r.get::<_, String>(0),
    )
}
