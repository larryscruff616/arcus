//! Direct executable launcher for standalone / custom PC games.

use crate::launchers::split_args;
use crate::models::GameSource;
use std::path::Path;
use std::process::Command;

/// Spawns a custom executable directly with optional `install_dir` working
/// directory and `launch_args`. Returns the spawned child PID.
pub fn launch(source: &GameSource, skip_launchers: bool) -> Result<Option<u32>, String> {
    let exe = source
        .executable_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Custom game source has no executable_path".to_string())?;

    let install_dir = source
        .install_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(Path::new);

    let working_dir = install_dir
        .map(Path::to_path_buf)
        .or_else(|| {
            Path::new(exe)
                .parent()
                .filter(|p| !p.as_os_str().is_empty() && p.exists())
                .map(Path::to_path_buf)
        });

    let args = source
        .launch_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(split_args)
        .unwrap_or_default();

    let (target_exe, target_dir, target_args) = if skip_launchers {
        let plan = crate::launchers::sublauncher::apply_direct_skip(
            Path::new(exe),
            working_dir.as_deref(),
            install_dir,
            args,
        );
        (plan.exe, plan.working_dir, plan.args)
    } else {
        (Path::new(exe).to_path_buf(), working_dir, args)
    };

    let mut cmd = Command::new(&target_exe);
    if let Some(dir) = &target_dir {
        cmd.current_dir(dir);
    }
    if !target_args.is_empty() {
        cmd.args(&target_args);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch executable '{}': {e}", target_exe.display()))?;

    Ok(Some(child.id()))
}
