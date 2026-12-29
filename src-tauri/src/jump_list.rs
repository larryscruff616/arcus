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
    let _removed: IObjectArray = cdl
        .BeginList(&mut min_slots)
        .map_err(|e| format!("ICustomDestinationList::BeginList failed: {}", e))?;

    let collection: IObjectCollection =
        CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("Failed to create EnumerableObjectCollection: {}", e))?;

    let mut added = 0usize;
    for game in games {
        let title = game.title.trim();
        if title.is_empty() {
            continue;
        }

        let link: IShellLinkW = match CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) {
            Ok(l) => l,
            Err(_) => continue,
        };

        let args = format!("--launch-game {}", game.id);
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
        let _ = link.SetArguments(PCWSTR(args_w.as_ptr()));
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
        return Ok(());
    }

    let array: IObjectArray = collection
        .cast()
        .map_err(|e| format!("Failed to cast IObjectCollection to IObjectArray: {}", e))?;

    cdl.AppendCategory(w!("Recently Played"), &array)
        .map_err(|e| format!("ICustomDestinationList::AppendCategory failed: {}", e))?;

    cdl.CommitList()
        .map_err(|e| format!("ICustomDestinationList::CommitList failed: {}", e))?;

    Ok(())
}
