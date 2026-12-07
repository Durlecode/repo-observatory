mod common;

use common::{commit, git, init_repo, metadata_for, path_string, write, Fixture};
use repo_observatory::branches::{
    inspect_local_branches, parse_local_branches, parse_upstream_track, UpstreamTrack,
    MAX_LOCAL_BRANCHES,
};
use repo_observatory::git as git_engine;

#[tokio::test]
async fn strictly_merged_vs_unmerged_and_base_branch_exclusion() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "alpha");
    write(&repo.join("README.md"), "initial\n");
    commit(&repo, "initial");

    // Create a feature branch, add a commit, merge it into main.
    git(&repo, &["checkout", "-q", "-b", "feature/merged"]);
    write(&repo.join("merged.txt"), "done\n");
    commit(&repo, "merged work");
    git(&repo, &["checkout", "-q", "main"]);
    git(&repo, &["merge", "-q", "--no-ff", "feature/merged", "-m", "merge feature"]);

    // Create an agent branch pointing at main (strictly merged).
    git(&repo, &["branch", "agent/done", "main"]);

    // Create an unmerged branch with a new commit.
    git(&repo, &["checkout", "-q", "-b", "feature/wip"]);
    write(&repo.join("wip.txt"), "in progress\n");
    commit(&repo, "wip commit");

    // Return to main.
    git(&repo, &["checkout", "-q", "main"]);

    let binding = metadata_for(&fixture, &repo);
    let detail = git_engine::repository_detail(&repo, &binding)
        .await
        .expect("repository detail");

    assert_eq!(detail.branches_base_ref.as_deref(), Some("main"));
    assert!(!detail.branches_truncated);
    assert_eq!(detail.branches.len(), 4);
    assert_eq!(detail.repository.branches.local_count, 4);
    assert_eq!(detail.repository.branches.merged_count, 2);
    assert_eq!(detail.repository.branches.gone_count, 0);

    let main_branch = detail.branches.iter().find(|b| b.name == "main").unwrap();
    assert!(main_branch.is_current);
    assert!(!main_branch.merged_into_base);
    assert!(!main_branch.is_agent_branch);

    let merged_branch = detail
        .branches
        .iter()
        .find(|b| b.name == "feature/merged")
        .unwrap();
    assert!(!merged_branch.is_current);
    assert!(merged_branch.merged_into_base);
    assert!(!merged_branch.upstream_gone);
    assert!(merged_branch.committed_at.is_some());
    assert!(!merged_branch.short_hash.is_empty());

    let agent_branch = detail
        .branches
        .iter()
        .find(|b| b.name == "agent/done")
        .unwrap();
    assert!(agent_branch.is_agent_branch);
    assert!(agent_branch.merged_into_base);

    let wip_branch = detail
        .branches
        .iter()
        .find(|b| b.name == "feature/wip")
        .unwrap();
    assert!(!wip_branch.merged_into_base);

    // Master fallback when main does not exist.
    let legacy = fixture.dir("legacy");
    git(&legacy, &["init", "-q", "-b", "master"]);
    git(&legacy, &["config", "user.name", "Test User"]);
    git(&legacy, &["config", "user.email", "test@example.com"]);
    git(&legacy, &["config", "commit.gpgSign", "false"]);
    write(&legacy.join("a.txt"), "one\n");
    commit(&legacy, "init master");
    git(&legacy, &["branch", "old-branch", "master"]);

    let legacy_binding = metadata_for(&fixture, &legacy);
    let legacy_detail = git_engine::repository_detail(&legacy, &legacy_binding)
        .await
        .expect("legacy detail");
    assert_eq!(legacy_detail.branches_base_ref.as_deref(), Some("master"));
    assert_eq!(legacy_detail.repository.branches.merged_count, 1);
    assert!(
        !legacy_detail
            .branches
            .iter()
            .find(|b| b.name == "master")
            .unwrap()
            .merged_into_base
    );
}

#[tokio::test]
async fn upstream_gone_after_remote_branch_deletion_and_prune() {
    let fixture = Fixture::new();
    let remote = fixture.dir("remote.git");
    git(&remote, &["init", "-q", "--bare"]);

    let repo = init_repo(&fixture.root, "tracked");
    write(&repo.join("file.txt"), "base\n");
    commit(&repo, "base");
    git(&repo, &["remote", "add", "origin", &path_string(&remote)]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);

    // Create a branch, push with upstream, then delete it on the remote and fetch --prune.
    git(&repo, &["checkout", "-q", "-b", "feature/gone"]);
    write(&repo.join("gone.txt"), "hello\n");
    commit(&repo, "gone commit");
    git(&repo, &["push", "-q", "-u", "origin", "feature/gone"]);

    // Also create an ahead branch to verify ahead/behind counts.
    git(&repo, &["checkout", "-q", "-b", "feature/ahead", "main"]);
    git(&repo, &["push", "-q", "-u", "origin", "feature/ahead"]);
    write(&repo.join("ahead.txt"), "local\n");
    commit(&repo, "ahead commit");

    git(&repo, &["checkout", "-q", "main"]);
    git(&repo, &["push", "-q", "origin", "--delete", "feature/gone"]);
    git(&repo, &["fetch", "-q", "--prune", "origin"]);

    let binding = metadata_for(&fixture, &repo);
    let detail = git_engine::repository_detail(&repo, &binding)
        .await
        .expect("tracked detail");

    assert_eq!(detail.repository.branches.local_count, 3);
    assert_eq!(detail.repository.branches.gone_count, 1);
    assert_eq!(detail.repository.branches.merged_count, 0);

    let gone = detail
        .branches
        .iter()
        .find(|b| b.name == "feature/gone")
        .unwrap();
    assert!(gone.upstream_gone);
    assert_eq!(gone.upstream.as_deref(), Some("origin/feature/gone"));
    assert_eq!(gone.ahead, 0);
    assert_eq!(gone.behind, 0);

    let ahead = detail
        .branches
        .iter()
        .find(|b| b.name == "feature/ahead")
        .unwrap();
    assert!(!ahead.upstream_gone);
    assert_eq!(ahead.upstream.as_deref(), Some("origin/feature/ahead"));
    assert_eq!(ahead.ahead, 1);
    assert_eq!(ahead.behind, 0);
}

#[tokio::test]
async fn linked_worktree_branch_association_and_unborn_head() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "main-repo");
    write(&repo.join("index.txt"), "hello\n");
    commit(&repo, "init");

    let worktree_path = fixture.root.join("main-repo-wt-agent");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "agent/task",
            &path_string(&worktree_path),
        ],
    );
    let canonical_wt = repo_observatory::platform::canonicalize_path(&worktree_path).unwrap();

    let binding = metadata_for(&fixture, &repo);
    let detail = git_engine::repository_detail(&repo, &binding)
        .await
        .expect("worktree detail");

    let main_branch = detail.branches.iter().find(|b| b.name == "main").unwrap();
    assert!(main_branch.is_current);
    assert_eq!(main_branch.worktree_path, None);

    let wt_branch = detail
        .branches
        .iter()
        .find(|b| b.name == "agent/task")
        .unwrap();
    assert!(!wt_branch.is_current);
    assert!(wt_branch.is_agent_branch);
    assert!(wt_branch.merged_into_base);
    let actual_wt = repo_observatory::platform::canonicalize_path(
        wt_branch
            .worktree_path
            .as_deref()
            .expect("linked worktree path"),
    )
    .unwrap();
    assert_eq!(actual_wt, canonical_wt);
    // Checked-out linked worktree branches are active work, not counted as stale merged branches.
    assert_eq!(detail.repository.branches.merged_count, 0);

    // Unborn HEAD (fresh git init with zero commits).
    let unborn = init_repo(&fixture.root, "unborn");
    let unborn_binding = metadata_for(&fixture, &unborn);
    let unborn_detail = git_engine::repository_detail(&unborn, &unborn_binding)
        .await
        .expect("unborn detail");
    assert!(unborn_detail.branches.is_empty());
    assert_eq!(unborn_detail.repository.branches.local_count, 0);
    assert_eq!(unborn_detail.repository.branches.merged_count, 0);
    assert_eq!(unborn_detail.repository.branches.gone_count, 0);
    assert_eq!(unborn_detail.branches_base_ref, None);
    assert!(!unborn_detail.branches_truncated);

    // Direct call on unborn repo also stays empty and clean.
    let direct = inspect_local_branches(&unborn, Some(&unborn_binding), false, false).await;
    assert!(direct.branches.is_empty());
    assert_eq!(MAX_LOCAL_BRANCHES, 100);
}

#[test]
fn cap_truncation_and_control_char_sanitization() {
    assert_eq!(
        parse_upstream_track("[gone]"),
        UpstreamTrack {
            gone: true,
            ahead: 0,
            behind: 0,
        }
    );
    assert_eq!(
        parse_upstream_track("[ahead 4, behind 2]"),
        UpstreamTrack {
            gone: false,
            ahead: 4,
            behind: 2,
        }
    );
    assert_eq!(
        parse_upstream_track("[behind 7]"),
        UpstreamTrack {
            gone: false,
            ahead: 0,
            behind: 7,
        }
    );
    assert_eq!(parse_upstream_track(""), UpstreamTrack::default());

    let raw = [
        "*\x1fmain\x1fabc1234\x1forigin/main\x1f\x1f2026-12-01T10:00:00Z",
        "\n \x1fagent/evil\x07\x1bname\x1fdef5678\x1forigin/agent/evil\x1f[gone]\x1f2026-11-30T09:00:00Z",
        "\n \x1ffeature/two\x1f1112223\x1forigin/feature/two\x1f[ahead 2, behind 1]\x1f2026-11-29T08:00:00Z",
        "\n \x1ffeature/three\x1f4445556\x1f\x1f\x1f2026-11-28T07:00:00Z",
    ]
    .join("\0");

    let (branches, truncated) = parse_local_branches(&raw, 3);
    assert!(truncated);
    assert_eq!(branches.len(), 3);
    assert!(branches[0].is_current);
    assert_eq!(branches[0].name, "main");

    assert!(!branches[1].is_current);
    assert_eq!(branches[1].name, "agent/evilname");
    assert!(branches[1].is_agent_branch);
    assert!(branches[1].upstream_gone);

    assert_eq!(branches[2].name, "feature/two");
    assert_eq!(branches[2].ahead, 2);
    assert_eq!(branches[2].behind, 1);
}
