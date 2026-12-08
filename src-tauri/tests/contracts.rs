use std::path::Path;

use repo_observatory::contracts::{
    ActivityThreshold, FileChange, RepoGroup, RepositorySummary, Settings, Theme, WatcherStatus,
    WorkspaceSnapshot, WorktreeInfo,
};
use repo_observatory::git;
use serde_json::{json, Value};

#[test]
fn summary_serializes_camel_case_and_omits_optional_error() {
    let mut summary = git::failed_summary(Path::new("/tmp/example"), "broken", false);
    let value: Value = serde_json::to_value(&summary).unwrap();
    assert_eq!(value["isAgentBranch"], json!(false));
    assert_eq!(value["isWorktree"], json!(false));
    assert!(value.get("is_agent_branch").is_none());
    assert!(value.get("worktrees").is_some());
    assert_eq!(value["activity"], Value::Null);
    assert_eq!(value["localModificationEstimate"], Value::Null);
    assert_eq!(value["error"], json!("broken"));
    for key in [
        "usesLegacyMaster",
        "behindUpstream",
        "hasDetachedHead",
        "canFastForward",
        "hasAgentsDoc",
    ] {
        assert_eq!(value["hygiene"][key], json!(false), "hygiene.{key}");
    }
    assert_eq!(value["branches"]["localCount"], json!(0));
    assert_eq!(value["branches"]["mergedCount"], json!(0));
    assert_eq!(value["branches"]["goneCount"], json!(0));

    summary.error = None;
    let value: Value = serde_json::to_value(&summary).unwrap();
    assert!(value.get("error").is_none());
    assert!(value.get("warnings").is_none());
    assert_eq!(value["branch"], json!("unknown"));
}

#[test]
fn file_change_omits_previous_path_when_absent() {
    let change = FileChange {
        path: "src/a.ts".to_string(),
        previous_path: None,
        status: "M".to_string(),
        staged: false,
        unstaged: true,
        untracked: false,
        conflicted: false,
        additions: 2,
        deletions: 1,
    };
    let value = serde_json::to_value(change).unwrap();
    assert!(value.get("previousPath").is_none());
    assert_eq!(value["path"], json!("src/a.ts"));

    let renamed = FileChange {
        path: "src/b.ts".to_string(),
        previous_path: Some("src/a.ts".to_string()),
        status: "R".to_string(),
        staged: true,
        unstaged: false,
        untracked: false,
        conflicted: false,
        additions: 0,
        deletions: 0,
    };
    let value = serde_json::to_value(renamed).unwrap();
    assert_eq!(value["previousPath"], json!("src/a.ts"));
}

#[test]
fn workspace_snapshot_exposes_monotonic_revision() {
    let snapshot = WorkspaceSnapshot {
        revision: 7,
        root: None,
        repositories: Vec::new(),
        non_git_folders: Vec::new(),
        warnings: Vec::new(),
        scanned_at: None,
    };
    let value = serde_json::to_value(snapshot).unwrap();
    assert_eq!(value["revision"], serde_json::json!(7));
    assert_eq!(value["nonGitFolders"], serde_json::json!([]));
}

#[test]
fn settings_and_watcher_status_match_frontend_contract() {
    let settings = Settings {
        root: None,
        show_tray_icon: true,
        activity_threshold: ActivityThreshold::OneDay,
        theme: Theme::System,
        excluded_folders: vec!["node_modules".to_string()],
        pinned_repos: vec!["0123456789abcdef0123".to_string()],
        repo_groups: vec![RepoGroup {
            id: "core".to_string(),
            name: "Core".to_string(),
            root: "/tmp/core".to_string(),
            repos: vec!["repo-one".to_string()],
            note: None,
        }],
        ..Settings::default()
    };
    let value = serde_json::to_value(settings).unwrap();
    assert_eq!(value["activityThreshold"], json!("24h"));
    assert_eq!(value["showTrayIcon"], json!(true));
    assert_eq!(value["theme"], json!("system"));
    assert_eq!(value["radarSort"], json!("priority"));
    assert_eq!(value["preferredEditor"], json!("auto"));
    #[cfg(target_os = "macos")]
    assert_eq!(value["playbookTarget"], json!("tern"));
    #[cfg(not(target_os = "macos"))]
    assert_eq!(value["playbookTarget"], json!("clipboard"));
    assert_eq!(value["recentRoots"], json!([]));
    assert_eq!(value["root"], Value::Null);
    assert_eq!(value["excludedFolders"], json!(["node_modules"]));
    assert_eq!(value["pinnedRepos"], json!(["0123456789abcdef0123"]));
    assert_eq!(
        value["repoGroups"],
        json!([{
            "id": "core",
            "name": "Core",
            "root": "/tmp/core",
            "repos": ["repo-one"]
        }])
    );
    assert_eq!(value["watchWorkspace"], json!(true));
    assert_eq!(value["detectLocalAgents"], json!(true));

    let status = WatcherStatus::default();
    let value = serde_json::to_value(status).unwrap();
    assert_eq!(value["active"], json!(false));
    assert_eq!(value["watchingRoot"], Value::Null);
    assert_eq!(value["lastEventAt"], Value::Null);
    assert_eq!(value["error"], Value::Null);
}

#[test]
fn worktree_info_allows_null_branch_when_detached() {
    let info = WorktreeInfo {
        path: "/tmp/worktree".to_string(),
        branch: None,
        head: "a".repeat(40),
        is_main: false,
        is_bare: false,
        is_detached: true,
        prunable: false,
        outside_root: false,
    };
    let value = serde_json::to_value(info).unwrap();
    assert_eq!(value["branch"], Value::Null);
    assert_eq!(value["isMain"], json!(false));
    assert_eq!(value["isDetached"], json!(true));
    assert_eq!(value["prunable"], json!(false));
    assert_eq!(value["outsideRoot"], json!(false));
}

#[test]
fn repository_summary_shape_retains_legacy_fields() {
    let summary: RepositorySummary = git::failed_summary(Path::new("/tmp/example"), "x", false);
    let value = serde_json::to_value(summary).unwrap();
    for key in [
        "id",
        "name",
        "path",
        "branch",
        "upstream",
        "ahead",
        "behind",
        "staged",
        "unstaged",
        "untracked",
        "conflicts",
        "additions",
        "deletions",
        "lastFetch",
        "activity",
        "localModificationEstimate",
        "isAgentBranch",
        "isWorktree",
        "worktrees",
        "hygiene",
    ] {
        assert!(value.get(key).is_some(), "missing {key}");
    }
}
