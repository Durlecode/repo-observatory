use std::path::{Path, PathBuf};
use std::process::Command;

use crate::contracts::{EditorPreference, InstalledEditor};
use crate::error::AppError;

struct EditorSpec {
    id: EditorPreference,
    name: &'static str,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    macos_bundles: &'static [&'static str],
    #[cfg_attr(not(windows), allow(dead_code))]
    windows_rel_paths: &'static [&'static str],
    /// Bounded 1-level `(parent_rel, dir_prefix, exe_rel)` patterns for versioned install folders
    /// such as `%ProgramFiles%\JetBrains\IntelliJ IDEA 2025.x\bin\idea64.exe`.
    #[cfg_attr(not(windows), allow(dead_code))]
    windows_versioned_dirs: &'static [(&'static str, &'static str, &'static str)],
    #[cfg_attr(not(windows), allow(dead_code))]
    windows_path_bins: &'static [&'static str],
}

#[cfg(any(windows, test))]
const MAX_VERSIONED_DIR_ENTRIES: usize = 64;

/// Fixed catalog of supported code editors in Auto detection priority order.
/// On macOS, only known `.app` bundle names inside `/Applications` (and `~/Applications`) are checked.
/// On Windows, known per-user / system install paths and absolute `PATH` entries are checked.
const EDITORS: &[EditorSpec] = &[
    EditorSpec {
        id: EditorPreference::Antigravity,
        name: "Antigravity",
        macos_bundles: &["Antigravity.app"],
        windows_rel_paths: &[
            r"Programs\Antigravity\Antigravity.exe",
            r"Programs\Antigravity\bin\antigravity.cmd",
            r"Antigravity\Antigravity.exe",
        ],
        windows_versioned_dirs: &[],
        windows_path_bins: &["antigravity.exe", "antigravity.cmd"],
    },
    EditorSpec {
        id: EditorPreference::Cursor,
        name: "Cursor",
        macos_bundles: &["Cursor.app"],
        windows_rel_paths: &[
            r"Programs\cursor\Cursor.exe",
            r"Programs\Cursor\Cursor.exe",
            r"Cursor\Cursor.exe",
        ],
        windows_versioned_dirs: &[],
        windows_path_bins: &["cursor.exe", "cursor.cmd"],
    },
    EditorSpec {
        id: EditorPreference::Zed,
        name: "Zed",
        macos_bundles: &["Zed.app"],
        windows_rel_paths: &[r"Programs\Zed\Zed.exe", r"Zed\Zed.exe"],
        windows_versioned_dirs: &[],
        windows_path_bins: &["zed.exe"],
    },
    EditorSpec {
        id: EditorPreference::Vscode,
        name: "Visual Studio Code",
        macos_bundles: &["Visual Studio Code.app"],
        windows_rel_paths: &[
            r"Programs\Microsoft VS Code\Code.exe",
            r"Microsoft VS Code\Code.exe",
        ],
        windows_versioned_dirs: &[],
        windows_path_bins: &["code.exe", "code.cmd"],
    },
    EditorSpec {
        id: EditorPreference::Intellij,
        name: "IntelliJ IDEA",
        macos_bundles: &[
            "IntelliJ IDEA.app",
            "IntelliJ IDEA Ultimate.app",
            "IntelliJ IDEA CE.app",
            "IntelliJ IDEA Community Edition.app",
        ],
        windows_rel_paths: &[
            r"Programs\IntelliJ IDEA Ultimate\bin\idea64.exe",
            r"Programs\IntelliJ IDEA Community Edition\bin\idea64.exe",
            r"Programs\IntelliJ IDEA\bin\idea64.exe",
            r"JetBrains\Toolbox\scripts\idea.cmd",
            r"JetBrains\Toolbox\scripts\idea.bat",
        ],
        windows_versioned_dirs: &[
            ("Programs", "IntelliJ IDEA", r"bin\idea64.exe"),
            ("JetBrains", "IntelliJ IDEA", r"bin\idea64.exe"),
        ],
        windows_path_bins: &["idea64.exe", "idea.cmd", "idea.bat"],
    },
];

#[cfg(target_os = "macos")]
fn macos_application_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/Applications")];
    if let Some(home) = crate::platform::home_dir() {
        dirs.push(home.join("Applications"));
    }
    dirs
}

#[cfg(any(target_os = "macos", test))]
fn find_bundle_in(bundles: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        for bundle in bundles {
            let candidate = dir.join(bundle);
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
fn windows_install_roots() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for env_key in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(value) = std::env::var_os(env_key).filter(|value| !value.is_empty()) {
            dirs.push(PathBuf::from(value));
        }
    }
    dirs
}

#[cfg(windows)]
fn windows_path_dirs() -> Vec<PathBuf> {
    let Some(path_env) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&path_env)
        .filter(|entry| entry.is_absolute())
        .collect()
}

#[cfg(any(windows, test))]
fn join_windows_rel(base: &Path, rel: &str) -> PathBuf {
    rel.split('\\')
        .filter(|part| !part.is_empty())
        .fold(base.to_path_buf(), |acc, part| acc.join(part))
}

#[cfg(any(windows, test))]
fn find_windows_editor_in(
    spec: &EditorSpec,
    install_roots: &[PathBuf],
    path_dirs: &[PathBuf],
) -> Option<PathBuf> {
    for root in install_roots {
        for rel in spec.windows_rel_paths {
            let candidate = join_windows_rel(root, rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        for (parent_rel, dir_prefix, exe_rel) in spec.windows_versioned_dirs {
            let parent = join_windows_rel(root, parent_rel);
            let Ok(entries) = std::fs::read_dir(&parent) else {
                continue;
            };
            let mut matched_dirs: Vec<(String, PathBuf)> = Vec::new();
            for entry in entries.take(MAX_VERSIONED_DIR_ENTRIES).flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if !file_type.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.len() >= dir_prefix.len()
                    && name[..dir_prefix.len()].eq_ignore_ascii_case(dir_prefix)
                {
                    matched_dirs.push((name, entry.path()));
                }
            }
            // Prefer the highest lexical version (e.g. `IntelliJ IDEA 2025.3` over `2024.2`).
            matched_dirs.sort_by(|left, right| right.0.cmp(&left.0));
            for (_, dir_path) in matched_dirs {
                let candidate = join_windows_rel(&dir_path, exe_rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    for dir in path_dirs {
        for bin in spec.windows_path_bins {
            let candidate = dir.join(bin);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn spec_for(preference: EditorPreference) -> Option<&'static EditorSpec> {
    EDITORS.iter().find(|spec| spec.id == preference)
}

pub fn detect_installed_editors() -> Vec<InstalledEditor> {
    #[cfg(target_os = "macos")]
    {
        detect_installed_editors_in(&macos_application_dirs())
    }
    #[cfg(target_os = "windows")]
    {
        detect_installed_windows_editors_in(&windows_install_roots(), &windows_path_dirs())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        EDITORS
            .iter()
            .map(|spec| InstalledEditor {
                id: spec.id,
                name: spec.name.to_string(),
                installed: false,
            })
            .collect()
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn detect_installed_editors_in(dirs: &[PathBuf]) -> Vec<InstalledEditor> {
    EDITORS
        .iter()
        .map(|spec| InstalledEditor {
            id: spec.id,
            name: spec.name.to_string(),
            installed: find_bundle_in(spec.macos_bundles, dirs).is_some(),
        })
        .collect()
}

#[cfg(any(windows, test))]
pub(crate) fn detect_installed_windows_editors_in(
    install_roots: &[PathBuf],
    path_dirs: &[PathBuf],
) -> Vec<InstalledEditor> {
    EDITORS
        .iter()
        .map(|spec| InstalledEditor {
            id: spec.id,
            name: spec.name.to_string(),
            installed: find_windows_editor_in(spec, install_roots, path_dirs).is_some(),
        })
        .collect()
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_editor_bundle_in(
    preference: EditorPreference,
    dirs: &[PathBuf],
) -> Result<PathBuf, AppError> {
    match preference {
        EditorPreference::Auto => {
            for spec in EDITORS {
                if let Some(bundle) = find_bundle_in(spec.macos_bundles, dirs) {
                    return Ok(bundle);
                }
            }
            Err(AppError::new(
                "No supported editor found in /Applications (Antigravity, Cursor, Zed, Visual Studio Code, IntelliJ IDEA).",
            ))
        }
        explicit => {
            let spec = spec_for(explicit)
                .ok_or_else(|| AppError::new("Selected editor is not supported."))?;
            find_bundle_in(spec.macos_bundles, dirs).ok_or_else(|| {
                AppError::new(format!(
                    "Selected editor ({}) is not installed in /Applications.",
                    spec.name
                ))
            })
        }
    }
}

#[cfg(any(windows, test))]
pub(crate) fn resolve_windows_editor_in(
    preference: EditorPreference,
    install_roots: &[PathBuf],
    path_dirs: &[PathBuf],
) -> Result<PathBuf, AppError> {
    match preference {
        EditorPreference::Auto => {
            for spec in EDITORS {
                if let Some(binary) = find_windows_editor_in(spec, install_roots, path_dirs) {
                    return Ok(binary);
                }
            }
            Err(AppError::new(
                "No supported editor found (Antigravity, Cursor, Zed, Visual Studio Code, IntelliJ IDEA).",
            ))
        }
        explicit => {
            let spec = spec_for(explicit)
                .ok_or_else(|| AppError::new("Selected editor is not supported."))?;
            find_windows_editor_in(spec, install_roots, path_dirs).ok_or_else(|| {
                AppError::new(format!("Selected editor ({}) is not installed.", spec.name))
            })
        }
    }
}

pub fn open_path_in_editor(path: &Path, preference: EditorPreference) -> Result<(), AppError> {
    #[cfg(target_os = "macos")]
    {
        if !Path::new("/usr/bin/open").is_file() {
            return Err(AppError::new("Editor integration is unavailable"));
        }
        let bundle = resolve_editor_bundle_in(preference, &macos_application_dirs())?;
        let status = Command::new("/usr/bin/open")
            .arg("-a")
            .arg(&bundle)
            .arg(path)
            .status()
            .map_err(|_| AppError::new("Could not open the path in the editor"))?;
        if !status.success() {
            return Err(AppError::new("Could not open the path in the editor"));
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let binary =
            resolve_windows_editor_in(preference, &windows_install_roots(), &windows_path_dirs())?;
        let is_batch = binary
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
        if is_batch {
            validate_windows_batch_path(path)?;
            // Invoke the `.cmd`/`.bat` directly via Rust's stdlib hardened batch handling
            // (resolving system `cmd.exe` and quoting safely) rather than spawning an ambient `cmd.exe /C`.
            let mut command = Command::new(&binary);
            crate::platform::configure_no_window_std(&mut command);
            command.arg(path);
            command
                .spawn()
                .map_err(|_| AppError::new("Could not open the path in the editor"))?;
        } else {
            let mut command = Command::new(&binary);
            command.arg(path);
            command
                .spawn()
                .map_err(|_| AppError::new("Could not open the path in the editor"))?;
        }
        Ok(())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = (path, preference);
        Err(AppError::new("Editor integration is unavailable"))
    }
}

#[cfg(any(windows, test))]
pub(crate) fn validate_windows_batch_path(path: &Path) -> Result<(), AppError> {
    let Some(text) = path.to_str() else {
        return Err(AppError::new("Path contains unsupported characters for editor launch"));
    };
    if text
        .chars()
        .any(|ch| matches!(ch, '\r' | '\n' | '\0' | '"' | '%' | '!' | '&' | '|' | '<' | '>' | '^'))
    {
        return Err(AppError::new(
            "Cannot open paths with shell metacharacters via a Windows batch shim; install the desktop editor executable.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn detect_installed_editors_checks_all_supported_bundles() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("Cursor.app")).unwrap();
        fs::create_dir_all(dir.path().join("Visual Studio Code.app")).unwrap();

        let detected = detect_installed_editors_in(&[dir.path().to_path_buf()]);
        assert_eq!(detected.len(), 5);
        assert_eq!(detected[0].id, EditorPreference::Antigravity);
        assert!(!detected[0].installed);
        assert_eq!(detected[1].id, EditorPreference::Cursor);
        assert!(detected[1].installed);
        assert_eq!(detected[2].id, EditorPreference::Zed);
        assert!(!detected[2].installed);
        assert_eq!(detected[3].id, EditorPreference::Vscode);
        assert!(detected[3].installed);
        assert_eq!(detected[4].id, EditorPreference::Intellij);
        assert!(!detected[4].installed);

        fs::create_dir_all(dir.path().join("IntelliJ IDEA CE.app")).unwrap();
        let with_intellij = detect_installed_editors_in(&[dir.path().to_path_buf()]);
        assert!(with_intellij[4].installed);
        assert_eq!(
            resolve_editor_bundle_in(EditorPreference::Intellij, &[dir.path().to_path_buf()])
                .unwrap(),
            dir.path().join("IntelliJ IDEA CE.app")
        );
    }

    #[test]
    fn auto_resolution_follows_priority_order_and_fails_cleanly_when_none_installed() {
        let primary = tempfile::TempDir::new().unwrap();
        let secondary = tempfile::TempDir::new().unwrap();
        let dirs = vec![primary.path().to_path_buf(), secondary.path().to_path_buf()];

        assert!(resolve_editor_bundle_in(EditorPreference::Auto, &dirs).is_err());

        fs::create_dir_all(secondary.path().join("Zed.app")).unwrap();
        assert_eq!(
            resolve_editor_bundle_in(EditorPreference::Auto, &dirs).unwrap(),
            secondary.path().join("Zed.app")
        );

        fs::create_dir_all(primary.path().join("Antigravity.app")).unwrap();
        assert_eq!(
            resolve_editor_bundle_in(EditorPreference::Auto, &dirs).unwrap(),
            primary.path().join("Antigravity.app")
        );

        assert_eq!(
            resolve_editor_bundle_in(EditorPreference::Zed, &dirs).unwrap(),
            secondary.path().join("Zed.app")
        );
        assert!(resolve_editor_bundle_in(EditorPreference::Cursor, &dirs).is_err());
    }

    #[test]
    fn windows_editor_detection_checks_install_roots_and_path_priority() {
        let local_app_data = tempfile::TempDir::new().unwrap();
        let path_dir = tempfile::TempDir::new().unwrap();
        let vscode = local_app_data
            .path()
            .join("Programs")
            .join("Microsoft VS Code")
            .join("Code.exe");
        fs::create_dir_all(vscode.parent().unwrap()).unwrap();
        fs::write(&vscode, b"").unwrap();

        let cursor_cmd = path_dir.path().join("cursor.cmd");
        fs::write(&cursor_cmd, b"").unwrap();

        let roots = vec![local_app_data.path().to_path_buf()];
        let paths = vec![path_dir.path().to_path_buf()];

        let detected = detect_installed_windows_editors_in(&roots, &paths);
        assert!(!detected[0].installed);
        assert!(detected[1].installed);
        assert!(!detected[2].installed);
        assert!(detected[3].installed);

        // Cursor has higher Auto priority than VS Code.
        assert_eq!(
            resolve_windows_editor_in(EditorPreference::Auto, &roots, &paths).unwrap(),
            cursor_cmd
        );
        assert_eq!(
            resolve_windows_editor_in(EditorPreference::Vscode, &roots, &paths).unwrap(),
            vscode
        );
        assert!(resolve_windows_editor_in(EditorPreference::Zed, &roots, &paths).is_err());
        assert!(resolve_windows_editor_in(EditorPreference::Intellij, &roots, &paths).is_err());

        // Versioned JetBrains install folders prefer the newest lexical version.
        let idea_old = local_app_data
            .path()
            .join("JetBrains")
            .join("IntelliJ IDEA 2024.2")
            .join("bin")
            .join("idea64.exe");
        let idea_new = local_app_data
            .path()
            .join("JetBrains")
            .join("IntelliJ IDEA 2025.3")
            .join("bin")
            .join("idea64.exe");
        fs::create_dir_all(idea_old.parent().unwrap()).unwrap();
        fs::create_dir_all(idea_new.parent().unwrap()).unwrap();
        fs::write(&idea_old, b"").unwrap();
        fs::write(&idea_new, b"").unwrap();
        assert_eq!(
            resolve_windows_editor_in(EditorPreference::Intellij, &roots, &paths).unwrap(),
            idea_new
        );
        let with_idea = detect_installed_windows_editors_in(&roots, &paths);
        assert!(with_idea[4].installed);

        // JetBrains Toolbox script fallback works when no full install folder exists.
        let toolbox_root = tempfile::TempDir::new().unwrap();
        let idea_cmd = toolbox_root
            .path()
            .join("JetBrains")
            .join("Toolbox")
            .join("scripts")
            .join("idea.cmd");
        fs::create_dir_all(idea_cmd.parent().unwrap()).unwrap();
        fs::write(&idea_cmd, b"").unwrap();
        assert_eq!(
            resolve_windows_editor_in(
                EditorPreference::Auto,
                &[toolbox_root.path().to_path_buf()],
                &[]
            )
            .unwrap(),
            idea_cmd
        );
    }

    #[test]
    fn windows_batch_path_validation_rejects_shell_metacharacters() {
        assert!(validate_windows_batch_path(Path::new(r"C:\Users\Example\My Projects\repo")).is_ok());
        for unsafe_path in [
            r"C:\Users\Example\R&D\repo",
            r"C:\Users\Example\%TEMP%\repo",
            r"C:\Users\Example\a|b\repo",
            r"C:\Users\Example\a^b\repo",
            "C:\\Users\\Example\\line\nbreak",
        ] {
            assert!(
                validate_windows_batch_path(Path::new(unsafe_path)).is_err(),
                "expected batch validation to reject {unsafe_path}"
            );
        }
    }
}
