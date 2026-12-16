use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs_util::{read_bounded_utf8, BoundedRead};
use crate::remote_snapshot::roots_match;

/// Filename written atomically by the decoupled `repo-observatory-remote` companion inside
/// Repo Observatory's application data directory.
pub const REMOTE_EVENTS_FILE: &str = "remote-events.json";

/// Only `schemaVersion: 1` payloads are accepted.
pub const REMOTE_EVENTS_SCHEMA_VERSION: u32 = 1;

/// Maximum accepted file size for `remote-events.json` (1 MiB, matching the companion's bound).
pub const MAX_REMOTE_EVENTS_BYTES: u64 = 1024 * 1024;

/// Maximum number of transition events retained defensively on load (matching the companion cap).
pub const MAX_REMOTE_EVENTS: usize = 200;

const MAX_URL_CHARS: usize = 512;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EventSeverity {
    Info,
    Warning,
    Critical,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEventKind {
    DriftDetected,
    DriftResolved,
    UpstreamGone,
    SubmoduleDrifted,
    CiFailed,
    CiFailureChanged,
    CiRecovered,
    MergeRequestOpened,
    MergeRequestClosed,
    MergeRequestConflicts,
    MergeRequestUnresolvedIncreased,
    ReleasePublished,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Structured projection of `RemoteEvent.details`. Extra companion keys are silently ignored so
/// additive `schemaVersion: 1` updates stay forward-compatible while keeping the IPC contract
/// strictly typed.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoteEventDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_remote_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submodule_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed_jobs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub previous_failed_jobs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_unresolved: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unresolved_discussions: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEvent {
    pub id: String,
    pub detected_at: String,
    #[serde(default)]
    pub kind: RemoteEventKind,
    #[serde(default)]
    pub severity: EventSeverity,
    pub repository_id: String,
    pub repository_name: String,
    pub relative_path: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<RemoteEventDetails>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEventsLog {
    pub schema_version: u32,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default)]
    pub events: Vec<RemoteEvent>,
}

/// Returns the expected path of `remote-events.json` inside `data_dir`.
pub fn events_path(data_dir: &Path) -> PathBuf {
    data_dir.join(REMOTE_EVENTS_FILE)
}

/// Reads and validates `remote-events.json` strictly offline and read-only.
///
/// Returns `None` without error when the file is absent, non-regular, exceeds the 1 MiB bound,
/// contains invalid JSON, declares an unsupported `schemaVersion`, or targets a different root
/// than `active_root`.
pub fn load_remote_events(data_dir: &Path, active_root: Option<&Path>) -> Option<RemoteEventsLog> {
    let active_root = active_root?;
    let path = events_path(data_dir);
    let raw = match read_bounded_utf8(&path, MAX_REMOTE_EVENTS_BYTES) {
        BoundedRead::Text(text) => text,
        BoundedRead::Missing
        | BoundedRead::NotRegular
        | BoundedRead::TooLarge
        | BoundedRead::Unreadable => return None,
    };
    let mut log: RemoteEventsLog = serde_json::from_str(&raw).ok()?;
    if log.schema_version != REMOTE_EVENTS_SCHEMA_VERSION {
        return None;
    }
    let log_root = log.root.as_deref()?;
    if !roots_match(log_root, active_root) {
        return None;
    }
    if log.events.len() > MAX_REMOTE_EVENTS {
        log.events.truncate(MAX_REMOTE_EVENTS);
    }
    for event in &mut log.events {
        if let Some(details) = event.details.as_mut() {
            details.url = details.url.as_deref().and_then(sanitize_web_url);
        }
    }
    Some(log)
}

/// Accepts only credential-free `http://` or `https://` URLs with no control characters.
fn sanitize_web_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_URL_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_valid_events_and_sanitizes_urls_and_unknown_variants() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = crate::platform::canonicalize_path(workspace).unwrap();

        let payload = serde_json::json!({
            "schemaVersion": 1,
            "updatedAt": "2026-12-10T10:15:00.000Z",
            "root": workspace.to_string_lossy(),
            "events": [
                {
                    "id": "0123456789abcdef",
                    "detectedAt": "2026-12-10T10:15:00.000Z",
                    "kind": "ciFailed",
                    "severity": "critical",
                    "repositoryId": "aaaaaaaaaaaaaaaaaaaa",
                    "repositoryName": "aurora-api",
                    "relativePath": "aurora-api",
                    "summary": "Default-branch CI failed on main (unit-tests)",
                    "details": {
                        "branch": "main",
                        "sha": "1111111111111111111111111111111111111111",
                        "failedJobs": ["unit-tests"],
                        "url": "https://gitlab.example.com/org/aurora-api/-/pipelines/42",
                        "futureFieldIgnored": true
                    }
                },
                {
                    "id": "fedcba9876543210",
                    "detectedAt": "2026-12-10T10:10:00.000Z",
                    "kind": "futureEventKindV04",
                    "severity": "futureSeverity",
                    "repositoryId": "aaaaaaaaaaaaaaaaaaaa",
                    "repositoryName": "aurora-api",
                    "relativePath": "aurora-api",
                    "summary": "Additive future event",
                    "details": {
                        "url": "https://token@gitlab.example.com/secret"
                    }
                },
                {
                    "id": "1111222233334444",
                    "detectedAt": "2026-12-10T10:05:00.000Z",
                    "kind": "releasePublished",
                    "severity": "info",
                    "repositoryId": "aaaaaaaaaaaaaaaaaaaa",
                    "repositoryName": "aurora-api",
                    "relativePath": "aurora-api",
                    "summary": "New release published: v1.2.0",
                    "details": {
                        "tag": "v1.2.0",
                        "url": "javascript:alert(1)"
                    }
                }
            ]
        });
        std::fs::write(
            events_path(temp.path()),
            serde_json::to_vec(&payload).unwrap(),
        )
        .unwrap();

        let loaded = load_remote_events(temp.path(), Some(&workspace)).expect("valid events log");
        assert_eq!(loaded.events.len(), 3);
        assert_eq!(loaded.events[0].kind, RemoteEventKind::CiFailed);
        assert_eq!(loaded.events[0].severity, EventSeverity::Critical);
        assert_eq!(
            loaded.events[0]
                .details
                .as_ref()
                .and_then(|d| d.url.as_deref()),
            Some("https://gitlab.example.com/org/aurora-api/-/pipelines/42")
        );
        assert_eq!(loaded.events[1].kind, RemoteEventKind::Unknown);
        assert_eq!(loaded.events[1].severity, EventSeverity::Unknown);
        assert_eq!(
            loaded.events[1]
                .details
                .as_ref()
                .and_then(|d| d.url.as_deref()),
            None
        );
        assert_eq!(
            loaded.events[2]
                .details
                .as_ref()
                .and_then(|d| d.url.as_deref()),
            None
        );
    }

    #[test]
    fn rejects_wrong_schema_root_mismatch_oversized_and_caps_events() {
        let temp = tempfile::TempDir::new().unwrap();
        let ws_a = temp.path().join("a");
        let ws_b = temp.path().join("b");
        std::fs::create_dir_all(&ws_a).unwrap();
        std::fs::create_dir_all(&ws_b).unwrap();
        let ws_a = crate::platform::canonicalize_path(ws_a).unwrap();
        let ws_b = crate::platform::canonicalize_path(ws_b).unwrap();

        // Missing file -> None
        assert!(load_remote_events(temp.path(), Some(&ws_a)).is_none());

        // Unsupported schemaVersion -> None
        let bad_schema = serde_json::json!({
            "schemaVersion": 2,
            "updatedAt": "2026-12-10T10:15:00.000Z",
            "root": ws_a.to_string_lossy(),
            "events": []
        });
        std::fs::write(
            events_path(temp.path()),
            serde_json::to_vec(&bad_schema).unwrap(),
        )
        .unwrap();
        assert!(load_remote_events(temp.path(), Some(&ws_a)).is_none());

        // Caps > 200 events defensively and rejects mismatched root
        let many: Vec<_> = (0..220)
            .map(|idx| {
                serde_json::json!({
                    "id": format!("{idx:016x}"),
                    "detectedAt": "2026-12-10T10:15:00.000Z",
                    "kind": "driftDetected",
                    "severity": "warning",
                    "repositoryId": "aaaaaaaaaaaaaaaaaaaa",
                    "repositoryName": "alpha",
                    "relativePath": "alpha",
                    "summary": format!("Event {idx}")
                })
            })
            .collect();
        let valid_many = serde_json::json!({
            "schemaVersion": 1,
            "updatedAt": "2026-12-10T10:15:00.000Z",
            "root": ws_a.to_string_lossy(),
            "events": many
        });
        std::fs::write(
            events_path(temp.path()),
            serde_json::to_vec(&valid_many).unwrap(),
        )
        .unwrap();

        assert!(load_remote_events(temp.path(), Some(&ws_b)).is_none());
        let loaded = load_remote_events(temp.path(), Some(&ws_a)).expect("capped events");
        assert_eq!(loaded.events.len(), MAX_REMOTE_EVENTS);

        // Oversized (> 1 MiB) -> None
        std::fs::write(
            events_path(temp.path()),
            vec![b' '; (MAX_REMOTE_EVENTS_BYTES as usize) + 16],
        )
        .unwrap();
        assert!(load_remote_events(temp.path(), Some(&ws_a)).is_none());
    }
}
