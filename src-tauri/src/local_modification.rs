use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, SecondsFormat, Utc};

use crate::contracts::LocalModificationEstimate;

/// Metadata-only estimate. It never reads file contents, never follows a symlink component and
/// never consults Git history. Copied or checkout-preserved mtimes therefore remain unverified.
const MAX_CANDIDATE_PATHS: usize = 1_000;
const MAX_PATH_LENGTH: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModificationResult {
    pub estimate: Option<LocalModificationEstimate>,
    pub warnings: Vec<String>,
}

fn is_missing(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Rejects absolute paths, traversal, empty segments and `.git` metadata. Git reports
/// repository-relative paths, so anything else is untrusted.
pub fn is_safe_relative_path(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_PATH_LENGTH || value.contains('\0') {
        return false;
    }
    if Path::new(value).is_absolute() {
        return false;
    }
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    value.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && !segment.eq_ignore_ascii_case(".git")
    })
}

struct CandidateMtime {
    mtime_ms: Option<i64>,
    partial: bool,
}

/// Walks every parent with `lstat` so no symlink component is ever followed. Missing paths yield
/// no date without making the estimate partial; directories, symlinks, unreadable paths and
/// invalid dates are partial because they cannot be dated honestly.
fn read_candidate_mtime(repo: &Path, relative: &str) -> CandidateMtime {
    let segments: Vec<&str> = relative.split('/').collect();
    let mut current = repo.to_path_buf();
    for (index, segment) in segments.iter().enumerate() {
        current.push(segment);
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) => {
                return CandidateMtime {
                    mtime_ms: None,
                    partial: !is_missing(&error),
                };
            }
        };
        if metadata.file_type().is_symlink() {
            return CandidateMtime {
                mtime_ms: None,
                partial: true,
            };
        }
        if index + 1 < segments.len() {
            if !metadata.is_dir() {
                return CandidateMtime {
                    mtime_ms: None,
                    partial: true,
                };
            }
            continue;
        }
        if !metadata.is_file() {
            return CandidateMtime {
                mtime_ms: None,
                partial: true,
            };
        }
        let modified = match metadata.modified() {
            Ok(modified) => modified,
            Err(_) => {
                return CandidateMtime {
                    mtime_ms: None,
                    partial: true,
                };
            }
        };
        let duration = match modified.duration_since(UNIX_EPOCH) {
            Ok(duration) => duration,
            Err(_) => {
                return CandidateMtime {
                    mtime_ms: None,
                    partial: true,
                };
            }
        };
        let Ok(mtime_ms) = i64::try_from(duration.as_millis()) else {
            return CandidateMtime {
                mtime_ms: None,
                partial: true,
            };
        };
        return CandidateMtime {
            mtime_ms: Some(mtime_ms),
            partial: false,
        };
    }
    CandidateMtime {
        mtime_ms: None,
        partial: false,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

fn iso_millis(millis: i64) -> Option<String> {
    let date: DateTime<Utc> = DateTime::from_timestamp_millis(millis)?;
    Some(date.to_rfc3339_opts(SecondsFormat::Millis, true))
}

pub fn estimate_local_modification(
    repo: &Path,
    relative_paths: &[String],
) -> LocalModificationResult {
    let mut latest_ms: Option<i64> = None;
    let mut partial = false;
    let mut skipped = 0_u64;
    let mut future = 0_u64;
    let mut beyond_budget = 0_u64;
    let mut considered = 0_usize;

    for relative in relative_paths {
        if considered >= MAX_CANDIDATE_PATHS {
            beyond_budget += 1;
            continue;
        }
        considered += 1;
        if !is_safe_relative_path(relative) {
            skipped += 1;
            continue;
        }
        let candidate = read_candidate_mtime(repo, relative);
        if candidate.partial {
            skipped += 1;
        }
        let Some(mtime_ms) = candidate.mtime_ms else {
            continue;
        };
        if mtime_ms > now_ms() {
            future += 1;
            continue;
        }
        if latest_ms.map_or(true, |latest| mtime_ms > latest) {
            latest_ms = Some(mtime_ms);
        }
    }

    let mut warnings = Vec::new();
    if beyond_budget > 0 {
        partial = true;
        warnings.push(format!(
            "Local modification estimate is partial: only the first {MAX_CANDIDATE_PATHS} changed paths were considered"
        ));
    }
    if skipped > 0 {
        partial = true;
        warnings.push(format!(
            "Local modification estimate is partial: {skipped} changed path(s) were skipped (symlink, unsupported type, unreadable or invalid)"
        ));
    }
    if future > 0 {
        partial = true;
        warnings.push(format!(
            "Local modification estimate ignored {future} future-dated file(s)"
        ));
    }

    let estimate = latest_ms
        .and_then(iso_millis)
        .map(|at| LocalModificationEstimate { at, partial });
    LocalModificationResult { estimate, warnings }
}
