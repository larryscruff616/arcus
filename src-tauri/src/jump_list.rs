//! Windows Taskbar Jump List integration for Arcus v0.4.0.
//!
//! Populates a "Recently Played" category with up to 10 recently launched games.
//! Clicking an entry invokes `arcus.exe --launch-game <game_id>`.
//! No-op on non-Windows platforms.

/// Explicitly sets the process AppUserModelID so Windows taskbar pins and Jump Lists
/// consistently associate with `com.arcus.launcher` across upgrades and launches.
#[cfg(not(target_os = "windows"))]
pub fn set_app_user_model_id() {}

#[cfg(target_os = "windows")]
pub fn set_app_user_model_id() {
    use windows::core::w;
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(w!(
            "com.arcus.launcher"
        ));
    }
}

#[cfg(not(target_os = "windows"))]
pub fn update_jump_list(_conn: &rusqlite::Connection) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn update_jump_list(conn: &rusqlite::Connection) -> Result<(), String> {
    let recent_games = crate::db::list_recently_played_games(conn, 10)?;
    unsafe { update_jump_list_windows(&recent_games) }
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
struct ComGuard {
    should_uninitialize: bool,
}

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn format_launch_game_args(game_id: &str) -> Option<String> {
    let trimmed = game_id.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c == '"' || c == '\0' || c.is_control()) {
        return None;
    }
    Some(format!("--launch-game \"{trimmed}\""))
}

#[cfg(any(target_os = "windows", test))]
fn parse_launch_game_id_from_args(args: &str) -> Option<String> {
    let rest = args.trim().strip_prefix("--launch-game")?.trim();
    if let Some(quoted) = rest.strip_prefix('"') {
        let end = quoted.find('"')?;
        let id = quoted[..end].trim();
        if id.is_empty() { None } else { Some(id.to_string()) }
    } else {
        let id = rest.split_whitespace().next()?;
        if id.is_empty() { None } else { Some(id.to_string()) }
    }
}

#[cfg(target_os = "windows")]
struct JumpListGuard<'a> {
    cdl: &'a windows::Win32::UI::Shell::ICustomDestinationList,
    committed: bool,
}

#[cfg(target_os = "windows")]
impl Drop for JumpListGuard<'_> {
    fn drop(&mut self) {
        if !self.committed {
            unsafe {
                let _ = self.cdl.AbortList();
            }
        }
    }
}

#[cfg(target_os = "windows")]
unsafe fn collect_removed_game_ids(
    removed: &windows::Win32::UI::Shell::Common::IObjectArray,
) -> std::collections::HashSet<String> {
    use windows::Win32::UI::Shell::IShellLinkW;

    let mut removed_ids = std::collections::HashSet::new();
    let Ok(count) = removed.GetCount() else {
        return removed_ids;
    };
    let mut buf = [0u16; 1024];
    for idx in 0..count {
        let Ok(link) = removed.GetAt::<IShellLinkW>(idx) else {
            continue;
        };
        buf.fill(0);
        if link.GetArguments(&mut buf).is_err() {
            continue;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let args = String::from_utf16_lossy(&buf[..len]);
        if let Some(id) = parse_launch_game_id_from_args(&args) {
            removed_ids.insert(id);
        }
    }
    removed_ids
}

#[cfg(target_os = "windows")]
unsafe fn update_jump_list_windows(games: &[crate::models::Game]) -> Result<(), String> {
    use std::path::Path;
    use windows::core::{w, Interface, IUnknown, GUID, PCWSTR, PROPVARIANT};
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY};
    use windows::Win32::UI::Shell::{
        DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
    };

    const PKEY_TITLE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9),
        pid: 2,
    };

    let init_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let _com_guard = if init_hr == S_OK || init_hr == S_FALSE {
        ComGuard {
            should_uninitialize: true,
        }
    } else if init_hr == RPC_E_CHANGED_MODE {
        // COM is already initialized on this thread with a different concurrency model;
        // do not call CoUninitialize on drop.
        ComGuard {
            should_uninitialize: false,
        }
    } else {
        return Err(format!("CoInitializeEx failed: {:?}", init_hr));
    };

    let cdl: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("Failed to create DestinationList COM instance: {}", e))?;

    if games.is_empty() {
        let _ = cdl.DeleteList(PCWSTR::null());
        return Ok(());
    }

    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Failed to determine current executable path: {}", e))?;
    let current_exe_str = current_exe.to_string_lossy().to_string();
    let current_exe_w = to_wide_null(&current_exe_str);

    let mut min_slots: u32 = 0;
    let removed: IObjectArray = cdl
        .BeginList(&mut min_slots)
        .map_err(|e| format!("ICustomDestinationList::BeginList failed: {}", e))?;
    let mut list_guard = JumpListGuard {
        cdl: &cdl,
        committed: false,
    };

    let removed_ids = collect_removed_game_ids(&removed);
    let max_items = if min_slots == 0 {
        10usize
    } else {
        (min_slots as usize).min(10)
    };

    let collection: IObjectCollection =
        CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("Failed to create EnumerableObjectCollection: {}", e))?;

    let mut added = 0usize;
    for game in games {
        if added >= max_items {
            break;
        }
        let title = game.title.trim();
        if title.is_empty() || removed_ids.contains(game.id.trim()) {
            continue;
        }
        let Some(args) = format_launch_game_args(&game.id) else {
            continue;
        };

        let link: IShellLinkW = match CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) {
            Ok(l) => l,
            Err(_) => continue,
        };

        let args_w = to_wide_null(&args);
        let desc_w = to_wide_null(title);

        let icon_path = game
            .sources
            .as_ref()
            .and_then(|srcs| {
                srcs.iter()
                    .find(|s| s.is_default)
                    .or_else(|| srcs.first())
            })
            .and_then(|s| s.executable_path.as_deref())
            .filter(|p| {
                let path = Path::new(p);
                path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("exe"))
                        .unwrap_or(false)
            })
            .unwrap_or(current_exe_str.as_str());
        let icon_w = to_wide_null(icon_path);

        if link.SetPath(PCWSTR(current_exe_w.as_ptr())).is_err() {
            continue;
        }
        if link.SetArguments(PCWSTR(args_w.as_ptr())).is_err() {
            continue;
        }
        let _ = link.SetDescription(PCWSTR(desc_w.as_ptr()));
        let _ = link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0);

        if let Ok(prop_store) = link.cast::<IPropertyStore>() {
            let title_prop = PROPVARIANT::from(title);
            if prop_store.SetValue(&PKEY_TITLE, &title_prop).is_err()
                || prop_store.Commit().is_err()
            {
                continue;
            }
        } else {
            continue;
        }

        if let Ok(unk) = link.cast::<IUnknown>() {
            if collection.AddObject(&unk).is_ok() {
                added += 1;
            }
        }
    }

    if added == 0 {
        let _ = cdl.AbortList();
        list_guard.committed = true;
        let _ = cdl.DeleteList(PCWSTR::null());
        return Ok(());
    }

    let array: IObjectArray = collection
        .cast()
        .map_err(|e| format!("Failed to cast IObjectCollection to IObjectArray: {}", e))?;

    cdl.AppendCategory(w!("Recently Played"), &array)
        .map_err(|e| format!("ICustomDestinationList::AppendCategory failed: {}", e))?;

    cdl.CommitList()
        .map_err(|e| format!("ICustomDestinationList::CommitList failed: {}", e))?;
    list_guard.committed = true;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_parses_launch_game_args() {
        let args = format_launch_game_args("game-123").unwrap();
        assert_eq!(args, "--launch-game \"game-123\"");
        assert_eq!(parse_launch_game_id_from_args(&args).as_deref(), Some("game-123"));
        assert_eq!(
            parse_launch_game_id_from_args("--launch-game legacy-id").as_deref(),
            Some("legacy-id")
        );
        assert_eq!(format_launch_game_args(""), None);
        assert_eq!(format_launch_game_args("bad\"id"), None);
        assert_eq!(format_launch_game_args("bad\0id"), None);
    }
}
