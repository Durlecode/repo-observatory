use std::cmp::Ordering;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::platform;

/// Maximum number of entries returned for a single directory listing.
pub const MAX_DIRECTORY_ENTRIES: usize = 500;

/// Maximum raw directory entries read before sorting and truncating, preventing runaway memory
/// usage on very large dependency folders.
const MAX_RAW_DIRECTORY_SCAN: usize = 2_000;

/// Maximum text bytes returned for a single file preview (256 KiB).
pub const MAX_PREVIEW_BYTES: u64 = 256 * 1024;

/// Maximum relative path length accepted from IPC callers.
const MAX_RELATIVE_PATH_LEN: usize = 2_048;

const NOISY_DIRECTORIES: &[&str] = &[
    "node_modules",
    "target",
    ".next",
    ".turbo",
    ".cache",
    "dist",
    "build",
    "out",
    "vendor",
    "coverage",
    ".venv",
    "venv",
    "__pycache__",
    ".pnpm-store",
];

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TreeEntryKind {
    Dir,
    File,
    Symlink,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TreeEntry {
    pub name: String,
    /// Normalized `/`-separated path relative to the repository root.
    pub path: String,
    pub kind: TreeEntryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dimmed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryListing {
    /// Normalized `/`-separated relative directory path (`""` for repository root).
    pub path: String,
    pub entries: Vec<TreeEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilePreview {
    /// Normalized `/`-separated relative file path.
    pub path: String,
    pub size_bytes: u64,
    pub binary: bool,
    pub truncated: bool,
    pub sensitive: bool,
    /// UTF-8 text content (empty when `binary` is true).
    pub content: String,
}

pub fn is_noisy_directory(name: &str) -> bool {
    NOISY_DIRECTORIES
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

/// Conservative filename classifier used purely as a local screen-sharing privacy veil in the UI.
/// Sensitive files remain visible in the tree and can be revealed locally on explicit click.
pub fn is_sensitive_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env.") {
        return !matches!(
            lower.as_str(),
            ".env.example" | ".env.sample" | ".env.template" | ".env.dist"
        );
    }
    if matches!(
        lower.as_str(),
        ".npmrc"
            | ".netrc"
            | ".pypirc"
            | "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
            | "credentials.json"
            | "secrets.json"
            | "secrets.yaml"
            | "secrets.yml"
            | "master.key"
    ) {
        return true;
    }
    matches!(
        Path::new(&lower).extension().and_then(|ext| ext.to_str()),
        Some("pem" | "key" | "p12" | "pfx" | "jks" | "keystore")
    )
}

fn validate_relative_segments(relative: &str) -> Result<Vec<&str>, AppError> {
    if relative.len() > MAX_RELATIVE_PATH_LEN {
        return Err(AppError::new("Path is too long"));
    }
    if relative.chars().any(|ch| ch.is_control() || ch == '\0') {
        return Err(AppError::new("Path contains invalid characters"));
    }
    if relative.contains('\\') || relative.starts_with('/') || relative.ends_with('/') {
        return Err(AppError::new("Path must be a clean relative path"));
    }
    let mut segments = Vec::new();
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(AppError::new("Path traversal is not allowed"));
        }
        if segment.eq_ignore_ascii_case(".git") {
            return Err(AppError::new("Git metadata is not accessible here"));
        }
        if segment.contains(':') && segment.len() >= 2 && segment.as_bytes()[1] == b':' {
            return Err(AppError::new("Absolute drive paths are not allowed"));
        }
        segments.push(segment);
    }
    Ok(segments)
}

/// Resolves a relative path strictly inside `repo_root`, rejecting traversal, `.git` segments,
/// and any symlink component along the path.
fn resolve_confined_path(
    repo_root: &Path,
    relative: &str,
    allow_empty: bool,
) -> Result<(PathBuf, String), AppError> {
    let canonical_root = platform::canonicalize_path(repo_root)
        .map_err(|_| AppError::new("Repository folder is no longer available"))?;
    if relative.is_empty() {
        if allow_empty {
            return Ok((canonical_root, String::new()));
        }
        return Err(AppError::new("File path is required"));
    }
    let segments = validate_relative_segments(relative)?;
    let mut current = canonical_root.clone();
    for segment in &segments {
        current.push(segment);
        let meta = fs::symlink_metadata(&current)
            .map_err(|_| AppError::not_found("Path does not exist in this repository"))?;
        if meta.file_type().is_symlink() {
            return Err(AppError::new("Symlinks cannot be opened in the tree viewer"));
        }
    }
    let canonical = platform::canonicalize_path(&current)
        .map_err(|_| AppError::not_found("Path does not exist in this repository"))?;
    if !platform::path_is_within(&canonical_root, &canonical) {
        return Err(AppError::new("Path is outside the repository"));
    }
    Ok((canonical, segments.join("/")))
}

/// Lists one directory inside a repository lazily, skipping `.git` and never following symlinks.
pub fn list_directory(
    repo_root: &Path,
    relative_dir: Option<&str>,
) -> Result<DirectoryListing, AppError> {
    let requested = relative_dir.unwrap_or("").trim();
    let (dir_path, normalized_path) = resolve_confined_path(repo_root, requested, true)?;
    let meta = fs::symlink_metadata(&dir_path)
        .map_err(|_| AppError::not_found("Directory does not exist"))?;
    if !meta.is_dir() {
        return Err(AppError::new("Requested path is not a directory"));
    }

    let read_dir =
        fs::read_dir(&dir_path).map_err(|_| AppError::new("Could not read directory contents"))?;

    let mut entries = Vec::new();
    let mut truncated = false;
    let mut scanned = 0usize;

    for item in read_dir {
        let Ok(entry) = item else {
            continue;
        };
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if name.eq_ignore_ascii_case(".git") {
            continue;
        }
        scanned += 1;
        if scanned > MAX_RAW_DIRECTORY_SCAN {
            truncated = true;
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let entry_path = if normalized_path.is_empty() {
            name.clone()
        } else {
            format!("{normalized_path}/{name}")
        };
        if file_type.is_symlink() {
            entries.push(TreeEntry {
                name,
                path: entry_path,
                kind: TreeEntryKind::Symlink,
                size_bytes: None,
                dimmed: false,
                sensitive: false,
            });
        } else if file_type.is_dir() {
            let dimmed = is_noisy_directory(&name);
            entries.push(TreeEntry {
                name,
                path: entry_path,
                kind: TreeEntryKind::Dir,
                size_bytes: None,
                dimmed,
                sensitive: false,
            });
        } else if file_type.is_file() {
            let size_bytes = entry.metadata().ok().map(|m| m.len());
            let sensitive = is_sensitive_filename(&name);
            entries.push(TreeEntry {
                name,
                path: entry_path,
                kind: TreeEntryKind::File,
                size_bytes,
                dimmed: false,
                sensitive,
            });
        }
    }

    entries.sort_by(|left, right| {
        let kind_rank = |kind: TreeEntryKind| match kind {
            TreeEntryKind::Dir => 0u8,
            TreeEntryKind::File => 1u8,
            TreeEntryKind::Symlink => 2u8,
        };
        match kind_rank(left.kind).cmp(&kind_rank(right.kind)) {
            Ordering::Equal => left
                .name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.name.cmp(&right.name)),
            other => other,
        }
    });

    if entries.len() > MAX_DIRECTORY_ENTRIES {
        entries.truncate(MAX_DIRECTORY_ENTRIES);
        truncated = true;
    }

    Ok(DirectoryListing {
        path: normalized_path,
        entries,
        truncated,
    })
}

/// Reads a bounded, read-only UTF-8 preview of a regular file inside `repo_root`.
pub fn read_file_preview(repo_root: &Path, relative_file: &str) -> Result<FilePreview, AppError> {
    let requested = relative_file.trim();
    let (file_path, normalized_path) = resolve_confined_path(repo_root, requested, false)?;
    let filename = file_path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let sensitive = is_sensitive_filename(filename);

    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let handle = options.open(&file_path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            AppError::not_found("File does not exist")
        } else {
            AppError::new("Could not open file for preview")
        }
    })?;
    let metadata = handle
        .metadata()
        .map_err(|_| AppError::new("Could not inspect file metadata"))?;
    if !metadata.is_file() {
        return Err(AppError::new("Only regular files can be previewed"));
    }

    let size_bytes = metadata.len();
    let read_limit = MAX_PREVIEW_BYTES.saturating_add(1);
    let mut bytes = Vec::with_capacity(size_bytes.min(read_limit) as usize);
    handle
        .take(read_limit)
        .read_to_end(&mut bytes)
        .map_err(|_| AppError::new("Could not read file contents"))?;

    let truncated = (bytes.len() as u64) > MAX_PREVIEW_BYTES || size_bytes > MAX_PREVIEW_BYTES;
    if (bytes.len() as u64) > MAX_PREVIEW_BYTES {
        bytes.truncate(MAX_PREVIEW_BYTES as usize);
    }

    if bytes.contains(&0) {
        return Ok(FilePreview {
            path: normalized_path,
            size_bytes,
            binary: true,
            truncated: false,
            sensitive,
            content: String::new(),
        });
    }

    match decode_utf8_preview(bytes, truncated) {
        Some(content) => Ok(FilePreview {
            path: normalized_path,
            size_bytes,
            binary: false,
            truncated,
            sensitive,
            content,
        }),
        None => Ok(FilePreview {
            path: normalized_path,
            size_bytes,
            binary: true,
            truncated: false,
            sensitive,
            content: String::new(),
        }),
    }
}

fn decode_utf8_preview(mut bytes: Vec<u8>, truncated: bool) -> Option<String> {
    match String::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(error) if truncated => {
            let valid_up_to = error.utf8_error().valid_up_to();
            let err_len = error.utf8_error().error_len();
            bytes = error.into_bytes();
            // Only trim an incomplete trailing UTF-8 sequence split across the truncation boundary.
            if err_len.is_none() && bytes.len().saturating_sub(valid_up_to) <= 3 {
                bytes.truncate(valid_up_to);
                String::from_utf8(bytes).ok()
            } else {
                None
            }
        }
        Err(_) => None,
    }
}
