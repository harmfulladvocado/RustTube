//! Finds yt-dlp and ffmpeg even when they are missing from the process PATH.
//! Installers often put them in folders that Explorer-launched apps don't see.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

// keep version probes from flashing a terminal window
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// True if the executable runs and exits successfully.
fn probe(path: &Path, version_arg: &str) -> bool {
    let mut command = Command::new(path);
    command
        .arg(version_arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Builds the order of directories to search for tools.
fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push = |dir: PathBuf| {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };

    // bundled builds: look next to the exe first
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            push(parent.to_path_buf());
            push(parent.join("bin"));
            push(parent.join("tools"));
        }
    }

    // the normal case, when PATH is set correctly
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            push(dir);
        }
    }

    // per-user installs often missing from PATH
    if let Some(local) = dirs::data_local_dir() {
        push(local.join("Microsoft").join("WinGet").join("Links"));
        push(local.join("Programs"));
        push(local.join("Programs").join("Python").join("Scripts"));
        let python_root = local.join("Programs").join("Python");
        if let Ok(entries) = std::fs::read_dir(&python_root) {
            for entry in entries.flatten() {
                push(entry.path().join("Scripts"));
            }
        }
    }
    if let Some(roaming) = dirs::config_dir() {
        push(roaming.join("Python").join("Scripts"));
    }
    if let Some(home) = dirs::home_dir() {
        push(home.join("scoop").join("shims"));
        push(
            home.join("AppData")
                .join("Local")
                .join("Microsoft")
                .join("WinGet")
                .join("Links"),
        );
        push(
            home.join("AppData")
                .join("Roaming")
                .join("Python")
                .join("Scripts"),
        );
        push(
            home.join("AppData")
                .join("Local")
                .join("Programs")
                .join("Python")
                .join("Scripts"),
        );
    }

    // machine-wide installers
    if let Some(prog) = std::env::var_os("ProgramFiles") {
        let prog = PathBuf::from(prog);
        push(prog.join("yt-dlp"));
        push(prog.join("ffmpeg").join("bin"));
        if let Ok(entries) = std::fs::read_dir(&prog) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.starts_with("ffmpeg") {
                    push(entry.path());
                    push(entry.path().join("bin"));
                }
            }
        }
    }
    if let Some(program_data) = std::env::var_os("ProgramData") {
        push(PathBuf::from(program_data).join("chocolatey").join("bin"));
    }
    push(PathBuf::from(r"C:\ProgramData\chocolatey\bin"));
    push(PathBuf::from(r"C:\ffmpeg\bin"));

    dirs
}

/// Finds a tool: env var first, then search dirs, then the OS PATH.
fn resolve(names: &[&str], env_vars: &[&str], version_arg: &str) -> Option<PathBuf> {
    for var in env_vars {
        if let Some(value) = std::env::var_os(var) {
            if !value.is_empty() {
                let path = PathBuf::from(value);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }

    for dir in candidate_dirs() {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    for name in names {
        let candidate = PathBuf::from(name);
        if probe(&candidate, version_arg) {
            return Some(candidate);
        }
    }
    None
}

/// Path to `yt-dlp`, or the bare name if it is missing.
pub fn yt_dlp() -> PathBuf {
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| resolve(&["yt-dlp.exe", "yt-dlp"], &["RUSTTUBE_YTDLP"], "--version"))
        .clone()
        .unwrap_or_else(|| PathBuf::from("yt-dlp"))
}

/// Path to `ffmpeg` when one can be found.
pub fn ffmpeg() -> Option<PathBuf> {
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| resolve(&["ffmpeg.exe", "ffmpeg"], &["RUSTTUBE_FFMPEG"], "-version"))
        .clone()
}

/// Whether a usable ffmpeg is available (needed to merge 1080p+ streams).
pub fn ffmpeg_available() -> bool {
    ffmpeg().is_some()
}
