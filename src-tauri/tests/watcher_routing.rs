use std::collections::HashSet;
use std::path::PathBuf;

use repo_observatory::metadata::ExcludedFolders;
use repo_observatory::watcher::{is_noise_path, keep_event_path, route_paths, RouteRepo};

fn repos() -> Vec<RouteRepo> {
    vec![
        RouteRepo {
            id: "main-repo".to_string(),
            path: PathBuf::from("/workspace/main"),
            git_dir: PathBuf::from("/workspace/main/.git"),
            common_dir: PathBuf::from("/workspace/main/.git"),
        },
        RouteRepo {
            id: "linked-repo".to_string(),
            path: PathBuf::from("/workspace/linked"),
            git_dir: PathBuf::from("/workspace/main/.git/worktrees/linked"),
            common_dir: PathBuf::from("/workspace/main/.git"),
        },
    ]
}

fn ids(values: &[&str]) -> HashSet<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

#[test]
fn working_tree_changes_route_to_their_repository() {
    let repo_list = repos();
    let route = route_paths(
        &repo_list,
        &[
            PathBuf::from("/workspace/main/src/lib.rs"),
            PathBuf::from("/workspace/linked/src/lib.rs"),
        ],
    );
    assert_eq!(route.ids, ids(&["main-repo", "linked-repo"]));
    assert!(!route.rescan);
}

#[test]
fn shared_metadata_routes_to_every_worktree() {
    let repo_list = repos();
    let shared = route_paths(
        &repo_list,
        &[
            PathBuf::from("/workspace/main/.git/FETCH_HEAD"),
            PathBuf::from("/workspace/main/.git/refs/heads/main"),
        ],
    );
    assert_eq!(shared.ids, ids(&["main-repo", "linked-repo"]));
    assert!(!shared.rescan);

    let worktree_head = route_paths(
        &repo_list,
        &[PathBuf::from("/workspace/main/.git/worktrees/linked/HEAD")],
    );
    assert_eq!(worktree_head.ids, ids(&["main-repo", "linked-repo"]));
    assert!(!worktree_head.rescan);

    let private_index = route_paths(
        &repo_list,
        &[PathBuf::from("/workspace/main/.git/worktrees/linked/index")],
    );
    assert_eq!(private_index.ids, ids(&["linked-repo"]));
    assert!(!private_index.rescan);

    let main_index = route_paths(&repo_list, &[PathBuf::from("/workspace/main/.git/index")]);
    assert_eq!(main_index.ids, ids(&["main-repo"]));
    assert!(!main_index.rescan);
}

#[test]
fn routing_stays_within_one_common_dir_and_uses_deepest_working_tree() {
    let repo_list = vec![
        RouteRepo {
            id: "main-a".to_string(),
            path: PathBuf::from("/workspace/a/main"),
            git_dir: PathBuf::from("/workspace/a/main/.git"),
            common_dir: PathBuf::from("/workspace/a/main/.git"),
        },
        RouteRepo {
            id: "linked-a".to_string(),
            path: PathBuf::from("/workspace/a/linked"),
            git_dir: PathBuf::from("/workspace/a/main/.git/worktrees/linked"),
            common_dir: PathBuf::from("/workspace/a/main/.git"),
        },
        RouteRepo {
            id: "main-b".to_string(),
            path: PathBuf::from("/workspace/b/main"),
            git_dir: PathBuf::from("/workspace/b/main/.git"),
            common_dir: PathBuf::from("/workspace/b/main/.git"),
        },
        RouteRepo {
            id: "linked-b".to_string(),
            path: PathBuf::from("/workspace/b/linked"),
            git_dir: PathBuf::from("/workspace/b/main/.git/worktrees/linked"),
            common_dir: PathBuf::from("/workspace/b/main/.git"),
        },
        RouteRepo {
            id: "nested".to_string(),
            path: PathBuf::from("/workspace/a/main/sub/nested"),
            git_dir: PathBuf::from("/workspace/a/main/sub/nested/.git"),
            common_dir: PathBuf::from("/workspace/a/main/sub/nested/.git"),
        },
    ];

    let linked_head = route_paths(
        &repo_list,
        &[PathBuf::from(
            "/workspace/a/main/.git/worktrees/linked/HEAD",
        )],
    );
    assert_eq!(linked_head.ids, ids(&["main-a", "linked-a"]));

    let main_a_index = route_paths(&repo_list, &[PathBuf::from("/workspace/a/main/.git/index")]);
    assert_eq!(main_a_index.ids, ids(&["main-a"]));

    let main_b_index = route_paths(&repo_list, &[PathBuf::from("/workspace/b/main/.git/index")]);
    assert_eq!(main_b_index.ids, ids(&["main-b"]));

    let shared_refs = route_paths(
        &repo_list,
        &[PathBuf::from("/workspace/a/main/.git/refs/heads/main")],
    );
    assert_eq!(shared_refs.ids, ids(&["main-a", "linked-a"]));

    let nested_worktree = route_paths(
        &repo_list,
        &[PathBuf::from("/workspace/a/main/sub/nested/src/lib.rs")],
    );
    assert_eq!(nested_worktree.ids, ids(&["nested"]));
}

#[test]
fn git_marker_changes_request_a_rescan() {
    let repo_list = repos();
    let route = route_paths(&repo_list, &[PathBuf::from("/workspace/new-repo/.git")]);
    assert!(route.rescan);
    assert!(route.ids.is_empty());

    // A modify event on an already-known `.git` directory routes only to its owners instead of
    // triggering a full workspace rescan.
    let existing = route_paths(&repo_list, &[PathBuf::from("/workspace/main/.git")]);
    assert!(!existing.rescan);
    assert_eq!(existing.ids, ids(&["main-repo", "linked-repo"]));
}

#[test]
fn exclusions_cover_names_paths_and_excluded_git_metadata() {
    let root = PathBuf::from("/workspace");
    let excluded = ExcludedFolders::from_values(&[
        "node_modules".to_string(),
        "vendor/cache".to_string(),
    ]);
    for path in [
        "/workspace/node_modules",
        "/workspace/node_modules/pkg/.git",
        "/workspace/src/node_modules/pkg/.git/HEAD",
        "/workspace/vendor/cache",
        "/workspace/vendor/cache/lib/.git",
        "/workspace/vendor/cache/lib",
    ] {
        assert!(
            excluded.matches_path(&root, &PathBuf::from(path)),
            "{path} should be excluded"
        );
    }
    for path in [
        "/workspace",
        "/workspace/src",
        "/workspace/vendor",
        "/workspace/vendor/keep",
        "/workspace/vendor/keep/.git",
        "/workspace/node_modules-build",
    ] {
        assert!(
            !excluded.matches_path(&root, &PathBuf::from(path)),
            "{path} should be watched"
        );
    }

    let named_root = PathBuf::from("/workspace/node_modules");
    assert!(!excluded.matches_path(&named_root, &named_root));
    assert!(!excluded.matches_path(&named_root, &named_root.join("pkg")));
    assert!(excluded.matches_path(
        &named_root,
        &named_root.join("node_modules").join("pkg")
    ));
}

#[test]
fn a_file_that_shares_an_excluded_folder_name_is_not_dropped() {
    let temp = tempfile::TempDir::new().unwrap();
    let root = repo_observatory::platform::canonicalize_path(temp.path()).unwrap();
    std::fs::create_dir_all(root.join("archive")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src").join("archive"), "file").unwrap();
    let excluded = ExcludedFolders::from_values(&["archive".to_string()]);

    assert!(excluded.matches_event_path(&root, &root.join("archive")));
    // A leaf file with the excluded name is not an excluded folder.
    assert!(!excluded.matches_event_path(&root, &root.join("src").join("archive")));
    // A deleted or never-created entry has no reliable type and stays routable.
    assert!(!excluded.matches_event_path(&root, &root.join("missing").join("archive")));
    // A matching ancestor is a folder by construction.
    assert!(excluded.matches_event_path(
        &root,
        &root.join("src").join("archive").join("child")
    ));
    // Excluded `.git` folders still drop their contents.
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let git_excluded = ExcludedFolders::from_values(&[".git".to_string()]);
    assert!(git_excluded.matches_event_path(&root, &root.join(".git")));
    assert!(!git_excluded.matches_event_path(&root, &root.join("src").join(".git")));
}

#[test]
fn visible_worktree_keeps_shared_metadata_under_an_excluded_main() {
    let root = PathBuf::from("/workspace");
    let excluded = ExcludedFolders::from_values(&["blocked".to_string()]);
    let repos = vec![RouteRepo {
        id: "worktree".to_string(),
        path: root.join("wt"),
        git_dir: root.join("blocked/.git/worktrees/wt"),
        common_dir: root.join("blocked/.git"),
    }];

    for path in [
        root.join("blocked/.git/refs/heads/main"),
        root.join("blocked/.git/worktrees/wt/HEAD"),
        root.join("wt/src/lib.rs"),
    ] {
        assert!(
            keep_event_path(&root, &path, &excluded, &repos),
            "{} should stay routable",
            path.display()
        );
    }
    for path in [
        root.join("blocked/src/lib.rs"),
        root.join("blocked/another/file"),
    ] {
        assert!(
            !keep_event_path(&root, &path, &excluded, &repos),
            "{} belongs to the excluded repository",
            path.display()
        );
    }

    let temp = tempfile::TempDir::new().unwrap();
    let file_root = repo_observatory::platform::canonicalize_path(temp.path()).unwrap();
    std::fs::write(file_root.join("blocked"), "file").unwrap();
    assert!(
        keep_event_path(&file_root, &file_root.join("blocked"), &excluded, &[]),
        "a file named like an excluded folder keeps its event"
    );
}

#[test]
fn noisy_build_pack_and_state_paths_are_ignored_below_the_root() {
    let root = PathBuf::from("/workspace");
    for path in [
        "/workspace/main/node_modules/pkg/index.js",
        "/workspace/main/target/debug/app",
        "/workspace/main/.next/cache/file",
        "/workspace/main/.git/objects/pack/pack-123.pack",
        "/workspace/main/.repo-observatory/activity.json",
        "/workspace/main/.DS_Store",
    ] {
        assert!(
            is_noise_path(&root, &PathBuf::from(path)),
            "{path} should be noisy"
        );
    }
    for path in [
        "/workspace/main/src/lib.rs",
        "/workspace/main/.git/index",
        "/workspace/main/.git/refs/heads/main",
    ] {
        assert!(
            !is_noise_path(&root, &PathBuf::from(path)),
            "{path} should be watched"
        );
    }

    let root_named_build = PathBuf::from("/Users/example/build");
    assert!(!is_noise_path(
        &root_named_build,
        &root_named_build.join("src/lib.rs")
    ));
    assert!(is_noise_path(
        &root_named_build,
        &root_named_build.join("target/debug/app")
    ));
}
