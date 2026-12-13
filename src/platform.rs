use std::path::PathBuf;
use std::process::Command;

/// Resolve an external tool (`ffmpeg`, `ffprobe`, `yt-dlp`) across Linux, macOS, and Windows:
/// 1. Check alongside the running executable (works for bundled tools on all OSes).
/// 2. On macOS, check common Homebrew / MacPorts locations since Finder-launched `.app` bundles
///    do not inherit interactive shell `$PATH`.
/// 3. Fall back to normal `PATH` lookup.
pub fn resolve_tool(program: &str) -> PathBuf {
    let exe_name = if cfg!(windows) && !program.ends_with(".exe") {
        format!("{program}.exe")
    } else {
        program.to_string()
    };

    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            let sibling = dir.join(&exe_name);
            if sibling.is_file() {
                return sibling;
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
            let candidate = PathBuf::from(dir).join(&exe_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    PathBuf::from(program)
}

/// Build a `Command` for a background media tool (`ffmpeg`, `ffprobe`, `yt-dlp`).
/// On Windows, sets `CREATE_NO_WINDOW` so spawning tools from the GUI never flashes console windows.
pub fn tool_command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(resolve_tool(program));
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
