// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(target_os = "windows", feature = "gui"))]
struct SingleInstanceGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(all(target_os = "windows", feature = "gui"))]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(all(target_os = "windows", feature = "gui"))]
fn acquire_single_instance_mutex() -> Option<SingleInstanceGuard> {
    use std::ptr;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let mutex_name: Vec<u16> = "Local\\ArcusLauncherSingleInstance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
    if handle.is_null() {
        return None;
    }

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let title: Vec<u16> = "Arcus"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let hwnd = unsafe { FindWindowW(ptr::null(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(handle);
        }
        std::process::exit(0);
    }

    Some(SingleInstanceGuard(handle))
}

#[cfg(all(target_os = "windows", feature = "gui"))]
fn is_single_instance_running() -> bool {
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let mutex_name: Vec<u16> = "Local\\ArcusLauncherSingleInstance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    unsafe {
        CloseHandle(handle);
    }
    already_exists
}

fn main() {
    arcus_lib::jump_list::set_app_user_model_id();

    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--launch-game") {
        let Some(game_id) = args.get(pos + 1).map(String::as_str).filter(|s| !s.trim().is_empty())
        else {
            eprintln!("Error: --launch-game requires a game ID argument");
            std::process::exit(2);
        };

        #[cfg(all(target_os = "windows", feature = "gui"))]
        if is_single_instance_running() && arcus_lib::try_forward_launch_game(game_id) {
            return;
        }

        if let Ok(conn) = arcus_lib::db::open_db(&arcus_lib::db::default_db_path()) {
            if let Ok(sources) = arcus_lib::db::list_sources_for_game(&conn, game_id) {
                if let Some(source) =
                    sources.iter().find(|s| s.is_default).or(sources.first())
                {
                    let emulator = source.emulator_id.as_deref().and_then(|eid| {
                        arcus_lib::db::get_emulator(&conn, eid).ok().flatten()
                    });
                    let settings = arcus_lib::db::get_app_settings(&conn).unwrap_or_default();
                    let launch_opts = arcus_lib::launchers::LaunchOptions {
                        gog_launch_via_galaxy: settings.gog_launch_via_galaxy,
                        skip_game_launchers: settings.skip_game_launchers,
                    };
                    if arcus_lib::launchers::launch_source(
                        source,
                        emulator.as_ref(),
                        &launch_opts,
                    )
                    .is_ok()
                    {
                        let _ = arcus_lib::db::record_game_launched(&conn, game_id);
                        let _ = arcus_lib::jump_list::update_jump_list(&conn);
                    }
                }
            }
        }
        return;
    }

    #[cfg(all(target_os = "windows", feature = "gui"))]
    let _single_instance = acquire_single_instance_mutex();

    #[cfg(feature = "gui")]
    arcus_lib::run()
}
