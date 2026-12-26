//! Direct executable launcher for standalone / custom PC games.

use crate::launchers::split_args;
use crate::models::GameSource;
use std::path::Path;
use std::process::Command;

/// Spawns a custom executable directly with optional `install_dir` working
/// directory and `launch_args`. Returns the spawned child PID.
pub fn launch(source: &GameSource) -> Result<Option<u32>, String> {
    let exe = source
        .executable_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Custom game source has no executable_path".to_string())?;

    let mut cmd = Command::new(exe);

    if let Some(dir) = source
        .install_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.current_dir(dir);
    } else if let Some(parent) = Path::new(exe).parent() {
        if !parent.as_os_str().is_empty() && parent.exists() {
            cmd.current_dir(parent);
        }
    }

    if let Some(args) = source
        .launch_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.args(split_args(args));
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch executable '{exe}': {e}"))?;

    Ok(Some(child.id()))
}
