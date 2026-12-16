mod common;

use std::path::Path;

use repo_observatory::contracts::DiffMode;
use repo_observatory::git;
use repo_observatory::metadata;

use common::*;

#[tokio::test]
async fn status_agent_branch_counts_and_files() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "alpha");
    write(&repo.join("tracked.txt"), "one\n");
    commit(&repo, "initial");
    git(&repo, &["checkout", "-q", "-b", "agent/feature"]);

    write(&repo.join("tracked.txt"), "one\ntwo\n");
    write(&repo.join("staged.txt"), "staged\n");
    git(&repo, &["add", "staged.txt"]);
    write(&repo.join("untracked.txt"), "new\n");

    let inspection = git::inspect_repository(&repo, None).await.unwrap();
    let summary = inspection.summary;
    assert_eq!(summary.branch, "agent/feature");
    assert!(summary.is_agent_branch);
    assert!(!summary.is_worktree);
    assert_eq!(summary.staged, 1);
    assert_eq!(summary.unstaged, 1);
    assert_eq!(summary.untracked, 1);
    assert_eq!(summary.conflicts, 0);
    assert_eq!(inspection.files.len(), 3);
    assert!(summary.local_modification_estimate.is_some());
    assert_eq!(summary.worktrees.len(), 1);
    assert!(summary.worktrees[0].is_main);
    assert_eq!(
        summary.worktrees[0].branch.as_deref(),
        Some("agent/feature")
    );
}

#[tokio::test]
async fn detached_head_uses_head_label() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "detached");
    write(&repo.join("file.txt"), "one\n");
    commit(&repo, "initial");
    git(&repo, &["checkout", "-q", "--detach", "HEAD"]);

    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert_eq!(summary.branch, "HEAD");
    assert!(!summary.is_agent_branch);

    let worktrees = git::worktree_list(&repo, None).await.unwrap();
    assert_eq!(worktrees.len(), 1);
    assert!(worktrees[0].is_detached);
    assert!(worktrees[0].branch.is_none());
}

#[tokio::test]
async fn linked_worktree_is_detected_and_parsed() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "main");
    write(&repo.join("file.txt"), "one\n");
    commit(&repo, "initial");
    let linked = fixture.root.join("linked");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "worktree-branch",
            path_string(&linked).as_str(),
        ],
    );

    let metadata = metadata::validate_repository_metadata(&linked, &fixture.root)
        .expect("linked worktree metadata");
    assert!(metadata.is_worktree);
    assert_eq!(metadata.common_dir, repo.join(".git"));

    let summary = git::inspect_repository(&linked, Some(&metadata))
        .await
        .unwrap()
        .summary;
    assert!(summary.is_worktree);
    assert_eq!(summary.branch, "worktree-branch");
    assert_eq!(summary.worktrees.len(), 2);
    assert!(summary.worktrees.iter().any(|worktree| worktree.is_main));
    assert!(summary
        .worktrees
        .iter()
        .any(|worktree| worktree.path == path_string(&linked)));
}

#[tokio::test]
async fn merge_conflict_is_reported_once() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "conflict");
    write(&repo.join("conflict.txt"), "base\n");
    commit(&repo, "base");
    git(&repo, &["checkout", "-q", "-b", "other"]);
    write(&repo.join("conflict.txt"), "other\n");
    commit(&repo, "other");
    git(&repo, &["checkout", "-q", "main"]);
    write(&repo.join("conflict.txt"), "main\n");
    commit(&repo, "main");
    git_fails(&repo, &["merge", "other"]);

    let inspection = git::inspect_repository(&repo, None).await.unwrap();
    assert_eq!(inspection.summary.conflicts, 1);
    let conflicted = inspection
        .files
        .iter()
        .find(|file| file.path == "conflict.txt")
        .expect("conflicted file");
    assert!(conflicted.conflicted);
    assert!(conflicted.unstaged);
    assert_eq!(conflicted.status, "U");
}

#[tokio::test]
async fn porcelain_parsers_handle_rename_conflict_and_untracked() {
    let status = "# branch.oid abcdef\0# branch.head feature\0# branch.upstream origin/feature\0# branch.ab +2 -3\0\
1 .M N... 100644 100644 100644 aaaa bbbb tracked.txt\0\
2 R. N... 100644 100644 100644 aaaa bbbb R100 new name.txt\0old name.txt\0\
u UU N... 100644 100644 100644 100644 aaaa bbbb cccc conflicted.txt\0\
? untracked.txt\0";
    let parsed = git::parse_status(status);
    assert_eq!(parsed.branch, "feature");
    assert_eq!(parsed.upstream.as_deref(), Some("origin/feature"));
    assert_eq!(parsed.ahead, 2);
    assert_eq!(parsed.behind, 3);
    assert_eq!(parsed.entries.len(), 4);
    let rename = &parsed.entries[1];
    assert_eq!(rename.path, "new name.txt");
    assert_eq!(rename.previous_path.as_deref(), Some("old name.txt"));
    assert_eq!(rename.kind, git::StatusKind::Tracked);
    assert_eq!(parsed.entries[2].kind, git::StatusKind::Conflict);
    assert_eq!(parsed.entries[3].kind, git::StatusKind::Untracked);

    let numstat = "1\t2\ttracked.txt\0-\t-\t\0old name.txt\0new name.txt\0";
    let stats = git::parse_numstat(numstat);
    assert_eq!(stats.get("tracked.txt").unwrap().additions, 1);
    assert_eq!(stats.get("new name.txt").unwrap().deletions, 0);
}

#[tokio::test]
async fn diff_modes_and_path_conflicts() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "diff");
    write(&repo.join("file.txt"), "one\n");
    let base = commit(&repo, "initial");
    git(&repo, &["branch", "base"]);

    write(&repo.join("file.txt"), "one\ntwo\n");
    let unstaged = git::repository_diff(
        &repo,
        None,
        git::DiffRequest {
            mode: DiffMode::Unstaged,
            path: Some("file.txt".to_string()),
            reference: None,
        },
    )
    .await
    .unwrap();
    assert!(unstaged.patch.contains("+two"));
    assert!(!unstaged.patch.contains("-one"));

    git(&repo, &["add", "file.txt"]);
    let staged = git::repository_diff(
        &repo,
        None,
        git::DiffRequest {
            mode: DiffMode::Staged,
            path: Some("file.txt".to_string()),
            reference: None,
        },
    )
    .await
    .unwrap();
    assert!(staged.patch.contains("+two"));

    write(&repo.join("new.txt"), "brand new\n");
    let untracked = git::repository_diff(
        &repo,
        None,
        git::DiffRequest {
            mode: DiffMode::Untracked,
            path: Some("new.txt".to_string()),
            reference: None,
        },
    )
    .await
    .unwrap();
    assert!(untracked.patch.contains("+brand new"));

    commit(&repo, "second");
    let compared = git::repository_diff(
        &repo,
        None,
        git::DiffRequest {
            mode: DiffMode::Compare,
            path: None,
            reference: Some("base".to_string()),
        },
    )
    .await
    .unwrap();
    assert!(compared.patch.contains("+two"));
    assert_eq!(base.len(), 40);
}

#[tokio::test]
async fn path_and_ref_validation_blocks_escapes_and_revision_syntax() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "paths");
    write(&repo.join("src").join("é space.ts"), "unicode\n");
    commit(&repo, "initial");

    assert_eq!(
        git::resolve_repository_path(&repo, None, "src/é space.ts")
            .await
            .unwrap(),
        "src/é space.ts"
    );
    for invalid in [
        "../outside",
        "a/../b",
        "/etc/passwd",
        ".git/config",
        "src//file.ts",
        "bad\nname",
    ] {
        assert!(
            git::resolve_repository_path(&repo, None, invalid)
                .await
                .is_err(),
            "path {invalid:?} should be rejected"
        );
    }

    let outside = fixture.root.join("outside.txt");
    write(&outside, "outside\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, repo.join("escape")).unwrap();
    #[cfg(unix)]
    assert!(git::resolve_repository_path(&repo, None, "escape")
        .await
        .is_err());

    assert!(git::validate_ref_syntax("agent/fix-é").is_ok());
    assert!(git::validate_ref_syntax("refs/heads/main").is_ok());
    for invalid in [
        "",
        "HEAD~1",
        "a..b",
        "a b",
        "a.lock",
        "--upload-pack=x",
        "a@{1}",
        "@",
    ] {
        assert!(
            git::validate_ref_syntax(invalid).is_err(),
            "ref {invalid:?} should be rejected"
        );
    }

    git(&repo, &["branch", "agent/fix-é"]);
    let expected = git(&repo, &["rev-parse", "agent/fix-é"]).trim().to_string();
    let resolved = git::resolve_commit_ref(&repo, None, "agent/fix-é")
        .await
        .unwrap();
    assert_eq!(resolved, expected);
    assert!(git::resolve_commit_ref(&repo, None, "missing-ref")
        .await
        .is_err());
    assert!(git::resolve_commit_ref(&repo, None, "../main")
        .await
        .is_err());

    let outside_diff = git::repository_diff(
        &repo,
        None,
        git::DiffRequest {
            mode: DiffMode::Unstaged,
            path: Some(outside.to_string_lossy().into_owned()),
            reference: None,
        },
    )
    .await;
    assert!(outside_diff.is_err());
}

#[tokio::test]
async fn real_rename_uses_destination_path_and_numstat() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "rename");
    write(&repo.join("old.txt"), "one\n");
    commit(&repo, "initial");
    git(&repo, &["mv", "old.txt", "new.txt"]);
    write(&repo.join("new.txt"), "one\ntwo\n");
    git(&repo, &["add", "new.txt"]);

    let inspection = git::inspect_repository(&repo, None).await.unwrap();
    let renamed = inspection
        .files
        .iter()
        .find(|file| file.path == "new.txt")
        .expect("renamed file is reported by its destination");
    assert_eq!(renamed.previous_path.as_deref(), Some("old.txt"));
    assert_eq!(renamed.status, "R");
    assert!(renamed.staged);
    assert_eq!(renamed.additions, 1);
    assert!(inspection.files.iter().all(|file| file.path != "old.txt"));
}

#[tokio::test]
async fn untracked_inspection_is_bounded_and_binary_files_count_zero() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "untracked-bounds");
    write(&repo.join("tracked.txt"), "one\n");
    commit(&repo, "initial");
    for index in 0..202 {
        write(&repo.join(format!("untracked-{index:03}.txt")), "line\n");
    }
    std::fs::write(repo.join("binary.bin"), [0_u8, 1, 2, 3]).unwrap();

    let inspection = git::inspect_repository(&repo, None).await.unwrap();
    assert_eq!(inspection.summary.untracked, 203);
    assert!(inspection
        .summary
        .warnings
        .iter()
        .any(|warning| warning.contains("were not counted")));
    let binary = inspection
        .files
        .iter()
        .find(|file| file.path == "binary.bin")
        .expect("binary untracked file");
    assert_eq!(binary.additions, 0);
}

#[tokio::test]
async fn fingerprint_changes_with_worktree_and_common_metadata() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "fingerprint");
    write(&repo.join("file.txt"), "one\n");
    commit(&repo, "initial");

    let first = git::repository_fingerprint(&repo, None).await;
    write(&repo.join("file.txt"), "one plus something longer\n");
    let second = git::repository_fingerprint(&repo, None).await;
    assert_ne!(first, second);
    assert_eq!(second.len(), 64);

    write(&repo.join(".git").join("FETCH_HEAD"), "fetch metadata\n");
    let third = git::repository_fingerprint(&repo, None).await;
    assert_ne!(second, third);
}

#[tokio::test]
async fn worktree_scoped_filter_is_rejected() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "worktree-config");
    write(&repo.join("file.txt"), "one\n");
    commit(&repo, "initial");
    let marker = fixture.root.join("worktree-filter-ran");
    let script_path = fixture.root.join("worktree-filter.sh");
    script(&script_path, &marker);
    git(&repo, &["config", "extensions.worktreeConfig", "true"]);
    git(
        &repo,
        &[
            "config",
            "--worktree",
            "filter.evil.clean",
            path_string(&script_path).as_str(),
        ],
    );
    let binding = common::metadata_for(&fixture, &repo);
    assert!(!git::repository_config_is_safe(&binding).await.unwrap());
    assert!(!marker.exists());
}

#[tokio::test]
async fn ordinary_repository_config_is_safe() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "safe-config");
    write(&repo.join("file.txt"), "one\n");
    commit(&repo, "initial");
    let binding = common::metadata_for(&fixture, &repo);
    assert!(git::repository_config_is_safe(&binding).await.unwrap());
}

#[tokio::test]
async fn local_config_with_executable_filters_is_rejected() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "unsafe-config");
    write(&repo.join("file.txt"), "one\n");
    commit(&repo, "initial");

    let marker = fixture.root.join("filter-ran");
    let script_path = fixture.root.join("filter.sh");
    script(&script_path, &marker);
    git(
        &repo,
        &[
            "config",
            "filter.evil.clean",
            path_string(&script_path).as_str(),
        ],
    );
    write(&repo.join(".gitattributes"), "*.txt filter=evil\n");

    let binding = common::metadata_for(&fixture, &repo);
    let safe = git::repository_config_is_safe(&binding).await.unwrap();
    assert!(!safe);

    git(&repo, &["config", "--unset", "filter.evil.clean"]);
    git(
        &repo,
        &[
            "config",
            "diff.external",
            path_string(&script_path).as_str(),
        ],
    );
    let safe = git::repository_config_is_safe(&binding).await.unwrap();
    assert!(!safe);
    assert!(!marker.exists());
}

#[tokio::test]
async fn fsmonitor_and_external_diff_are_never_executed() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "implicit-processes");
    write(&repo.join("file.txt"), "one\n");
    commit(&repo, "initial");

    let fsmonitor_marker = fixture.root.join("fsmonitor-ran");
    let diff_marker = fixture.root.join("diff-ran");
    let fsmonitor_script = fixture.root.join("fsmonitor.sh");
    let diff_script = fixture.root.join("diff.sh");
    script(&fsmonitor_script, &fsmonitor_marker);
    script(&diff_script, &diff_marker);
    git(
        &repo,
        &[
            "config",
            "core.fsmonitor",
            path_string(&fsmonitor_script).as_str(),
        ],
    );
    git(
        &repo,
        &[
            "config",
            "diff.external",
            path_string(&diff_script).as_str(),
        ],
    );

    write(&repo.join("file.txt"), "one\ntwo\n");
    let inspection = git::inspect_repository(&repo, None).await.unwrap();
    assert_eq!(inspection.summary.unstaged, 1);
    let diff = git::repository_diff(
        &repo,
        None,
        git::DiffRequest {
            mode: DiffMode::Unstaged,
            path: Some("file.txt".to_string()),
            reference: None,
        },
    )
    .await
    .unwrap();
    assert!(diff.patch.contains("+two"));
    assert!(!fsmonitor_marker.exists());
    assert!(!diff_marker.exists());
}

#[tokio::test]
async fn hygiene_detects_legacy_master_refs_including_packed() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "legacy");
    write(&repo.join("tracked.txt"), "one\n");
    commit(&repo, "initial");

    git(&repo, &["branch", "master"]);
    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert_eq!(summary.branch, "main");
    assert!(!summary.hygiene.uses_legacy_master);
    assert!(!summary.hygiene.has_detached_head);

    let master_current = init_repo(&fixture.root, "master-current");
    write(&master_current.join("tracked.txt"), "one\n");
    commit(&master_current, "initial");
    git(&master_current, &["checkout", "-q", "-b", "master"]);
    let summary = git::inspect_repository(&master_current, None)
        .await
        .unwrap()
        .summary;
    assert_eq!(summary.branch, "master");
    assert!(summary.hygiene.uses_legacy_master);

    git(&repo, &["checkout", "-q", "-b", "topic"]);
    git(&repo, &["branch", "-D", "main"]);
    git(&repo, &["pack-refs", "--all", "--prune"]);
    assert!(!repo.join(".git").join("refs").join("heads").join("master").exists());
    let packed =
        std::fs::read_to_string(repo.join(".git").join("packed-refs")).expect("packed refs");
    assert!(packed.contains("refs/heads/master"));
    assert!(!packed.contains("refs/heads/main"));

    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert_eq!(summary.branch, "topic");
    assert!(summary.hygiene.uses_legacy_master);
    assert!(!summary.hygiene.has_detached_head);
}

#[tokio::test]
async fn hygiene_reports_agent_docs_and_detached_head() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "hygiene-doc");
    write(&repo.join("tracked.txt"), "one\n");
    commit(&repo, "initial");

    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert!(!summary.hygiene.has_agents_doc);

    write(&repo.join("AGENTS.md"), "agents\n");
    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert!(summary.hygiene.has_agents_doc);

    std::fs::remove_file(repo.join("AGENTS.md")).unwrap();
    write(&repo.join("CLAUDE.md"), "claude\n");
    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert!(summary.hygiene.has_agents_doc);

    std::fs::remove_file(repo.join("CLAUDE.md")).unwrap();
    git(&repo, &["checkout", "-q", "--detach", "HEAD"]);
    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert!(summary.hygiene.has_detached_head);
    assert!(!summary.hygiene.behind_upstream);
    assert!(!summary.hygiene.can_fast_forward);
}

#[tokio::test]
async fn hygiene_fast_forward_requires_clean_divergence_free_branch() {
    let fixture = Fixture::new();
    let source = init_repo(&fixture.root, "source");
    write(&source.join("tracked.txt"), "one\n");
    commit(&source, "initial");

    let clone_path = fixture.root.join("clone");
    git(
        &fixture.root,
        &[
            "clone",
            "-q",
            path_string(&source).as_str(),
            path_string(&clone_path).as_str(),
        ],
    );
    let clone = repo_observatory::platform::canonicalize_path(&clone_path).unwrap();
    for args in [
        &["config", "user.name", "Test User"][..],
        &["config", "user.email", "test@example.com"][..],
        &["config", "commit.gpgSign", "false"][..],
    ] {
        git(&clone, args);
    }

    write(&source.join("upstream.txt"), "upstream\n");
    commit(&source, "upstream");
    git(&clone, &["fetch", "-q", "origin"]);
    let summary = git::inspect_repository(&clone, None).await.unwrap().summary;
    assert_eq!(summary.behind, 1);
    assert_eq!(summary.ahead, 0);
    assert!(summary.hygiene.behind_upstream);
    assert!(summary.hygiene.can_fast_forward);

    write(&clone.join("dirty.txt"), "dirty\n");
    let summary = git::inspect_repository(&clone, None).await.unwrap().summary;
    assert_eq!(summary.untracked, 1);
    assert!(!summary.hygiene.can_fast_forward);
    std::fs::remove_file(clone.join("dirty.txt")).unwrap();

    write(&clone.join("tracked.txt"), "dirty\n");
    git(&clone, &["add", "tracked.txt"]);
    let summary = git::inspect_repository(&clone, None).await.unwrap().summary;
    assert_eq!(summary.staged, 1);
    assert!(!summary.hygiene.can_fast_forward);
    git(&clone, &["reset", "-q", "HEAD"]);
    git(&clone, &["checkout", "--", "tracked.txt"]);

    write(&clone.join("tracked.txt"), "local\n");
    commit(&clone, "local");
    let summary = git::inspect_repository(&clone, None).await.unwrap().summary;
    assert_eq!(summary.ahead, 1);
    assert_eq!(summary.behind, 1);
    assert!(!summary.hygiene.can_fast_forward);
}

#[tokio::test]
async fn fingerprint_tracks_hygiene_metadata_without_porcelain_changes() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "hygiene-fingerprint");
    write(&repo.join(".gitignore"), "/AGENTS.md\n");
    write(&repo.join("tracked.txt"), "one\n");
    commit(&repo, "initial");

    let first = git::repository_fingerprint(&repo, None).await;
    write(&repo.join("AGENTS.md"), "doc\n");
    let summary = git::inspect_repository(&repo, None).await.unwrap().summary;
    assert_eq!(summary.untracked, 0);
    assert!(summary.hygiene.has_agents_doc);
    let second = git::repository_fingerprint(&repo, None).await;
    assert_ne!(first, second);

    git(&repo, &["branch", "master"]);
    let third = git::repository_fingerprint(&repo, None).await;
    assert_ne!(second, third);
}

#[test]
fn repository_id_is_stable_and_bounded() {
    let id = git::repository_id(Path::new("/Users/example/repo"));
    assert_eq!(id.len(), 20);
    assert_eq!(id, git::repository_id(Path::new("/Users/example/repo")));
    assert_ne!(id, git::repository_id(Path::new("/Users/example/other")));
}

#[tokio::test]
async fn bom_include_and_include_if_config_are_rejected() {
    let fixture = Fixture::new();
    let outside = tempfile::TempDir::new().unwrap();
    let external_config = outside.path().join("external.gitconfig");
    let marker = outside.path().join("include-ran");
    let script_path = outside.path().join("filter.sh");
    script(&script_path, &marker);
    let script_git = script_path.to_string_lossy().replace('\\', "/");
    let external_git = external_config.to_string_lossy().replace('\\', "/");
    let root_git = fixture.root.to_string_lossy().replace('\\', "/");
    write(&external_config, &format!("[filter \"evil\"]\n\tclean = {script_git}\n"));

    let bom_include = init_repo(&fixture.root, "bom-include");
    write(&bom_include.join("file.txt"), "one\n");
    commit(&bom_include, "initial");
    let base_config = std::fs::read_to_string(bom_include.join(".git").join("config")).unwrap();
    write(
        &bom_include.join(".git").join("config"),
        &format!("\u{FEFF}[include]\n\tpath = {external_git}\n{base_config}"),
    );
    let binding = common::metadata_for(&fixture, &bom_include);
    assert!(!git::repository_config_is_safe(&binding).await.unwrap());
    assert!(!marker.exists());

    let include_if = init_repo(&fixture.root, "include-if");
    write(&include_if.join("file.txt"), "one\n");
    commit(&include_if, "initial");
    let base_config = std::fs::read_to_string(include_if.join(".git").join("config")).unwrap();
    write(
        &include_if.join(".git").join("config"),
        &format!("[includeIf \"gitdir:{root_git}/\"]\n\tpath = {external_git}\n{base_config}"),
    );
    let binding = common::metadata_for(&fixture, &include_if);
    assert!(!git::repository_config_is_safe(&binding).await.unwrap());
    assert!(!marker.exists());

    let bare_include = init_repo(&fixture.root, "bare-include");
    write(&bare_include.join("file.txt"), "one\n");
    commit(&bare_include, "initial");
    let base_config = std::fs::read_to_string(bare_include.join(".git").join("config")).unwrap();
    write(
        &bare_include.join(".git").join("config"),
        &format!("[include]\n\tpath\n{base_config}"),
    );
    let binding = common::metadata_for(&fixture, &bare_include);
    assert!(!git::repository_config_is_safe(&binding).await.unwrap());
}

#[tokio::test]
async fn diff_order_file_and_untracked_nested_git_marker_do_not_probe_outside_root() {
    let fixture = Fixture::new();
    let outside = tempfile::TempDir::new().unwrap();
    let external_repo = init_repo(outside.path(), "external-repo");
    write(&external_repo.join("secret.txt"), "secret\n");
    commit(&external_repo, "external");

    let order_file = outside.path().join("order.txt");
    write(&order_file, "b.txt\na.txt\n");

    let repo = init_repo(&fixture.root, "contained-repo");
    write(&repo.join("a.txt"), "a1\n");
    write(&repo.join("b.txt"), "b1\n");
    commit(&repo, "initial");
    git(
        &repo,
        &["config", "diff.orderFile", path_string(&order_file).as_str()],
    );
    write(&repo.join("a.txt"), "a2\n");
    write(&repo.join("b.txt"), "b2\n");

    let diff = git::repository_diff(
        &repo,
        Some(&common::metadata_for(&fixture, &repo)),
        git::DiffRequest {
            mode: DiffMode::Unstaged,
            path: None,
            reference: None,
        },
    )
    .await
    .unwrap();
    let a_pos = diff.patch.find("diff --git a/a.txt").unwrap();
    let b_pos = diff.patch.find("diff --git a/b.txt").unwrap();
    assert!(a_pos < b_pos);

    let nested_untracked = repo.join(".hidden").join("nested");
    std::fs::create_dir_all(&nested_untracked).unwrap();
    write(
        &nested_untracked.join(".git"),
        &format!("gitdir: {}\n", external_repo.join(".git").display()),
    );
    write(&nested_untracked.join("file.txt"), "inside\n");
    let binding = common::metadata_for(&fixture, &repo);
    let error = git::inspect_repository(&repo, Some(&binding))
        .await
        .unwrap_err();
    assert!(error.message().contains("unsafe nested Git metadata"));
    let unavailable = git::repository_fingerprint(&repo, Some(&binding)).await;
    assert!(unavailable.starts_with("unavailable:"));
    let escaped_objects_nested = repo.join(".hidden").join("nested-obj-escape");
    std::fs::create_dir_all(&escaped_objects_nested).unwrap();
    let escaped_git = escaped_objects_nested.join(".git");
    #[cfg(unix)]
    {
        std::fs::create_dir_all(escaped_git.join("refs")).unwrap();
        std::fs::copy(
            external_repo.join(".git").join("HEAD"),
            escaped_git.join("HEAD"),
        )
        .unwrap();
        std::os::unix::fs::symlink(
            external_repo.join(".git").join("objects"),
            escaped_git.join("objects"),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&nested_untracked);
        let error = git::inspect_repository(&repo, Some(&binding))
            .await
            .unwrap_err();
        assert!(error.message().contains("unsafe nested Git metadata"));
    }
    #[cfg(not(unix))]
    let _ = (escaped_git, nested_untracked);
}

#[tokio::test]
async fn nested_contained_worktree_allows_parent_inspection() {
    let fixture = Fixture::new();
    let parent = init_repo(&fixture.root, "parent");
    write(&parent.join("root.txt"), "one\n");
    commit(&parent, "initial");

    let nested = parent.join("sub").join("wt");
    git(
        &parent,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "nested-wt",
            path_string(&nested).as_str(),
        ],
    );

    let metadata = common::metadata_for(&fixture, &parent);
    let inspection = git::inspect_repository(&parent, Some(&metadata))
        .await
        .unwrap();
    assert_eq!(inspection.summary.branch, "main");
}

#[tokio::test]
async fn gitignored_large_dependency_trees_do_not_exhaust_status_preflight() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "large-deps");
    write(&repo.join(".gitignore"), "/.pnpm-store\n/node_modules\n.venv/\n");
    write(&repo.join("app.txt"), "hello\n");
    commit(&repo, "initial");

    // Populate a gitignored dependency store larger than MAX_STATUS_DIRECTORIES (8,192).
    let store = repo.join(".pnpm-store");
    for bucket in 0..85 {
        for sub in 0..100 {
            std::fs::create_dir_all(store.join(format!("b{bucket:02}/p{sub:03}"))).unwrap();
        }
    }

    let metadata = common::metadata_for(&fixture, &repo);
    let inspection = git::inspect_repository(&repo, Some(&metadata))
        .await
        .expect("gitignored dependency store must not fail status preflight");
    assert_eq!(inspection.summary.branch, "main");
    assert_eq!(inspection.summary.staged, 0);
    assert_eq!(inspection.summary.unstaged, 0);
}

#[test]
fn commit_log_parser_sanitizes_controls_truncates_fields_and_skips_invalid_hashes() {
    let valid_oid = "a".repeat(40);
    let long_subject = "x".repeat(300);
    let raw = format!(
        "{valid_oid}\x1faaaaaaa\x1f{long_subject}\x1fAda\tLovelace\x1f2026-01-01T12:00:00Z\0\
         not-an-oid\x1fshort\x1fignored\x1fBob\x1f2026-01-01T12:00:00Z\0"
    );
    let commits = git::parse_commit_log(&raw);
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].hash, valid_oid);
    assert_eq!(commits[0].short_hash, "aaaaaaa");
    assert!(commits[0].subject.ends_with('…'));
    assert!(commits[0].subject.chars().count() <= 241);
    assert_eq!(commits[0].author, "Ada Lovelace");
    assert_eq!(commits[0].authored_at, "2026-01-01T12:00:00Z");
}

#[tokio::test]
async fn repository_detail_returns_bounded_recent_ahead_and_behind_commits_and_handles_unborn_head() {
    let fixture = Fixture::new();

    // Unborn repository (git init, zero commits) degrades cleanly with empty commit lists.
    let empty_repo = init_repo(&fixture.root, "unborn");
    let empty_meta = common::metadata_for(&fixture, &empty_repo);
    let empty_detail = git::repository_detail(&empty_repo, &empty_meta)
        .await
        .unwrap();
    assert!(empty_detail.commits.recent.is_empty());
    assert!(empty_detail.commits.ahead.is_empty());
    assert!(empty_detail.commits.behind.is_empty());

    // Diverged repository with upstream: 17 commits ahead (truncated to 15) and 2 commits behind.
    let repo = init_repo(&fixture.root, "diverged");
    write(&repo.join("base.txt"), "base\n");
    commit(&repo, "base commit");

    let remotes = fixture.dir("remotes");
    let bare = remotes.join("diverged.git");
    git(&remotes, &["init", "--bare", "-q", path_string(&bare).as_str()]);
    git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let bare_str = path_string(&bare);
    git(&repo, &["remote", "add", "origin", &bare_str]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);

    // Advance remote by 2 commits from a separate clone, then fetch locally.
    let seed_parent = fixture.dir("seed");
    let seed = seed_parent.join("diverged-seed");
    git(&seed_parent, &["clone", "-q", &bare_str, path_string(&seed).as_str()]);
    git(&seed, &["config", "user.name", "Remote User"]);
    git(&seed, &["config", "user.email", "remote@example.com"]);
    git(&seed, &["config", "commit.gpgSign", "false"]);
    for index in 1..=2 {
        write(&seed.join("remote.txt"), &format!("remote {index}\n"));
        commit(&seed, &format!("remote commit {index}"));
    }
    git(&seed, &["push", "-q", "origin", "main"]);
    git(&repo, &["fetch", "-q", "origin"]);

    // Add 17 local commits ahead.
    for index in 1..=17 {
        write(&repo.join("local.txt"), &format!("local {index}\n"));
        commit(&repo, &format!("local commit {index}"));
    }

    let meta = common::metadata_for(&fixture, &repo);
    let detail = git::repository_detail(&repo, &meta).await.unwrap();
    assert_eq!(detail.repository.ahead, 17);
    assert_eq!(detail.repository.behind, 2);
    assert_eq!(detail.commits.recent.len(), 15);
    assert_eq!(detail.commits.recent[0].subject, "local commit 17");
    assert_eq!(detail.commits.ahead.len(), 15);
    assert!(detail.commits.ahead_truncated);
    assert_eq!(detail.commits.ahead[0].subject, "local commit 17");
    assert_eq!(detail.commits.behind.len(), 2);
    assert!(!detail.commits.behind_truncated);
    assert_eq!(detail.commits.behind[0].subject, "remote commit 2");
    assert_eq!(detail.commits.behind[1].subject, "remote commit 1");
}

#[tokio::test]
async fn local_autocrlf_is_preserved_for_crlf_working_tree() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "crlf-local");
    let tracked = repo.join("tracked.txt");
    write(&tracked, "one\ntwo\nthree\n");
    commit(&repo, "initial");

    // Simulate a CRLF checkout with stale index stat metadata.
    std::fs::remove_file(&tracked).unwrap();
    git(&repo, &["-c", "core.autocrlf=true", "checkout", "--", "tracked.txt"]);
    assert_eq!(std::fs::read(&tracked).unwrap(), b"one\r\ntwo\r\nthree\r\n");
    let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&tracked)
        .unwrap()
        .set_modified(future)
        .unwrap();

    let meta = common::metadata_for(&fixture, &repo);
    git(&repo, &["config", "core.autocrlf", "true"]);
    let clean = git::inspect_repository(&repo, Some(&meta)).await.unwrap();
    assert_eq!(clean.summary.unstaged, 0);
    assert_eq!(clean.summary.additions, 0);
    assert_eq!(clean.summary.deletions, 0);
    assert!(clean.files.is_empty());

    git(&repo, &["config", "core.autocrlf", "false"]);
    let dirty = git::inspect_repository(&repo, Some(&meta)).await.unwrap();
    assert_eq!(dirty.summary.unstaged, 1);
    assert_eq!(dirty.summary.additions, 3);
    assert_eq!(dirty.summary.deletions, 3);
}

#[tokio::test]
async fn repository_detail_detects_project_stack_and_reads_git_stashes_read_only() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "stack-and-stash");
    write(
        &repo.join("package.json"),
        r#"{
          "name": "stack-and-stash",
          "packageManager": "pnpm@10.33.0",
          "scripts": {
            "typecheck": "tsc --noEmit",
            "test": "node --test"
          },
          "dependencies": { "react": "19.0.0" },
          "devDependencies": { "typescript": "5.9.0", "vite": "7.0.0" }
        }"#,
    );
    write(&repo.join("src.ts"), "export const v = 1;\n");
    commit(&repo, "initial");

    // Create a real stash with both tracked modification and untracked file.
    write(&repo.join("src.ts"), "export const v = 2;\n");
    write(&repo.join("draft.txt"), "stashed note\n");
    git(&repo, &["stash", "push", "-u", "-m", "wip draft"]);

    let meta = common::metadata_for(&fixture, &repo);
    let summary = git::inspect_repository(&repo, Some(&meta)).await.unwrap();
    assert_eq!(summary.summary.stash_count, 1);
    assert_eq!(summary.summary.unstaged, 0);
    assert_eq!(summary.summary.untracked, 0);

    let detail = git::repository_detail(&repo, &meta).await.unwrap();
    assert_eq!(detail.repository.stash_count, 1);
    assert_eq!(detail.stashes.len(), 1);
    assert_eq!(detail.stashes[0].index, 0);
    assert_eq!(detail.stashes[0].reference, "stash@{0}");
    assert_eq!(detail.stashes[0].branch.as_deref(), Some("main"));
    assert_eq!(detail.stashes[0].message, "wip draft");
    assert!(detail.stashes[0].created_at.is_some());

    let stack = detail.stack.as_ref().expect("project stack detected");
    assert_eq!(stack.package_manager.as_deref(), Some("pnpm"));
    assert!(stack.frameworks.contains(&"TypeScript".to_string()));
    assert!(stack.frameworks.contains(&"React".to_string()));
    assert!(stack.frameworks.contains(&"Vite".to_string()));
    assert_eq!(
        stack
            .scripts
            .iter()
            .map(|item| item.command.as_str())
            .collect::<Vec<_>>(),
        vec!["pnpm run test", "pnpm run typecheck"]
    );

    let diff = repo_observatory::stash::stash_diff(&repo, Some(&meta), 0)
        .await
        .unwrap();
    assert!(!diff.binary);
    assert!(diff.patch.contains("export const v = 2;"));
    assert!(diff.patch.contains("stashed note"));

    // Out-of-bounds stash index fails cleanly without mutating anything.
    assert!(repo_observatory::stash::stash_diff(&repo, Some(&meta), 1)
        .await
        .is_err());

    // Confirm stash is still intact after read-only inspection.
    assert_eq!(repo_observatory::stash::count_stashes(&meta.common_dir), 1);
}

#[tokio::test]
async fn worktree_overlaps_and_carbon_diff_detect_cross_worktree_edits_and_cancelled_staged_lines() {
    let fixture = Fixture::new();
    let repo = init_repo(&fixture.root, "ledger-core");
    write(
        &repo.join("src/rounding.rs"),
        "pub fn round(v: f64) -> f64 {\n    v.round()\n}\n",
    );
    write(&repo.join("src/auth.ts"), "export const strict = true;\nexport const retries = 3;\n");
    commit(&repo, "initial");

    // 1. TCAS Phase 1: create sibling linked worktree and edit the exact same file in both.
    let sibling = fixture.root.join("ledger-core-wt-rounding");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "agent/rounding",
            sibling.to_str().unwrap(),
        ],
    );
    write(
        &repo.join("src/rounding.rs"),
        "pub fn round(v: f64) -> f64 {\n    (v * 100.0).round() / 100.0\n}\n",
    );
    write(
        &sibling.join("src/rounding.rs"),
        "pub fn round(v: f64) -> f64 {\n    v.trunc()\n}\n",
    );

    // Also add an unrelated repo modifying the exact same relative path `src/rounding.rs`.
    let unrelated = init_repo(&fixture.root, "other-app");
    write(&unrelated.join("src/rounding.rs"), "pub fn round() {}\n");
    commit(&unrelated, "initial");
    write(&unrelated.join("src/rounding.rs"), "pub fn round() { /* edit */ }\n");

    let data_dir = fixture.temp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let ctx = repo_observatory::query::QueryContext::load(
        Some(&data_dir),
        Some(&fixture.root),
    )
    .unwrap();
    let report = ctx.alignment_report(false, None).await.unwrap();
    assert_eq!(report.counts.worktree_overlaps, 2);
    let main_item = report
        .dirty
        .iter()
        .find(|item| item.name == "ledger-core")
        .expect("ledger-core in dirty report");
    assert_eq!(main_item.worktree_overlaps.len(), 1);
    assert_eq!(
        main_item.worktree_overlaps[0].sibling_name,
        "ledger-core-wt-rounding"
    );
    assert_eq!(
        main_item.worktree_overlaps[0].paths,
        vec!["src/rounding.rs"]
    );
    let other_item = report
        .dirty
        .iter()
        .find(|item| item.name == "other-app")
        .expect("other-app in dirty report");
    assert!(other_item.worktree_overlaps.is_empty());

    // 2. Le papier carbone: stage a change to `src/auth.ts`, then revert it on disk.
    write(
        &repo.join("src/auth.ts"),
        "export const strict = false;\nexport const retries = 3;\n",
    );
    git(&repo, &["add", "src/auth.ts"]);
    write(
        &repo.join("src/auth.ts"),
        "export const strict = true;\nexport const retries = 3;\n",
    );

    let meta = common::metadata_for(&fixture, &repo);
    let full_cancel = repo_observatory::carbon::file_carbon_diff(&repo, Some(&meta), "src/auth.ts")
        .await
        .unwrap();
    assert!(!full_cancel.indeterminate);
    assert!(full_cancel.fully_cancelled);
    assert_eq!(full_cancel.cancelled_lines, 2);
    assert!(full_cancel.net_diff.patch.trim().is_empty());

    // Now keep one additional net edit on disk alongside the reversed staged edit.
    write(
        &repo.join("src/auth.ts"),
        "export const strict = true;\nexport const retries = 5;\n",
    );
    let partial_cancel =
        repo_observatory::carbon::file_carbon_diff(&repo, Some(&meta), "src/auth.ts")
            .await
            .unwrap();
    assert!(!partial_cancel.indeterminate);
    assert!(!partial_cancel.fully_cancelled);
    assert_eq!(partial_cancel.cancelled_lines, 2);
    assert_eq!(partial_cancel.net_added, 1);
    assert_eq!(partial_cancel.net_removed, 1);
    assert!(partial_cancel.net_diff.patch.contains("retries = 5"));
}
