use std::collections::{BTreeMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use crate::contracts::NonGitFolder;
use crate::fs_util::{read_bounded_utf8, BoundedRead};

pub const MAX_SCAN_DEPTH: usize = 12;
pub const MAX_VISITED_DIRECTORIES: usize = 800;
pub const MAX_ENTRIES_PER_DIRECTORY: usize = 500;
pub const MAX_REPOSITORIES: usize = 300;
pub const MAX_NON_GIT_FOLDERS: usize = 100;
const MAX_EXCLUDED_FOLDERS: usize = 50;
const MAX_EXCLUDED_FOLDER_LEN: usize = 256;

const EXCLUDED_FOLDER_INVALID: &str =
    "Excluded folders must be relative paths without empty, '.' or '..' components";
const EXCLUDED_FOLDER_LIMIT: &str = "Too many excluded folders";

/// Validates a settings exclusion list. Duplicates collapse to their first occurrence, and the
/// limit applies after deduplication.
pub fn validate_excluded_folders(values: &[String]) -> Result<Vec<String>, &'static str> {
    let mut folders = Vec::with_capacity(values.len().min(MAX_EXCLUDED_FOLDERS));
    let mut seen = HashSet::new();
    for value in values {
        if !valid_excluded_folder(value) {
            return Err(EXCLUDED_FOLDER_INVALID);
        }
        if seen.insert(value.as_str()) {
            folders.push(value.clone());
        }
    }
    if folders.len() > MAX_EXCLUDED_FOLDERS {
        return Err(EXCLUDED_FOLDER_LIMIT);
    }
    Ok(folders)
}

fn valid_excluded_folder(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= MAX_EXCLUDED_FOLDER_LEN
        && !value.starts_with('/')
        && !value.ends_with('/')
        && !value.contains('\\')
        && !value.chars().any(char::is_control)
        && value
            .split('/')
            .all(|component| !component.is_empty() && component != "." && component != "..")
}

/// Drops invalid or redundant stored entries while preserving every valid one.
pub(crate) fn sanitize_excluded_folders(values: &[String]) -> (Vec<String>, bool) {
    let mut folders = Vec::with_capacity(values.len().min(MAX_EXCLUDED_FOLDERS));
    let mut seen = HashSet::new();
    for value in values {
        if !valid_excluded_folder(value) || folders.len() >= MAX_EXCLUDED_FOLDERS {
            continue;
        }
        if seen.insert(value.as_str()) {
            folders.push(value.clone());
        }
    }
    let changed = folders.as_slice() != values;
    (folders, changed)
}

/// A settings exclusion set. A single-component entry matches every directory with that name
/// below the root (never the root itself); a multi-component entry matches that path relative to
/// the root and every path below it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExcludedFolders {
    names: HashSet<String>,
    paths: Vec<Vec<String>>,
}

impl ExcludedFolders {
    pub fn from_values(values: &[String]) -> Self {
        let (values, _) = sanitize_excluded_folders(values);
        let mut names = HashSet::new();
        let mut paths = Vec::new();
        for value in values {
            if value.contains('/') {
                paths.push(value.split('/').map(ToString::to_string).collect());
            } else {
                names.insert(value);
            }
        }
        Self { names, paths }
    }

    pub fn matches_path(&self, root: &Path, path: &Path) -> bool {
        if self.names.is_empty() && self.paths.is_empty() {
            return false;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            return false;
        };
        let Some(components) = relative_components(relative) else {
            return false;
        };
        if components.is_empty() {
            return false;
        }
        self.matches_components(&components)
    }

    /// Watcher event paths are not known directories: a matching ancestor is a folder by
    /// construction, but a matching leaf is excluded only when it is currently a directory. A
    /// file with the same name, or a deleted entry whose type is unknown, stays routable.
    pub fn matches_event_path(&self, root: &Path, path: &Path) -> bool {
        if self.names.is_empty() && self.paths.is_empty() {
            return false;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            return false;
        };
        let Some(components) = relative_components(relative) else {
            return false;
        };
        let Some((_, ancestors)) = components.split_last() else {
            return false;
        };
        if self.matches_components(ancestors) {
            return true;
        }
        if !self.matches_components(&components) {
            return false;
        }
        fs::symlink_metadata(path)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false)
    }

    fn matches_components(&self, components: &[&OsStr]) -> bool {
        if components
            .iter()
            .any(|name| name.to_str().is_some_and(|name| self.names.contains(name)))
        {
            return true;
        }
        self.paths.iter().any(|rule| {
            components.len() >= rule.len()
                && rule
                    .iter()
                    .zip(components)
                    .all(|(segment, component)| *component == OsStr::new(segment))
        })
    }
}

fn relative_components(relative: &Path) -> Option<Vec<&OsStr>> {
    let mut components: Vec<&OsStr> = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => components.push(name),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(components)
}

/// Normalizes a path without touching the filesystem so a lexical exclusion still applies when a
/// worktree registration path contains `..` or reaches its target through a symlink.
fn normalize_lexical(path: &Path) -> Option<PathBuf> {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return None;
                }
            }
            Component::Normal(name) => normalized.push(name),
        }
    }
    Some(normalized)
}

const MAX_GIT_MARKER_BYTES: u64 = 8 * 1024;
const MAX_ALTERNATES_DEPTH: usize = 4;
const MAX_OBJECT_SCAN_ENTRIES: usize = 32_768;
const MAX_REF_SCAN_ENTRIES: usize = 4_096;
const MAX_METADATA_SCAN_DEPTH: usize = 8;
const MAX_SPLIT_INDEX_ENTRIES: usize = 1_024;
const MAX_STATUS_DIRECTORIES: usize = 8_192;
const MAX_STATUS_ENTRIES: usize = 65_536;
const MAX_STATUS_NESTED_REPOSITORIES: usize = 100;
const MAX_STATUS_DEPTH: usize = 64;

const STATUS_SCAN_ERROR: &str = "Git status unavailable: could not validate the working tree";
const STATUS_SCAN_LIMIT: &str = "Git status unavailable: nested repository preflight limit reached";
const STATUS_UNSAFE_MARKER: &str = "Git status unavailable: unsafe nested Git metadata";

const SKIPPED_DIRECTORIES: &[&str] = &[
    "node_modules",
    ".git",
    ".next",
    ".turbo",
    ".cache",
    "dist",
    "build",
    "out",
    "target",
    "vendor",
    "coverage",
    ".venv",
    "venv",
    "__pycache__",
    ".pnpm-store",
    ".local",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataValidationError {
    OutsideRoot,
    LimitExceeded,
}

impl MetadataValidationError {
    pub fn user_message(self) -> &'static str {
        match self {
            Self::OutsideRoot => "Repository Git metadata is outside the selected folder",
            Self::LimitExceeded => "Repository Git metadata exceeded inspection limits",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitMetadata {
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    /// True when `.git` is a file (or a symlink to a file) pointing into a linked worktree gitdir.
    pub is_worktree: bool,
    pub(crate) workspace_root: PathBuf,
}

#[derive(Debug)]
pub struct Discovery {
    pub paths: Vec<PathBuf>,
    pub warnings: Vec<String>,
    pub metadata: BTreeMap<PathBuf, GitMetadata>,
    pub non_git_folders: Vec<NonGitFolder>,
}

pub fn is_contained(root: &Path, target: &Path) -> bool {
    crate::platform::path_is_within(root, target)
}

fn is_missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

enum MarkerRead {
    Absent,
    Unsafe,
    Text(String),
}

/// Reads a small metadata file only when its canonical target is inside the scanned root.
fn read_contained_marker(file: &Path, root: &Path) -> MarkerRead {
    let info = match fs::symlink_metadata(file) {
        Ok(info) => info,
        Err(error) if is_missing(&error) => return MarkerRead::Absent,
        Err(_) => return MarkerRead::Unsafe,
    };
    if !info.is_file() && !info.file_type().is_symlink() {
        return MarkerRead::Unsafe;
    }
    let target = match crate::platform::canonicalize_path(file) {
        Ok(target) => target,
        Err(_) => return MarkerRead::Unsafe,
    };
    if !is_contained(root, &target) {
        return MarkerRead::Unsafe;
    }
    let metadata = match fs::metadata(&target) {
        Ok(metadata) => metadata,
        Err(_) => return MarkerRead::Unsafe,
    };
    if !metadata.is_file() || metadata.len() > MAX_GIT_MARKER_BYTES {
        return MarkerRead::Unsafe;
    }
    match fs::read_to_string(&target) {
        Ok(text) => MarkerRead::Text(text),
        Err(_) => MarkerRead::Unsafe,
    }
}

fn resolve_metadata_directory(base: &Path, raw: &str, root: &Path) -> Option<PathBuf> {
    // Git strips trailing CR/LF, not spaces, when reading either kind of marker.
    let raw = raw.trim_end_matches(['\r', '\n']);
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let target = crate::platform::canonicalize_path(base.join(raw)).ok()?;
    (is_contained(root, &target) && target.is_dir()).then_some(target)
}

fn resolve_common_directory(git_dir: &Path, root: &Path) -> Option<PathBuf> {
    match read_contained_marker(&git_dir.join("commondir"), root) {
        MarkerRead::Absent => Some(git_dir.to_path_buf()),
        MarkerRead::Unsafe => None,
        MarkerRead::Text(text) => resolve_metadata_directory(git_dir, &text, root),
    }
}

/// Walks a metadata tree, counting entries before memory can grow, and rejects any symlink that
/// resolves outside the expected Git boundary. Depth and total entries are bounded.
fn validate_contained_tree(
    path: &Path,
    boundary: &Path,
    budget: &mut usize,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), MetadataValidationError> {
    if depth > MAX_METADATA_SCAN_DEPTH {
        return Err(MetadataValidationError::LimitExceeded);
    }
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(error) if is_missing(&error) => return Ok(()),
        Err(_) => return Err(MetadataValidationError::OutsideRoot),
    };
    let current = if info.file_type().is_symlink() {
        let target = crate::platform::canonicalize_path(path)
            .map_err(|_| MetadataValidationError::OutsideRoot)?;
        if !is_contained(boundary, &target) {
            return Err(MetadataValidationError::OutsideRoot);
        }
        target
    } else {
        if !is_contained(boundary, path) {
            return Err(MetadataValidationError::OutsideRoot);
        }
        path.to_path_buf()
    };
    let info = fs::metadata(&current).map_err(|_| MetadataValidationError::OutsideRoot)?;
    if !info.is_dir() {
        return Ok(());
    }
    if !visited.insert(current.clone()) {
        return Ok(());
    }
    let entries = fs::read_dir(&current).map_err(|_| MetadataValidationError::OutsideRoot)?;
    for entry in entries {
        if *budget == 0 {
            return Err(MetadataValidationError::LimitExceeded);
        }
        *budget -= 1;
        let entry = entry.map_err(|_| MetadataValidationError::OutsideRoot)?;
        validate_contained_tree(&entry.path(), boundary, budget, depth + 1, visited)?;
    }
    Ok(())
}

fn validate_contained_metadata_path(path: &Path, boundary: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(_) => match crate::platform::canonicalize_path(path) {
            Ok(target) => is_contained(boundary, &target),
            Err(_) => false,
        },
        Err(error) if is_missing(&error) => true,
        Err(_) => false,
    }
}

/// Split-index layouts make Git rewrite/freshen the shared index even during read-only
/// inspection, so they are rejected from the marker instead of after Git reads the index.
fn has_split_index(git_dir: &Path, common_dir: &Path) -> bool {
    let mut directories = vec![git_dir.to_path_buf()];
    if common_dir != git_dir {
        directories.push(common_dir.to_path_buf());
    }
    for directory in directories {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if is_missing(&error) => continue,
            Err(_) => return true,
        };
        let mut count = 0_usize;
        for entry in entries {
            if count >= MAX_SPLIT_INDEX_ENTRIES {
                return true;
            }
            count += 1;
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => return true,
            };
            let name = entry.file_name();
            let prefix = b"sharedindex.";
            if name
                .as_encoded_bytes()
                .get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
            {
                return true;
            }
        }
    }
    false
}

fn validate_object_directory(
    objects_dir: &Path,
    root: &Path,
    visited: &mut HashSet<PathBuf>,
    depth: usize,
) -> Result<(), MetadataValidationError> {
    if depth > MAX_ALTERNATES_DEPTH {
        return Err(MetadataValidationError::LimitExceeded);
    }
    let real = crate::platform::canonicalize_path(objects_dir)
        .map_err(|_| MetadataValidationError::OutsideRoot)?;
    if !is_contained(root, &real) {
        return Err(MetadataValidationError::OutsideRoot);
    }
    match fs::metadata(&real) {
        Ok(metadata) if metadata.is_dir() => {}
        _ => return Err(MetadataValidationError::OutsideRoot),
    }
    if !visited.insert(real.clone()) {
        return Ok(());
    }

    let mut budget = MAX_OBJECT_SCAN_ENTRIES;
    let mut tree_visited = HashSet::new();
    validate_contained_tree(&real, root, &mut budget, 0, &mut tree_visited)?;

    match read_contained_marker(&real.join("info/alternates"), root) {
        MarkerRead::Unsafe => return Err(MetadataValidationError::OutsideRoot),
        MarkerRead::Absent => {}
        MarkerRead::Text(text) => {
            for line in text.lines() {
                let value = line.trim();
                if value.is_empty() {
                    continue;
                }
                let target_path = if Path::new(value).is_absolute() {
                    PathBuf::from(value)
                } else {
                    real.join(value)
                };
                let target = crate::platform::canonicalize_path(target_path)
                    .map_err(|_| MetadataValidationError::OutsideRoot)?;
                if !is_contained(root, &target) {
                    return Err(MetadataValidationError::OutsideRoot);
                }
                validate_object_directory(&target, root, visited, depth + 1)?;
            }
        }
    }
    Ok(())
}

fn resolve_git_directory(directory: &Path, root: &Path) -> Option<(PathBuf, bool)> {
    let marker = directory.join(".git");
    let marker_info = fs::symlink_metadata(&marker).ok()?;

    let mut marker_path = marker;
    let mut marker_info = marker_info;
    if marker_info.file_type().is_symlink() {
        marker_path = crate::platform::canonicalize_path(&marker_path).ok()?;
        if !is_contained(root, &marker_path) {
            return None;
        }
        marker_info = fs::metadata(&marker_path).ok()?;
    }

    if marker_info.is_dir() {
        let git_dir = crate::platform::canonicalize_path(marker_path).ok()?;
        is_contained(root, &git_dir).then_some((git_dir, false))
    } else if marker_info.is_file() {
        let MarkerRead::Text(text) = read_contained_marker(&marker_path, root) else {
            return None;
        };
        let raw = text.strip_prefix("gitdir: ")?;
        resolve_metadata_directory(directory, raw, root).map(|path| (path, true))
    } else {
        None
    }
}

/// Validates the `.git` marker, worktree gitdir, commondir, object directory, object symlinks and
/// alternates against the selected root. Any unsafe metadata fails closed.
pub fn validate_repository_metadata(directory: &Path, root: &Path) -> Option<GitMetadata> {
    validate_repository_metadata_checked(directory, root).ok()
}

/// Checked variant of [`validate_repository_metadata`] that distinguishes confinement violations
/// from bounded-scan ceilings (loose objects, refs, logs, or alternates depth).
pub fn validate_repository_metadata_checked(
    directory: &Path,
    root: &Path,
) -> Result<GitMetadata, MetadataValidationError> {
    let directory = crate::platform::canonicalize_path(directory)
        .map_err(|_| MetadataValidationError::OutsideRoot)?;
    if !is_contained(root, &directory) {
        return Err(MetadataValidationError::OutsideRoot);
    }
    let (git_dir, marker_is_file) =
        resolve_git_directory(&directory, root).ok_or(MetadataValidationError::OutsideRoot)?;

    let common_dir =
        resolve_common_directory(&git_dir, root).ok_or(MetadataValidationError::OutsideRoot)?;
    // A linked worktree's gitdir is distinct from its commondir. A submodule or a plain gitdir
    // file has no commondir redirection and must not be labelled as a worktree.
    let is_worktree = marker_is_file && common_dir != git_dir;

    if has_split_index(&git_dir, &common_dir) {
        return Err(MetadataValidationError::OutsideRoot);
    }

    let key_files = [
        (git_dir.join("HEAD"), git_dir.as_path()),
        (git_dir.join("index"), git_dir.as_path()),
        (git_dir.join("config.worktree"), git_dir.as_path()),
        (common_dir.join("config"), common_dir.as_path()),
        (common_dir.join("packed-refs"), common_dir.as_path()),
        (common_dir.join("FETCH_HEAD"), common_dir.as_path()),
        (
            common_dir.join("info").join("attributes"),
            common_dir.as_path(),
        ),
        (
            common_dir.join("info").join("exclude"),
            common_dir.as_path(),
        ),
    ];
    if key_files
        .iter()
        .any(|(path, boundary)| !validate_contained_metadata_path(path, boundary))
    {
        return Err(MetadataValidationError::OutsideRoot);
    }
    for (tree, boundary, budget) in [
        (
            common_dir.join("refs"),
            common_dir.as_path(),
            MAX_REF_SCAN_ENTRIES,
        ),
        (
            common_dir.join("logs"),
            common_dir.as_path(),
            MAX_REF_SCAN_ENTRIES,
        ),
        (
            common_dir.join("worktrees"),
            common_dir.as_path(),
            MAX_REF_SCAN_ENTRIES,
        ),
    ] {
        let mut remaining = budget;
        let mut tree_visited = HashSet::new();
        validate_contained_tree(&tree, boundary, &mut remaining, 0, &mut tree_visited)?;
    }

    let mut visited = HashSet::new();
    validate_object_directory(&common_dir.join("objects"), root, &mut visited, 0)?;
    if common_dir != git_dir && fs::symlink_metadata(git_dir.join("objects")).is_ok() {
        validate_object_directory(&git_dir.join("objects"), root, &mut visited, 0)?;
    }

    Ok(GitMetadata {
        git_dir,
        common_dir,
        is_worktree,
        workspace_root: root.to_path_buf(),
    })
}

/// Validates a worktree-list record against the filesystem instead of trusting Git's output.
/// The worktree directory must exist, its bounded regular `.git` marker must resolve to exactly
/// `<common_dir>/worktrees/<id>`, and that gitdir's bounded `gitdir` backlink must point back to
/// the same `.git` marker. Symlinked, excluded, or redirected records are refused. A Git lock only
/// protects the registration from pruning; it does not invalidate that marker/backlink proof.
pub fn validate_linked_worktree(
    path: &Path,
    common_dir: &Path,
    root: &Path,
    excluded: &ExcludedFolders,
) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || excluded.matches_path(root, path) {
        return None;
    }
    let link = fs::symlink_metadata(path).ok()?;
    if link.file_type().is_symlink() || !link.is_dir() {
        return None;
    }
    let canonical = crate::platform::canonicalize_path(path).ok()?;
    if excluded.matches_path(root, &canonical) {
        return None;
    }

    let marker = canonical.join(".git");
    let marker_info = fs::symlink_metadata(&marker).ok()?;
    if !marker_info.is_file() {
        return None;
    }
    let marker_text = match read_bounded_utf8(&marker, MAX_GIT_MARKER_BYTES) {
        BoundedRead::Text(text) => text,
        _ => return None,
    };
    let raw_gitdir = marker_text
        .strip_prefix("gitdir: ")?
        .trim_end_matches(['\r', '\n']);
    if raw_gitdir.is_empty() || raw_gitdir.contains('\0') {
        return None;
    }
    let target = crate::platform::canonicalize_path(canonical.join(raw_gitdir)).ok()?;
    if !is_contained(common_dir, &target) {
        return None;
    }
    let target_info = fs::metadata(&target).ok()?;
    if !target_info.is_dir() {
        return None;
    }
    let worktrees_dir = crate::platform::canonicalize_path(common_dir.join("worktrees")).ok()?;
    if target.parent() != Some(worktrees_dir.as_path()) {
        return None;
    }
    let id = target.file_name()?.to_str()?;
    if id.is_empty()
        || id.len() > 128
        || id.contains('/')
        || id.contains('\\')
        || id.chars().any(char::is_control)
    {
        return None;
    }
    let backlink_path = target.join("gitdir");
    let backlink_info = fs::symlink_metadata(&backlink_path).ok()?;
    if !backlink_info.is_file() {
        return None;
    }
    let backlink = match read_bounded_utf8(&backlink_path, MAX_GIT_MARKER_BYTES) {
        BoundedRead::Text(text) => text,
        _ => return None,
    };
    let raw_backlink = backlink.trim_end_matches(['\r', '\n']);
    if raw_backlink.is_empty() || raw_backlink.contains('\0') {
        return None;
    }
    let backlink_target = Path::new(raw_backlink);
    // `git worktree list` canonicalizes before this helper sees the path, so an excluded alias
    // would otherwise borrow the registered path's proof. Check the raw registration spelling
    // from the backlink (absolute, or relative to the admin target) before canonical comparison.
    let raw_marker = if backlink_target.is_absolute() {
        backlink_target.to_path_buf()
    } else {
        target.join(backlink_target)
    };
    let raw_checkout = normalize_lexical(&raw_marker)?.parent()?.to_path_buf();
    if excluded.matches_path(root, &raw_checkout) {
        return None;
    }
    let resolved_backlink = if backlink_target.is_absolute() {
        crate::platform::canonicalize_path(backlink_target).ok()?
    } else {
        crate::platform::canonicalize_path(target.join(backlink_target)).ok()?
    };
    let expected_marker = crate::platform::canonicalize_path(&marker).ok()?;
    (resolved_backlink == expected_marker).then_some(canonical)
}

const MAX_GITIGNORE_BYTES: u64 = 64 * 1024;

#[derive(Clone, Default)]
struct SimpleGitIgnore {
    /// Slash-separated directory paths anchored to the repository root.
    root_paths: HashSet<String>,
    /// Single-segment directory names ignored at any depth within the current scope.
    any_dirs: HashSet<String>,
}

fn join_rel_path(base_rel: &str, child: &str) -> String {
    if base_rel.is_empty() {
        child.to_string()
    } else {
        format!("{base_rel}/{child}")
    }
}

/// Conservative glob matcher for `.gitignore` negation segments (`*`, `?`). Character classes
/// (`[`) and escapes (`\`) fail closed by returning `true` so potentially un-ignored directories
/// are never skipped during `validate_status_tree`.
fn conservative_glob_matches(pattern: &str, text: &str) -> bool {
    if pattern.contains('[') || pattern.contains('\\') {
        return true;
    }
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0_usize, 0_usize);
    let mut star_p: Option<usize> = None;
    let mut star_t: usize = 0;

    while t < txt.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == txt[t]) {
            p += 1;
            t += 1;
        } else if p < pat.len() && pat[p] == '*' {
            star_p = Some(p);
            p += 1;
            star_t = t;
        } else if let Some(sp) = star_p {
            p = sp + 1;
            star_t += 1;
            t = star_t;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == '*' {
        p += 1;
    }
    p == pat.len()
}

fn path_prefix_matches(pattern_segments: &[&str], path: &str) -> bool {
    let path_segments: Vec<&str> = path.split('/').collect();
    let overlap = pattern_segments.len().min(path_segments.len());
    overlap > 0
        && (0..overlap).all(|index| conservative_glob_matches(pattern_segments[index], path_segments[index]))
}

impl SimpleGitIgnore {
    /// Parses simple, non-negated directory ignore rules from `.gitignore` (and `info/exclude`
    /// when local), including root-anchored multi-segment paths such as `src-tauri/target/`.
    /// Wildcard negations conservatively drop only matching rules rather than disabling all
    /// skipping (so `!.env.example` or `!*.keep` do not force scanning `node_modules/` or
    /// `src-tauri/target/`).
    fn load(repo: &Path, root: &Path) -> Self {
        let mut candidates = vec![repo.join(".gitignore")];
        if let Some(common_dir) = resolve_git_directory(repo, root)
            .and_then(|(git_dir, _)| resolve_common_directory(&git_dir, root))
        {
            candidates.push(common_dir.join("info").join("exclude"));
        } else {
            candidates.push(repo.join(".git").join("info").join("exclude"));
        }

        let mut texts = Vec::new();
        for candidate in candidates {
            match fs::symlink_metadata(&candidate) {
                Ok(_) => match read_small_contained_file(&candidate, root, MAX_GITIGNORE_BYTES) {
                    Some(text) => texts.push(text),
                    // Fail closed if an existing ignore file cannot be safely read in full.
                    None => return Self::default(),
                },
                Err(error) if is_missing(&error) => {}
                Err(_) => return Self::default(),
            }
        }

        let mut ignore = Self::default();
        for text in &texts {
            ignore.apply_text(text, "");
        }
        ignore
    }

    fn with_nested(&self, directory: &Path, base_rel: &str, root: &Path) -> Self {
        let Some(text) =
            read_small_contained_file(&directory.join(".gitignore"), root, MAX_GITIGNORE_BYTES)
        else {
            return Self::default();
        };
        let mut child = self.clone();
        child.apply_text(&text, base_rel);
        child
    }

    fn clear(&mut self) {
        self.root_paths.clear();
        self.any_dirs.clear();
    }

    fn apply_text(&mut self, text: &str, base_rel: &str) {
        let mut negations: Vec<(String, bool)> = Vec::new();

        for raw_line in text.lines() {
            let line = raw_line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(negated) = line.strip_prefix('!') {
                let raw_trimmed = negated.trim();
                let trimmed = raw_trimmed.trim_start_matches('/').trim_end_matches('/');
                if trimmed.is_empty() {
                    continue;
                }
                let anchored = raw_trimmed.starts_with('/') || trimmed.contains('/');
                negations.push((trimmed.to_string(), anchored));
                continue;
            }
            if line.contains('*')
                || line.contains('?')
                || line.contains('[')
                || line.contains('\\')
            {
                continue;
            }
            let trimmed = line.trim_end_matches([' ', '\t']);
            if trimmed.is_empty() {
                continue;
            }
            let (has_leading_slash, rest) = match trimmed.strip_prefix('/') {
                Some(rest) => (true, rest),
                None => (false, trimmed),
            };
            let pattern = rest.trim_end_matches('/');
            if pattern.is_empty() {
                continue;
            }
            if pattern.contains('/') {
                if pattern
                    .split('/')
                    .any(|segment| segment.is_empty() || segment == "." || segment == "..")
                {
                    continue;
                }
                self.root_paths.insert(join_rel_path(base_rel, pattern));
            } else {
                if pattern == "." || pattern == ".." {
                    continue;
                }
                if has_leading_slash {
                    self.root_paths.insert(join_rel_path(base_rel, pattern));
                } else {
                    self.any_dirs.insert(pattern.to_string());
                }
            }
        }

        for (trimmed, anchored) in negations {
            self.apply_negation(&trimmed, anchored, base_rel);
            if self.root_paths.is_empty() && self.any_dirs.is_empty() {
                break;
            }
        }
    }

    fn apply_negation(&mut self, trimmed: &str, anchored: bool, base_rel: &str) {
        if trimmed == "*" || trimmed == "**" {
            self.clear();
            return;
        }
        let raw_segments: Vec<&str> = trimmed.split('/').collect();
        if raw_segments.iter().any(|segment| segment.is_empty()) {
            self.clear();
            return;
        }

        if raw_segments.contains(&"**") {
            let ends_with_wildcard = matches!(raw_segments.last().copied(), Some("**" | "*"));
            if ends_with_wildcard {
                if raw_segments[0] == "**" {
                    self.clear();
                    return;
                }
                let prefix_len = raw_segments
                    .iter()
                    .position(|segment| *segment == "**")
                    .unwrap_or(raw_segments.len());
                let prefix_rel = join_rel_path(base_rel, &raw_segments[..prefix_len].join("/"));
                let prefix_segments: Vec<&str> = prefix_rel.split('/').collect();
                self.root_paths
                    .retain(|path| !path_prefix_matches(&prefix_segments, path));
                // An unanchored `any_dirs` entry could appear beneath the negated subtree.
                self.any_dirs.clear();
                return;
            }

            let concrete_segments: Vec<&str> = raw_segments
                .into_iter()
                .filter(|segment| *segment != "**")
                .collect();
            self.any_dirs.retain(|dir| {
                !concrete_segments
                    .iter()
                    .any(|pattern| conservative_glob_matches(pattern, dir))
            });
            self.root_paths.retain(|path| {
                !path.split('/').any(|segment| {
                    concrete_segments
                        .iter()
                        .any(|pattern| conservative_glob_matches(pattern, segment))
                })
            });
            return;
        }

        if !anchored {
            let pattern = raw_segments[0];
            self.any_dirs
                .retain(|dir| !conservative_glob_matches(pattern, dir));
            self.root_paths.retain(|path| {
                !path
                    .split('/')
                    .any(|segment| conservative_glob_matches(pattern, segment))
            });
            return;
        }

        let effective = join_rel_path(base_rel, trimmed);
        let effective_segments: Vec<&str> = effective.split('/').collect();
        self.root_paths
            .retain(|path| !path_prefix_matches(&effective_segments, path));
        self.any_dirs.retain(|dir| {
            !raw_segments
                .iter()
                .any(|pattern| conservative_glob_matches(pattern, dir))
        });
    }

    fn is_ignored_dir(&self, name: &str, rel_path: &str) -> bool {
        self.any_dirs.contains(name) || self.root_paths.contains(rel_path)
    }
}

fn read_small_contained_file(path: &Path, root: &Path, max_bytes: u64) -> Option<String> {
    let info = fs::symlink_metadata(path).ok()?;
    if !info.file_type().is_file() && !info.file_type().is_symlink() {
        return None;
    }
    let canonical = crate::platform::canonicalize_path(path).ok()?;
    if !is_contained(root, &canonical) {
        return None;
    }
    let target = fs::metadata(&canonical).ok()?;
    if !target.is_file() || target.len() > max_bytes {
        return None;
    }
    fs::read_to_string(&canonical).ok()
}

/// Unlike discovery, Git status can consider hidden and ignored-by-Observatory folders. It checks
/// nested gitfiles and their HEAD, objects and refs before deciding how to report a directory.
/// Directories ignored by simple non-negated `.gitignore` rules are skipped because `git status`
/// without `--ignored` never descends into them for untracked files.
pub(crate) fn validate_status_tree(repo: &Path, root: &Path) -> Result<(), &'static str> {
    let repo = crate::platform::canonicalize_path(repo).map_err(|_| STATUS_SCAN_ERROR)?;
    if !is_contained(root, &repo) {
        return Err(STATUS_SCAN_ERROR);
    }

    let root_ignore = Rc::new(SimpleGitIgnore::load(&repo, root));
    let mut pending = vec![(repo, String::new(), 0_usize, root_ignore)];
    let mut directories = 1;
    let mut entries = 0;
    let mut markers = 0;
    while let Some((directory, rel_path, depth, ignore)) = pending.pop() {
        if depth != 0 {
            match fs::symlink_metadata(directory.join(".git")) {
                Ok(_) => {
                    if markers == MAX_STATUS_NESTED_REPOSITORIES {
                        return Err(STATUS_SCAN_LIMIT);
                    }
                    markers += 1;
                    let (git_dir, _) =
                        resolve_git_directory(&directory, root).ok_or(STATUS_UNSAFE_MARKER)?;
                    let common_dir =
                        resolve_common_directory(&git_dir, root).ok_or(STATUS_UNSAFE_MARKER)?;
                    if !validate_contained_metadata_path(&git_dir.join("HEAD"), &git_dir)
                        || !validate_contained_metadata_path(&common_dir.join("objects"), root)
                        || !validate_contained_metadata_path(&common_dir.join("refs"), &common_dir)
                    {
                        return Err(STATUS_UNSAFE_MARKER);
                    }
                    let mut tree_budget = MAX_REF_SCAN_ENTRIES;
                    let mut tree_visited = HashSet::new();
                    validate_contained_tree(
                        &common_dir.join("refs"),
                        &common_dir,
                        &mut tree_budget,
                        0,
                        &mut tree_visited,
                    )
                    .map_err(|error| match error {
                        MetadataValidationError::LimitExceeded => STATUS_SCAN_LIMIT,
                        MetadataValidationError::OutsideRoot => STATUS_UNSAFE_MARKER,
                    })?;
                    let mut object_visited = HashSet::new();
                    validate_object_directory(
                        &common_dir.join("objects"),
                        root,
                        &mut object_visited,
                        0,
                    )
                    .map_err(|error| match error {
                        MetadataValidationError::LimitExceeded => STATUS_SCAN_LIMIT,
                        MetadataValidationError::OutsideRoot => STATUS_UNSAFE_MARKER,
                    })?;
                }
                Err(error) if is_missing(&error) => {}
                Err(_) => return Err(STATUS_SCAN_ERROR),
            }
        }

        let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
        let mut has_nested_gitignore = false;
        for entry in fs::read_dir(&directory).map_err(|_| STATUS_SCAN_ERROR)? {
            if entries == MAX_STATUS_ENTRIES {
                return Err(STATUS_SCAN_LIMIT);
            }
            entries += 1;
            let entry = entry.map_err(|_| STATUS_SCAN_ERROR)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == ".git" {
                continue;
            }
            // DirEntry::file_type does not follow directory symlinks.
            let file_type = entry.file_type().map_err(|_| STATUS_SCAN_ERROR)?;
            if depth != 0
                && name == ".gitignore"
                && (file_type.is_file() || file_type.is_symlink())
            {
                has_nested_gitignore = true;
                continue;
            }
            if !file_type.is_dir() {
                continue;
            }
            subdirs.push((name.into_owned(), entry.path()));
        }

        let active_ignore = if has_nested_gitignore {
            Rc::new(ignore.with_nested(&directory, &rel_path, root))
        } else {
            ignore
        };

        for (name, path) in subdirs {
            let child_rel = join_rel_path(&rel_path, &name);
            if active_ignore.is_ignored_dir(&name, &child_rel) {
                continue;
            }
            if depth == MAX_STATUS_DEPTH || directories == MAX_STATUS_DIRECTORIES {
                return Err(STATUS_SCAN_LIMIT);
            }
            directories += 1;
            pending.push((path, child_rel, depth + 1, Rc::clone(&active_ignore)));
        }
    }
    Ok(())
}

fn is_git_repository(directory: &Path) -> bool {
    fs::symlink_metadata(directory.join(".git")).is_ok()
}

struct Builder<'a> {
    root: &'a Path,
    excluded: &'a ExcludedFolders,
    found: BTreeMap<PathBuf, GitMetadata>,
    top_level_candidates: Vec<PathBuf>,
    warnings: Vec<String>,
    visited: usize,
    repository_limit_warned: bool,
    directory_limit_warned: bool,
    entry_limit_warned: bool,
    depth_limit_warned: bool,
}

impl Builder<'_> {
    fn add_repository(&mut self, candidate: &Path) -> Option<GitMetadata> {
        // A registration path can reach its target through a symlink. Apply the exclusion to the
        // lexical candidate first so a visible target cannot hide an excluded registration path.
        let lexical = normalize_lexical(candidate).unwrap_or_else(|| candidate.to_path_buf());
        if self.excluded.matches_path(self.root, &lexical) {
            return None;
        }
        let canonical = match crate::platform::canonicalize_path(candidate) {
            Ok(canonical) => canonical,
            Err(_) => {
                self.warnings.push(format!(
                    "Could not resolve {}; skipped",
                    candidate.display()
                ));
                return None;
            }
        };
        if let Some(existing) = self.found.get(&canonical) {
            return Some(existing.clone());
        }
        if self.found.len() >= MAX_REPOSITORIES {
            if !self.repository_limit_warned {
                self.warnings.push(format!(
                    "Repository limit reached ({MAX_REPOSITORIES}); some repositories were skipped"
                ));
                self.repository_limit_warned = true;
            }
            return None;
        }
        if !is_contained(self.root, &canonical) {
            self.warnings.push(format!(
                "Skipped {}: it resolves outside the selected folder",
                display_name(candidate)
            ));
            return None;
        }
        if self.excluded.matches_path(self.root, &canonical) {
            return None;
        }
        if canonical.to_str().is_none() {
            self.warnings.push(format!(
                "Skipped {}: path is not valid UTF-8",
                display_name(candidate)
            ));
            return None;
        }
        let metadata = match validate_repository_metadata_checked(&canonical, self.root) {
            Ok(metadata) => metadata,
            Err(MetadataValidationError::LimitExceeded) => {
                self.warnings.push(format!(
                    "Skipped {}: Git metadata exceeded inspection limits",
                    display_name(candidate)
                ));
                return None;
            }
            Err(MetadataValidationError::OutsideRoot) => {
                self.warnings.push(format!(
                    "Skipped {}: Git metadata resolves outside the selected folder",
                    display_name(candidate)
                ));
                return None;
            }
        };
        self.found.insert(canonical, metadata.clone());
        Some(metadata)
    }

    /// Discovers linked worktrees registered in `<common_dir>/worktrees/*/gitdir` without
    /// traversing source trees inside an already-discovered repository.
    fn add_linked_worktrees(&mut self, common_dir: &Path) {
        let worktrees_dir = common_dir.join("worktrees");
        let Ok(entries) = fs::read_dir(&worktrees_dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        for (enumerated, entry) in entries.enumerate() {
            if enumerated >= MAX_ENTRIES_PER_DIRECTORY {
                break;
            }
            if let Ok(entry) = entry {
                paths.push(entry.path());
            }
        }
        paths.sort();

        for entry_path in paths {
            let MarkerRead::Text(raw) =
                read_contained_marker(&entry_path.join("gitdir"), self.root)
            else {
                continue;
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let marker = if Path::new(trimmed).is_absolute() {
                PathBuf::from(trimmed)
            } else {
                entry_path.join(trimmed)
            };
            let Some(worktree_dir) = marker.parent() else {
                continue;
            };
            if is_git_repository(worktree_dir) {
                self.add_repository(worktree_dir);
            }
        }
    }

    fn walk(&mut self, root: &Path) {
        let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
        queue.push_back((root.to_path_buf(), 0));

        while let Some((directory, depth)) = queue.pop_front() {
            if self.visited >= MAX_VISITED_DIRECTORIES {
                if !self.directory_limit_warned {
                    self.warnings.push(format!(
                        "Directory limit reached ({MAX_VISITED_DIRECTORIES}); some folders were skipped"
                    ));
                    self.directory_limit_warned = true;
                }
                break;
            }
            self.visited += 1;

            if is_git_repository(&directory) {
                if let Some(metadata) = self.add_repository(&directory) {
                    self.add_linked_worktrees(&metadata.common_dir);
                }
                // Stop descending into a repository's source tree so large repositories never
                // exhaust the directory budget before sibling repositories are discovered.
                continue;
            }
            if depth >= MAX_SCAN_DEPTH {
                if !self.depth_limit_warned {
                    self.warnings.push(format!(
                        "Discovery depth limit reached ({MAX_SCAN_DEPTH}); deeper folders were not searched"
                    ));
                    self.depth_limit_warned = true;
                }
                continue;
            }

            let directory_entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(_) => {
                    self.warnings.push(format!(
                        "Could not read {}; skipped",
                        if display_name(&directory).is_empty() {
                            directory.display().to_string()
                        } else {
                            display_name(&directory)
                        }
                    ));
                    continue;
                }
            };
            let mut entries: Vec<fs::DirEntry> = Vec::new();
            let mut enumerated = 0_usize;
            for entry in directory_entries {
                enumerated += 1;
                if enumerated > MAX_ENTRIES_PER_DIRECTORY {
                    if !self.entry_limit_warned {
                        self.warnings.push(format!(
                            "Folder entry limit reached ({MAX_ENTRIES_PER_DIRECTORY}); some folders were skipped"
                        ));
                        self.entry_limit_warned = true;
                    }
                    break;
                }
                if let Ok(entry) = entry {
                    entries.push(entry);
                }
            }
            entries.sort_by_key(|entry| entry.file_name());

            for entry in entries {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if SKIPPED_DIRECTORIES.contains(&name.as_ref())
                    || self
                        .excluded
                        .matches_path(root, &entry.path())
                {
                    continue;
                }
                let hidden = name.starts_with('.');
                let file_type = match entry.file_type() {
                    Ok(file_type) => file_type,
                    Err(_) => continue,
                };
                // Never follow a symlinked directory. Hidden directories are only entered when they
                // themselves contain a repository marker, so no broad hidden tree is scanned.
                if !file_type.is_dir() || file_type.is_symlink() {
                    continue;
                }
                if hidden && fs::symlink_metadata(entry.path().join(".git")).is_err() {
                    continue;
                }
                if depth == 0 && !hidden && !is_git_repository(&entry.path()) {
                    if self.top_level_candidates.len() < MAX_NON_GIT_FOLDERS {
                        self.top_level_candidates.push(entry.path());
                    }
                }
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn discover_repositories(root: &Path) -> Discovery {
    discover_repositories_filtered(root, &ExcludedFolders::default())
}

pub fn discover_repositories_filtered(root: &Path, excluded: &ExcludedFolders) -> Discovery {
    let mut builder = Builder {
        root,
        excluded,
        found: BTreeMap::new(),
        top_level_candidates: Vec::new(),
        warnings: Vec::new(),
        visited: 0,
        repository_limit_warned: false,
        directory_limit_warned: false,
        entry_limit_warned: false,
        depth_limit_warned: false,
    };
    builder.walk(root);
    let canonical_root = crate::platform::canonicalize_path(root).unwrap_or_else(|_| root.to_path_buf());
    let mut non_git_folders: Vec<NonGitFolder> = builder
        .top_level_candidates
        .into_iter()
        .filter_map(|candidate| {
            let canonical = crate::platform::canonicalize_path(&candidate).ok()?;
            if !is_contained(&canonical_root, &canonical) || !canonical.is_dir() {
                return None;
            }
            if is_git_repository(&canonical) {
                return None;
            }
            if builder
                .found
                .keys()
                .any(|repo| crate::platform::path_is_within(&canonical, repo))
            {
                return None;
            }
            let path = canonical.to_str()?.to_string();
            let name = canonical.file_name()?.to_str()?.to_string();
            Some(NonGitFolder { name, path })
        })
        .collect();
    non_git_folders.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.path.cmp(&right.path))
    });
    Discovery {
        paths: builder.found.keys().cloned().collect(),
        warnings: builder.warnings,
        metadata: builder.found,
        non_git_folders,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_gitignore_negations_preserve_unrelated_ignored_directories() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = crate::platform::canonicalize_path(temp.path()).unwrap();
        let repo = root.join("app");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join(".gitignore"),
            "node_modules/\ntarget/\ndist/\nsrc-tauri/target/\n.env*\n!.env.example\n!*.keep\n!dist/*.json\n",
        )
        .unwrap();

        let ignored = SimpleGitIgnore::load(&repo, &root);
        assert!(ignored.is_ignored_dir("node_modules", "node_modules"));
        assert!(ignored.is_ignored_dir("target", "target"));
        assert!(ignored.is_ignored_dir("target", "src-tauri/target"));
        // `!dist/*.json` has literal first segment `dist`, so `dist` is conservatively un-skipped.
        assert!(!ignored.is_ignored_dir("dist", "dist"));

        // `!target*` matches `target` and drops both unanchored `target/` and `src-tauri/target/`.
        fs::write(
            repo.join(".gitignore"),
            "node_modules/\ntarget/\nsrc-tauri/target/\n!target*\n",
        )
        .unwrap();
        let glob_ignored = SimpleGitIgnore::load(&repo, &root);
        assert!(glob_ignored.is_ignored_dir("node_modules", "node_modules"));
        assert!(!glob_ignored.is_ignored_dir("target", "target"));
        assert!(!glob_ignored.is_ignored_dir("target", "src-tauri/target"));

        // Catch-all `!*` stays fail-closed and disables all directory skipping.
        fs::write(
            repo.join(".gitignore"),
            "node_modules/\ntarget/\nsrc-tauri/target/\n!*\n",
        )
        .unwrap();
        let catch_all = SimpleGitIgnore::load(&repo, &root);
        assert!(!catch_all.is_ignored_dir("node_modules", "node_modules"));
        assert!(!catch_all.is_ignored_dir("target", "target"));
        assert!(!catch_all.is_ignored_dir("target", "src-tauri/target"));
    }

    #[test]
    fn multi_segment_gitignore_rules_are_root_anchored_and_fail_closed_on_negation() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = crate::platform::canonicalize_path(temp.path()).unwrap();
        let repo = root.join("app");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join(".gitignore"),
            "src-tauri/target/\n/apps/web/.next/\n.env*\n!.env.example\n!src-tauri/gen/*.json\n",
        )
        .unwrap();

        let ignored = SimpleGitIgnore::load(&repo, &root);
        assert!(ignored.is_ignored_dir("target", "src-tauri/target"));
        assert!(ignored.is_ignored_dir(".next", "apps/web/.next"));
        // Root-anchored multi-segment rules must not match elsewhere.
        assert!(!ignored.is_ignored_dir("target", "target"));
        assert!(!ignored.is_ignored_dir("target", "nested/src-tauri/target"));
        assert!(!ignored.is_ignored_dir(".next", "other/apps/web/.next"));

        // Direct or wildcard negation overlapping `src-tauri/target` disables skipping it.
        for negation in [
            "!src-tauri/target/keep.json",
            "!src-tauri/target/",
            "!src-tauri/*",
            "!src-tauri/**",
            "!**/target",
        ] {
            fs::write(
                repo.join(".gitignore"),
                format!("src-tauri/target/\napps/web/.next/\n{negation}\n"),
            )
            .unwrap();
            let rules = SimpleGitIgnore::load(&repo, &root);
            assert!(
                !rules.is_ignored_dir("target", "src-tauri/target"),
                "negation {negation} must conservatively un-skip src-tauri/target"
            );
        }

        // Unrelated double-star file negation preserves `src-tauri/target/`.
        fs::write(
            repo.join(".gitignore"),
            "src-tauri/target/\n!**/*.keep\n",
        )
        .unwrap();
        let preserved = SimpleGitIgnore::load(&repo, &root);
        assert!(preserved.is_ignored_dir("target", "src-tauri/target"));
    }

    #[test]
    fn validate_status_tree_skips_multi_segment_and_nested_ignored_dirs_but_catches_negated_unsafe_git() {
        let temp = tempfile::TempDir::new().unwrap();
        let outside = tempfile::TempDir::new().unwrap();
        let root = crate::platform::canonicalize_path(temp.path()).unwrap();
        let outside_git = crate::platform::canonicalize_path(outside.path()).unwrap();
        let repo = root.join("tauri-app");
        fs::create_dir_all(repo.join(".git")).unwrap();

        // Multi-segment rule `src-tauri/target/` skips deeply nested artifacts under `src-tauri/target`.
        fs::write(repo.join(".gitignore"), "src-tauri/target/\n").unwrap();
        let ignored_nested = repo.join("src-tauri/target/debug/sub");
        fs::create_dir_all(&ignored_nested).unwrap();
        fs::write(
            ignored_nested.join(".git"),
            format!("gitdir: {}\n", outside_git.display()),
        )
        .unwrap();
        assert_eq!(validate_status_tree(&repo, &root), Ok(()));

        // Nested `packages/web/.gitignore` with `/build/` skips `packages/web/build` only.
        let pkg = repo.join("packages/web");
        fs::create_dir_all(pkg.join("build/nested")).unwrap();
        fs::write(pkg.join(".gitignore"), "/build/\n").unwrap();
        fs::write(
            pkg.join("build/nested/.git"),
            format!("gitdir: {}\n", outside_git.display()),
        )
        .unwrap();
        assert_eq!(validate_status_tree(&repo, &root), Ok(()));

        // A sibling `packages/other/build` is NOT ignored by `packages/web/.gitignore`, so unsafe `.git` is caught.
        let sibling = repo.join("packages/other/build");
        fs::create_dir_all(&sibling).unwrap();
        fs::write(
            sibling.join(".git"),
            format!("gitdir: {}\n", outside_git.display()),
        )
        .unwrap();
        assert_eq!(validate_status_tree(&repo, &root), Err(STATUS_UNSAFE_MARKER));
        fs::remove_dir_all(repo.join("packages/other")).unwrap();

        // A negation in `src-tauri/.gitignore` (`!target`) re-enables validation of `src-tauri/target`.
        fs::write(repo.join("src-tauri/.gitignore"), "!target\n").unwrap();
        assert_eq!(validate_status_tree(&repo, &root), Err(STATUS_UNSAFE_MARKER));
    }

    #[test]
    fn metadata_tree_validation_distinguishes_limit_exceeded_from_outside_root() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = crate::platform::canonicalize_path(temp.path()).unwrap();
        let dir = root.join("refs");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a"), "1").unwrap();
        fs::write(dir.join("b"), "2").unwrap();

        let mut budget = 1_usize;
        let mut visited = HashSet::new();
        assert_eq!(
            validate_contained_tree(&dir, &root, &mut budget, 0, &mut visited),
            Err(MetadataValidationError::LimitExceeded)
        );

        let outside = tempfile::TempDir::new().unwrap();
        let outside_root = crate::platform::canonicalize_path(outside.path()).unwrap();
        let mut big_budget = 100_usize;
        let mut visited_out = HashSet::new();
        assert_eq!(
            validate_contained_tree(&outside_root, &root, &mut big_budget, 0, &mut visited_out),
            Err(MetadataValidationError::OutsideRoot)
        );
    }
}
