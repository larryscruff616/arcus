//! Unified launcher & emulator adapter layer for Arcus.

pub mod custom;
pub mod ea;
pub mod emulators;
pub mod epic;
pub mod gog;
pub mod steam;
pub mod ubisoft;
pub mod xbox;

use crate::models::{DetectedEmulator, DiscoveredGame, Emulator, EmulatorUpdateInfo, GameSource};

/// Scans a storefront for installed games and optionally fetches the user's
/// full owned library via authenticated API tokens stored in `credentials`.
pub async fn scan_store(store: &str, include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    match store.to_lowercase().as_str() {
        "steam" => steam::scan(include_owned).await,
        "epic" => epic::scan(include_owned).await,
        "gog" => gog::scan(include_owned).await,
        "ea" => ea::scan(include_owned).await,
        "xbox" => xbox::scan(include_owned).await,
        "ubisoft" => ubisoft::scan(include_owned).await,
        other => Err(format!("Unsupported store '{other}'")),
    }
}

/// Auto-detects installed emulators across user-specified folders and standard
/// Windows paths using `emulators.json` definitions.
pub fn detect_emulators(
    search_dirs: Vec<String>,
    definitions_json: &str,
) -> Result<Vec<DetectedEmulator>, String> {
    emulators::detect_emulators(search_dirs, definitions_json)
}

/// Scans all configured platform ROM folders for a single emulator profile.
pub fn scan_emulator_roms(emulator: &Emulator) -> Result<Vec<DiscoveredGame>, String> {
    emulators::scan_emulator_roms(emulator)
}

/// Launches a game source (store URI, WinRT AppUserModelID, emulator ROM, or
/// standalone executable). Returns the spawned child PID when available.
pub fn launch_source(
    source: &GameSource,
    emulator: Option<&Emulator>,
) -> Result<Option<u32>, String> {
    match source.launcher_type.to_lowercase().as_str() {
        "emulator" => emulators::launch_rom(source, emulator),
        "custom" => custom::launch(source),
        _ => {
            if let Some(ref uri) = source.launch_uri {
                if !uri.trim().is_empty() {
                    open_uri(uri)?;
                    return Ok(None);
                }
            }
            if source.executable_path.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                return custom::launch(source);
            }
            Err(format!(
                "No launch URI or executable path configured for source '{}'",
                source.id
            ))
        }
    }
}

/// Checks GitHub Releases API for a newer version of an emulator.
pub async fn check_emulator_update(
    update_repo: &str,
    installed_version: Option<&str>,
) -> Result<EmulatorUpdateInfo, String> {
    emulators::check_emulator_update(update_repo, installed_version).await
}

/// Opens a launcher URI or shell path using the OS default handler.
pub(crate) fn open_uri(uri: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        Command::new("cmd")
            .args(["/C", "start", "", uri])
            .spawn()
            .map_err(|e| format!("Failed to launch URI '{uri}': {e}"))?;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        // On non-Windows development/CI hosts, fall back to xdg-open if available.
        let status = std::process::Command::new("xdg-open").arg(uri).spawn();
        match status {
            Ok(_) => Ok(()),
            Err(e) => Err(format!("Failed to open URI '{uri}' on non-Windows host: {e}")),
        }
    }
}

/// Splits a launch arguments string respecting double and single quotes.
pub(crate) fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut chars = args.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' if !in_single => {
                in_double = !in_double;
            }
            '\'' if !in_double => {
                in_single = !in_single;
            }
            '\\' if in_double => {
                if let Some(&next) = chars.peek() {
                    if next == '"' || next == '\\' {
                        cur.push(next);
                        chars.next();
                    } else {
                        cur.push(ch);
                    }
                } else {
                    cur.push(ch);
                }
            }
            c if c.is_whitespace() && !in_double && !in_single => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::split_args;

    #[test]
    fn split_args_handles_quotes_and_spaces() {
        let parsed = split_args(r#"-fullscreen -batch -- "C:\Games\PS2\Final Fantasy X.iso""#);
        assert_eq!(
            parsed,
            vec![
                "-fullscreen",
                "-batch",
                "--",
                r"C:\Games\PS2\Final Fantasy X.iso"
            ]
        );
    }
}
