use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use chrono::{DateTime, Utc};

use crate::contracts::{DiffResult, StashInfo};
use crate::error::AppError;
use crate::git::{diff_result_from, sanitize_commit_field};
use crate::metadata::GitMetadata;

pub const MAX_STASHES: usize = 50;
const MAX_STASH_REFLOG_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Default)]
pub struct StashInspection {
    pub stashes: Vec<StashInfo>,
    pub truncated: bool,
}

/// Zero-subprocess stash count read directly from `<common_dir>/refs/stash` and
/// `<common_dir>/logs/refs/stash` (capped at 256 KiB, symlinks ignored).
pub fn count_stashes(common_dir: &Path) -> usize {
    if !has_stash_ref(common_dir) {
        return 0;
    }
    match read_stash_reflog_lines(common_dir) {
        Some(lines) if !lines.is_empty() => lines.len(),
        _ => 1,
    }
}

/// Read-only stash list inspection. Uses `<common_dir>/logs/refs/stash` directly with zero
/// subprocesses; if `refs/stash` exists without a reflog (e.g. `core.logAllRefUpdates=false`),
/// reports the single tip entry from `refs/stash`.
pub fn inspect_stashes(common_dir: &Path) -> StashInspection {
    if !has_stash_ref(common_dir) {
        return StashInspection::default();
    }
    if let Some(lines) = read_stash_reflog_lines(common_dir) {
        if !lines.is_empty() {
            let truncated = lines.len() > MAX_STASHES;
            let mut stashes = Vec::with_capacity(lines.len().min(MAX_STASHES));
            // Reflog is oldest-first; `stash@{0}` is the newest (last) line.
            for (index, line) in lines.iter().rev().take(MAX_STASHES).enumerate() {
                if let Some(info) = parse_reflog_line(index, line) {
                    stashes.push(info);
                }
            }
            return StashInspection { stashes, truncated };
        }
    }

    // Fallback when `refs/stash` exists without a reflog file.
    let short_hash = read_regular_text(&common_dir.join("refs").join("stash"), 128)
        .map(|raw| raw.trim().chars().take(7).collect::<String>())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    StashInspection {
        stashes: vec![StashInfo {
            index: 0,
            reference: "stash@{0}".to_string(),
            short_hash,
            branch: None,
            message: "Saved stash (no reflog entry)".to_string(),
            created_at: None,
        }],
        truncated: false,
    }
}

/// Strictly read-only patch preview for a single stash entry (`stash@{index}`).
pub async fn stash_diff(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    index: usize,
) -> Result<DiffResult, AppError> {
    if index >= MAX_STASHES {
        return Err(AppError::new("Stash index exceeds the inspection limit"));
    }
    if let Some(meta) = metadata {
        let total = count_stashes(&meta.common_dir);
        if total == 0 || index >= total {
            return Err(AppError::not_found("Stash entry was not found"));
        }
    }
    let stash_ref = format!("stash@{{{index}}}");
    diff_result_from(
        repo,
        metadata,
        &[
            "stash",
            "show",
            "--patch",
            "--include-untracked",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            &stash_ref,
        ],
        false,
    )
    .await
}

fn has_stash_ref(common_dir: &Path) -> bool {
    let loose = common_dir.join("refs").join("stash");
    if fs::symlink_metadata(&loose)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
    {
        return true;
    }
    // Stash refs are normally loose, but `git pack-refs --all` can pack `refs/stash`.
    let packed = common_dir.join("packed-refs");
    if let Some(text) = read_regular_text(&packed, 512 * 1024) {
        return text.lines().any(|line| {
            let trimmed = line.trim();
            !trimmed.starts_with('#')
                && !trimmed.starts_with('^')
                && trimmed.ends_with(" refs/stash")
        });
    }
    false
}

fn read_stash_reflog_lines(common_dir: &Path) -> Option<Vec<String>> {
    let path = common_dir.join("logs").join("refs").join("stash");
    let text = read_regular_text(&path, MAX_STASH_REFLOG_BYTES)?;
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.trim().is_empty())
        .map(ToString::to_string)
        .collect();
    Some(lines)
}

fn read_regular_text(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > max_bytes {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut bytes = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > max_bytes {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Parses a single Git reflog line:
/// `<old_oid> <new_oid> <name> <email> <unix_secs> <tz>\t<message>`
fn parse_reflog_line(index: usize, line: &str) -> Option<StashInfo> {
    let (header, raw_message) = line.split_once('\t')?;
    let mut tokens = header.split_whitespace();
    let _old_oid = tokens.next()?;
    let new_oid = tokens.next()?;
    if new_oid.len() < 7 || !new_oid.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let short_hash: String = new_oid.chars().take(7).collect();

    // Timestamp sits right before the trailing timezone offset (`+0100` / `-0500`).
    let rev_tokens: Vec<&str> = header.split_whitespace().collect();
    let created_at = rev_tokens
        .len()
        .checked_sub(2)
        .and_then(|pos| rev_tokens.get(pos))
        .and_then(|raw| raw.parse::<i64>().ok())
        .and_then(|secs| DateTime::<Utc>::from_timestamp(secs, 0))
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));

    let clean_msg = sanitize_commit_field(raw_message, 160);
    let (branch, message) = split_stash_branch(&clean_msg);

    Some(StashInfo {
        index,
        reference: format!("stash@{{{index}}}"),
        short_hash,
        branch,
        message,
        created_at,
    })
}

fn split_stash_branch(message: &str) -> (Option<String>, String) {
    for prefix in ["WIP on ", "On "] {
        if let Some(rest) = message.strip_prefix(prefix) {
            if let Some((branch, detail)) = rest.split_once(':') {
                let branch_trimmed = branch.trim();
                let detail_trimmed = detail.trim();
                if !branch_trimmed.is_empty() {
                    let final_msg = if detail_trimmed.is_empty() {
                        message.to_string()
                    } else {
                        detail_trimmed.to_string()
                    };
                    return (Some(branch_trimmed.to_string()), final_msg);
                }
            }
        }
    }
    (None, message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parses_stash_reflog_newest_first_with_branch_and_timestamp() {
        let dir = tempdir().unwrap();
        let common = dir.path();
        fs::create_dir_all(common.join("refs")).unwrap();
        fs::create_dir_all(common.join("logs").join("refs")).unwrap();
        fs::write(
            common.join("refs").join("stash"),
            "bbbbbbb1234567890abcdef1234567890abcdef0\n",
        )
        .unwrap();
        fs::write(
            common.join("logs").join("refs").join("stash"),
            concat!(
                "0000000000000000000000000000000000000000 aaaaaaa1234567890abcdef1234567890abcdef0 Arthur <a@example.com> 1765400000 +0100\tWIP on main: 1234abc first work\n",
                "aaaaaaa1234567890abcdef1234567890abcdef0 bbbbbbb1234567890abcdef1234567890abcdef0 Arthur <a@example.com> 1765403600 +0100\tOn agent/ux: save draft\n",
            ),
        )
        .unwrap();

        assert_eq!(count_stashes(common), 2);
        let inspection = inspect_stashes(common);
        assert!(!inspection.truncated);
        assert_eq!(inspection.stashes.len(), 2);

        assert_eq!(inspection.stashes[0].index, 0);
        assert_eq!(inspection.stashes[0].reference, "stash@{0}");
        assert_eq!(inspection.stashes[0].short_hash, "bbbbbbb");
        assert_eq!(inspection.stashes[0].branch.as_deref(), Some("agent/ux"));
        assert_eq!(inspection.stashes[0].message, "save draft");
        assert!(inspection.stashes[0].created_at.is_some());

        assert_eq!(inspection.stashes[1].index, 1);
        assert_eq!(inspection.stashes[1].reference, "stash@{1}");
        assert_eq!(inspection.stashes[1].short_hash, "aaaaaaa");
        assert_eq!(inspection.stashes[1].branch.as_deref(), Some("main"));
        assert_eq!(inspection.stashes[1].message, "1234abc first work");
    }

    #[test]
    fn missing_stash_ref_returns_zero_and_empty() {
        let dir = tempdir().unwrap();
        assert_eq!(count_stashes(dir.path()), 0);
        let inspection = inspect_stashes(dir.path());
        assert!(inspection.stashes.is_empty());
        assert!(!inspection.truncated);
    }
}
