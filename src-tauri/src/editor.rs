use std::path::{Path, PathBuf};
use std::process::Command;

use crate::contracts::{EditorPreference, InstalledEditor};
use crate::error::AppError;

struct EditorSpec {
    id: EditorPreference,
    name: &'static str,
    bundle: &'static str,
}

/// Fixed catalog of supported macOS code editors in Auto detection priority order.
/// Only known `.app` bundle names inside `/Applications` (and `~/Applications`) are checked.
const EDITORS: &[EditorSpec] = &[
    EditorSpec {
        id: EditorPreference::Antigravity,
        name: "Antigravity",
        bundle: "Antigravity.app",
    },
    EditorSpec {
        id: EditorPreference::Cursor,
        name: "Cursor",
        bundle: "Cursor.app",
    },
    EditorSpec {
        id: EditorPreference::Zed,
        name: "Zed",
        bundle: "Zed.app",
    },
    EditorSpec {
        id: EditorPreference::Vscode,
        name: "Visual Studio Code",
        bundle: "Visual Studio Code.app",
    },
];

fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(home).join("Applications"));
    }
    dirs
}

fn find_bundle_in(bundle: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let candidate = dir.join(bundle);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn spec_for(preference: EditorPreference) -> Option<&'static EditorSpec> {
    EDITORS.iter().find(|spec| spec.id == preference)
}

pub fn detect_installed_editors() -> Vec<InstalledEditor> {
    detect_installed_editors_in(&application_dirs())
}

pub(crate) fn detect_installed_editors_in(dirs: &[PathBuf]) -> Vec<InstalledEditor> {
    EDITORS
        .iter()
        .map(|spec| InstalledEditor {
            id: spec.id,
            name: spec.name.to_string(),
            installed: find_bundle_in(spec.bundle, dirs).is_some(),
        })
        .collect()
}

pub(crate) fn resolve_editor_bundle_in(
    preference: EditorPreference,
    dirs: &[PathBuf],
) -> Result<PathBuf, AppError> {
    match preference {
        EditorPreference::Auto => {
            for spec in EDITORS {
                if let Some(bundle) = find_bundle_in(spec.bundle, dirs) {
                    return Ok(bundle);
                }
            }
            Err(AppError::new(
                "No supported editor found in /Applications (Antigravity, Cursor, Zed, Visual Studio Code).",
            ))
        }
        explicit => {
            let spec = spec_for(explicit)
                .ok_or_else(|| AppError::new("Selected editor is not supported."))?;
            find_bundle_in(spec.bundle, dirs).ok_or_else(|| {
                AppError::new(format!(
                    "Selected editor ({}) is not installed in /Applications.",
                    spec.name
                ))
            })
        }
    }
}

pub fn open_path_in_editor(path: &Path, preference: EditorPreference) -> Result<(), AppError> {
    if !Path::new("/usr/bin/open").is_file() {
        return Err(AppError::new("Editor integration is unavailable"));
    }
    let bundle = resolve_editor_bundle_in(preference, &application_dirs())?;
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
        assert_eq!(detected.len(), 4);
        assert_eq!(detected[0].id, EditorPreference::Antigravity);
        assert!(!detected[0].installed);
        assert_eq!(detected[1].id, EditorPreference::Cursor);
        assert!(detected[1].installed);
        assert_eq!(detected[2].id, EditorPreference::Zed);
        assert!(!detected[2].installed);
        assert_eq!(detected[3].id, EditorPreference::Vscode);
        assert!(detected[3].installed);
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
}
