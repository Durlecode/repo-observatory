mod common;

use std::path::{Path, PathBuf};

use repo_observatory::metadata;

use common::{write, Fixture};

fn fake_repo(path: &Path) {
    std::fs::create_dir_all(path.join(".git").join("objects")).expect("fake git objects");
}

fn fake_repo_path(path: &Path) -> PathBuf {
    repo_observatory::platform::canonicalize_path(path).expect("canonical fake repository")
}

fn chain(root: &Path, prefix: &str, depth: usize) -> PathBuf {
    let mut current = root.join(prefix);
    for index in 0..depth {
        current.push(format!("d{index}"));
    }
    std::fs::create_dir_all(&current).expect("deep chain");
    current
}

#[test]
fn discovery_is_bounded_and_does_not_follow_symlinked_directories() {
    let fixture = Fixture::new();
    let root = fixture.root.clone();

    for index in 0..(metadata::MAX_REPOSITORIES + 1) {
        let repo = root.join(format!("repo-{index:03}"));
        std::fs::create_dir_all(repo.join(".git").join("objects")).unwrap();
    }
    let discovery = metadata::discover_repositories(&root);
    assert_eq!(discovery.paths.len(), metadata::MAX_REPOSITORIES);
    assert!(discovery
        .warnings
        .iter()
        .any(|warning| warning.contains("Repository limit reached")));

    let outside = tempfile::TempDir::new().unwrap();
    let outside_repo = outside.path().join("outside-repo");
    fake_repo(&outside_repo);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside_repo, root.join("linked-outside")).unwrap();
    let discovery = metadata::discover_repositories(&root);
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.starts_with(&outside_repo)));
}

#[test]
fn discovery_applies_depth_and_entry_limits() {
    let fixture = Fixture::new();
    let root = fixture.root.clone();

    let deep_repo = chain(&root, "found", 11);
    fake_repo(&deep_repo);

    let blocked = chain(&root, "blocked", 11);
    let too_deep = blocked.join("late");
    fake_repo(&too_deep);

    let discovery = metadata::discover_repositories(&root);
    assert!(discovery
        .paths
        .iter()
        .any(|path| path.ends_with("found/d0/d1/d2/d3/d4/d5/d6/d7/d8/d9/d10")));
    assert!(!discovery.paths.iter().any(|path| path.ends_with("late/d0")));
    assert!(discovery
        .warnings
        .iter()
        .any(|warning| warning.contains("Discovery depth limit")));

    let fixture = Fixture::new();
    let root = fixture.root.clone();
    let entries = root.join("entries");
    std::fs::create_dir_all(&entries).unwrap();
    for index in 0..501 {
        write(&entries.join(format!("f{index:04}")), "x");
    }
    fake_repo(&entries.join("zzz"));
    let discovery = metadata::discover_repositories(&root);
    assert!(discovery
        .warnings
        .iter()
        .any(|warning| warning.contains("Folder entry limit")));
}

#[test]
fn discovery_fails_closed_on_unsafe_git_metadata() {
    let fixture = Fixture::new();
    let root = fixture.root.clone();
    let outside = tempfile::TempDir::new().unwrap();

    let external_gitdir = outside.path().join("external.git");
    std::fs::create_dir_all(external_gitdir.join("objects")).unwrap();

    let symlinked = root.join("symlinked-git");
    std::fs::create_dir_all(&symlinked).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&external_gitdir, symlinked.join(".git")).unwrap();

    let file_marker = root.join("outside-file");
    std::fs::create_dir_all(&file_marker).unwrap();
    write(
        &file_marker.join(".git"),
        &format!("gitdir: {}\n", external_gitdir.display()),
    );

    let alternates = root.join("alternates");
    fake_repo(&alternates);
    write(
        &alternates
            .join(".git")
            .join("objects")
            .join("info")
            .join("alternates"),
        &format!("{}\n", external_gitdir.join("objects").display()),
    );

    let commondir_outside = root.join("commondir-outside");
    let commondir_gitdir = root.join("commondir-gitdir");
    std::fs::create_dir_all(&commondir_gitdir).unwrap();
    std::fs::create_dir_all(&commondir_outside).unwrap();
    write(
        &commondir_gitdir.join("commondir"),
        &format!("{}\n", external_gitdir.display()),
    );
    write(
        &commondir_outside.join(".git"),
        &format!("gitdir: {}\n", commondir_gitdir.display()),
    );

    let split_index = root.join("split-index");
    fake_repo(&split_index);
    common::write(
        &split_index.join(".git").join("sharedindex.abcdef"),
        "split\n",
    );
    let split_index_upper = root.join("split-index-upper");
    fake_repo(&split_index_upper);
    common::write(
        &split_index_upper.join(".git").join("SHAREDINDEX.ABCDEF"),
        "split\n",
    );

    #[cfg(unix)]
    {
        let object_symlink = root.join("object-symlink");
        fake_repo(&object_symlink);
        std::os::unix::fs::symlink(
            external_gitdir.join("objects"),
            object_symlink.join(".git").join("objects").join("escape"),
        )
        .unwrap();
    }

    let discovery = metadata::discover_repositories(&root);
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.ends_with("symlinked-git")));
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.ends_with("outside-file")));
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.ends_with("alternates")));
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.ends_with("commondir-outside")));
    #[cfg(unix)]
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.ends_with("object-symlink")));
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.ends_with("split-index")));
    assert!(!discovery
        .paths
        .iter()
        .any(|path| path.ends_with("split-index-upper")));
    assert!(
        discovery
            .warnings
            .iter()
            .filter(|warning| warning.contains("Git metadata resolves outside"))
            .count()
            >= 2
    );

    let valid_worktree = root.join("worktree");
    let main = root.join("main");
    fake_repo(&main);
    let worktree_gitdir = main.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&worktree_gitdir).unwrap();
    write(&worktree_gitdir.join("commondir"), "../..\n");
    std::fs::create_dir_all(&valid_worktree).unwrap();
    write(
        &valid_worktree.join(".git"),
        &format!("gitdir: {}\n", worktree_gitdir.display()),
    );

    let discovery = metadata::discover_repositories(&root);
    let worktree = fake_repo_path(&valid_worktree);
    let metadata = discovery
        .metadata
        .get(&worktree)
        .expect("valid worktree metadata");
    assert!(metadata.is_worktree);
    assert_eq!(metadata.common_dir, main.join(".git"));

    let plain_gitdir = root.join("plain-gitdir");
    std::fs::create_dir_all(plain_gitdir.join("objects")).unwrap();
    let plain_marker = root.join("plain-marker");
    std::fs::create_dir_all(&plain_marker).unwrap();
    write(
        &plain_marker.join(".git"),
        &format!("gitdir: {}\n", plain_gitdir.display()),
    );
    let discovery = metadata::discover_repositories(&root);
    let plain = discovery
        .metadata
        .get(&fake_repo_path(&plain_marker))
        .expect("plain gitdir metadata");
    assert!(!plain.is_worktree);
    assert_eq!(plain.common_dir, plain_gitdir);
}

#[test]
fn discovery_applies_name_and_path_exclusions() {
    let fixture = Fixture::new();
    let root = fixture.root.clone();

    let name_excluded = root.join("archive").join("package");
    fake_repo(&name_excluded);
    let nested_name_excluded = root.join("src").join("archive").join("package");
    fake_repo(&nested_name_excluded);
    let path_excluded = root.join("external").join("cache").join("package");
    fake_repo(&path_excluded);
    let path_kept = root.join("external").join("keep").join("package");
    fake_repo(&path_kept);
    let plain = root.join("alpha");
    fake_repo(&plain);

    let excluded = metadata::ExcludedFolders::from_values(&[
        "archive".to_string(),
        "external/cache".to_string(),
    ]);
    let filtered = metadata::discover_repositories_filtered(&root, &excluded);
    for path in [&name_excluded, &nested_name_excluded, &path_excluded] {
        assert!(
            !filtered.paths.contains(&fake_repo_path(path)),
            "{} should be excluded",
            path.display()
        );
    }
    for path in [&path_kept, &plain] {
        assert!(
            filtered.paths.contains(&fake_repo_path(path)),
            "{} should be discovered",
            path.display()
        );
    }

    let all = metadata::discover_repositories(&root);
    assert!(all.paths.contains(&fake_repo_path(&name_excluded)));
    assert!(all.paths.contains(&fake_repo_path(&path_excluded)));
}

#[cfg(unix)]
#[test]
fn excluded_worktree_registration_path_is_rejected_before_canonicalization() {
    let fixture = Fixture::new();
    let root = fixture.root.clone();

    let main = root.join("main");
    fake_repo(&main);
    // `vendor` is skipped by the walk, so this repository is only reachable through the
    // worktree registration below.
    let hidden_target = root.join("vendor").join("pkg");
    fake_repo(&hidden_target);

    std::fs::create_dir_all(root.join("blocked")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&hidden_target, root.join("blocked").join("wt")).unwrap();

    let worktree_gitdir = main.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&worktree_gitdir).unwrap();
    write(&worktree_gitdir.join("commondir"), "../..\n");
    write(
        &worktree_gitdir.join("gitdir"),
        &format!("{}\n", root.join("blocked/wt/.git").display()),
    );

    let all = metadata::discover_repositories(&root);
    assert!(
        all.paths.contains(&fake_repo_path(&hidden_target)),
        "unfiltered discovery reaches the target through the registration"
    );

    let excluded = metadata::ExcludedFolders::from_values(&["blocked".to_string()]);
    let filtered = metadata::discover_repositories_filtered(&root, &excluded);
    assert!(
        !filtered.paths.contains(&fake_repo_path(&hidden_target)),
        "the lexical registration path stays excluded even though it resolves to a visible folder"
    );
    assert!(filtered.paths.contains(&fake_repo_path(&main)));
}

#[test]
fn discovery_uses_bfs_prunes_repo_trees_and_still_finds_nested_worktrees() {
    let fixture = Fixture::new();
    let root = fixture.root.clone();

    // A repository whose source tree has more folders than MAX_VISITED_DIRECTORIES must not
    // starve later sibling repositories.
    let big_repo = root.join("aaa-big-repo");
    fake_repo(&big_repo);
    for group in 0..10 {
        for sub in 0..100 {
            std::fs::create_dir_all(big_repo.join(format!("src-{group:02}/mod-{sub:03}")))
                .unwrap();
        }
    }

    // A linked worktree nested inside the big repository is still discovered through
    // `.git/worktrees/*/gitdir` without walking the parent source tree.
    let nested_wt = big_repo.join(".worktrees").join("agent-wt");
    let wt_gitdir = big_repo.join(".git").join("worktrees").join("agent-wt");
    std::fs::create_dir_all(&wt_gitdir).unwrap();
    std::fs::create_dir_all(&nested_wt).unwrap();
    write(&wt_gitdir.join("commondir"), "../..\n");
    write(
        &wt_gitdir.join("gitdir"),
        &format!("{}\n", nested_wt.join(".git").display()),
    );
    write(
        &nested_wt.join(".git"),
        &format!("gitdir: {}\n", wt_gitdir.display()),
    );

    // A large non-Git folder alphabetically earlier must not starve sibling repositories at
    // depth 1 because traversal is breadth-first.
    let deep_non_git = root.join("aab-non-git-archive");
    for group in 0..10 {
        for sub in 0..90 {
            std::fs::create_dir_all(deep_non_git.join(format!("g{group:02}/s{sub:03}"))).unwrap();
        }
    }

    let zzz_repo = root.join("zzz-sibling-repo");
    fake_repo(&zzz_repo);

    let discovery = metadata::discover_repositories(&root);
    assert!(
        discovery.paths.contains(&fake_repo_path(&big_repo)),
        "expected aaa-big-repo to be discovered"
    );
    assert!(
        discovery.paths.contains(&fake_repo_path(&zzz_repo)),
        "expected zzz-sibling-repo to be discovered despite large earlier folders"
    );
    let wt_canonical = fake_repo_path(&nested_wt);
    assert!(
        discovery.paths.contains(&wt_canonical),
        "expected nested linked worktree to be discovered via .git/worktrees/*/gitdir"
    );
    assert!(discovery.metadata[&wt_canonical].is_worktree);
}

#[test]
fn discovery_records_non_git_top_level_folders_and_excludes_containers_and_exclusions() {
    let fixture = Fixture::new();
    let root = fixture.root.clone();

    let git_repo = root.join("alpha");
    fake_repo(&git_repo);
    let container_child = root.join("group").join("inner");
    fake_repo(&container_child);

    let unversioned = root.join("scratch-app");
    std::fs::create_dir_all(&unversioned).unwrap();
    let excluded_non_git = root.join("noise");
    std::fs::create_dir_all(&excluded_non_git).unwrap();
    let skipped_dir = root.join("node_modules");
    std::fs::create_dir_all(&skipped_dir).unwrap();
    let hidden_dir = root.join(".hidden-scratch");
    std::fs::create_dir_all(&hidden_dir).unwrap();
    #[cfg(unix)]
    {
        let outside = tempfile::TempDir::new().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("symlink-folder")).unwrap();
    }

    let excluded = metadata::ExcludedFolders::from_values(&["noise".to_string()]);
    let discovery = metadata::discover_repositories_filtered(&root, &excluded);
    let folder_names: Vec<&str> = discovery
        .non_git_folders
        .iter()
        .map(|folder| folder.name.as_str())
        .collect();
    assert_eq!(folder_names, vec!["scratch-app"]);
    assert_eq!(
        discovery.non_git_folders[0].path,
        repo_observatory::platform::canonicalize_path(&unversioned)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    );
}
