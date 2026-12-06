use std::collections::HashSet;
use std::path::Path;

use crate::contracts::{BranchHygieneSummary, LocalBranchInfo, WorktreeInfo};
use crate::git;
use crate::metadata::GitMetadata;

pub const MAX_LOCAL_BRANCHES: usize = 100;
const BRANCHES_MAX_BYTES: usize = 256 * 1024;
const MAX_FIELD_CHARS: usize = 256;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BranchInspection {
    pub summary: BranchHygieneSummary,
    pub branches: Vec<LocalBranchInfo>,
    pub base_ref: Option<String>,
    pub truncated: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UpstreamTrack {
    pub gone: bool,
    pub ahead: u64,
    pub behind: u64,
}

fn sanitize_branch_field(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let trimmed = cleaned.trim();
    let mut chars = trimmed.chars();
    let bounded: String = chars.by_ref().take(MAX_FIELD_CHARS).collect();
    bounded
}

/// Parses Git's `%(upstream:track)` output under `LC_ALL=C` (e.g. `[gone]`, `[ahead 3]`,
/// `[behind 2]`, `[ahead 3, behind 2]`).
pub fn parse_upstream_track(track: &str) -> UpstreamTrack {
    let trimmed = track.trim();
    let Some(inner) = trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    else {
        return UpstreamTrack::default();
    };
    let mut parsed = UpstreamTrack::default();
    for token in inner.split(',') {
        let token = token.trim();
        if token == "gone" {
            parsed.gone = true;
        } else if let Some(rest) = token.strip_prefix("ahead ") {
            if let Ok(count) = rest.trim().parse::<u64>() {
                parsed.ahead = count;
            }
        } else if let Some(rest) = token.strip_prefix("behind ") {
            if let Ok(count) = rest.trim().parse::<u64>() {
                parsed.behind = count;
            }
        }
    }
    parsed
}

/// Parses bounded `git for-each-ref` output produced with
/// `--format=%(HEAD)%1f%(refname:short)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track)%1f%(committerdate:iso-strict)%00`.
pub fn parse_local_branches(output: &str, max_branches: usize) -> (Vec<LocalBranchInfo>, bool) {
    let mut branches = Vec::new();
    let mut truncated = false;
    for raw_record in output.split('\0') {
        let record = raw_record.trim_start_matches(['\n', '\r']);
        if record.is_empty() {
            continue;
        }
        let mut fields = record.splitn(6, '\x1f');
        let Some(head_marker) = fields.next() else {
            continue;
        };
        let Some(raw_name) = fields.next() else {
            continue;
        };
        let Some(raw_short_hash) = fields.next() else {
            continue;
        };
        let raw_upstream = fields.next().unwrap_or("");
        let raw_track = fields.next().unwrap_or("");
        let raw_committed_at = fields.next().unwrap_or("");

        let name = sanitize_branch_field(raw_name);
        if name.is_empty() {
            continue;
        }
        if branches.len() >= max_branches {
            truncated = true;
            break;
        }

        let short_hash = sanitize_branch_field(raw_short_hash);
        let upstream = {
            let value = sanitize_branch_field(raw_upstream);
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        };
        let track = parse_upstream_track(raw_track);
        let committed_at = {
            let value = sanitize_branch_field(raw_committed_at);
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        };
        let is_current = head_marker.trim() == "*";
        let is_agent_branch = name.starts_with("agent/");

        branches.push(LocalBranchInfo {
            name,
            short_hash,
            upstream,
            upstream_gone: track.gone,
            ahead: track.ahead,
            behind: track.behind,
            committed_at,
            is_current,
            is_agent_branch,
            merged_into_base: false,
            worktree_path: None,
        });
    }
    (branches, truncated)
}

pub fn attach_worktree_paths(inspection: &mut BranchInspection, worktrees: &[WorktreeInfo]) {
    for branch in &mut inspection.branches {
        if branch.is_current {
            branch.worktree_path = None;
            continue;
        }
        branch.worktree_path = worktrees
            .iter()
            .find(|worktree| {
                !worktree.is_bare
                    && !worktree.is_detached
                    && worktree.branch.as_deref() == Some(branch.name.as_str())
            })
            .map(|worktree| worktree.path.clone());
    }
    inspection.summary = summarize_branches(&inspection.branches, inspection.base_ref.as_deref());
}

fn select_base_ref(
    branches: &[LocalBranchInfo],
    has_main_ref: bool,
    has_master_ref: bool,
) -> Option<String> {
    if has_main_ref || branches.iter().any(|branch| branch.name == "main") {
        return Some("main".to_string());
    }
    if has_master_ref || branches.iter().any(|branch| branch.name == "master") {
        return Some("master".to_string());
    }
    branches
        .iter()
        .find(|branch| branch.is_current)
        .map(|branch| branch.name.clone())
}

fn summarize_branches(branches: &[LocalBranchInfo], base_ref: Option<&str>) -> BranchHygieneSummary {
    let mut merged_count = 0usize;
    let mut gone_count = 0usize;
    for branch in branches {
        if branch.merged_into_base
            && !branch.is_current
            && branch.worktree_path.is_none()
            && base_ref != Some(branch.name.as_str())
        {
            merged_count += 1;
        }
        if branch.upstream_gone {
            gone_count += 1;
        }
    }
    BranchHygieneSummary {
        local_count: branches.len(),
        merged_count,
        gone_count,
    }
}

async fn read_merged_branches(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    base_ref: &str,
) -> Option<HashSet<String>> {
    if git::validate_ref_syntax(base_ref).is_err() {
        return None;
    }
    let full_base = format!("refs/heads/{base_ref}");
    let output = git::run_git(
        repo,
        metadata,
        &[
            "for-each-ref",
            "--merged",
            &full_base,
            "--format=%(refname:short)",
            "refs/heads",
        ],
        git::GIT_TIMEOUT,
        BRANCHES_MAX_BYTES,
    )
    .await
    .ok()?;
    if output.timed_out || output.overflow || output.code != Some(0) {
        return None;
    }
    let merged = output
        .stdout
        .lines()
        .map(sanitize_branch_field)
        .filter(|name| !name.is_empty())
        .collect();
    Some(merged)
}

/// Inspects local branches under `refs/heads/` read-only using the hardened Git runner.
///
/// Runs a single bounded `for-each-ref` on every repository, and runs a conditional
/// `--merged <base>` check only when more than one local branch exists (zero extra Git cost
/// on single-branch repositories). Failures degrade cleanly to an empty `BranchInspection`.
pub async fn inspect_local_branches(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    has_main_ref: bool,
    has_master_ref: bool,
) -> BranchInspection {
    let count_arg = format!("--count={}", MAX_LOCAL_BRANCHES + 1);
    let output = match git::run_git(
        repo,
        metadata,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            &count_arg,
            "--format=%(HEAD)%1f%(refname:short)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track)%1f%(committerdate:iso-strict)%00",
            "refs/heads",
        ],
        git::GIT_TIMEOUT,
        BRANCHES_MAX_BYTES,
    )
    .await
    {
        Ok(output) => output,
        Err(_) => return BranchInspection::default(),
    };
    if output.timed_out || output.code != Some(0) {
        return BranchInspection::default();
    }

    let (mut branches, mut truncated) = parse_local_branches(&output.stdout, MAX_LOCAL_BRANCHES);
    if output.overflow {
        truncated = true;
    }

    let base_ref = select_base_ref(&branches, has_main_ref, has_master_ref);

    if branches.len() > 1 {
        if let Some(base) = base_ref.as_deref() {
            if let Some(merged_set) = read_merged_branches(repo, metadata, base).await {
                for branch in &mut branches {
                    if branch.name != base && merged_set.contains(&branch.name) {
                        branch.merged_into_base = true;
                    }
                }
            }
        }
    }

    let summary = summarize_branches(&branches, base_ref.as_deref());
    BranchInspection {
        summary,
        branches,
        base_ref,
        truncated,
    }
}
