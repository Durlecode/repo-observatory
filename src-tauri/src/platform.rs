use std::ffi::OsStr;
#[cfg(windows)]
use std::ffi::OsString;
use std::fs;
use std::io;
#[cfg(any(windows, test))]
use std::path::Component;
use std::path::{Path, PathBuf};

/// Application identifier shared by Tauri (`tauri.conf.json`), CLI, and MCP data-dir resolution.
pub const APP_IDENTIFIER: &str = "dev.durlecode.repo-observatory";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Canonicalizes a path and, on Windows, strips the Win32 verbatim prefix (`\\?\`) when the
/// resulting path is a normal drive or UNC path safe for external tools (`git.exe`, Explorer,
/// editors) and display.
pub fn canonicalize_path(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let canonical = fs::canonicalize(path.as_ref())?;
    #[cfg(windows)]
    {
        Ok(normalize_windows_verbatim_path(canonical))
    }
    #[cfg(not(windows))]
    {
        Ok(canonical)
    }
}

/// Strips the Windows verbatim prefix (`\\?\` or `\\?\UNC\`) when the path is safe to pass to
/// standard Win32 APIs and external tools. Paths at or above `MAX_PATH` safety bounds or with
/// trailing dots/spaces in a component keep their verbatim prefix intact.
pub fn strip_windows_verbatim_str(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        let candidate = format!(r"\\{rest}");
        if is_safe_standard_windows_path(&candidate) {
            return candidate;
        }
        return raw.to_string();
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        let is_drive_path = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/');
        if is_drive_path && is_safe_standard_windows_path(rest) {
            return rest.to_string();
        }
    }
    raw.to_string()
}

fn is_safe_standard_windows_path(path: &str) -> bool {
    // Keep a margin below legacy MAX_PATH (260) so child paths remain safe for Win32 tools.
    if path.len() >= 248 {
        return false;
    }
    for segment in path.split(['\\', '/']) {
        if segment.is_empty() {
            continue;
        }
        if segment == "." || segment == ".." {
            return false;
        }
        if segment.ends_with('.') || segment.ends_with(' ') {
            return false;
        }
    }
    true
}

#[cfg(windows)]
fn normalize_windows_verbatim_path(path: PathBuf) -> PathBuf {
    match path.to_str() {
        Some(raw) => PathBuf::from(strip_windows_verbatim_str(raw)),
        None => path,
    }
}

/// Checks whether `candidate` equals `root` or resides strictly inside `root`.
/// On Windows, ASCII path components are compared case-insensitively to match NTFS semantics.
pub fn path_is_within(root: &Path, candidate: &Path) -> bool {
    #[cfg(windows)]
    {
        path_is_within_case_insensitive(root, candidate)
    }
    #[cfg(not(windows))]
    {
        candidate == root || candidate.starts_with(root)
    }
}

#[cfg(any(windows, test))]
pub(crate) fn path_is_within_case_insensitive(root: &Path, candidate: &Path) -> bool {
    let mut root_components = root.components();
    let mut candidate_components = candidate.components();
    for root_component in &mut root_components {
        let Some(candidate_component) = candidate_components.next() else {
            return false;
        };
        if !components_eq_ignore_ascii_case(root_component, candidate_component) {
            return false;
        }
    }
    true
}

#[cfg(any(windows, test))]
fn components_eq_ignore_ascii_case(left: Component<'_>, right: Component<'_>) -> bool {
    match (left, right) {
        (Component::RootDir, Component::RootDir)
        | (Component::CurDir, Component::CurDir)
        | (Component::ParentDir, Component::ParentDir) => true,
        (Component::Normal(a), Component::Normal(b)) => os_eq_ignore_ascii_case(a, b),
        (Component::Prefix(a), Component::Prefix(b)) => prefixes_eq_ignore_ascii_case(a, b),
        _ => false,
    }
}

#[cfg(any(windows, test))]
fn prefixes_eq_ignore_ascii_case(
    left: std::path::PrefixComponent<'_>,
    right: std::path::PrefixComponent<'_>,
) -> bool {
    use std::path::Prefix;
    match (left.kind(), right.kind()) {
        (
            Prefix::Disk(a) | Prefix::VerbatimDisk(a),
            Prefix::Disk(b) | Prefix::VerbatimDisk(b),
        ) => a.eq_ignore_ascii_case(&b),
        (
            Prefix::UNC(ls, lsh) | Prefix::VerbatimUNC(ls, lsh),
            Prefix::UNC(rs, rsh) | Prefix::VerbatimUNC(rs, rsh),
        ) => os_eq_ignore_ascii_case(ls, rs) && os_eq_ignore_ascii_case(lsh, rsh),
        (Prefix::DeviceNS(a), Prefix::DeviceNS(b)) => os_eq_ignore_ascii_case(a, b),
        (Prefix::Verbatim(a), Prefix::Verbatim(b)) => os_eq_ignore_ascii_case(a, b),
        _ => os_eq_ignore_ascii_case(left.as_os_str(), right.as_os_str()),
    }
}

#[cfg(any(windows, test))]
fn os_eq_ignore_ascii_case(left: &OsStr, right: &OsStr) -> bool {
    match (left.to_str(), right.to_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => left == right,
    }
}

/// Returns the current user's home directory from standard OS environment variables.
pub fn home_dir() -> Option<PathBuf> {
    home_dir_from(
        std::env::var_os("USERPROFILE").as_deref(),
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("HOMEDRIVE").as_deref(),
        std::env::var_os("HOMEPATH").as_deref(),
    )
}

pub(crate) fn home_dir_from(
    userprofile: Option<&OsStr>,
    home: Option<&OsStr>,
    homedrive: Option<&OsStr>,
    homepath: Option<&OsStr>,
) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(value) = userprofile.filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(value));
        }
        if let Some(value) = home.filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(value));
        }
        if let (Some(drive), Some(path)) = (
            homedrive.filter(|value| !value.is_empty()),
            homepath.filter(|value| !value.is_empty()),
        ) {
            let mut combined = OsString::from(drive);
            combined.push(path);
            return Some(PathBuf::from(combined));
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = (userprofile, homedrive, homepath);
        home.filter(|value| !value.is_empty()).map(PathBuf::from)
    }
}

/// Resolves the default application data directory matching Tauri's `app.path().app_data_dir()`
/// on each supported OS, so GUI, CLI, and MCP always read the same settings and activity store.
pub fn default_app_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = home_dir()?;
        Some(
            home.join("Library")
                .join("Application Support")
                .join(APP_IDENTIFIER),
        )
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(appdata).join(APP_IDENTIFIER));
        }
        let home = home_dir()?;
        Some(
            home.join("AppData")
                .join("Roaming")
                .join(APP_IDENTIFIER),
        )
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(xdg).join(APP_IDENTIFIER));
        }
        let home = home_dir()?;
        Some(home.join(".local").join("share").join(APP_IDENTIFIER))
    }
}

/// Returns a safe temporary directory path for ephemeral files.
pub fn temp_dir() -> PathBuf {
    #[cfg(unix)]
    {
        let tmp = Path::new("/tmp");
        if tmp.is_dir() {
            return tmp.to_path_buf();
        }
    }
    std::env::temp_dir()
}

/// Suppresses console window creation on Windows for background `tokio::process::Command` calls.
pub fn configure_no_window_tokio(command: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

/// Suppresses console window creation on Windows for background `std::process::Command` calls.
pub fn configure_no_window_std(command: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

/// Returns whether `path` is a regular executable file on the current OS.
pub fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Safe fallback `PATH` containing only fixed absolute system directories.
pub fn default_system_path() -> String {
    #[cfg(windows)]
    {
        let system_root = std::env::var("SystemRoot")
            .ok()
            .filter(|value| !value.is_empty() && Path::new(value).is_absolute())
            .unwrap_or_else(|| r"C:\Windows".to_string());
        let mut entries = vec![
            PathBuf::from(&system_root).join("System32"),
            PathBuf::from(&system_root),
            PathBuf::from(&system_root).join("System32").join("Wbem"),
            PathBuf::from(&system_root)
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0"),
        ];
        for candidate in windows_standard_git_dirs() {
            if candidate.is_dir() {
                entries.push(candidate);
            }
        }
        std::env::join_paths(entries)
            .map(|joined| joined.to_string_lossy().into_owned())
            .unwrap_or_else(|_| format!(r"{system_root}\System32;{system_root}"))
    }
    #[cfg(not(windows))]
    {
        "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".to_string()
    }
}

/// Resolves the Git executable from fixed system locations (and absolute PATH entries on Windows).
pub fn resolve_git_binary() -> String {
    #[cfg(windows)]
    {
        if let Some(path_env) = std::env::var_os("PATH") {
            for entry in std::env::split_paths(&path_env) {
                if !entry.is_absolute() {
                    continue;
                }
                let candidate = entry.join("git.exe");
                if candidate.is_file() {
                    return candidate.to_string_lossy().into_owned();
                }
            }
        }
        for dir in windows_standard_git_dirs() {
            let candidate = dir.join("git.exe");
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
        "git.exe".to_string()
    }
    #[cfg(not(windows))]
    {
        for candidate in [
            "/opt/homebrew/bin/git",
            "/usr/local/bin/git",
            "/usr/bin/git",
        ] {
            if Path::new(candidate).is_file() {
                return candidate.to_string();
            }
        }
        "git".to_string()
    }
}

#[cfg(windows)]
pub(crate) fn windows_standard_git_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(env_key).filter(|value| !value.is_empty()) {
            let git_root = PathBuf::from(base).join("Git");
            dirs.push(git_root.join("cmd"));
            dirs.push(git_root.join("bin"));
            dirs.push(git_root.join("usr").join("bin"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty()) {
        let git_root = PathBuf::from(local).join("Programs").join("Git");
        dirs.push(git_root.join("cmd"));
        dirs.push(git_root.join("bin"));
        dirs.push(git_root.join("usr").join("bin"));
    }
    dirs
}

/// Minimal sanitized environment for external tools and shells. Only non-secret identity,
/// system, and absolute PATH entries are forwarded, with stable OS defaults when absent.
pub fn base_environment() -> Vec<(String, String)> {
    #[cfg(windows)]
    const ALLOWED: &[&str] = &[
        "USERPROFILE",
        "HOME",
        "USERNAME",
        "TEMP",
        "TMP",
        "SystemRoot",
        "ComSpec",
        "PATHEXT",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "PATH",
    ];
    #[cfg(not(windows))]
    const ALLOWED: &[&str] = &["HOME", "USER", "LOGNAME", "TMPDIR", "PATH"];

    let mut environment: Vec<(String, String)> = ALLOWED
        .iter()
        .filter_map(|key| {
            let value = std::env::var(key).ok()?;
            let value = if key.eq_ignore_ascii_case("PATH") {
                sanitize_path_value(&value)?
            } else {
                value
            };
            (!value.is_empty()).then(|| ((*key).to_string(), value))
        })
        .collect();

    if !environment
        .iter()
        .any(|(key, _)| key.eq_ignore_ascii_case("PATH"))
    {
        environment.push(("PATH".to_string(), default_system_path()));
    }

    #[cfg(windows)]
    {
        if !environment
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("SystemRoot"))
        {
            environment.push(("SystemRoot".to_string(), r"C:\Windows".to_string()));
        }
        if !environment
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("TEMP"))
        {
            let tmp = std::env::temp_dir().to_string_lossy().into_owned();
            environment.push(("TEMP".to_string(), tmp.clone()));
            if !environment
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case("TMP"))
            {
                environment.push(("TMP".to_string(), tmp));
            }
        }
    }
    #[cfg(not(windows))]
    {
        if !environment.iter().any(|(key, _)| key == "TMPDIR") {
            environment.push(("TMPDIR".to_string(), "/tmp".to_string()));
        }
    }

    environment
}

/// Filters a `PATH` string to keep only absolute directory entries.
pub fn sanitize_path_value(value: &str) -> Option<String> {
    let absolute: Vec<PathBuf> = std::env::split_paths(value)
        .filter(|entry| entry.is_absolute())
        .collect();
    if absolute.is_empty() {
        return None;
    }
    std::env::join_paths(absolute)
        .ok()
        .map(|joined| joined.to_string_lossy().into_owned())
}

/// Resolves a Windows system executable anchored under `%SystemRoot%` (with a fixed `C:\Windows`
/// fallback) rather than relying on ambient `PATH` lookup.
#[cfg(any(windows, test))]
pub fn windows_system_binary(segments: &[&str]) -> PathBuf {
    let system_root = std::env::var("SystemRoot")
        .ok()
        .filter(|value| !value.is_empty() && Path::new(value).is_absolute())
        .unwrap_or_else(|| r"C:\Windows".to_string());
    segments
        .iter()
        .fold(PathBuf::from(system_root), |acc, part| acc.join(part))
}

/// Formats an explicit `/select,"<path>"` raw argument for `explorer.exe` so paths containing
/// spaces or commas are selected reliably without shell interpretation.
#[cfg(any(windows, test))]
pub fn windows_explorer_select_raw_arg(path: &Path) -> Result<String, crate::error::AppError> {
    let Some(text) = path.to_str() else {
        return Err(crate::error::AppError::new("Path is invalid"));
    };
    if text
        .chars()
        .any(|ch| matches!(ch, '"' | '\0' | '\r' | '\n'))
    {
        return Err(crate::error::AppError::new(
            "Path contains characters unsupported by Explorer",
        ));
    }
    Ok(format!(r#"/select,"{text}""#))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_standard_windows_verbatim_drive_and_unc_prefixes() {
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\Users\Alice\Projects\repo"),
            r"C:\Users\Alice\Projects\repo"
        );
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\UNC\server\share\Projects\repo"),
            r"\\server\share\Projects\repo"
        );
        // Non-verbatim paths stay unchanged.
        assert_eq!(
            strip_windows_verbatim_str(r"C:\Users\Alice\Projects"),
            r"C:\Users\Alice\Projects"
        );
        assert_eq!(
            strip_windows_verbatim_str("/Users/alice/Projects"),
            "/Users/alice/Projects"
        );
    }

    #[test]
    fn preserves_windows_verbatim_prefix_when_long_or_trailing_dot_space() {
        let long_path = format!(r"\\?\C:\{}", "a".repeat(250));
        assert_eq!(strip_windows_verbatim_str(&long_path), long_path);

        let trailing_space = r"\\?\C:\Users\Alice\weird \repo";
        assert_eq!(strip_windows_verbatim_str(trailing_space), trailing_space);

        let trailing_dot = r"\\?\C:\Users\Alice\weird.\repo";
        assert_eq!(strip_windows_verbatim_str(trailing_dot), trailing_dot);
    }

    #[test]
    fn case_insensitive_containment_handles_matching_and_escaping_paths() {
        let root = Path::new("/Users/Alice/Projects");
        assert!(path_is_within_case_insensitive(
            root,
            Path::new("/users/alice/projects/repo-a")
        ));
        assert!(path_is_within_case_insensitive(
            root,
            Path::new("/USERS/ALICE/PROJECTS")
        ));
        assert!(!path_is_within_case_insensitive(
            root,
            Path::new("/Users/Alice/Projects-other/repo-a")
        ));
        assert!(!path_is_within_case_insensitive(
            root,
            Path::new("/Users/Bob/Projects/repo-a")
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_verbatim_and_standard_prefixes_match_containment() {
        let root = Path::new(r"C:\Users\Alice\Projects");
        assert!(path_is_within(
            root,
            Path::new(r"\\?\C:\Users\Alice\Projects\very\deep\repo")
        ));
        assert!(path_is_within(
            root,
            Path::new(r"\\?\c:\users\alice\projects\repo")
        ));
        assert!(!path_is_within(
            root,
            Path::new(r"\\?\D:\Users\Alice\Projects\repo")
        ));
        assert!(!path_is_within(
            root,
            Path::new(r"\\?\C:\Users\Alice\Projects-other\repo")
        ));

        let unc_root = Path::new(r"\\server\share\Projects");
        assert!(path_is_within(
            unc_root,
            Path::new(r"\\?\UNC\SERVER\Share\Projects\repo")
        ));
        assert!(!path_is_within(
            unc_root,
            Path::new(r"\\?\UNC\other\share\Projects\repo")
        ));
    }

    #[test]
    fn windows_explorer_select_arg_quotes_commas_and_rejects_quotes() {
        assert_eq!(
            windows_explorer_select_raw_arg(Path::new(r"C:\Users\Example\a, b\repo")).unwrap(),
            r#"/select,"C:\Users\Example\a, b\repo""#
        );
        assert!(windows_explorer_select_raw_arg(Path::new("C:\\bad\"path")).is_err());
        assert!(windows_explorer_select_raw_arg(Path::new("C:\\bad\npath")).is_err());

        let explorer = windows_system_binary(&["explorer.exe"]);
        assert_eq!(
            explorer.file_name().and_then(|name| name.to_str()),
            Some("explorer.exe")
        );
    }
}
