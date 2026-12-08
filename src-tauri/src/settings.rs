use std::collections::HashSet;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use crate::contracts::Settings;
use crate::fs_util::{read_bounded_utf8, write_atomic, BoundedRead};
use crate::git;
use crate::metadata;

const SETTINGS_FILE: &str = "settings.json";
const MAX_SETTINGS_BYTES: u64 = 256 * 1024;
const MAX_PINNED_REPOS: usize = 100;
pub const MAX_RECENT_ROOTS: usize = 5;

const DEFAULT_WARNING: &str = "Stored settings are unreadable; defaults were used";
const INVALID_ROOT_WARNING: &str = "Stored workspace root is invalid; it was cleared";
const INVALID_RECENT_ROOTS_WARNING: &str =
    "Stored recent workspace roots were sanitized; invalid or duplicate entries were removed";
const INVALID_EXCLUSIONS_WARNING: &str =
    "Stored excluded folders were sanitized; invalid or duplicate entries were removed";
const INVALID_PINS_WARNING: &str =
    "Stored pinned repositories were sanitized; invalid or duplicate entries were removed";
const INVALID_GROUPS_WARNING: &str =
    "Stored repository groups were sanitized; invalid or duplicate entries were removed";
const PIN_LIMIT: &str = "Too many pinned repositories";
const PIN_INVALID: &str = "Pinned repository ids are invalid";

/// Inserts `root` at the front of the MRU list, removes duplicates, and caps the list at
/// `MAX_RECENT_ROOTS`.
pub fn record_recent_root(recent_roots: &mut Vec<String>, root: &str) {
    recent_roots.retain(|existing| existing != root);
    recent_roots.insert(0, root.to_string());
    recent_roots.truncate(MAX_RECENT_ROOTS);
}

pub(crate) fn sanitize_recent_roots(values: &[String]) -> (Vec<String>, bool) {
    let mut roots = Vec::with_capacity(values.len().min(MAX_RECENT_ROOTS));
    let mut seen = HashSet::new();
    for value in values {
        if roots.len() >= MAX_RECENT_ROOTS {
            break;
        }
        let Some(valid) = validate_stored_root(value) else {
            continue;
        };
        if seen.insert(valid.clone()) {
            roots.push(valid);
        }
    }
    let changed = roots.as_slice() != values;
    (roots, changed)
}

/// Validates a settings pin list. Pins are stable repository ids (20 lowercase hex characters),
/// deduplicated in first-seen order before the limit is applied.
pub fn validate_pinned_repos(values: &[String]) -> Result<Vec<String>, &'static str> {
    let mut pins = Vec::with_capacity(values.len().min(MAX_PINNED_REPOS));
    let mut seen = HashSet::new();
    for value in values {
        if !git::is_repository_id(value) {
            return Err(PIN_INVALID);
        }
        if seen.insert(value.as_str()) {
            if pins.len() >= MAX_PINNED_REPOS {
                return Err(PIN_LIMIT);
            }
            pins.push(value.clone());
        }
    }
    Ok(pins)
}

pub(crate) fn sanitize_pinned_repos(values: &[String]) -> (Vec<String>, bool) {
    let mut pins = Vec::with_capacity(values.len().min(MAX_PINNED_REPOS));
    let mut seen = HashSet::new();
    for value in values {
        if !git::is_repository_id(value) || pins.len() >= MAX_PINNED_REPOS {
            continue;
        }
        if seen.insert(value.as_str()) {
            pins.push(value.clone());
        }
    }
    let changed = pins.as_slice() != values;
    (pins, changed)
}

pub struct SettingsStore {
    directory: PathBuf,
    file: PathBuf,
}

impl SettingsStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        let file = directory.join(SETTINGS_FILE);
        Self { directory, file }
    }

    /// A missing settings file is a normal first run and selects the conventional projects folder
    /// when it exists. A present file is authoritative even when it explicitly clears the root.
    pub fn load(&self) -> (Settings, Vec<String>) {
        let mut warnings = Vec::new();
        let text = match read_bounded_utf8(&self.file, MAX_SETTINGS_BYTES) {
            BoundedRead::Missing => return (first_run_defaults(), warnings),
            BoundedRead::Text(text) => text,
            BoundedRead::NotRegular | BoundedRead::TooLarge | BoundedRead::Unreadable => {
                warnings.push(DEFAULT_WARNING.to_string());
                return (Settings::default(), warnings);
            }
        };
        let mut raw = match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) => value,
            Err(_) => {
                warnings.push(DEFAULT_WARNING.to_string());
                return (Settings::default(), warnings);
            }
        };
        let malformed_groups = crate::groups::sanitize_raw_repo_groups(&mut raw);
        let mut settings = match serde_json::from_value::<Settings>(raw) {
            Ok(settings) => settings,
            Err(_) => {
                warnings.push(DEFAULT_WARNING.to_string());
                return (Settings::default(), warnings);
            }
        };

        if let Some(root) = settings.root.as_deref() {
            match validate_stored_root(root) {
                Some(valid) => settings.root = Some(valid),
                None => {
                    settings.root = None;
                    warnings.push(INVALID_ROOT_WARNING.to_string());
                }
            }
        }
        let (recent_roots, recent_changed) = sanitize_recent_roots(&settings.recent_roots);
        if recent_changed {
            settings.recent_roots = recent_roots;
            warnings.push(INVALID_RECENT_ROOTS_WARNING.to_string());
        }
        if let Some(root) = settings.root.clone() {
            if !settings.recent_roots.iter().any(|existing| existing == &root) {
                record_recent_root(&mut settings.recent_roots, &root);
            }
        }
        let (excluded, exclusions_changed) =
            metadata::sanitize_excluded_folders(&settings.excluded_folders);
        if exclusions_changed {
            settings.excluded_folders = excluded;
            warnings.push(INVALID_EXCLUSIONS_WARNING.to_string());
        }
        let (pins, pins_changed) = sanitize_pinned_repos(&settings.pinned_repos);
        if pins_changed {
            settings.pinned_repos = pins;
            warnings.push(INVALID_PINS_WARNING.to_string());
        }
        let (groups, groups_changed) = crate::groups::sanitize_repo_groups(&settings.repo_groups);
        settings.repo_groups = groups;
        if malformed_groups || groups_changed {
            warnings.push(INVALID_GROUPS_WARNING.to_string());
        }
        (settings, warnings)
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        let mut payload = serde_json::to_string(settings).map_err(io::Error::other)?;
        payload.push('\n');
        if payload.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "settings exceed the stored size limit",
            ));
        }
        write_atomic(&self.directory, &self.file, payload.as_bytes())
    }
}

fn first_run_defaults() -> Settings {
    let mut settings = Settings::default();
    let home = crate::platform::home_dir();
    settings.root = default_root_from(home.as_deref().map(Path::as_os_str));
    if let Some(root) = settings.root.clone() {
        record_recent_root(&mut settings.recent_roots, &root);
    }
    settings
}

/// The conventional `~/Projects` folder is only a first-run default; an explicit stored root,
/// including an explicitly empty one, always wins over it.
fn default_root_from(home: Option<&OsStr>) -> Option<String> {
    let home = home.filter(|value| !value.is_empty())?;
    let candidate = PathBuf::from(home).join("Projects");
    if !candidate.is_dir() {
        return None;
    }
    crate::platform::canonicalize_path(&candidate)
        .ok()
        .filter(|path| path.is_dir())
        .and_then(|path| path.to_str().map(ToString::to_string))
}

fn validate_stored_root(root: &str) -> Option<String> {
    if root.is_empty()
        || root.len() > 4_096
        || root.contains('\0')
        || !Path::new(root).is_absolute()
    {
        return None;
    }
    let canonical = crate::platform::canonicalize_path(Path::new(root)).ok()?;
    if !canonical.is_dir() {
        return None;
    }
    canonical.to_str().map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_root_uses_existing_home_projects() {
        let home = tempfile::TempDir::new().unwrap();
        let projects = home.path().join("Projects");
        std::fs::create_dir_all(&projects).unwrap();
        let expected = crate::platform::canonicalize_path(projects).unwrap();
        assert_eq!(
            default_root_from(Some(home.path().as_os_str())),
            Some(expected.to_string_lossy().into_owned())
        );
    }

    #[test]
    fn first_run_root_is_none_when_home_projects_is_missing() {
        let home = tempfile::TempDir::new().unwrap();
        assert_eq!(default_root_from(Some(home.path().as_os_str())), None);
    }

    #[test]
    fn first_run_root_is_none_when_home_is_unset_or_empty() {
        assert_eq!(default_root_from(None), None);
        assert_eq!(default_root_from(Some(OsStr::new(""))), None);
    }
}
