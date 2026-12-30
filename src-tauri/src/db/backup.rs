use crate::models::AutoBackupEntry;
use chrono::Utc;
use rusqlite::{params, Connection};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use uuid::Uuid;
use super::{canonical_db_key, clear_initialized_db_path, db_init_mutex, now_iso};

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return ca == cb;
    }
    if let (Some(ap), Some(af), Some(bp), Some(bf)) =
        (a.parent(), a.file_name(), b.parent(), b.file_name())
    {
        if af == bf {
            if let (Ok(cap), Ok(cbp)) = (std::fs::canonicalize(ap), std::fs::canonicalize(bp)) {
                return cap == cbp;
            }
        }
    }
    false
}

pub(super) fn append_path_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn atomic_replace_with_bak(tmp_path: &Path, dest_path: &Path, context: &str) -> Result<(), String> {
    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = dest_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "arcus.db".to_string());

    let bak_path = if dest_path.exists() {
        let b = parent.join(format!(".{file_name}.{}.bak", Uuid::new_v4()));
        std::fs::rename(dest_path, &b).map_err(|e| {
            let _ = std::fs::remove_file(tmp_path);
            format!("Failed to stage existing {context}: {e}")
        })?;
        Some(b)
    } else {
        None
    };

    if let Err(e) = std::fs::rename(tmp_path, dest_path) {
        let _ = std::fs::remove_file(tmp_path);
        if let Some(ref b) = bak_path {
            let _ = std::fs::rename(b, dest_path);
        }
        return Err(format!("Failed to finalize {context}: {e}"));
    }
    if let Some(b) = bak_path {
        let _ = std::fs::remove_file(b);
    }
    Ok(())
}

pub fn backup_database(src_path: &Path, dest_path: &Path) -> Result<u64, String> {
    if !src_path.exists() {
        return Err(format!("Database file not found: {}", src_path.display()));
    }
    if paths_refer_to_same_file(src_path, dest_path) {
        return Err("Backup destination cannot be the same file as the live database".to_string());
    }
    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let file_name = dest_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "backup.db".to_string());
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let conn = Connection::open(src_path)
        .map_err(|e| format!("Failed to open database for backup: {e}"))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    let tmp_str = tmp_path.to_string_lossy().to_string();
    if let Err(e) = conn.execute("VACUUM INTO ?1", params![tmp_str]) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("VACUUM INTO backup failed: {e}"));
    }
    drop(conn);

    atomic_replace_with_bak(&tmp_path, dest_path, "backup")?;
    let meta = std::fs::metadata(dest_path)
        .map_err(|e| format!("Failed to stat backup file: {e}"))?;
    Ok(meta.len())
}

pub fn restore_database(src_path: &Path, dest_path: &Path) -> Result<u64, String> {
    if !src_path.exists() {
        return Err(format!("Backup file not found: {}", src_path.display()));
    }
    if paths_refer_to_same_file(src_path, dest_path) {
        return Err("Restore source cannot be the same file as the destination database".to_string());
    }
    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // DB-30: Copy source backup (and any sibling -wal/-shm sidecars) to a writable temp copy
    // so WAL-mode backups located in read-only directories can be validated and restored cleanly.
    let copy_id = Uuid::new_v4();
    let src_copy_path = parent.join(format!(".restore-src-{copy_id}.db"));
    let src_wal = append_path_suffix(src_path, "-wal");
    let src_shm = append_path_suffix(src_path, "-shm");
    let copy_wal = append_path_suffix(&src_copy_path, "-wal");
    let copy_shm = append_path_suffix(&src_copy_path, "-shm");

    let cleanup_src_copy = || {
        let _ = std::fs::remove_file(&src_copy_path);
        let _ = std::fs::remove_file(&copy_wal);
        let _ = std::fs::remove_file(&copy_shm);
    };

    if let Err(e) = std::fs::copy(src_path, &src_copy_path) {
        cleanup_src_copy();
        return Err(format!("Failed to copy backup file for validation: {e}"));
    }
    if src_wal.exists() {
        if let Err(e) = std::fs::copy(&src_wal, &copy_wal) {
            cleanup_src_copy();
            return Err(format!("Failed to copy backup WAL sidecar for validation: {e}"));
        }
    }
    if src_shm.exists() {
        if let Err(e) = std::fs::copy(&src_shm, &copy_shm) {
            cleanup_src_copy();
            return Err(format!("Failed to copy backup SHM sidecar for validation: {e}"));
        }
    }

    let file_name = dest_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "arcus.db".to_string());
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let stage_res = (|| -> Result<(), String> {
        let src_conn = Connection::open(&src_copy_path)
            .map_err(|e| format!("Backup file is not a valid SQLite database: {e}"))?;
        let _ = src_conn.busy_timeout(std::time::Duration::from_secs(5));

        let check: String = src_conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|e| format!("Backup integrity check failed: {e}"))?;
        if check.trim().to_ascii_lowercase() != "ok" {
            return Err(format!("Backup database failed integrity check: {check}"));
        }

        let has_games_table: i64 = src_conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'games'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("Failed to inspect backup schema: {e}"))?;
        if has_games_table == 0 {
            return Err("Backup database is missing required 'games' table".to_string());
        }

        let tmp_str = tmp_path.to_string_lossy().to_string();
        src_conn
            .execute("VACUUM INTO ?1", params![tmp_str])
            .map_err(|e| format!("Failed to stage restore snapshot: {e}"))?;
        Ok(())
    })();

    cleanup_src_copy();
    if let Err(e) = stage_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    // CORE-05(b): Hold the same per-DB init mutex used by `open_db()` across the swap and clear
    // `initialized_db_paths()` both before and after replacing the file so a concurrent `open_db()`
    // can never skip `init_schema()` on an older restored backup.
    let init_lock = canonical_db_key(dest_path).map(|k| db_init_mutex(&k));
    let _init_guard = match init_lock.as_ref() {
        Some(lock) => Some(
            lock.lock()
                .map_err(|_| "Database initialization lock poisoned".to_string())?,
        ),
        None => None,
    };
    clear_initialized_db_path(dest_path);

    // DB-03: Atomically move aside stale -wal/-shm sidecars alongside the DB swap so stale WAL
    // frames can never be replayed onto the restored database, and rollback sidecars on failure.
    let wal_path = append_path_suffix(dest_path, "-wal");
    let shm_path = append_path_suffix(dest_path, "-shm");
    let wal_bak = append_path_suffix(dest_path, "-wal.restore.bak");
    let shm_bak = append_path_suffix(dest_path, "-shm.restore.bak");
    let _ = std::fs::remove_file(&wal_bak);
    let _ = std::fs::remove_file(&shm_bak);

    let moved_wal = wal_path.exists() && std::fs::rename(&wal_path, &wal_bak).is_ok();
    let moved_shm = shm_path.exists() && std::fs::rename(&shm_path, &shm_bak).is_ok();

    if let Err(e) = atomic_replace_with_bak(&tmp_path, dest_path, "restore") {
        if moved_wal {
            let _ = std::fs::rename(&wal_bak, &wal_path);
        }
        if moved_shm {
            let _ = std::fs::rename(&shm_bak, &shm_path);
        }
        clear_initialized_db_path(dest_path);
        return Err(e);
    }

    let _ = std::fs::remove_file(&wal_bak);
    let _ = std::fs::remove_file(&shm_bak);
    let _ = std::fs::remove_file(&wal_path);
    let _ = std::fs::remove_file(&shm_path);
    clear_initialized_db_path(dest_path);
    drop(_init_guard);

    let meta = std::fs::metadata(dest_path)
        .map_err(|e| format!("Failed to stat restored database: {e}"))?;
    Ok(meta.len())
}

pub(super) fn is_auto_backup_filename(name: &str) -> bool {
    // Exact format: `arcus-auto-YYYY-MM-DD.db` (24 ASCII chars)
    if name.len() != 24 {
        return false;
    }
    let Some(date_part) = name
        .strip_prefix("arcus-auto-")
        .and_then(|s| s.strip_suffix(".db"))
    else {
        return false;
    };
    if date_part.len() != 10 {
        return false;
    }
    let bytes = date_part.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    crate::models::parse_date_to_ymd(date_part).is_some()
}

/// Lists auto-backup files in `backup_dir`, sorted newest-first by filename.
pub fn list_auto_backups(backup_dir: &Path) -> Result<Vec<AutoBackupEntry>, String> {
    if !backup_dir.exists() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let rd = std::fs::read_dir(backup_dir)
        .map_err(|e| format!("Failed to read backup directory: {e}"))?;
    for entry_res in rd {
        let entry = entry_res.map_err(|e| format!("Failed to read backup directory entry: {e}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) if is_auto_backup_filename(n) => n.to_string(),
            _ => continue,
        };
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let created_at = meta
            .modified()
            .ok()
            .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339())
            .unwrap_or_else(now_iso);
        entries.push(AutoBackupEntry {
            file_name,
            path: path.to_string_lossy().to_string(),
            size_bytes: meta.len(),
            created_at,
        });
    }
    entries.sort_by(|a, b| b.file_name.cmp(&a.file_name));
    Ok(entries)
}

fn auto_backup_mutex() -> &'static std::sync::Mutex<()> {
    static GUARD: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    GUARD.get_or_init(|| std::sync::Mutex::new(()))
}

/// Creates a daily SQLite backup `arcus-auto-YYYY-MM-DD.db` in `backup_dir`
/// using `VACUUM INTO` (via a temp file for atomic replacement) and prunes oldest
/// `arcus-auto-YYYY-MM-DD.db` files so at most `keep` remain (never pruning today's `dest_path`).
/// Returns `Ok(None)` when `force == false` and today's backup already exists.
pub fn run_daily_auto_backup(
    db_path: &Path,
    backup_dir: &Path,
    keep: usize,
    force: bool,
) -> Result<Option<AutoBackupEntry>, String> {
    let _guard = auto_backup_mutex()
        .lock()
        .map_err(|_| "Auto-backup lock poisoned".to_string())?;
    if keep == 0 {
        return Ok(None);
    }
    if !db_path.exists() {
        return Err(format!("Database file not found: {}", db_path.display()));
    }
    std::fs::create_dir_all(backup_dir)
        .map_err(|e| format!("Failed to create backup directory: {e}"))?;

    let today = Utc::now().format("%Y-%m-%d").to_string();
    let file_name = format!("arcus-auto-{today}.db");
    let dest_path = backup_dir.join(&file_name);

    if !force && dest_path.exists() {
        return Ok(None);
    }

    let tmp_path = backup_dir.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let conn = Connection::open(db_path)
        .map_err(|e| format!("Failed to open database for auto backup: {e}"))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    let tmp_str = tmp_path.to_string_lossy().to_string();
    if let Err(e) = conn.execute("VACUUM INTO ?1", params![tmp_str]) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("VACUUM INTO failed for auto backup: {e}"));
    }
    drop(conn);

    atomic_replace_with_bak(&tmp_path, &dest_path, "auto backup")?;

    // Prune oldest backups so at most `keep` remain, always excluding `dest_path`.
    let existing = list_auto_backups(backup_dir)?; // newest-first
    let mut kept = 1usize; // count `dest_path` itself
    for item in existing {
        let item_path = Path::new(&item.path);
        if paths_refer_to_same_file(item_path, &dest_path) {
            continue;
        }
        if kept < keep {
            kept += 1;
        } else {
            let _ = std::fs::remove_file(item_path);
        }
    }

    let meta = std::fs::metadata(&dest_path)
        .map_err(|e| format!("Failed to stat auto backup: {e}"))?;
    let created_at = meta
        .modified()
        .ok()
        .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339())
        .unwrap_or_else(now_iso);

    Ok(Some(AutoBackupEntry {
        file_name,
        path: dest_path.to_string_lossy().to_string(),
        size_bytes: meta.len(),
        created_at,
    }))
}
