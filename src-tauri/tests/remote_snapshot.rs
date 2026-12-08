use std::fs;
use std::path::Path;

use repo_observatory::remote_snapshot::{
    load_remote_snapshot, roots_match, snapshot_path, CiState, FetchStatus, ForgeProvider,
    HostStatus, ReviewState, MAX_REMOTE_SNAPSHOT_BYTES, REMOTE_SNAPSHOT_SCHEMA_VERSION,
};
use serde_json::{json, Value};

fn sample_snapshot_json(root: &Path, schema_version: u32) -> Value {
    json!({
        "schemaVersion": schema_version,
        "generatedAt": "2026-12-08T21:00:00.000Z",
        "root": root.to_string_lossy(),
        "hosts": {
            "gitlab.example.com": {
                "provider": "gitlab",
                "apiUrl": "https://gitlab.example.com/api/v4",
                "status": "ok",
                "checkedAt": "2026-12-08T21:00:00.000Z",
                "consecutiveFailures": 0
            },
            "github.com": {
                "provider": "github",
                "status": "degraded",
                "checkedAt": "2026-12-08T20:55:00.000Z",
                "consecutiveFailures": 2,
                "message": "rate limited"
            }
        },
        "repositories": {
            "0123456789abcdef0123": {
                "repositoryId": "0123456789abcdef0123",
                "name": "alpha",
                "relativePath": "alpha",
                "remoteName": "origin",
                "remoteHost": "gitlab.example.com",
                "provider": "gitlab",
                "projectPath": "team/alpha",
                "probe": {
                    "checkedAt": "2026-12-08T20:58:00.000Z",
                    "defaultBranch": "main",
                    "remoteHeadSha": "1111111111111111111111111111111111111111",
                    "localTrackingSha": "2222222222222222222222222222222222222222",
                    "currentBranch": "feat/reader",
                    "currentUpstream": "origin/feat/reader",
                    "currentRemoteSha": "3333333333333333333333333333333333333333",
                    "currentLocalTrackingSha": "3333333333333333333333333333333333333333",
                    "upstreamGone": false,
                    "drifted": true,
                    "remoteBranchCount": 5,
                    "latestTag": "v1.4.0"
                },
                "fetch": {
                    "fetchedAt": "2026-12-08T20:59:00.000Z",
                    "status": "updated",
                    "updatedRefs": 2,
                    "prunedRefs": 1
                },
                "forge": {
                    "syncedAt": "2026-12-08T20:59:30.000Z",
                    "webUrl": "https://gitlab.example.com/team/alpha",
                    "defaultBranch": "main",
                    "openRequests": [
                        {
                            "number": 42,
                            "title": "Add offline snapshot reader",
                            "sourceBranch": "feat/reader",
                            "targetBranch": "main",
                            "author": "dev",
                            "draft": true,
                            "reviewState": "changesRequested",
                            "hasConflicts": true,
                            "ciStatus": "failed",
                            "unresolvedDiscussions": 2,
                            "updatedAt": "2026-12-08T20:40:00.000Z",
                            "url": "https://gitlab.example.com/team/alpha/-/merge_requests/42"
                        }
                    ],
                    "defaultBranchCi": {
                        "status": "failed",
                        "sha": "1111111111111111111111111111111111111111",
                        "updatedAt": "2026-12-08T20:50:00.000Z",
                        "url": "https://gitlab.example.com/team/alpha/-/pipelines/99",
                        "failedJobs": ["rust-check", "lint"]
                    },
                    "latestRemoteCommits": [
                        {
                            "sha": "1111111111111111111111111111111111111111",
                            "shortSha": "1111111",
                            "subject": "feat: ship reader",
                            "author": "dev",
                            "committedAt": "2026-12-08T20:30:00.000Z"
                        }
                    ],
                    "latestRelease": {
                        "tag": "v1.4.0",
                        "name": "Release 1.4.0",
                        "publishedAt": "2026-12-01T12:00:00.000Z",
                        "url": "https://gitlab.example.com/team/alpha/-/releases/v1.4.0"
                    }
                }
            }
        }
    })
}

#[test]
fn missing_snapshot_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir_all(&root).unwrap();
    assert!(load_remote_snapshot(dir.path(), Some(&root)).is_none());
    assert!(load_remote_snapshot(dir.path(), None).is_none());
}

#[test]
fn valid_snapshot_deserializes_and_round_trips_camel_case() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir_all(&root).unwrap();

    let payload = sample_snapshot_json(&root, REMOTE_SNAPSHOT_SCHEMA_VERSION);
    fs::write(snapshot_path(dir.path()), serde_json::to_vec_pretty(&payload).unwrap()).unwrap();

    let loaded = load_remote_snapshot(dir.path(), Some(&root)).expect("valid snapshot");
    assert_eq!(loaded.schema_version, 1);
    assert_eq!(loaded.hosts.len(), 2);
    assert_eq!(loaded.hosts["gitlab.example.com"].status, HostStatus::Ok);
    assert_eq!(loaded.hosts["github.com"].status, HostStatus::Degraded);

    let repo = loaded
        .repositories
        .get("0123456789abcdef0123")
        .expect("repo entry");
    assert_eq!(repo.provider, ForgeProvider::GitLab);
    let probe = repo.probe.as_ref().unwrap();
    assert!(probe.drifted);
    assert!(!probe.upstream_gone);
    assert_eq!(probe.remote_branch_count, 5);
    assert_eq!(probe.latest_tag.as_deref(), Some("v1.4.0"));

    let fetch = repo.fetch.as_ref().unwrap();
    assert_eq!(fetch.status, FetchStatus::Updated);
    assert_eq!(fetch.updated_refs, 2);
    assert_eq!(fetch.pruned_refs, 1);

    let forge = repo.forge.as_ref().unwrap();
    assert_eq!(forge.open_requests.len(), 1);
    let mr = &forge.open_requests[0];
    assert_eq!(mr.number, 42);
    assert!(mr.draft);
    assert!(mr.has_conflicts);
    assert_eq!(mr.review_state, ReviewState::ChangesRequested);
    assert_eq!(mr.ci_status, CiState::Failed);
    assert_eq!(mr.unresolved_discussions, Some(2));

    let ci = forge.default_branch_ci.as_ref().unwrap();
    assert_eq!(ci.status, CiState::Failed);
    assert_eq!(ci.failed_jobs, vec!["rust-check", "lint"]);
    assert_eq!(forge.latest_remote_commits.len(), 1);
    assert_eq!(forge.latest_release.as_ref().unwrap().tag, "v1.4.0");

    let serialized: Value = serde_json::to_value(&loaded).unwrap();
    assert_eq!(serialized["schemaVersion"], json!(1));
    assert_eq!(
        serialized["repositories"]["0123456789abcdef0123"]["forge"]["defaultBranchCi"]["failedJobs"],
        json!(["rust-check", "lint"])
    );
    assert_eq!(
        serialized["repositories"]["0123456789abcdef0123"]["forge"]["openRequests"][0]["reviewState"],
        json!("changesRequested")
    );
}

#[test]
fn rejects_corrupted_wrong_schema_wrong_root_directory_and_oversized() {
    let dir = tempfile::tempdir().unwrap();
    let root_a = dir.path().join("workspace-a");
    let root_b = dir.path().join("workspace-b");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    let path = snapshot_path(dir.path());

    // Corrupted JSON
    fs::write(&path, "{not valid json").unwrap();
    assert!(load_remote_snapshot(dir.path(), Some(&root_a)).is_none());

    // Wrong schemaVersion
    let v2 = sample_snapshot_json(&root_a, 2);
    fs::write(&path, serde_json::to_vec(&v2).unwrap()).unwrap();
    assert!(load_remote_snapshot(dir.path(), Some(&root_a)).is_none());

    // Different root
    let v1 = sample_snapshot_json(&root_a, 1);
    fs::write(&path, serde_json::to_vec(&v1).unwrap()).unwrap();
    assert!(load_remote_snapshot(dir.path(), Some(&root_b)).is_none());

    // Missing root field in snapshot
    let mut no_root = sample_snapshot_json(&root_a, 1);
    no_root.as_object_mut().unwrap().remove("root");
    fs::write(&path, serde_json::to_vec(&no_root).unwrap()).unwrap();
    assert!(load_remote_snapshot(dir.path(), Some(&root_a)).is_none());

    // Non-regular path (directory)
    fs::remove_file(&path).unwrap();
    fs::create_dir_all(&path).unwrap();
    assert!(load_remote_snapshot(dir.path(), Some(&root_a)).is_none());
    fs::remove_dir_all(&path).unwrap();

    // Oversized file (> 8 MiB)
    let oversized = vec![b' '; (MAX_REMOTE_SNAPSHOT_BYTES + 1) as usize];
    fs::write(&path, oversized).unwrap();
    assert!(load_remote_snapshot(dir.path(), Some(&root_a)).is_none());
}

#[test]
fn accepts_trailing_slash_root_and_unknown_future_enum_values() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir_all(&root).unwrap();

    let trailing = format!("{}/", root.to_string_lossy());
    assert!(roots_match(&trailing, &root));

    let future_enums = json!({
        "schemaVersion": 1,
        "generatedAt": "2026-12-08T21:00:00.000Z",
        "root": trailing,
        "hosts": {
            "custom.host": {
                "provider": "bitbucket",
                "status": "throttled",
                "checkedAt": "2026-12-08T21:00:00.000Z",
                "consecutiveFailures": 1
            }
        },
        "repositories": {
            "aaaaaaaaaaaaaaaaaaaa": {
                "repositoryId": "aaaaaaaaaaaaaaaaaaaa",
                "name": "beta",
                "relativePath": "beta",
                "provider": "forgejo",
                "fetch": {
                    "fetchedAt": "2026-12-08T21:00:00.000Z",
                    "status": "deferred",
                    "updatedRefs": 0,
                    "prunedRefs": 0
                },
                "forge": {
                    "syncedAt": "2026-12-08T21:00:00.000Z",
                    "openRequests": [
                        {
                            "number": 7,
                            "title": "Future enum test",
                            "sourceBranch": "feat/x",
                            "targetBranch": "main",
                            "reviewState": "commented",
                            "ciStatus": "manual"
                        }
                    ]
                }
            }
        }
    });
    fs::write(
        snapshot_path(dir.path()),
        serde_json::to_vec(&future_enums).unwrap(),
    )
    .unwrap();

    let loaded = load_remote_snapshot(dir.path(), Some(&root)).expect("forward-compatible load");
    assert_eq!(loaded.hosts["custom.host"].provider, ForgeProvider::Git);
    assert_eq!(loaded.hosts["custom.host"].status, HostStatus::Unknown);
    let repo = &loaded.repositories["aaaaaaaaaaaaaaaaaaaa"];
    assert_eq!(repo.provider, ForgeProvider::Git);
    assert_eq!(repo.fetch.as_ref().unwrap().status, FetchStatus::Unknown);
    let req = &repo.forge.as_ref().unwrap().open_requests[0];
    assert_eq!(req.review_state, ReviewState::Unknown);
    assert_eq!(req.ci_status, CiState::Unknown);
}
