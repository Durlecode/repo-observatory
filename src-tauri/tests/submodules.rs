mod common;

use std::fs;
use std::path::Path;

use common::Fixture;
use repo_observatory::contracts::SubmoduleState;
use repo_observatory::query::{format_repo, format_report, QueryContext};
use repo_observatory::{git, metadata};

fn git_with_file_protocol(cwd: &Path, args: &[&str]) {
    let mut full = vec!["-c", "protocol.file.allow=always"];
    full.extend_from_slice(args);
    common::git(cwd, &full);
}

#[tokio::test]
async fn white_label_submodules_correlate_with_root_repo_and_track_states() {
    let fixture = Fixture::new();
    let remotes = tempfile::TempDir::new().unwrap();
    let remotes_root = repo_observatory::platform::canonicalize_path(remotes.path()).unwrap();

    // 1. Create bare remotes for a shared white-label core and a consumer project.
    let shared_bare = remotes_root.join("shared-core.git");
    let consumer_bare = remotes_root.join("project-a.git");
    fs::create_dir_all(&shared_bare).unwrap();
    fs::create_dir_all(&consumer_bare).unwrap();
    common::git(&shared_bare, &["init", "--bare", "-b", "main"]);
    common::git(&consumer_bare, &["init", "--bare", "-b", "main"]);

    let shared_remote_url = shared_bare.to_string_lossy().replace('\\', "/");
    let consumer_remote_url = consumer_bare.to_string_lossy().replace('\\', "/");

    // 2. Seed the shared white-label repository inside the workspace root.
    let shared_repo = common::init_repo(&fixture.root, "shared-core");
    common::write(&shared_repo.join("README.md"), "# shared-core\n");
    common::git(&shared_repo, &["add", "README.md"]);
    common::git(&shared_repo, &["commit", "-m", "Initial shared core"]);
    common::git(&shared_repo, &["remote", "add", "origin", &shared_remote_url]);
    common::git(&shared_repo, &["push", "-u", "origin", "main"]);

    // 3. Seed consumer project-a inside the same workspace root, referencing ../shared-core.git.
    let project_a = common::init_repo(&fixture.root, "project-a");
    common::write(&project_a.join("README.md"), "# project-a\n");
    common::git(&project_a, &["add", "README.md"]);
    common::git(&project_a, &["commit", "-m", "Initial project-a"]);
    common::git(&project_a, &["remote", "add", "origin", &consumer_remote_url]);
    git_with_file_protocol(
        &project_a,
        &["submodule", "add", "../shared-core.git", "libs/core"],
    );
    common::git(&project_a, &["commit", "-m", "Add shared-core submodule"]);

    // Also add an uninitialized entry in .gitmodules (never cloned).
    let mut gitmodules = fs::read_to_string(project_a.join(".gitmodules")).unwrap();
    gitmodules.push_str(
        "\n[submodule \"libs/uninit\"]\n\tpath = libs/uninit\n\turl = ../uninit-module.git\n",
    );
    fs::write(project_a.join(".gitmodules"), gitmodules).unwrap();

    // Verify clean submodule + white-label correlation via QueryContext::repo (CLI/MCP path).
    let data_dir = tempfile::TempDir::new().unwrap();
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();
    let detail = ctx.repo("project-a").await.unwrap();
    assert_eq!(detail.repository.submodule_count, 2);
    assert_eq!(detail.submodules.len(), 2);

    let core = detail
        .submodules
        .iter()
        .find(|sub| sub.path == "libs/core")
        .expect("libs/core submodule");
    assert_eq!(core.state, SubmoduleState::Clean);
    assert!(core.expected_commit.is_some());
    assert_eq!(core.checked_out_commit, core.expected_commit);
    assert_eq!(
        core.linked_repository_id.as_deref(),
        Some(git::repository_id(&shared_repo).as_str())
    );
    assert_eq!(core.linked_repository_name.as_deref(), Some("shared-core"));
    assert!(!core.behind_linked_head);

    let uninit = detail
        .submodules
        .iter()
        .find(|sub| sub.path == "libs/uninit")
        .expect("libs/uninit submodule");
    assert_eq!(uninit.state, SubmoduleState::Uninitialized);
    assert!(uninit.checked_out_commit.is_none());

    let markdown = format_repo(&detail);
    assert!(markdown.contains("## Submodules (2)"));
    assert!(markdown.contains("linked to workspace repo `shared-core`"));

    // 4. Advance HEAD in the root shared-core repo -> project-a's submodule is now behind root HEAD.
    common::write(&shared_repo.join("brand.txt"), "new white-label commit\n");
    common::git(&shared_repo, &["add", "brand.txt"]);
    common::git(&shared_repo, &["commit", "-m", "Update shared core"]);

    let detail_after_root_commit = ctx.repo("project-a").await.unwrap();
    let core_behind = detail_after_root_commit
        .submodules
        .iter()
        .find(|sub| sub.path == "libs/core")
        .unwrap();
    assert_eq!(core_behind.state, SubmoduleState::Clean);
    assert!(core_behind.behind_linked_head);

    // 5. Dirty the submodule working tree -> state becomes Dirty.
    let sub_dir = project_a.join("libs").join("core");
    common::write(&sub_dir.join("local-edit.txt"), "wip\n");
    let detail_dirty = ctx.repo("project-a").await.unwrap();
    let core_dirty = detail_dirty
        .submodules
        .iter()
        .find(|sub| sub.path == "libs/core")
        .unwrap();
    assert_eq!(core_dirty.state, SubmoduleState::Dirty);
    assert_eq!(detail_dirty.repository.submodules.total, 2);
    assert_eq!(detail_dirty.repository.submodules.dirty, 1);
    assert_eq!(detail_dirty.repository.submodules.uninitialized, 1);

    let report_dirty = ctx.report(false).await.unwrap();
    assert_eq!(report_dirty.counts.dirty_submodules, 1);
    assert_eq!(report_dirty.counts.drifted_submodules, 0);
    assert_eq!(report_dirty.counts.uninitialized_submodules, 1);
    assert_eq!(report_dirty.submodule_issues.len(), 1);
    assert_eq!(report_dirty.submodule_issues[0].name, "project-a");
    let report_md = format_report(&report_dirty);
    assert!(report_md.contains("- Submodule issues: 1 dirty, 0 drifted, 1 uninitialized"));
    assert!(report_md.contains("## Submodule issues (1)"));

    // 6. Commit inside the submodule without committing the gitlink in project-a -> Drifted.
    common::git(&sub_dir, &["add", "local-edit.txt"]);
    common::git(
        &sub_dir,
        &[
            "-c",
            "user.name=Test User",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "Local submodule drift",
        ],
    );
    let detail_drifted = ctx.repo("project-a").await.unwrap();
    let core_drifted = detail_drifted
        .submodules
        .iter()
        .find(|sub| sub.path == "libs/core")
        .unwrap();
    assert_eq!(core_drifted.state, SubmoduleState::Drifted);
    assert_ne!(core_drifted.checked_out_commit, core_drifted.expected_commit);
    assert_eq!(detail_drifted.repository.submodules.drifted, 1);
    assert_eq!(detail_drifted.repository.submodules.dirty, 0);

    let report_drifted = ctx.report(false).await.unwrap();
    assert_eq!(report_drifted.counts.dirty_submodules, 0);
    assert_eq!(report_drifted.counts.drifted_submodules, 1);
    assert_eq!(report_drifted.counts.uninitialized_submodules, 1);
}

#[tokio::test]
async fn worktrees_flag_outside_root_and_prunable_entries_in_engine_and_report() {
    let fixture = Fixture::new();
    let outside = tempfile::TempDir::new().unwrap();
    let outside_root = repo_observatory::platform::canonicalize_path(outside.path()).unwrap();

    let app_repo = common::init_repo(&fixture.root, "app");
    let outside_wt = outside_root.join("opencode-wt");
    let prunable_wt = fixture.root.join("app-deleted-wt");

    common::git(
        &app_repo,
        &[
            "worktree",
            "add",
            "-b",
            "agent/outside",
            outside_wt.to_str().unwrap(),
        ],
    );
    common::git(
        &app_repo,
        &[
            "worktree",
            "add",
            "-b",
            "agent/gone",
            prunable_wt.to_str().unwrap(),
        ],
    );
    // Remove the second worktree directory on disk so Git reports it as prunable.
    fs::remove_dir_all(&prunable_wt).unwrap();

    let meta = metadata::validate_repository_metadata(&app_repo, &fixture.root).unwrap();
    let inspection = git::inspect_repository(&app_repo, Some(&meta))
        .await
        .unwrap();
    assert_eq!(inspection.summary.worktrees.len(), 3);

    let main_wt = inspection
        .summary
        .worktrees
        .iter()
        .find(|wt| wt.is_main)
        .unwrap();
    assert!(!main_wt.outside_root);
    assert!(!main_wt.prunable);

    let ext_wt = inspection
        .summary
        .worktrees
        .iter()
        .find(|wt| wt.branch.as_deref() == Some("agent/outside"))
        .unwrap();
    assert!(ext_wt.outside_root);
    assert!(!ext_wt.prunable);

    let gone_wt = inspection
        .summary
        .worktrees
        .iter()
        .find(|wt| wt.branch.as_deref() == Some("agent/gone"))
        .unwrap();
    assert!(!gone_wt.outside_root);
    assert!(gone_wt.prunable);

    // Verify AlignmentReport counts and Markdown output.
    let data_dir = tempfile::TempDir::new().unwrap();
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();
    let report = ctx.report(false).await.unwrap();
    assert_eq!(report.counts.outside_root_worktrees, 1);
    assert_eq!(report.counts.prunable_worktrees, 1);

    let markdown = format_report(&report);
    assert!(markdown.contains("- Outside-root worktrees: 1"));
    assert!(markdown.contains("- Prunable worktrees: 1"));
}
