use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs_util::{read_bounded_utf8, BoundedRead};
use crate::platform;
use crate::submodules::sanitize_remote_url;

/// Filename written atomically by the decoupled `repo-observatory-remote` companion inside
/// Repo Observatory's application data directory.
pub const REMOTE_SNAPSHOT_FILE: &str = "remote-snapshot.json";

/// Only `schemaVersion: 1` payloads are accepted.
pub const REMOTE_SNAPSHOT_SCHEMA_VERSION: u32 = 1;

/// Maximum accepted file size for `remote-snapshot.json` (8 MiB, matching the companion's bound).
pub const MAX_REMOTE_SNAPSHOT_BYTES: u64 = 8 * 1024 * 1024;

#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(rename_all = "lowercase")]
pub enum ForgeProvider {
    GitLab,
    GitHub,
    #[default]
    #[serde(other)]
    Git,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HostStatus {
    Ok,
    Degraded,
    Unreachable,
    AuthMissing,
    Skipped,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostHealth {
    #[serde(default)]
    pub provider: ForgeProvider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
    #[serde(default)]
    pub status: HostStatus,
    pub checked_at: String,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSnapshot {
    pub schema_version: u32,
    pub generated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default)]
    pub hosts: BTreeMap<String, HostHealth>,
    #[serde(default)]
    pub repositories: BTreeMap<String, RepoRemoteSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepoRemoteSnapshot {
    pub repository_id: String,
    pub name: String,
    pub relative_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_host: Option<String>,
    #[serde(default)]
    pub provider: ForgeProvider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ProbeInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch: Option<FetchInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<ForgeInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubmoduleProbeInfo {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_head_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_sha: Option<String>,
    #[serde(default)]
    pub drifted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_mismatch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProbeInfo {
    pub checked_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_head_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_tracking_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_upstream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_remote_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_local_tracking_sha: Option<String>,
    #[serde(default)]
    pub upstream_gone: bool,
    #[serde(default)]
    pub drifted: bool,
    #[serde(default)]
    pub remote_branch_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submodules: Vec<SubmoduleProbeInfo>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FetchStatus {
    Updated,
    UpToDate,
    SkippedLocked,
    SkippedNoRemote,
    SkippedUnreachable,
    Failed,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FetchInfo {
    pub fetched_at: String,
    #[serde(default)]
    pub status: FetchStatus,
    #[serde(default)]
    pub updated_refs: usize,
    #[serde(default)]
    pub pruned_refs: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CiState {
    Success,
    Failed,
    Running,
    Pending,
    Canceled,
    None,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    Pending,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenMergeRequest {
    pub number: u64,
    pub title: String,
    pub source_branch: String,
    pub target_branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub review_state: ReviewState,
    #[serde(default)]
    pub has_conflicts: bool,
    #[serde(default)]
    pub ci_status: CiState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved_discussions: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_current_branch: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_agent_branch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CiStatusInfo {
    #[serde(default)]
    pub status: CiState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_jobs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCommitInfo {
    pub sha: String,
    pub short_sha: String,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteReleaseInfo {
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ForgeInfo {
    pub synced_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub open_requests: Vec<OpenMergeRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch_ci: Option<CiStatusInfo>,
    #[serde(default)]
    pub latest_remote_commits: Vec<RemoteCommitInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_release: Option<RemoteReleaseInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
}

/// Returns the expected path of `remote-snapshot.json` inside `data_dir`.
pub fn snapshot_path(data_dir: &Path) -> PathBuf {
    data_dir.join(REMOTE_SNAPSHOT_FILE)
}

/// Reads and validates `remote-snapshot.json` strictly offline and read-only.
///
/// Returns `None` without error when the file is absent, non-regular, exceeds the 8 MiB bound,
/// contains invalid JSON, declares an unsupported `schemaVersion`, or targets a different root
/// than `active_root`.
pub fn load_remote_snapshot(data_dir: &Path, active_root: Option<&Path>) -> Option<RemoteSnapshot> {
    let active_root = active_root?;
    let path = snapshot_path(data_dir);
    let raw = match read_bounded_utf8(&path, MAX_REMOTE_SNAPSHOT_BYTES) {
        BoundedRead::Text(text) => text,
        BoundedRead::Missing
        | BoundedRead::NotRegular
        | BoundedRead::TooLarge
        | BoundedRead::Unreadable => return None,
    };
    let mut snapshot: RemoteSnapshot = serde_json::from_str(&raw).ok()?;
    if snapshot.schema_version != REMOTE_SNAPSHOT_SCHEMA_VERSION {
        return None;
    }
    let snapshot_root = snapshot.root.as_deref()?;
    if !roots_match(snapshot_root, active_root) {
        return None;
    }
    sanitize_snapshot(&mut snapshot);
    Some(snapshot)
}

fn sanitize_snapshot(snapshot: &mut RemoteSnapshot) {
    for repo in snapshot.repositories.values_mut() {
        if let Some(probe) = repo.probe.as_mut() {
            for submodule in &mut probe.submodules {
                submodule.url = sanitize_remote_url(&submodule.url).unwrap_or_default();
            }
        }
    }
}

/// Checks whether a serialized snapshot root refers to the same directory as `active_root`.
pub fn roots_match(snapshot_root: &str, active_root: &Path) -> bool {
    let trimmed = snapshot_root.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return false;
    }
    let left = normalize_root_for_comparison(Path::new(trimmed));
    let right = normalize_root_for_comparison(active_root);
    #[cfg(windows)]
    {
        platform::path_is_within(&left, &right) && platform::path_is_within(&right, &left)
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

fn normalize_root_for_comparison(path: &Path) -> PathBuf {
    if let Ok(canonical) = platform::canonicalize_path(path) {
        return canonical;
    }
    let cleaned = match path.to_str() {
        Some(raw) => PathBuf::from(platform::strip_windows_verbatim_str(raw)),
        None => path.to_path_buf(),
    };
    cleaned.components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_v03_submodules_and_branch_flags_and_sanitizes_urls() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = crate::platform::canonicalize_path(workspace).unwrap();

        let payload = serde_json::json!({
            "schemaVersion": 1,
            "generatedAt": "2026-12-10T10:15:00.000Z",
            "root": workspace.to_string_lossy(),
            "hosts": {},
            "repositories": {
                "aaaaaaaaaaaaaaaaaaaa": {
                    "repositoryId": "aaaaaaaaaaaaaaaaaaaa",
                    "name": "aurora-api",
                    "relativePath": "aurora-api",
                    "provider": "gitlab",
                    "probe": {
                        "checkedAt": "2026-12-10T10:15:00.000Z",
                        "upstreamGone": false,
                        "drifted": false,
                        "remoteBranchCount": 4,
                        "submodules": [
                            {
                                "name": "shared-core",
                                "path": "libs/shared-core",
                                "url": "https://oauth2:secret@gitlab.example.com/org/shared-core.git",
                                "remoteHost": "gitlab.example.com",
                                "targetBranch": "main",
                                "pinnedSha": "1111111111111111111111111111111111111111",
                                "localHeadSha": "1111111111111111111111111111111111111111",
                                "remoteSha": "2222222222222222222222222222222222222222",
                                "drifted": true,
                                "localMismatch": false
                            }
                        ]
                    },
                    "forge": {
                        "syncedAt": "2026-12-10T10:15:00.000Z",
                        "openRequests": [
                            {
                                "number": 42,
                                "title": "feat: sync telemetry",
                                "sourceBranch": "agent/telemetry",
                                "targetBranch": "main",
                                "draft": false,
                                "reviewState": "pending",
                                "hasConflicts": false,
                                "ciStatus": "success",
                                "unresolvedDiscussions": 2,
                                "isCurrentBranch": true,
                                "isAgentBranch": true
                            }
                        ],
                        "latestRemoteCommits": []
                    }
                }
            }
        });
        std::fs::write(
            snapshot_path(temp.path()),
            serde_json::to_vec(&payload).unwrap(),
        )
        .unwrap();

        let loaded = load_remote_snapshot(temp.path(), Some(&workspace)).expect("valid snapshot");
        let repo = &loaded.repositories["aaaaaaaaaaaaaaaaaaaa"];
        let sub = &repo.probe.as_ref().unwrap().submodules[0];
        assert_eq!(sub.path, "libs/shared-core");
        assert_eq!(sub.url, "https://gitlab.example.com/org/shared-core.git");
        assert!(sub.drifted);
        assert!(!sub.local_mismatch);

        let mr = &repo.forge.as_ref().unwrap().open_requests[0];
        assert!(mr.is_current_branch);
        assert!(mr.is_agent_branch);
        assert_eq!(mr.unresolved_discussions, Some(2));
    }
}
