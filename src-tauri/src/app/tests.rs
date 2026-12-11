use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use tokio::sync::{Mutex, RwLock};

use super::agents::{AgentRegistry, AgentScope};
use super::remote::{RemoteEventsCache, RemoteSnapshotCache};
use super::{is_local_app_url, AppState, Inner, WatcherHealth};
use crate::activity::ActivityStore;
use crate::contracts::{RepoGroup, Settings, SettingsPatch};
use crate::fs_util::create_private_dir;
use crate::git;
use crate::harness::ActiveAgents;
use crate::settings::SettingsStore;
use crate::watcher;

fn test_state(
    temp: &tempfile::TempDir,
    root: Option<PathBuf>,
) -> Arc<AppState<tauri::test::MockRuntime>> {
    let app = tauri::test::mock_app();
    let data_dir = temp.path().join("app-data");
    create_private_dir(&data_dir).unwrap();
    let settings_store = SettingsStore::new(data_dir.clone());
    let settings = Settings {
        root: root.as_ref().map(|path| path.to_string_lossy().into_owned()),
        ..Settings::default()
    };
    settings_store.save(&settings).unwrap();
    let activity = Arc::new(ActivityStore::new(data_dir.clone()));
    Arc::new(AppState {
        app: app.handle().clone(),
        data_dir,
        initial_settings: settings.clone(),
        settings: RwLock::new(settings),
        settings_store,
        activity,
        scan_lock: Mutex::new(()),
        inner: Mutex::new(Inner::new(root)),
        watcher: Mutex::new(watcher::WatcherManager::new()),
        watcher_health: StdMutex::new(WatcherHealth::default()),
        last_full_scan_at: StdMutex::new(None),
        pending_rescan: AtomicBool::new(false),
        agents: StdMutex::new(AgentRegistry::default()),
        remote_snapshot: StdMutex::new(RemoteSnapshotCache::default()),
        remote_events: StdMutex::new(RemoteEventsCache::default()),
        settings_warnings: StdMutex::new(Vec::new()),
        window_active: AtomicBool::new(true),
        demo_launch: None,
        _demo_temp_dir: None,
    })
}

fn test_git_command(repo: &Path) -> std::process::Command {
    // Match tests/common: clear inherited Git variables so no GIT_DIR, GIT_WORK_TREE or
    // GIT_INDEX_FILE can redirect writes outside the fixture, and neutralize user config.
    let mut command = std::process::Command::new(git::git_binary());
    crate::platform::configure_no_window_std(&mut command);
    command
        .current_dir(repo)
        .env_clear()
        .env("PATH", crate::platform::default_system_path())
        .env("HOME", crate::platform::temp_dir())
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    {
        command.env("USERPROFILE", crate::platform::temp_dir());
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        command.env("SystemRoot", sys_root);
        let temp = crate::platform::temp_dir();
        command.env("TEMP", &temp);
        command.env("TMP", &temp);
    }
    command
}

fn run_test_git(repo: &Path, args: &[&str]) {
    let status = test_git_command(repo).args(args).status().unwrap();
    assert!(status.success(), "git {:?} failed", args);
}

fn init_git_repo(root: &Path, name: &str) -> PathBuf {
    let repo = root.join(name);
    std::fs::create_dir_all(&repo).unwrap();
    let repo = crate::platform::canonicalize_path(repo).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.name", "Test User"][..],
        &["config", "user.email", "test@example.com"][..],
        &["config", "commit.gpgSign", "false"][..],
    ] {
        let status = test_git_command(&repo).args(args).status().unwrap();
        assert!(status.success());
    }
    std::fs::write(repo.join("file.txt"), "one\n").unwrap();
    for args in [&["add", "."][..], &["commit", "-q", "-m", "initial"][..]] {
        let status = test_git_command(&repo).args(args).status().unwrap();
        assert!(status.success());
    }
    repo
}

#[tokio::test]
async fn first_ipc_get_workspace_starts_watcher_before_initialize() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let _repo = init_git_repo(&workspace, "alpha");

    let state = test_state(&temp, Some(workspace.clone()));
    let first = state.get_workspace().await;
    assert_eq!(first.repositories.len(), 1);
    let status = state.watcher_status().await;
    assert!(status.active);
    assert_eq!(
        status.watching_root.as_deref(),
        Some(workspace.to_string_lossy().as_ref())
    );
    let generation_after_ipc = state.watcher_generation();
    assert!(generation_after_ipc >= 1);

    state.initialize().await;
    assert_eq!(state.watcher_generation(), generation_after_ipc);
}

#[tokio::test]
async fn manual_refresh_is_not_overwritten_by_stale_watcher_batch_and_unaffected_repo_keeps_baseline()
{
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let alpha = init_git_repo(&workspace, "alpha");
    let beta = init_git_repo(&workspace, "beta");

    let state = test_state(&temp, Some(workspace.clone()));
    let initial = state.get_workspace().await;
    let generation = state.watcher_generation();
    assert_eq!(initial.repositories.len(), 2);
    let beta_initial = initial
        .repositories
        .iter()
        .find(|repo| repo.path == beta.to_string_lossy())
        .unwrap()
        .clone();
    assert!(beta_initial
        .activity
        .as_ref()
        .is_some_and(|activity| activity.last_changed_at.is_none()));

    std::fs::write(alpha.join("file.txt"), "one\nmanual-refresh\n").unwrap();
    let refreshed = state.refresh_workspace().await.unwrap();
    assert!(refreshed.revision > initial.revision);
    let alpha_refreshed = refreshed
        .repositories
        .iter()
        .find(|repo| repo.path == alpha.to_string_lossy())
        .unwrap()
        .clone();
    assert_eq!(alpha_refreshed.unstaged, 1);
    let beta_refreshed = refreshed
        .repositories
        .iter()
        .find(|repo| repo.path == beta.to_string_lossy())
        .unwrap()
        .clone();
    assert!(beta_refreshed
        .activity
        .as_ref()
        .is_some_and(|activity| activity.last_changed_at.is_none()));

    state
        .handle_watcher_batch(generation, vec![alpha.join("file.txt")], false)
        .await;

    let after_batch = state.get_workspace().await;
    assert_eq!(after_batch.revision, refreshed.revision);
    let alpha_after = after_batch
        .repositories
        .iter()
        .find(|repo| repo.path == alpha.to_string_lossy())
        .unwrap();
    assert_eq!(alpha_after.unstaged, 1);
    let beta_after = after_batch
        .repositories
        .iter()
        .find(|repo| repo.path == beta.to_string_lossy())
        .unwrap();
    assert_eq!(beta_after.activity, beta_refreshed.activity);
}

#[tokio::test]
async fn exclusion_patch_rescans_but_pin_patch_does_not() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let _alpha = init_git_repo(&workspace, "alpha");
    let _beta = init_git_repo(&workspace, "beta");

    let state = test_state(&temp, Some(workspace.clone()));
    let initial = state.get_workspace().await;
    assert_eq!(initial.repositories.len(), 2);

    let settings = state
        .update_settings(SettingsPatch {
            excluded_folders: Some(vec!["alpha".to_string()]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(settings.excluded_folders, vec!["alpha"]);
    let filtered = state.get_workspace().await;
    assert!(filtered.revision > initial.revision);
    assert_eq!(filtered.repositories.len(), 1);
    assert_eq!(filtered.repositories[0].name, "beta");

    let revision = filtered.revision;
    let pin = filtered.repositories[0].id.clone();
    let settings = state
        .update_settings(SettingsPatch {
            pinned_repos: Some(vec![pin.clone()]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(settings.pinned_repos, vec![pin]);
    let unchanged = state.get_workspace().await;
    assert_eq!(unchanged.revision, revision);
}

#[tokio::test]
async fn repo_group_patch_persists_without_rescanning() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let _alpha = init_git_repo(&workspace, "alpha");
    let state = test_state(&temp, Some(workspace.clone()));
    let initial = state.get_workspace().await;

    let group = RepoGroup {
        id: "core".to_string(),
        name: "Core".to_string(),
        root: crate::groups::normalize_group_root(&workspace.to_string_lossy()),
        repos: vec!["alpha".to_string()],
        note: None,
    };
    let settings = state
        .update_settings(SettingsPatch {
            repo_groups: Some(vec![group.clone()]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(settings.repo_groups, vec![group.clone()]);

    let (stored, warnings) = state.settings_store.load();
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(stored.repo_groups, vec![group]);

    let unchanged = state.get_workspace().await;
    assert_eq!(unchanged.revision, initial.revision);

    let missing = temp.path().join("missing-workspace");
    assert!(state
        .update_settings(SettingsPatch {
            repo_groups: Some(vec![RepoGroup {
                id: "bad".to_string(),
                name: "Bad".to_string(),
                root: missing.to_string_lossy().into_owned(),
                repos: Vec::new(),
                note: None,
            }]),
            ..SettingsPatch::default()
        })
        .await
        .is_err());
    assert_eq!(
        state.settings.read().await.repo_groups,
        settings.repo_groups
    );
}

#[tokio::test]
async fn watcher_hygiene_refresh_does_not_touch_activity_timestamp() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let repo = init_git_repo(&workspace, "alpha");
    std::fs::write(repo.join(".gitignore"), "/AGENTS.md\n").unwrap();
    run_test_git(&repo, &["add", ".gitignore"]);
    run_test_git(&repo, &["commit", "-q", "-m", "ignore agents doc"]);

    let state = test_state(&temp, Some(workspace.clone()));
    let initial = state.get_workspace().await;
    let generation = state.watcher_generation();
    let path = repo.to_string_lossy().into_owned();
    let before = initial
        .repositories
        .iter()
        .find(|summary| summary.path == path)
        .unwrap()
        .clone();
    assert!(before
        .activity
        .as_ref()
        .is_some_and(|activity| activity.last_changed_at.is_none()));
    assert!(!before.hygiene.has_agents_doc);

    std::fs::write(repo.join("AGENTS.md"), "doc\n").unwrap();
    state
        .handle_watcher_batch(generation, vec![repo.join("AGENTS.md")], false)
        .await;

    let after = state.get_workspace().await;
    assert!(after.revision > initial.revision);
    let summary = after
        .repositories
        .iter()
        .find(|summary| summary.path == path)
        .unwrap();
    assert!(summary.hygiene.has_agents_doc);
    assert_eq!(summary.untracked, 0);
    assert_eq!(
        summary
            .activity
            .as_ref()
            .and_then(|activity| activity.last_changed_at.clone()),
        before
            .activity
            .as_ref()
            .and_then(|activity| activity.last_changed_at.clone())
    );
}

#[tokio::test]
async fn stale_watcher_generation_cannot_publish_health_error() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();

    let state = test_state(&temp, Some(workspace));
    state.initialize().await;
    let old_generation = state.watcher_generation();
    state.restart_watcher_locked().await;
    let new_generation = state.watcher_generation();
    assert!(new_generation > old_generation);

    state.note_watcher_error(old_generation, "stale error".to_string());
    assert!(state.watcher_status().await.error.is_none());

    state.note_watcher_error(new_generation, "live error".to_string());
    assert_eq!(
        state.watcher_status().await.error.as_deref(),
        Some("live error")
    );
}

#[tokio::test]
async fn agent_registry_discards_sessions_from_another_root() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let state = test_state(&temp, Some(workspace.clone()));
    let payload = ActiveAgents::new(
        true,
        vec![crate::harness::ActiveAgentSession {
            repository_id: "repo".to_string(),
            harness: crate::harness::HarnessKind::OmpTern,
            source: crate::harness::AgentSource::Tern,
            block_id: Some(7),
            pid: None,
            tab_name: "Repo // omp".to_string(),
            title: "omp".to_string(),
            state: crate::harness::AgentState::Working,
        }],
    );

    let scope = AgentScope {
        root: workspace,
        repositories: Vec::new(),
        non_git_folders: Vec::new(),
    };
    state.commit_agents(Some(scope), payload.clone());
    assert_eq!(state.active_agents().await, payload);

    state.commit_agents(
        Some(AgentScope {
            root: temp.path().join("other"),
            repositories: Vec::new(),
            non_git_folders: Vec::new(),
        }),
        payload,
    );
    assert_eq!(state.active_agents().await, ActiveAgents::default());
}

#[tokio::test]
async fn removing_a_repository_invalidates_cached_sessions_at_the_same_root() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let alpha = init_git_repo(&workspace, "alpha");
    let _beta = init_git_repo(&workspace, "beta");
    let state = test_state(&temp, Some(workspace.clone()));
    let initial = state.get_workspace().await;
    assert_eq!(initial.repositories.len(), 2);
    let scope = state.agents_scope().await.unwrap();
    let payload = ActiveAgents::new(
        true,
        vec![crate::harness::ActiveAgentSession {
            repository_id: git::repository_id(&alpha),
            harness: crate::harness::HarnessKind::OmpTern,
            source: crate::harness::AgentSource::Tern,
            block_id: Some(7),
            pid: None,
            tab_name: "alpha // omp".to_string(),
            title: "omp".to_string(),
            state: crate::harness::AgentState::Working,
        }],
    );
    state.commit_agents(Some(scope), payload.clone());
    assert_eq!(state.active_agents().await, payload);

    state
        .update_settings(SettingsPatch {
            excluded_folders: Some(vec!["alpha".to_string()]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(state.active_agents().await, ActiveAgents::default());
}

#[tokio::test]
async fn rejects_unknown_well_formed_pin_and_keeps_stored_pins() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let alpha = init_git_repo(&workspace, "alpha");
    let _beta = init_git_repo(&workspace, "beta");
    let state = test_state(&temp, Some(workspace));
    let initial = state.get_workspace().await;

    let unknown = "0123456789abcdef0123".to_string();
    assert_ne!(unknown, git::repository_id(&alpha));
    let error = state
        .update_settings(SettingsPatch {
            pinned_repos: Some(vec![unknown]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap_err();
    assert!(error.message().contains("not part of the current workspace"));
    assert!(state.settings_snapshot().await.pinned_repos.is_empty());

    let alpha_id = git::repository_id(&alpha);
    state
        .update_settings(SettingsPatch {
            pinned_repos: Some(vec![alpha_id.clone()]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    // The old pin survives even when its repository leaves the discovered workspace.
    let settings = state
        .update_settings(SettingsPatch {
            excluded_folders: Some(vec!["alpha".to_string()]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(settings.pinned_repos, vec![alpha_id]);
    let filtered = state.get_workspace().await;
    assert_eq!(filtered.repositories.len(), initial.repositories.len() - 1);
}

#[tokio::test]
async fn combined_root_exclusions_and_pin_patch_uses_resulting_workspace() {
    let temp = tempfile::TempDir::new().unwrap();
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let first = crate::platform::canonicalize_path(first).unwrap();
    let second = crate::platform::canonicalize_path(second).unwrap();
    let _alpha = init_git_repo(&first, "alpha");
    let gamma = init_git_repo(&second, "gamma");
    let delta = init_git_repo(&second, "delta");
    let state = test_state(&temp, Some(first.clone()));
    state.get_workspace().await;

    let gamma_id = git::repository_id(&gamma);
    let delta_id = git::repository_id(&delta);
    let settings = state
        .update_settings(SettingsPatch {
            root: Some(Some(second.to_string_lossy().into_owned())),
            excluded_folders: Some(Vec::new()),
            pinned_repos: Some(vec![gamma_id.clone()]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(settings.pinned_repos, vec![gamma_id.clone()]);
    assert_eq!(
        settings.root.as_deref(),
        Some(second.to_string_lossy().as_ref())
    );

    // The same patch shape is rejected when the new pin's repository is excluded.
    let error = state
        .update_settings(SettingsPatch {
            root: Some(Some(second.to_string_lossy().into_owned())),
            excluded_folders: Some(vec!["delta".to_string()]),
            pinned_repos: Some(vec![gamma_id.clone(), delta_id]),
            ..SettingsPatch::default()
        })
        .await
        .unwrap_err();
    assert!(error.message().contains("not part of the current workspace"));
    let unchanged = state.settings_snapshot().await;
    assert_eq!(unchanged.pinned_repos, vec![gamma_id]);
    assert_eq!(
        unchanged.root.as_deref(),
        Some(second.to_string_lossy().as_ref())
    );
}

#[tokio::test]
async fn exclusion_and_tray_patch_without_root_is_persisted() {
    let temp = tempfile::TempDir::new().unwrap();
    let state = test_state(&temp, None);
    let settings = state
        .update_settings(SettingsPatch {
            excluded_folders: Some(vec!["archive".to_string()]),
            show_tray_icon: Some(false),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert_eq!(settings.excluded_folders, vec!["archive"]);
    assert!(!settings.show_tray_icon);
    assert!(state.settings_snapshot().await.root.is_none());
}

#[tokio::test]
async fn focus_rejects_a_block_that_is_not_active() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let state = test_state(&temp, Some(workspace));
    let error = state.focus_agent_session(42).await.unwrap_err();
    assert!(error.message().contains("no longer active"));
}

#[tokio::test]
async fn activate_root_tracks_recent_roots_mru_capped_at_five_and_open_editor_enforces_root_confinement()
{
    let temp = tempfile::TempDir::new().unwrap();
    let mut dirs = Vec::new();
    for index in 0..6 {
        let dir = temp.path().join(format!("ws-{index}"));
        std::fs::create_dir_all(&dir).unwrap();
        dirs.push(crate::platform::canonicalize_path(dir).unwrap());
    }
    let outside = temp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let outside = crate::platform::canonicalize_path(outside).unwrap();

    let state = test_state(&temp, None);
    for dir in &dirs {
        state
            .activate_root(&dir.to_string_lossy())
            .await
            .unwrap();
    }
    let settings = state.settings_snapshot().await;
    assert_eq!(settings.recent_roots.len(), 5);
    assert_eq!(settings.recent_roots[0], dirs[5].to_string_lossy());
    assert!(!settings
        .recent_roots
        .contains(&dirs[0].to_string_lossy().into_owned()));

    // Re-activating an older root promotes it to the top.
    state
        .activate_root(&dirs[2].to_string_lossy())
        .await
        .unwrap();
    let settings = state.settings_snapshot().await;
    assert_eq!(settings.recent_roots[0], dirs[2].to_string_lossy());

    // Clearing root keeps recent_roots intact.
    state.clear_root().await.unwrap();
    let cleared = state.settings_snapshot().await;
    assert!(cleared.root.is_none());
    assert_eq!(cleared.recent_roots.len(), 5);

    // open_in_editor rejects paths outside the active workspace root.
    state
        .activate_root(&dirs[5].to_string_lossy())
        .await
        .unwrap();
    let error = state
        .open_in_editor(&outside.to_string_lossy())
        .await
        .unwrap_err();
    assert!(error.message().contains("outside the selected workspace"));
}

#[test]
fn navigation_guard_allows_only_local_app_urls() {
    for allowed in [
        "tauri://localhost/index.html",
        "http://tauri.localhost/index.html",
        "https://tauri.localhost/index.html",
        "about:blank",
    ] {
        assert!(
            is_local_app_url(&tauri::Url::parse(allowed).unwrap()),
            "{allowed} should be allowed"
        );
    }
    for rejected in [
        "https://example.com/",
        "http://localhost:1420/",
        "http://ipc.localhost/",
        "file:///etc/passwd",
        "data:text/html,hello",
        "tauri://evil.example/index.html",
    ] {
        assert!(
            !is_local_app_url(&tauri::Url::parse(rejected).unwrap()),
            "{rejected} should be blocked"
        );
    }
}

#[tokio::test]
async fn monitoring_toggles_control_watcher_and_agents_and_rescan_cooldown_blocks_loops() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let _repo = init_git_repo(&workspace, "alpha");

    let state = test_state(&temp, Some(workspace.clone()));
    let initial = state.get_workspace().await;
    let generation = state.watcher_generation();
    assert!(state.watcher_status().await.active);

    // An overflow rescan immediately after a completed full scan is suppressed by the cooldown
    // instead of looping back-to-back full scans.
    state
        .handle_watcher_batch(generation, Vec::new(), true)
        .await;
    let after_cooldown_rescan = state.get_workspace().await;
    assert_eq!(after_cooldown_rescan.revision, initial.revision);

    // Disabling watch_workspace stops the OS watcher immediately without error.
    let paused = state
        .update_settings(SettingsPatch {
            watch_workspace: Some(false),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert!(!paused.watch_workspace);
    let status = state.watcher_status().await;
    assert!(!status.active);
    assert!(status.watching_root.is_none());
    assert!(status.error.is_none());

    // Re-enabling watch_workspace restarts the watcher cleanly.
    let resumed = state
        .update_settings(SettingsPatch {
            watch_workspace: Some(true),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert!(resumed.watch_workspace);
    assert!(state.watcher_status().await.active);

    // Disabling detect_local_agents clears cached sessions immediately.
    let scope = state.agents_scope().await;
    state.commit_agents(
        scope,
        ActiveAgents {
            tern_available: true,
            sessions: Vec::new(),
            unversioned_sessions: Vec::new(),
            group: None,
        },
    );
    assert!(state.active_agents().await.tern_available);
    let quiet = state
        .update_settings(SettingsPatch {
            detect_local_agents: Some(false),
            ..SettingsPatch::default()
        })
        .await
        .unwrap();
    assert!(!quiet.detect_local_agents);
    assert!(!state.active_agents().await.tern_available);
}

#[tokio::test]
async fn remote_snapshot_tracks_root_changes_and_local_cache_updates() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_a = temp.path().join("workspace-a");
    let workspace_b = temp.path().join("workspace-b");
    std::fs::create_dir_all(&workspace_a).unwrap();
    std::fs::create_dir_all(&workspace_b).unwrap();
    let workspace_a = crate::platform::canonicalize_path(workspace_a).unwrap();
    let workspace_b = crate::platform::canonicalize_path(workspace_b).unwrap();
    let repo_a = init_git_repo(&workspace_a, "alpha");
    let _repo_b = init_git_repo(&workspace_b, "beta");
    let repo_a_id = git::repository_id(&repo_a);

    let state = test_state(&temp, Some(workspace_a.clone()));
    assert!(state.sync_remote_snapshot().await.is_none());

    // Writing a valid remote-snapshot.json matching workspace_a makes it readable immediately.
    let snapshot_file = crate::remote_snapshot::snapshot_path(&state.data_dir);
    let payload = serde_json::json!({
        "schemaVersion": 1,
        "generatedAt": "2026-12-08T21:00:00.000Z",
        "root": workspace_a.to_string_lossy(),
        "hosts": {},
        "repositories": {
            repo_a_id.clone(): {
                "repositoryId": repo_a_id.clone(),
                "name": "alpha",
                "relativePath": "alpha",
                "provider": "github",
                "probe": {
                    "checkedAt": "2026-12-08T21:00:00.000Z",
                    "upstreamGone": false,
                    "drifted": true,
                    "remoteBranchCount": 2
                }
            }
        }
    });
    std::fs::write(&snapshot_file, serde_json::to_vec(&payload).unwrap()).unwrap();

    let loaded = state
        .sync_remote_snapshot()
        .await
        .expect("matching remote snapshot");
    assert!(loaded.repositories[&repo_a_id].probe.as_ref().unwrap().drifted);

    // Switching the active root to workspace_b invalidates the mismatched snapshot cleanly.
    let _ = state
        .activate_root(workspace_b.to_str().unwrap())
        .await
        .unwrap();
    assert!(state.sync_remote_snapshot().await.is_none());

    // Switching back to workspace_a restores it; deleting the file drops it cleanly.
    let _ = state
        .activate_root(workspace_a.to_str().unwrap())
        .await
        .unwrap();
    assert!(state.sync_remote_snapshot().await.is_some());

    std::fs::remove_file(&snapshot_file).unwrap();
    assert!(state.sync_remote_snapshot().await.is_none());

    // remote-events.json follows the same root-scoping and invalidation lifecycle.
    assert!(state.sync_remote_events().await.is_none());
    let events_file = crate::remote_events::events_path(&state.data_dir);
    let events_payload = serde_json::json!({
        "schemaVersion": 1,
        "updatedAt": "2026-12-10T21:00:00.000Z",
        "root": workspace_a.to_string_lossy(),
        "events": [
            {
                "id": "0123456789abcdef",
                "detectedAt": "2026-12-10T21:00:00.000Z",
                "kind": "submoduleDrifted",
                "severity": "warning",
                "repositoryId": repo_a_id.clone(),
                "repositoryName": "alpha",
                "relativePath": "alpha",
                "summary": "Submodule 'libs/core' remote moved ahead (1111111 -> 2222222)"
            }
        ]
    });
    std::fs::write(&events_file, serde_json::to_vec(&events_payload).unwrap()).unwrap();

    let loaded_events = state
        .sync_remote_events()
        .await
        .expect("matching remote events");
    assert_eq!(loaded_events.events.len(), 1);
    assert_eq!(
        loaded_events.events[0].kind,
        crate::remote_events::RemoteEventKind::SubmoduleDrifted
    );

    let _ = state
        .activate_root(workspace_b.to_str().unwrap())
        .await
        .unwrap();
    assert!(state.sync_remote_events().await.is_none());

    let _ = state
        .activate_root(workspace_a.to_str().unwrap())
        .await
        .unwrap();
    assert!(state.sync_remote_events().await.is_some());

    std::fs::remove_file(&events_file).unwrap();
    assert!(state.sync_remote_events().await.is_none());
}

#[tokio::test]
async fn repository_tree_commands_are_confined_and_read_only() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let repo = init_git_repo(&workspace, "alpha");
    let repo_id = git::repository_id(&repo);

    let state = test_state(&temp, Some(workspace));
    let _ = state.get_workspace().await;

    let root_listing = state
        .list_repository_directory(&repo_id, None)
        .await
        .unwrap();
    assert_eq!(root_listing.entries.len(), 1);
    assert_eq!(root_listing.entries[0].path, "file.txt");

    let preview = state
        .read_repository_file(&repo_id, "file.txt".to_string())
        .await
        .unwrap();
    assert_eq!(preview.content, "one\n");
    assert!(!preview.binary);

    assert!(state
        .read_repository_file(&repo_id, ".git/HEAD".to_string())
        .await
        .is_err());
    assert!(state
        .list_repository_directory("ffffffffffffffffffff", None)
        .await
        .is_err());
}

#[tokio::test]
async fn rescan_during_cooldown_routes_captured_paths_and_arms_deferred_rescan() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let workspace = crate::platform::canonicalize_path(workspace).unwrap();
    let alpha = init_git_repo(&workspace, "alpha");

    let state = test_state(&temp, Some(workspace.clone()));
    let initial = state.get_workspace().await;
    let generation = state.watcher_generation();
    assert!(!state.pending_rescan.load(Ordering::Acquire));

    // Immediately after initial scan we are inside WATCHER_RESCAN_COOLDOWN.
    // A burst setting `rescan = true` alongside captured file paths must still
    // route and update `alpha` immediately AND arm a deferred full rescan.
    std::fs::write(alpha.join("file.txt"), "one\nduring-cooldown\n").unwrap();
    state
        .handle_watcher_batch(generation, vec![alpha.join("file.txt")], true)
        .await;

    let after = state.get_workspace().await;
    assert!(
        after.revision > initial.revision,
        "captured paths must still update during rescan cooldown"
    );
    let alpha_summary = after
        .repositories
        .iter()
        .find(|repo| repo.path == alpha.to_string_lossy())
        .unwrap();
    assert_eq!(alpha_summary.unstaged, 1);
    assert!(
        state.pending_rescan.load(Ordering::Acquire),
        "deferred full rescan should be armed while inside cooldown"
    );

    // A subsequent full scan commits and clears the pending deferred rescan flag.
    let _ = state.refresh_workspace().await.unwrap();
    assert!(!state.pending_rescan.load(Ordering::Acquire));
}
