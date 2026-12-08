use std::collections::HashSet;
use std::path::Path;

use crate::contracts::RepoGroup;

pub const MAX_REPO_GROUPS: usize = 50;
pub const MAX_REPOS_PER_GROUP: usize = 100;
pub const MAX_GROUP_ID_LEN: usize = 64;
pub const MAX_GROUP_NAME_CHARS: usize = 80;
pub const MAX_GROUP_NOTE_CHARS: usize = 240;
pub const MAX_GROUP_REFERENCE_CHARS: usize = 128;
const MAX_GROUP_ROOT_LEN: usize = 4_096;
const MAX_GROUP_REPO_PATH_LEN: usize = 4_096;

const GROUP_LIMIT: &str = "Too many repository groups";
const GROUP_ID_INVALID: &str = "Repository group ids are invalid";
const GROUP_ID_DUPLICATE: &str = "Repository group ids must be unique within a workspace";
const GROUP_NAME_INVALID: &str = "Repository group names are invalid";
const GROUP_NAME_DUPLICATE: &str = "Repository group names must be unique within a workspace";
const GROUP_NOTE_INVALID: &str = "Repository group notes are invalid";
const GROUP_ROOT_INVALID: &str = "Repository group roots must be absolute paths";
const GROUP_ROOT_MISSING: &str = "Repository group folder not found";
const GROUP_ROOT_NOT_FOLDER: &str = "Repository group path is not a folder";
const GROUP_ROOT_UTF8: &str = "Repository group path is not valid UTF-8";
const GROUP_REPO_INVALID: &str =
    "Repository group paths must be relative paths without empty, '.' or '..' components";
const GROUP_REPO_LIMIT: &str = "Too many repositories in a repository group";

/// Validates a user-supplied group reference from the CLI, MCP, or query layer. The raw value
/// must be at most `MAX_GROUP_REFERENCE_CHARS` scalar values with no control characters,
/// including at the edges; it is then trimmed and must not be blank.
pub fn parse_group_reference(raw: &str) -> Option<&str> {
    if raw.chars().count() > MAX_GROUP_REFERENCE_CHARS || raw.chars().any(char::is_control) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Normalizes a group root to a full native platform path: `\` separators plus a drive or UNC
/// prefix on Windows, `/` elsewhere. Trailing separators are trimmed without removing a
/// filesystem root; a trailing space is a component character and is preserved. Windows
/// verbatim paths keep `\\?\` only while a long component still needs it; they are never
/// rewritten to the broken `//?/` spelling.
pub fn normalize_group_root(root: &str) -> String {
    normalize_root_for_platform(root, cfg!(windows))
        .unwrap_or_else(|| fallback_normalize_group_root(root))
}

fn fallback_normalize_group_root(root: &str) -> String {
    let trimmed = crate::platform::strip_windows_verbatim_str(root.trim());
    trim_trailing_slash(trimmed.replace('\\', "/"))
}

fn trim_trailing_slash(mut value: String) -> String {
    while value.len() > 1 && value.ends_with('/') && !is_windows_drive_root(&value) {
        value.pop();
    }
    value
}

fn is_windows_drive_root(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

fn root_key(root: &str, windows: bool) -> String {
    let normalized = normalize_root_for_platform(root, windows)
        .unwrap_or_else(|| fallback_normalize_group_root(root));
    if windows {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

fn normalize_root_for_platform(root: &str, windows: bool) -> Option<String> {
    // Trailing whitespace is a legal component character on Unix and inside Windows verbatim
    // paths, so the raw spelling is used as-is. Only trailing separators are normalized away.
    if root.is_empty()
        || root.len() > MAX_GROUP_ROOT_LEN
        || root.chars().any(char::is_control)
    {
        return None;
    }
    if windows {
        let normalized = normalize_windows_absolute_root(root)?;
        Some(crate::platform::strip_windows_verbatim_str(&normalized))
    } else {
        let mut value = root.to_string();
        while value.len() > 1 && value.ends_with('/') {
            value.pop();
        }
        if !value.starts_with('/') || has_ambiguous_components(&value) {
            return None;
        }
        Some(value)
    }
}

/// Accepts native Windows roots and rejects device namespaces. Standard drive and UNC paths
/// accept both separators; verbatim paths use `\` only and keep `\\?\` for long routes.
fn normalize_windows_absolute_root(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && is_windows_separator(bytes[0]) && is_windows_separator(bytes[1]) {
        if bytes.len() >= 4 && bytes[2] == b'?' && bytes[3] == b'\\' {
            if bytes[0] != b'\\' || bytes[1] != b'\\' {
                return None;
            }
            return normalize_windows_verbatim_root(&raw[4..]);
        }
        // `\\?\` variants with forward separators and `\\.\` device namespaces are not roots.
        if bytes.len() >= 3 && (bytes[2] == b'?' || bytes[2] == b'.') {
            return None;
        }
        return normalize_windows_unc_root(&raw[2..], false);
    }
    normalize_windows_drive_root(raw, false)
}

fn normalize_windows_verbatim_root(rest: &str) -> Option<String> {
    if let Some(unc) = strip_ascii_prefix_case_insensitive(rest, "UNC\\") {
        return normalize_windows_unc_root(unc, true);
    }
    normalize_windows_drive_root(rest, true)
}

fn normalize_windows_drive_root(raw: &str, verbatim: bool) -> Option<String> {
    let bytes = raw.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !is_windows_separator(bytes[2])
        || (verbatim && bytes[2] != b'\\')
    {
        return None;
    }
    let components = normalize_windows_components(&raw[3..], verbatim)?;
    let mut value = String::new();
    if verbatim {
        value.push_str(r"\\?\");
    }
    value.push(bytes[0] as char);
    value.push_str(":\\");
    value.push_str(&components.join("\\"));
    Some(value)
}

fn normalize_windows_unc_root(raw: &str, verbatim: bool) -> Option<String> {
    let mut components = normalize_windows_components(raw, verbatim)?;
    if components.len() < 2 {
        return None;
    }
    let server = components.remove(0);
    let share = components.remove(0);
    let mut value = String::new();
    if verbatim {
        value.push_str(r"\\?\UNC\");
    } else {
        value.push_str(r"\\");
    }
    value.push_str(&server);
    value.push('\\');
    value.push_str(&share);
    if !components.is_empty() {
        value.push('\\');
        value.push_str(&components.join("\\"));
    }
    Some(value)
}

fn normalize_windows_components(raw: &str, verbatim: bool) -> Option<Vec<String>> {
    if raw.is_empty() {
        return Some(Vec::new());
    }
    if verbatim && raw.contains('/') {
        return None;
    }
    let path = raw
        .trim_end_matches(|character: char| character == '\\' || (!verbatim && character == '/'));
    if path.is_empty() {
        return Some(Vec::new());
    }
    let mut components = Vec::new();
    for component in
        path.split(|character: char| character == '\\' || (!verbatim && character == '/'))
    {
        if component.is_empty() || component == "." || component == ".." {
            return None;
        }
        if !verbatim && ambiguous_windows_component(component) {
            return None;
        }
        components.push(component.to_string());
    }
    Some(components)
}

fn strip_ascii_prefix_case_insensitive<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    if value.len() >= prefix.len()
        && value.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        Some(&value[prefix.len()..])
    } else {
        None
    }
}

fn is_windows_separator(byte: u8) -> bool {
    byte == b'\\' || byte == b'/'
}

/// Groups configured for exactly this workspace root. Comparison is case-insensitive on
/// Windows only, matching the platform's path semantics.
pub fn groups_for_root<'a>(groups: &'a [RepoGroup], root: &str) -> Vec<&'a RepoGroup> {
    groups_for_root_for_platform(groups, root, cfg!(windows))
}

fn groups_for_root_for_platform<'a>(
    groups: &'a [RepoGroup],
    root: &str,
    windows: bool,
) -> Vec<&'a RepoGroup> {
    let target = root_key(root, windows);
    groups
        .iter()
        .filter(|group| root_key(&group.root, windows) == target)
        .collect()
}

/// Resolves a group inside one workspace root by stable id first, then by case-insensitive
/// display name. Ambiguous names resolve to `None`.
pub fn resolve_group<'a>(
    groups: &'a [RepoGroup],
    root: &str,
    query: &str,
) -> Option<&'a RepoGroup> {
    resolve_group_for_platform(groups, root, query, cfg!(windows))
}

fn resolve_group_for_platform<'a>(
    groups: &'a [RepoGroup],
    root: &str,
    query: &str,
    windows: bool,
) -> Option<&'a RepoGroup> {
    let scoped = groups_for_root_for_platform(groups, root, windows);
    if let Some(group) = scoped.iter().find(|group| group.id == query) {
        return Some(*group);
    }
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    let mut matches = scoped
        .into_iter()
        .filter(|group| group.name.trim().to_lowercase() == needle);
    let first = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(first)
}

/// Stable group ids: lowercase ASCII letters and digits first, then lowercase letters, digits,
/// `-` or `_`, at most 64 characters.
pub fn is_valid_group_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_GROUP_ID_LEN
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-' || *byte == b'_'
        })
        && !bytes[0].is_ascii_uppercase()
}

fn normalize_group_name(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_GROUP_NAME_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Trims a note, collapses tabs/newlines and runs of whitespace to one space, and rejects other
/// control characters. An empty result is absent.
fn normalize_group_note(value: Option<&str>) -> Result<Option<String>, ()> {
    let Some(raw) = value else {
        return Ok(None);
    };
    if raw
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
    {
        return Err(());
    }
    let mut note = String::new();
    let mut pending_space = false;
    for character in raw.chars() {
        if character.is_whitespace() {
            pending_space = !note.is_empty();
        } else {
            if pending_space {
                note.push(' ');
                pending_space = false;
            }
            note.push(character);
        }
    }
    if note.is_empty() {
        return Ok(None);
    }
    if note.chars().count() > MAX_GROUP_NOTE_CHARS {
        return Err(());
    }
    Ok(Some(note))
}

fn sanitize_stored_root_for_platform(root: &str, windows: bool) -> Option<String> {
    let normalized = normalize_root_for_platform(root, windows)?;
    if root_is_definitely_not_directory(Path::new(&normalized)) {
        return None;
    }
    let Ok(canonical) = crate::platform::canonicalize_path(Path::new(&normalized)) else {
        // Unavailable but structurally valid absolute roots survive so the group returns when
        // its volume mounts again.
        return Some(normalized);
    };
    match std::fs::metadata(&canonical) {
        Ok(metadata) if !metadata.is_dir() => None,
        Ok(_) => {
            let text = canonical.to_str()?;
            normalize_root_for_platform(text, windows)
        }
        Err(_) => Some(normalized),
    }
}

/// Distinguishes a missing or inaccessible path from one whose existing component is a file.
fn root_is_definitely_not_directory(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(metadata) => !metadata.is_dir(),
        Err(_) => path.ancestors().skip(1).any(|ancestor| {
            !ancestor.as_os_str().is_empty()
                && std::fs::metadata(ancestor)
                    .map(|metadata| !metadata.is_dir())
                    .unwrap_or(false)
        }),
    }
}

fn canonicalize_group_root(root: &str) -> Result<String, &'static str> {
    canonicalize_group_root_for_platform(root, cfg!(windows))
}

fn canonicalize_group_root_for_platform(
    root: &str,
    windows: bool,
) -> Result<String, &'static str> {
    if root.trim().is_empty() {
        return Err("A folder path is required");
    }
    // The exact spelling wins whenever it is already a structurally valid absolute path: a
    // trailing space may name a real directory, so trimming it would bind a different sibling.
    // Leading whitespace remains a convenience for pasted paths, but trailing whitespace is
    // never trimmed: on Windows that would silently rebind a malformed standard spelling.
    let normalized = match normalize_root_for_platform(root, windows) {
        Some(normalized) => normalized,
        None => {
            let trimmed = root.trim_start();
            if trimmed == root {
                return Err(GROUP_ROOT_INVALID);
            }
            normalize_root_for_platform(trimmed, windows).ok_or(GROUP_ROOT_INVALID)?
        }
    };
    let canonical = crate::platform::canonicalize_path(Path::new(&normalized))
        .map_err(|_| GROUP_ROOT_MISSING)?;
    let metadata = std::fs::metadata(&canonical).map_err(|_| GROUP_ROOT_MISSING)?;
    if !metadata.is_dir() {
        return Err(GROUP_ROOT_NOT_FOLDER);
    }
    let text = canonical.to_str().ok_or(GROUP_ROOT_UTF8)?;
    normalize_root_for_platform(text, windows).ok_or(GROUP_ROOT_INVALID)
}

fn has_ambiguous_components(path: &str) -> bool {
    let rest = path.trim_start_matches('/');
    if rest.is_empty() {
        return false;
    }
    rest.split('/')
        .any(|component| component.is_empty() || component == "." || component == "..")
}

fn ambiguous_windows_component(component: &str) -> bool {
    if component.ends_with('.')
        || component.ends_with(' ')
        || component.chars().any(|character| {
            character.is_control() || matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
    {
        return true;
    }
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0')
}

fn normalize_repo_path(value: &str, windows: bool) -> Option<String> {
    if value.is_empty()
        || value.trim().is_empty()
        || value.len() > MAX_GROUP_REPO_PATH_LEN
        || value.chars().any(char::is_control)
    {
        return None;
    }
    let normalized = value.replace('\\', "/");
    if normalized.starts_with('/') || is_windows_absolute_path(&normalized) {
        return None;
    }
    let mut components = Vec::new();
    for component in normalized.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || (windows && ambiguous_windows_component(component))
        {
            return None;
        }
        components.push(component);
    }
    Some(components.join("/"))
}

fn is_windows_absolute_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || value.starts_with("//")
}

fn repo_key(value: &str, windows: bool) -> String {
    if windows {
        value.to_lowercase()
    } else {
        value.to_string()
    }
}

fn validate_group_repos(values: &[String], windows: bool) -> Result<Vec<String>, &'static str> {
    let mut repos = Vec::with_capacity(values.len().min(MAX_REPOS_PER_GROUP));
    let mut seen = HashSet::new();
    for value in values {
        let path = normalize_repo_path(value, windows).ok_or(GROUP_REPO_INVALID)?;
        if seen.insert(repo_key(&path, windows)) {
            if repos.len() >= MAX_REPOS_PER_GROUP {
                return Err(GROUP_REPO_LIMIT);
            }
            repos.push(path);
        }
    }
    Ok(repos)
}

fn sanitize_group_repos(values: &[String], windows: bool) -> (Vec<String>, bool) {
    let mut repos = Vec::with_capacity(values.len().min(MAX_REPOS_PER_GROUP));
    let mut seen = HashSet::new();
    for value in values {
        if repos.len() >= MAX_REPOS_PER_GROUP {
            break;
        }
        let Some(path) = normalize_repo_path(value, windows) else {
            continue;
        };
        if seen.insert(repo_key(&path, windows)) {
            repos.push(path);
        }
    }
    let changed = repos.as_slice() != values;
    (repos, changed)
}

/// Strictly validates a complete group list supplied by a settings patch. Every root must
/// canonicalize to an existing local directory; duplicate ids and case-insensitive names are
/// rejected within the same canonical root. Multiple groups may share a root.
pub fn validate_repo_groups(values: &[RepoGroup]) -> Result<Vec<RepoGroup>, &'static str> {
    validate_repo_groups_preserving_roots(values, &[])
}

/// Like `validate_repo_groups`, but allows an already-stored unavailable root from `existing` to
/// survive an edit affecting another workspace root (matching `pinned_repos` durability). Any
/// newly added or changed root must still exist and canonicalize to a directory, and an existing
/// root that resolves to a non-directory is still rejected.
pub fn validate_repo_groups_preserving_roots(
    values: &[RepoGroup],
    existing: &[RepoGroup],
) -> Result<Vec<RepoGroup>, &'static str> {
    validate_repo_groups_preserving_roots_for_platform(values, existing, cfg!(windows))
}

#[cfg(test)]
fn validate_repo_groups_for_platform(
    values: &[RepoGroup],
    windows: bool,
) -> Result<Vec<RepoGroup>, &'static str> {
    validate_repo_groups_preserving_roots_for_platform(values, &[], windows)
}

fn validate_repo_groups_preserving_roots_for_platform(
    values: &[RepoGroup],
    existing: &[RepoGroup],
    windows: bool,
) -> Result<Vec<RepoGroup>, &'static str> {
    if values.len() > MAX_REPO_GROUPS {
        return Err(GROUP_LIMIT);
    }
    let existing_roots: HashSet<String> = existing
        .iter()
        .map(|group| root_key(&group.root, windows))
        .collect();
    let mut groups = Vec::with_capacity(values.len());
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for group in values {
        if !is_valid_group_id(&group.id) {
            return Err(GROUP_ID_INVALID);
        }
        let name = normalize_group_name(&group.name).ok_or(GROUP_NAME_INVALID)?;
        let root = match canonicalize_group_root(&group.root) {
            Ok(canonical) => canonical,
            Err(GROUP_ROOT_MISSING) => {
                let normalized =
                    normalize_root_for_platform(&group.root, windows).ok_or(GROUP_ROOT_INVALID)?;
                if root_is_definitely_not_directory(Path::new(&normalized)) {
                    return Err(GROUP_ROOT_NOT_FOLDER);
                }
                if existing_roots.contains(&root_key(&normalized, windows)) {
                    normalized
                } else {
                    return Err(GROUP_ROOT_MISSING);
                }
            }
            Err(error) => return Err(error),
        };
        let note = normalize_group_note(group.note.as_deref()).map_err(|_| GROUP_NOTE_INVALID)?;
        let repos = validate_group_repos(&group.repos, windows)?;
        let scoped_root = root_key(&root, windows);
        let id_key = (scoped_root.clone(), group.id.clone());
        let name_key = (scoped_root, name.to_lowercase());
        if ids.contains(&id_key) {
            return Err(GROUP_ID_DUPLICATE);
        }
        if names.contains(&name_key) {
            return Err(GROUP_NAME_DUPLICATE);
        }
        ids.insert(id_key);
        names.insert(name_key);
        groups.push(RepoGroup {
            id: group.id.clone(),
            name,
            root,
            repos,
            note,
        });
    }
    Ok(groups)
}

/// Drops malformed, duplicate, or excess stored groups while preserving every valid group.
/// Existing directory roots are canonicalized to the same full native identity as the active
/// workspace root, including symlink aliases; roots that resolve to a file are removed.
/// Unavailable but structurally valid absolute roots are kept so a group can return when its
/// volume mounts again.
pub fn sanitize_repo_groups(values: &[RepoGroup]) -> (Vec<RepoGroup>, bool) {
    sanitize_repo_groups_for_platform(values, cfg!(windows))
}

fn sanitize_repo_groups_for_platform(
    values: &[RepoGroup],
    windows: bool,
) -> (Vec<RepoGroup>, bool) {
    let mut groups = Vec::with_capacity(values.len().min(MAX_REPO_GROUPS));
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for group in values {
        if groups.len() >= MAX_REPO_GROUPS {
            break;
        }
        if !is_valid_group_id(&group.id) {
            continue;
        }
        let Some(name) = normalize_group_name(&group.name) else {
            continue;
        };
        let Some(root) = sanitize_stored_root_for_platform(&group.root, windows) else {
            continue;
        };
        let scoped_root = root_key(&root, windows);
        let id_key = (scoped_root.clone(), group.id.clone());
        let name_key = (scoped_root, name.to_lowercase());
        if ids.contains(&id_key) || names.contains(&name_key) {
            continue;
        }
        ids.insert(id_key);
        names.insert(name_key);
        let note = normalize_group_note(group.note.as_deref()).ok().flatten();
        let (repos, _) = sanitize_group_repos(&group.repos, windows);
        groups.push(RepoGroup {
            id: group.id.clone(),
            name,
            root,
            repos,
            note,
        });
    }
    let changed = groups.as_slice() != values;
    (groups, changed)
}

/// Repairs a raw settings JSON value before strict `Settings` deserialization: entries whose
/// JSON shape or field types do not match `RepoGroup` are removed instead of resetting the whole
/// settings file. Returns true when the raw value changed.
pub fn sanitize_raw_repo_groups(value: &mut serde_json::Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let Some(raw) = object.get("repoGroups") else {
        return false;
    };
    if !raw.is_array() {
        if let Some(object) = value.as_object_mut() {
            object.remove("repoGroups");
        }
        return true;
    }
    let Some(items) = value
        .as_object_mut()
        .and_then(|object| object.get_mut("repoGroups"))
        .and_then(serde_json::Value::as_array_mut)
    else {
        return false;
    };
    let before = items.len();
    items.retain(|item| serde_json::from_value::<RepoGroup>(item.clone()).is_ok());
    items.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLATFORM_WINDOWS: bool = cfg!(windows);

    fn group(id: &str, name: &str, root: &str, repos: &[&str], note: Option<&str>) -> RepoGroup {
        RepoGroup {
            id: id.to_string(),
            name: name.to_string(),
            root: root.to_string(),
            repos: repos.iter().map(|value| value.to_string()).collect(),
            note: note.map(ToString::to_string),
        }
    }

    fn missing_root(temp: &tempfile::TempDir, name: &str) -> String {
        normalize_group_root(&temp.path().join(name).to_string_lossy())
    }

    #[test]
    fn stable_ids_reject_uppercase_and_oversized_values() {
        assert!(is_valid_group_id("a"));
        assert!(is_valid_group_id("repo-observatory_core9"));
        assert!(is_valid_group_id(&"a".repeat(MAX_GROUP_ID_LEN)));
        for invalid in [
            "",
            ".hidden",
            "-leading",
            "_leading",
            "Uppercase",
            "/slash",
            "with space",
        ] {
            assert!(!is_valid_group_id(invalid), "{invalid:?} should be invalid");
        }
        assert!(!is_valid_group_id(&"a".repeat(MAX_GROUP_ID_LEN + 1)));
    }

    #[test]
    fn names_trim_cap_and_compare_case_insensitively() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().to_string_lossy().into_owned();
        let valid = group("a", "  Team Core  ", &root, &[], None);
        let validated = validate_repo_groups_for_platform(&[valid], PLATFORM_WINDOWS).unwrap();
        assert_eq!(validated[0].name, "Team Core");

        let duplicate = [
            group("a", "Team", &root, &[], None),
            group("b", " team ", &root, &[], None),
        ];
        assert_eq!(
            validate_repo_groups_for_platform(&duplicate, PLATFORM_WINDOWS),
            Err(GROUP_NAME_DUPLICATE)
        );

        let empty = group("a", "   ", &root, &[], None);
        assert_eq!(
            validate_repo_groups_for_platform(&[empty], PLATFORM_WINDOWS),
            Err(GROUP_NAME_INVALID)
        );
        let oversized = group("a", &"x".repeat(MAX_GROUP_NAME_CHARS + 1), &root, &[], None);
        assert_eq!(
            validate_repo_groups_for_platform(&[oversized], PLATFORM_WINDOWS),
            Err(GROUP_NAME_INVALID)
        );
        let control = group("a", "bad\nname", &root, &[], None);
        assert_eq!(
            validate_repo_groups_for_platform(&[control], PLATFORM_WINDOWS),
            Err(GROUP_NAME_INVALID)
        );
    }

    #[test]
    fn notes_collapse_whitespace_and_reject_controls() {
        assert_eq!(
            normalize_group_note(Some("  release \t\n  train\r\n ")),
            Ok(Some("release train".to_string()))
        );
        assert_eq!(normalize_group_note(Some("   \t\n ")), Ok(None));
        assert_eq!(normalize_group_note(None), Ok(None));
        assert_eq!(
            normalize_group_note(Some(&"x".repeat(MAX_GROUP_NOTE_CHARS))),
            Ok(Some("x".repeat(MAX_GROUP_NOTE_CHARS)))
        );
        assert!(normalize_group_note(Some(&"x".repeat(MAX_GROUP_NOTE_CHARS + 1))).is_err());
        assert!(normalize_group_note(Some("bad\u{1}note")).is_err());
    }

    #[test]
    fn repository_paths_normalize_separators_and_reject_ambiguous_paths() {
        for value in ["a\\b\\c", "a/b\\c", " a b/c "] {
            assert!(normalize_repo_path(value, false).is_some(), "{value:?}");
        }
        assert_eq!(
            normalize_repo_path("a\\b/c", false),
            Some("a/b/c".to_string())
        );
        for invalid in [
            "",
            " ",
            "/absolute",
            "C:\\absolute",
            "C:relative",
            "\\\\server\\share",
            "a//b",
            "a/./b",
            "a/../b",
            "a/",
            "..",
            ".",
            "a\nb",
            "a\0b",
        ] {
            assert!(
                normalize_repo_path(invalid, false).is_none(),
                "{invalid:?} should be invalid"
            );
        }
        assert!(normalize_repo_path("CON", false).is_some());
        assert!(normalize_repo_path("dir:name", false).is_some());
        assert!(normalize_repo_path("a:b", false).is_none());
        for invalid in [
            "CON", "con.txt", "aux", "LPT9.log", "a.", "a ", "dir:name", "a?b",
        ] {
            assert!(
                normalize_repo_path(invalid, true).is_none(),
                "{invalid:?} should be invalid on Windows"
            );
        }
        assert!(normalize_repo_path("COM10", true).is_some());
    }

    #[test]
    fn repository_lists_deduplicate_in_order_and_cap_after_deduplication() {
        let repeated = vec![
            "b".to_string(),
            "a".to_string(),
            "b".to_string(),
            "a".to_string(),
        ];
        assert_eq!(
            validate_group_repos(&repeated, false).unwrap(),
            vec!["b", "a"]
        );

        let case_only = vec!["A".to_string(), "a".to_string()];
        assert_eq!(validate_group_repos(&case_only, true).unwrap(), vec!["A"]);
        assert_eq!(
            validate_group_repos(&case_only, false).unwrap(),
            vec!["A", "a"]
        );

        let too_many: Vec<String> = (0..=MAX_REPOS_PER_GROUP)
            .map(|index| format!("repo-{index}"))
            .collect();
        assert_eq!(
            validate_group_repos(&too_many, false),
            Err(GROUP_REPO_LIMIT)
        );
        let duplicates_only = vec!["same".to_string(); MAX_REPOS_PER_GROUP + 1];
        assert_eq!(
            validate_group_repos(&duplicates_only, false).unwrap(),
            vec!["same"]
        );
    }

    #[test]
    fn unavailable_absolute_roots_survive_stored_sanitization() {
        let temp = tempfile::TempDir::new().unwrap();
        let core_root = missing_root(&temp, "core");
        let other_root = missing_root(&temp, "other");
        let third_root = missing_root(&temp, "third");
        let ambiguous = format!("{}/../escape", temp.path().to_string_lossy());
        let groups = vec![
            group("core", "Core", &core_root, &[], None),
            group("relative", "Relative", "relative/path", &[], None),
            group("bad", "Bad", &ambiguous, &[], None),
            group("invalid id", "Invalid", &other_root, &[], None),
            group("core2", "core", &third_root, &[], None),
            group("core3", "CORE", &core_root, &[], None),
        ];
        let (sanitized, changed) = sanitize_repo_groups_for_platform(&groups, PLATFORM_WINDOWS);
        assert!(changed);
        assert_eq!(sanitized.len(), 2);
        assert_eq!(sanitized[0].id, "core");
        assert_eq!(sanitized[0].root, core_root);
        assert_eq!(sanitized[1].id, "core2");
    }

    #[test]
    fn stored_groups_drop_invalid_repos_and_normalize_notes() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = missing_root(&temp, "core");
        let groups = vec![group(
            "core",
            "Core",
            &root,
            &["repo\\one", "../escape", "repo/two", "repo/one"],
            Some("  line one\nline two  "),
        )];
        let (sanitized, changed) = sanitize_repo_groups_for_platform(&groups, PLATFORM_WINDOWS);
        assert!(changed);
        assert_eq!(sanitized[0].repos, vec!["repo/one", "repo/two"]);
        assert_eq!(sanitized[0].note.as_deref(), Some("line one line two"));
    }

    #[test]
    fn multi_root_resolution_scopes_by_root_then_id_or_name() {
        let groups = vec![
            group("core", "Core", "/tmp/group-a", &[], None),
            group("other", "Other", "/tmp/group-b", &[], None),
        ];
        let scoped = groups_for_root_for_platform(&groups, "/tmp/group-a", false);
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].id, "core");
        assert_eq!(
            resolve_group_for_platform(&groups, "/tmp/group-a", "core", false)
                .unwrap()
                .id,
            "core"
        );
        assert_eq!(
            resolve_group_for_platform(&groups, "/tmp/group-a", " CORE ", false)
                .unwrap()
                .id,
            "core"
        );
        assert!(resolve_group_for_platform(&groups, "/tmp/group-b", "core", false).is_none());
        assert!(resolve_group_for_platform(&groups, "/tmp/group-c", "core", false).is_none());
    }

    #[test]
    fn group_references_reject_raw_oversize_controls_and_blank() {
        assert_eq!(parse_group_reference(" core "), Some("core"));
        assert_eq!(parse_group_reference(""), None);
        assert_eq!(parse_group_reference("   "), None);
        assert_eq!(parse_group_reference("\tcore\t"), None);
        assert_eq!(parse_group_reference("bad\u{7f}name"), None);
        let maximum = "a".repeat(MAX_GROUP_REFERENCE_CHARS);
        assert_eq!(parse_group_reference(&maximum), Some(maximum.as_str()));
        let padded = format!("{} ", "a".repeat(MAX_GROUP_REFERENCE_CHARS));
        assert_eq!(
            parse_group_reference(&padded),
            None,
            "the advertised raw length bound applies before trimming"
        );
    }

    #[test]
    fn root_identity_is_case_insensitive_on_windows_only() {
        assert_eq!(
            root_key("C:\\Work\\Repo", true),
            root_key("c:/work/repo/", true)
        );
        assert_eq!(
            root_key(r"\\?\C:\Work\Repo", true),
            root_key(r"c:\work\repo", true)
        );
        assert_eq!(
            root_key(r"\\?\UNC\SERVER\Share", true),
            root_key(r"\\server\share", true)
        );
        assert_ne!(
            root_key("C:\\Work\\Repo", false),
            root_key("c:/work/repo", false)
        );
        assert_eq!(
            normalize_root_for_platform("/", false),
            Some("/".to_string())
        );
        assert_eq!(
            normalize_root_for_platform("/tmp/group/", false),
            Some("/tmp/group".to_string())
        );
        #[cfg(windows)]
        {
            assert_eq!(normalize_group_root(r"C:\Work\Repo\"), r"C:\Work\Repo");
        }
        #[cfg(not(windows))]
        {
            assert_eq!(normalize_group_root("/tmp/group/"), "/tmp/group");
        }
    }

    #[test]
    fn windows_roots_roundtrip_drive_unc_and_long_verbatim_paths() {
        assert_eq!(
            normalize_root_for_platform(r"C:\Work\Repo\", true),
            Some(r"C:\Work\Repo".to_string())
        );
        assert_eq!(
            normalize_root_for_platform("C:/Work/Repo", true),
            Some(r"C:\Work\Repo".to_string())
        );
        assert_eq!(
            normalize_root_for_platform(r"C:\", true),
            Some(r"C:\".to_string())
        );
        assert_eq!(
            normalize_root_for_platform(r"\\server\share\Projects\", true),
            Some(r"\\server\share\Projects".to_string())
        );
        assert_eq!(
            normalize_root_for_platform("//server/share/Projects/", true),
            Some(r"\\server\share\Projects".to_string())
        );
        assert_eq!(
            normalize_root_for_platform(r"\\?\UNC\server\share", true),
            Some(r"\\server\share".to_string())
        );
        // A safe verbatim prefix is stripped to the standard spelling; a long route keeps it.
        assert_eq!(
            normalize_root_for_platform(r"\\?\C:\Work\Repo", true),
            Some(r"C:\Work\Repo".to_string())
        );
        let long_drive = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(
            normalize_root_for_platform(&long_drive, true),
            Some(long_drive.clone())
        );
        assert!(!normalize_root_for_platform(&long_drive, true)
            .unwrap()
            .contains("//?/"));
        let long_unc = format!(r"\\?\UNC\server\share\{}", "b".repeat(300));
        assert_eq!(
            normalize_root_for_platform(&long_unc, true),
            Some(long_unc.clone())
        );
        let long_standard = format!(r"C:\{}", "c".repeat(300));
        assert_eq!(
            normalize_root_for_platform(&long_standard, true),
            Some(long_standard)
        );
    }

    #[test]
    fn windows_verbatim_roots_preserve_trailing_space_and_dot_components() {
        let drive_space = r"\\?\C:\Users\Alice\weird \repo";
        let drive_trailing_space = r"\\?\C:\Users\Alice\weird ";
        let unc_space = r"\\?\UNC\server\share\weird \repo";
        let drive_dot = r"\\?\C:\Users\Alice\weird.\repo";
        for (raw, expected) in [
            (drive_space, drive_space),
            (drive_trailing_space, drive_trailing_space),
            (unc_space, unc_space),
            (drive_dot, drive_dot),
        ] {
            assert_eq!(
                normalize_root_for_platform(raw, true).as_deref(),
                Some(expected),
                "{raw:?} should keep its verbatim spelling"
            );
        }
        // Storage keeps significant trailing whitespace for verbatim paths.
        assert_eq!(
            sanitize_stored_root_for_platform(drive_space, true),
            Some(drive_space.to_string())
        );
        // Standard spellings cannot name these components and are rejected instead of trimmed.
        for raw in [
            r"C:\Users\Alice\weird \repo",
            r"\\server\share\weird \repo",
            r"C:\Users\Alice\weird.\repo",
        ] {
            assert_eq!(
                normalize_root_for_platform(raw, false),
                None,
                "{raw:?} is not a Unix root"
            );
            assert_eq!(
                normalize_root_for_platform(raw, true),
                None,
                "{raw:?} is not a standard Windows root"
            );
        }
    }

    #[test]
    fn standard_windows_trailing_ambiguity_is_never_rebound_by_trimming() {
        // A standard (non-verbatim) spelling cannot name a component ending in a space, so these
        // inputs are malformed. Falling back to `trim()` would silently bind a different folder.
        let malformed = [
            r"C:\example\group ",
            r"c:/example/group ",
            r"\\server\share\group ",
            r"C:\example\group.",
        ];
        for windows in [false, true] {
            for raw in malformed {
                assert_eq!(
                    canonicalize_group_root_for_platform(raw, windows),
                    Err(GROUP_ROOT_INVALID),
                    "{raw:?} must stay invalid (windows={windows})"
                );
                let padded = format!("  {raw}");
                assert_eq!(
                    canonicalize_group_root_for_platform(&padded, windows),
                    Err(GROUP_ROOT_INVALID),
                    "leading whitespace must not rescue {raw:?} (windows={windows})"
                );
            }
        }
    }

    #[test]
    fn windows_roots_reject_device_namespaces_and_relative_forms() {
        for invalid in [
            r"\\.\C:\Work",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\",
            r"//?/C:/Work",
            r"\\?\C:relative",
            r"\\?\C:/forward",
            r"C:relative",
            r"\relative",
            r"\\server",
            r"\\server\share\..\escape",
            r"\\?\UNC\server",
        ] {
            assert_eq!(
                normalize_root_for_platform(invalid, true),
                None,
                "{invalid:?} should be rejected"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn existing_symlink_roots_canonicalize_to_the_active_root() {
        let temp = tempfile::TempDir::new().unwrap();
        let real = temp.path().join("workspace");
        std::fs::create_dir_all(&real).unwrap();
        let alias = temp.path().join("workspace-alias");
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let canonical = crate::platform::canonicalize_path(&real).unwrap();
        let canonical = normalize_group_root(&canonical.to_string_lossy());
        let groups = vec![group("core", "Core", &alias.to_string_lossy(), &[], None)];
        let (sanitized, changed) = sanitize_repo_groups_for_platform(&groups, PLATFORM_WINDOWS);
        assert!(changed);
        assert_eq!(sanitized[0].root, canonical);
        assert_eq!(
            groups_for_root_for_platform(&sanitized, &canonical, false).len(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_roots_preserve_trailing_space_and_symlink_targets() {
        let temp = tempfile::TempDir::new().unwrap();
        let plain = temp.path().join("group");
        let spaced = temp.path().join("group ");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(&spaced).unwrap();
        let canonical_root = |path: &Path| {
            let canonical = crate::platform::canonicalize_path(path).unwrap();
            normalize_group_root(&canonical.to_string_lossy())
        };
        let plain_root = canonical_root(&plain);
        let spaced_root = canonical_root(&spaced);
        assert!(spaced_root.ends_with("group "), "{spaced_root:?}");
        assert_ne!(plain_root, spaced_root);

        // A symlink to the spaced directory stores the exact canonical target, not a trimmed
        // sibling.
        let alias = temp.path().join("spaced-alias");
        std::os::unix::fs::symlink(&spaced, &alias).unwrap();
        let (sanitized, changed) = sanitize_repo_groups_for_platform(
            &[group("spaced", "Spaced", &alias.to_string_lossy(), &[], None)],
            false,
        );
        assert!(changed);
        assert_eq!(sanitized[0].root, spaced_root);

        let groups = vec![
            group("plain", "Plain", &plain_root, &[], None),
            group("spaced", "Spaced", &spaced_root, &[], None),
        ];
        let scoped = groups_for_root_for_platform(&groups, &spaced_root, false);
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].id, "spaced");

        // The exact absolute spelling wins over the legacy trim even when both siblings exist.
        let sibling_spelling = format!("{plain_root} ");
        assert_eq!(sibling_spelling, spaced_root);
        let validated = validate_repo_groups_for_platform(
            &[group("spaced", "Spaced", &sibling_spelling, &[], None)],
            false,
        )
        .unwrap();
        assert_eq!(validated[0].root, spaced_root);

        // Trimming stays a convenience only for input that is not already structurally absolute.
        let padded = format!(" {spaced_root}");
        let validated = validate_repo_groups_for_platform(
            &[group("spaced", "Spaced", &padded, &[], None)],
            false,
        )
        .unwrap();
        assert_eq!(validated[0].root, spaced_root);
    }

    #[test]
    fn stored_non_directories_are_dropped_while_unavailable_roots_survive() {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join("not-a-folder");
        std::fs::write(&file, "file").unwrap();
        let nested = file.join("child");
        let unavailable = missing_root(&temp, "missing");
        let groups = vec![
            group("file", "File", &file.to_string_lossy(), &[], None),
            group("nested", "Nested", &nested.to_string_lossy(), &[], None),
            group("missing", "Missing", &unavailable, &[], None),
        ];
        let (sanitized, changed) = sanitize_repo_groups_for_platform(&groups, PLATFORM_WINDOWS);
        assert!(changed);
        assert_eq!(sanitized.len(), 1);
        assert_eq!(sanitized[0].id, "missing");
        assert_eq!(sanitized[0].root, unavailable);
    }

    #[test]
    fn validate_groups_requires_canonical_existing_roots_and_per_root_uniqueness() {
        let temp = tempfile::TempDir::new().unwrap();
        let existing = temp.path().join("workspace");
        std::fs::create_dir_all(&existing).unwrap();
        let existing = crate::platform::canonicalize_path(&existing).unwrap();
        let existing = normalize_group_root(&existing.to_string_lossy());
        let other = temp.path().join("other-workspace");
        std::fs::create_dir_all(&other).unwrap();
        let other = crate::platform::canonicalize_path(&other).unwrap();
        let other = normalize_group_root(&other.to_string_lossy());

        let valid = group("core", "Core", &existing, &["repo-one"], None);
        let validated = validate_repo_groups_for_platform(&[valid], PLATFORM_WINDOWS).unwrap();
        assert_eq!(validated[0].root, existing);

        let missing = temp.path().join("missing");
        let missing = missing.to_string_lossy().into_owned();
        assert_eq!(
            validate_repo_groups_for_platform(
                &[group("core", "Core", &missing, &[], None)],
                PLATFORM_WINDOWS
            ),
            Err(GROUP_ROOT_MISSING)
        );

        // Multiple groups may share a root as long as ids and names are unique there.
        let shared_root = [
            group("core", "Core", &existing, &[], None),
            group("other", "Other", &existing, &[], None),
        ];
        assert!(validate_repo_groups_for_platform(&shared_root, PLATFORM_WINDOWS).is_ok());

        // Ids and names are scoped to their canonical root.
        let same_id_other_root = [
            group("core", "Core", &existing, &[], None),
            group("core", "Other", &other, &[], None),
        ];
        assert!(validate_repo_groups_for_platform(&same_id_other_root, PLATFORM_WINDOWS).is_ok());
        let same_name_other_root = [
            group("core", "Core", &existing, &[], None),
            group("other", " core ", &other, &[], None),
        ];
        assert!(validate_repo_groups_for_platform(&same_name_other_root, PLATFORM_WINDOWS).is_ok());

        let duplicate_ids = [
            group("core", "Core", &existing, &[], None),
            group("core", "Other", &existing, &[], None),
        ];
        assert_eq!(
            validate_repo_groups_for_platform(&duplicate_ids, PLATFORM_WINDOWS),
            Err(GROUP_ID_DUPLICATE)
        );
        let duplicate_names = [
            group("core", "Core", &existing, &[], None),
            group("other", " core ", &existing, &[], None),
        ];
        assert_eq!(
            validate_repo_groups_for_platform(&duplicate_names, PLATFORM_WINDOWS),
            Err(GROUP_NAME_DUPLICATE)
        );
    }

    #[test]
    fn group_limit_is_enforced() {
        let base = group("core", "Core", "/tmp", &[], None);
        let mut groups = Vec::new();
        for index in 0..=MAX_REPO_GROUPS {
            let mut entry = base.clone();
            entry.id = format!("group-{index}");
            entry.name = format!("Group {index}");
            entry.root = format!("/tmp/group-{index}");
            groups.push(entry);
        }
        assert_eq!(
            validate_repo_groups_for_platform(&groups, false),
            Err(GROUP_LIMIT)
        );
    }

    #[test]
    fn stored_groups_are_capped_without_erasing_valid_entries() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = missing_root(&temp, "shared");
        let mut groups = Vec::new();
        for index in 0..=MAX_REPO_GROUPS {
            let mut entry = group("group", "Group", &root, &[], None);
            entry.id = format!("group-{index}");
            entry.name = format!("Group {index}");
            groups.push(entry);
        }
        let (sanitized, changed) = sanitize_repo_groups_for_platform(&groups, PLATFORM_WINDOWS);
        assert!(changed);
        assert_eq!(sanitized.len(), MAX_REPO_GROUPS);

        let repos: Vec<String> = (0..=MAX_REPOS_PER_GROUP)
            .map(|index| format!("repo-{index}"))
            .collect();
        let mut oversized = group("core", "Core", &root, &[], None);
        oversized.repos = repos;
        let (sanitized, changed) =
            sanitize_repo_groups_for_platform(&[oversized], PLATFORM_WINDOWS);
        assert!(changed);
        assert_eq!(sanitized[0].repos.len(), MAX_REPOS_PER_GROUP);
    }

    #[test]
    fn raw_groups_repair_malformed_entries_without_touching_other_fields() {
        let mut value = serde_json::json!({
            "theme": "dark",
            "repoGroups": [
                "not-an-object",
                {"id": "missing-root", "name": "Missing"},
                {"id": "core", "name": "Core", "root": "/tmp/core", "repos": []}
            ]
        });
        assert!(sanitize_raw_repo_groups(&mut value));
        assert_eq!(value["theme"], serde_json::json!("dark"));
        let groups = value["repoGroups"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["id"], serde_json::json!("core"));

        let mut wrong_type = serde_json::json!({"repoGroups": {"id": "core"}, "theme": "dark"});
        assert!(sanitize_raw_repo_groups(&mut wrong_type));
        assert!(wrong_type.get("repoGroups").is_none());
        assert_eq!(wrong_type["theme"], serde_json::json!("dark"));
    }

    #[test]
    fn validate_preserving_roots_keeps_stored_unavailable_root_while_rejecting_new_missing() {
        let temp = tempfile::TempDir::new().unwrap();
        let active = temp.path().join("active");
        std::fs::create_dir_all(&active).unwrap();
        let active_canonical = crate::platform::canonicalize_path(&active)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let offline = missing_root(&temp, "unmounted-drive");
        let brand_new_missing = missing_root(&temp, "never-existed");

        let stored = vec![group("offline", "Offline", &offline, &["core"], None)];
        let patch_ok = vec![
            stored[0].clone(),
            group("active", "Active", &active_canonical, &["app"], None),
        ];
        let validated = validate_repo_groups_preserving_roots(&patch_ok, &stored).unwrap();
        assert_eq!(validated.len(), 2);
        assert_eq!(validated[0].root, offline);

        let patch_new_missing = vec![group(
            "missing",
            "Missing",
            &brand_new_missing,
            &["app"],
            None,
        )];
        assert_eq!(
            validate_repo_groups_preserving_roots(&patch_new_missing, &stored).unwrap_err(),
            GROUP_ROOT_MISSING
        );
    }
}
