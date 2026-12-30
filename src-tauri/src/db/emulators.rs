use crate::models::{Emulator, EmulatorPlatform};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use uuid::Uuid;

pub fn list_emulators(conn: &Connection) -> Result<Vec<Emulator>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, executable_path, working_dir, launch_args_template,
                    file_extensions_json, preset_id, auto_update_enabled, installed_version
             FROM emulators ORDER BY name ASC",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([], |r| {
            Ok(Emulator {
                id: r.get(0)?,
                name: r.get(1)?,
                executable_path: r.get(2)?,
                working_dir: r.get(3)?,
                launch_args_template: r.get(4)?,
                file_extensions_json: r.get(5)?,
                preset_id: r.get(6)?,
                auto_update_enabled: r.get::<_, i32>(7)? != 0,
                installed_version: r.get(8)?,
                platforms: None,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut emulators = Vec::new();
    for r in rows {
        let mut e = r.map_err(|e| e.to_string())?;
        e.platforms = Some(list_emulator_platforms(conn, &e.id)?);
        emulators.push(e);
    }
    Ok(emulators)
}

pub fn get_emulator(conn: &Connection, emulator_id: &str) -> Result<Option<Emulator>, String> {
    let mut emu = conn
        .query_row(
            "SELECT id, name, executable_path, working_dir, launch_args_template,
                    file_extensions_json, preset_id, auto_update_enabled, installed_version
             FROM emulators WHERE id = ?1",
            params![emulator_id],
            |r| {
                Ok(Emulator {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    executable_path: r.get(2)?,
                    working_dir: r.get(3)?,
                    launch_args_template: r.get(4)?,
                    file_extensions_json: r.get(5)?,
                    preset_id: r.get(6)?,
                    auto_update_enabled: r.get::<_, i32>(7)? != 0,
                    installed_version: r.get(8)?,
                    platforms: None,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(ref mut e) = emu {
        e.platforms = Some(list_emulator_platforms(conn, &e.id)?);
    }
    Ok(emu)
}

pub fn list_emulator_platforms(conn: &Connection, emulator_id: &str) -> Result<Vec<EmulatorPlatform>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, emulator_id, platform_name, rom_folders_json, scan_subfolders,
                    group_multi_disc, exclude_patterns_json, profile_name,
                    launch_args_template, file_extensions_json
             FROM emulator_platforms WHERE emulator_id = ?1 ORDER BY platform_name ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![emulator_id], |r| {
            Ok(EmulatorPlatform {
                id: r.get(0)?,
                emulator_id: r.get(1)?,
                platform_name: r.get(2)?,
                rom_folders_json: r.get(3)?,
                scan_subfolders: r.get::<_, i32>(4)? != 0,
                group_multi_disc: r.get::<_, i32>(5)? != 0,
                exclude_patterns_json: r.get(6)?,
                profile_name: r.get(7)?,
                launch_args_template: r.get(8)?,
                file_extensions_json: r.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn save_emulator(conn: &Connection, emulator: &Emulator) -> Result<Emulator, String> {
    let emu_id = if emulator.id.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        emulator.id.clone()
    };

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin save_emulator transaction: {}", e))?;
    let result = (|| -> Result<(), String> {
        conn.execute(
            "INSERT INTO emulators (
                id, name, executable_path, working_dir, launch_args_template,
                file_extensions_json, preset_id, auto_update_enabled, installed_version
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                executable_path = excluded.executable_path,
                working_dir = excluded.working_dir,
                launch_args_template = excluded.launch_args_template,
                file_extensions_json = excluded.file_extensions_json,
                preset_id = excluded.preset_id,
                auto_update_enabled = excluded.auto_update_enabled,
                installed_version = excluded.installed_version",
            params![
                emu_id,
                emulator.name,
                emulator.executable_path,
                emulator.working_dir,
                emulator.launch_args_template,
                emulator.file_extensions_json,
                emulator.preset_id,
                if emulator.auto_update_enabled { 1 } else { 0 },
                emulator.installed_version,
            ],
        )
        .map_err(|e| format!("Failed to save emulator: {}", e))?;

        if let Some(platforms) = &emulator.platforms {
            let mut kept_profile_ids: HashSet<String> = HashSet::new();
            conn.execute(
                "DELETE FROM emulator_platforms WHERE emulator_id = ?1",
                params![emu_id],
            )
            .map_err(|e| e.to_string())?;
            for p in platforms {
                let mut pid = if p.id.trim().is_empty() {
                    Uuid::new_v4().to_string()
                } else {
                    p.id.trim().to_string()
                };
                let owned_by_other: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM emulator_platforms WHERE id = ?1 AND emulator_id != ?2)",
                        params![pid, emu_id],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                if owned_by_other || kept_profile_ids.contains(&pid) {
                    pid = Uuid::new_v4().to_string();
                }
                kept_profile_ids.insert(pid.clone());
                conn.execute(
                    "INSERT INTO emulator_platforms (
                        id, emulator_id, platform_name, rom_folders_json, scan_subfolders,
                        group_multi_disc, exclude_patterns_json, profile_name,
                        launch_args_template, file_extensions_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        pid,
                        emu_id,
                        p.platform_name,
                        p.rom_folders_json,
                        if p.scan_subfolders { 1 } else { 0 },
                        if p.group_multi_disc { 1 } else { 0 },
                        p.exclude_patterns_json,
                        p.profile_name,
                        p.launch_args_template,
                        p.file_extensions_json,
                    ],
                )
                .map_err(|e| e.to_string())?;
            }
            // DB-29: Clear stale emulator_profile_id references for removed platform profiles.
            let stale_ids: Vec<String> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT DISTINCT emulator_profile_id FROM game_sources
                         WHERE emulator_id = ?1 AND emulator_profile_id IS NOT NULL",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![emu_id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.filter_map(|r| r.ok())
                    .filter(|id| !kept_profile_ids.contains(id))
                    .collect()
            };
            for stale_id in stale_ids {
                conn.execute(
                    "UPDATE game_sources SET emulator_profile_id = NULL
                     WHERE emulator_id = ?1 AND emulator_profile_id = ?2",
                    params![emu_id, stale_id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(err);
        }
    }

    get_emulator(conn, &emu_id)?.ok_or_else(|| "Saved emulator not found".to_string())
}

pub fn delete_emulator(conn: &Connection, emulator_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin delete_emulator transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        conn.execute(
            "UPDATE game_sources SET emulator_profile_id = NULL WHERE emulator_id = ?1",
            params![emulator_id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM emulators WHERE id = ?1", params![emulator_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit delete_emulator transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}
