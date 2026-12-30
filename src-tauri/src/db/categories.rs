use crate::models::{Category, CategoryItem};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;
use super::{has_table, prune_sidebar_layout_categories};

pub fn get_category_member_posters(
    conn: &Connection,
    category_id: &str,
    limit: usize,
) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT g.poster_path
             FROM category_items ci
             INNER JOIN games g ON g.id = ci.game_id
             WHERE ci.category_id = ?1
               AND g.is_hidden = 0
               AND g.poster_path IS NOT NULL
               AND g.poster_path != ''
             ORDER BY ci.position ASC, g.sort_title ASC
             LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![category_id, limit as i64], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn list_categories(conn: &Connection) -> Result<Vec<Category>, String> {
    let mut stmt = conn
        .prepare("SELECT id, name, is_smart_filter, filter_rules_json, pin_to_home, poster_path FROM categories ORDER BY name ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
                is_smart_filter: r.get::<_, i32>(2)? != 0,
                filter_rules_json: r.get(3)?,
                pin_to_home: r.get::<_, i32>(4)? != 0,
                poster_path: r.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn list_all_category_items(conn: &Connection) -> Result<Vec<CategoryItem>, String> {
    let mut stmt = conn
        .prepare("SELECT category_id, game_id, position FROM category_items ORDER BY position ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(CategoryItem {
                category_id: r.get(0)?,
                game_id: r.get(1)?,
                position: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn create_category(
    conn: &Connection,
    name: &str,
    is_smart_filter: bool,
    filter_rules_json: Option<&str>,
    pin_to_home: bool,
) -> Result<Category, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Category name cannot be empty".to_string());
    }
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            id,
            trimmed,
            if is_smart_filter { 1 } else { 0 },
            filter_rules_json,
            if pin_to_home { 1 } else { 0 },
        ],
    )
    .map_err(|e| format!("Failed to create category: {}", e))?;
    Ok(Category {
        id,
        name: trimmed.to_string(),
        is_smart_filter,
        filter_rules_json: filter_rules_json.map(|s| s.to_string()),
        pin_to_home,
        poster_path: None,
    })
}

pub fn update_category(conn: &Connection, category: &Category) -> Result<(), String> {
    let trimmed = category.name.trim();
    if trimmed.is_empty() {
        return Err("Category name cannot be empty".to_string());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin update_category transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        let affected = conn
            .execute(
                "UPDATE categories SET name = ?2, is_smart_filter = ?3, filter_rules_json = ?4, pin_to_home = ?5, poster_path = ?6 WHERE id = ?1",
                params![
                    category.id,
                    trimmed,
                    if category.is_smart_filter { 1 } else { 0 },
                    category.filter_rules_json,
                    if category.pin_to_home { 1 } else { 0 },
                    category.poster_path,
                ],
            )
            .map_err(|e| e.to_string())?;
        if affected == 0 {
            return Err(format!("Category not found: {}", category.id));
        }
        if category.is_smart_filter {
            conn.execute(
                "DELETE FROM category_items WHERE category_id = ?1",
                params![category.id],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit update_category transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Updates only `poster_path` for a category (CONF-13).
pub fn set_category_poster(
    conn: &Connection,
    category_id: &str,
    poster_path: Option<&str>,
) -> Result<(), String> {
    let affected = conn
        .execute(
            "UPDATE categories SET poster_path = ?2 WHERE id = ?1",
            params![category_id, poster_path],
        )
        .map_err(|e| format!("Failed to update category poster: {}", e))?;
    if affected == 0 {
        return Err(format!("Category not found: {}", category_id));
    }
    Ok(())
}

pub fn delete_category(conn: &Connection, category_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin delete_category transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        let affected = conn
            .execute("DELETE FROM categories WHERE id = ?1", params![category_id])
            .map_err(|e| e.to_string())?;
        if affected == 0 {
            return Err(format!("Category not found: {}", category_id));
        }
        if has_table(conn, "app_settings") {
            prune_sidebar_layout_categories(conn, |id| id != category_id)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit delete_category transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn add_games_to_category(conn: &Connection, category_id: &str, game_ids: &[String]) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin add_games_to_category transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        let mut pos: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM category_items WHERE category_id = ?1",
                params![category_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        for gid in game_ids {
            let changed = conn
                .execute(
                    "INSERT OR IGNORE INTO category_items (category_id, game_id, position) VALUES (?1, ?2, ?3)",
                    params![category_id, gid, pos],
                )
                .map_err(|e| e.to_string())?;
            if changed == 1 {
                pos += 1;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit add_games_to_category transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn remove_game_from_category(conn: &Connection, category_id: &str, game_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM category_items WHERE category_id = ?1 AND game_id = ?2",
        params![category_id, game_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn set_game_categories_inner(
    conn: &Connection,
    game_id: &str,
    category_ids: &[String],
) -> Result<(), String> {
    for cid in category_ids {
        let is_smart: Option<i32> = conn
            .query_row(
                "SELECT is_smart_filter FROM categories WHERE id = ?1",
                params![cid],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if is_smart == Some(1) {
            return Err(format!("Cannot manually assign games to smart filter category: {cid}"));
        }
    }
    conn.execute("DELETE FROM category_items WHERE game_id = ?1", params![game_id])
        .map_err(|e| e.to_string())?;
    for cid in category_ids {
        let pos: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM category_items WHERE category_id = ?1",
                params![cid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        conn.execute(
            "INSERT OR IGNORE INTO category_items (category_id, game_id, position) VALUES (?1, ?2, ?3)",
            params![cid, game_id, pos],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_game_categories(conn: &Connection, game_id: &str, category_ids: &[String]) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin set_game_categories transaction: {}", e))?;
    let result = set_game_categories_inner(conn, game_id, category_ids);
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}
