mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::Fixture;
use repo_observatory::contracts::SubmoduleState;
use repo_observatory::query::{format_groups, format_report, OverviewFilter, QueryContext};
use repo_observatory::{git, platform};
use serde_json::{json, Value};

fn path_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn write_settings(
    data_dir: &Path,
    root: Option<&Path>,
    repo_groups: Value,
    excluded_folders: &[&str],
) {
    fs::create_dir_all(data_dir).unwrap();
    let mut settings = json!({
        "repoGroups": repo_groups,
        "excludedFolders": excluded_folders,
    });
    if let Some(root) = root {
        settings["root"] = Value::String(path_string(root));
    }
    fs::write(
        data_dir.join("settings.json"),
        serde_json::to_vec_pretty(&settings).unwrap(),
    )
    .unwrap();
}

fn group(id: &str, name: &str, root: &Path, repos: &[&str]) -> Value {
    json!({
        "id": id,
        "name": name,
        "root": path_string(root),
        "repos": repos,
    })
}

fn git_with_file_protocol(cwd: &Path, args: &[&str]) {
    let mut full = vec!["-c", "protocol.file.allow=always"];
    full.extend_from_slice(args);
    common::git(cwd, &full);
}

fn workspace_snapshot(root: &Path) -> Vec<(PathBuf, bool, u64)> {
    fn walk(base: &Path, directory: &Path, out: &mut Vec<(PathBuf, bool, u64)>) {
        let entries = fs::read_dir(directory).unwrap();
        for entry in entries {
            let entry = entry.unwrap();
            let path = entry.path();
            let info = fs::symlink_metadata(&path).unwrap();
            let relative = path.strip_prefix(base).unwrap().to_path_buf();
            out.push((relative, info.is_dir(), info.len()));
            if info.is_dir() {
                walk(base, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

#[tokio::test]
async fn configured_order_survives_pins_and_symlink_aliases() {
    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let alpha = common::init_repo(&fixture.root, "alpha");
    common::write(&alpha.join("README.md"), "# alpha\n");
    common::commit(&alpha, "alpha");
    let beta = common::init_repo(&fixture.root, "beta");
    common::write(&beta.join("README.md"), "# beta\n");
    common::commit(&beta, "beta");
    let nested = common::init_repo(&fixture.root, "deep/inner");
    common::write(&nested.join("README.md"), "# nested\n");
    common::commit(&nested, "nested");
    let excluded = common::init_repo(&fixture.root, "excluded-repo");
    common::write(&excluded.join("README.md"), "# excluded\n");
    common::commit(&excluded, "excluded");
    let unrelated = common::init_repo(&fixture.root, "unrelated");
    common::write(&unrelated.join("README.md"), "# unrelated\n");
    common::commit(&unrelated, "unrelated");
    let not_git = fixture.root.join("notgit");
    fs::create_dir_all(&not_git).unwrap();

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&alpha, fixture.root.join("alias-alpha")).unwrap();
        let outside_temp = tempfile::TempDir::new().unwrap();
        let outside_repo = common::init_repo(outside_temp.path(), "escaped");
        std::os::unix::fs::symlink(&outside_repo, fixture.root.join("escape-link")).unwrap();
    }

    #[cfg(unix)]
    let repos: Vec<&str> = vec![
        "deep/inner",
        "beta",
        "alias-alpha",
        "ghost",
        "excluded-repo",
        "notgit",
        "escape-link",
    ];
    #[cfg(not(unix))]
    let repos: Vec<&str> = vec!["deep/inner", "beta", "missing", "excluded-repo", "notgit"];

    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([group("nearby", "Nearby", &fixture.root, &repos)]),
        &["excluded-repo"],
    );
    // Pin alpha at the front: scoped group order must still be the configured order.
    let settings_path = data_dir.path().join("settings.json");
    let mut raw: Value = serde_json::from_slice(&fs::read(&settings_path).unwrap()).unwrap();
    raw["pinnedRepos"] = json!([git::repository_id(&alpha)]);
    fs::write(&settings_path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();

    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();
    let listed = ctx.list_groups();
    assert_eq!(
        Path::new(listed.root.as_deref().unwrap()),
        fixture.root.as_path()
    );
    assert_eq!(listed.groups.len(), 1);
    assert_eq!(listed.groups[0].id, "nearby");
    assert_eq!(Path::new(&listed.groups[0].root), fixture.root.as_path());
    let expected_repos: Vec<String> = repos.iter().map(|value| value.to_string()).collect();
    assert_eq!(listed.groups[0].repos, expected_repos);
    let markdown = format_groups(&listed);
    assert!(markdown.contains("## Nearby"));
    assert!(markdown.contains("deep/inner"));

    let overview = ctx
        .overview(OverviewFilter::All, None, false, Some("nearby"))
        .await
        .unwrap();
    let paths: Vec<&str> = overview
        .repositories
        .iter()
        .map(|repository| repository.relative_path.as_str())
        .collect();
    #[cfg(unix)]
    assert_eq!(paths, vec!["deep/inner", "beta", "alias-alpha"]);
    #[cfg(not(unix))]
    assert_eq!(paths, vec!["deep/inner", "beta"]);
    assert!(!overview
        .repositories
        .iter()
        .any(|repository| repository.summary.name == "unrelated"));
    assert_eq!(overview.total_repositories, paths.len());

    let scope = overview.group.as_ref().expect("group scope");
    assert_eq!(scope.configured_repos, expected_repos);
    assert_eq!(scope.excluded_repos, vec!["excluded-repo"]);
    #[cfg(unix)]
    {
        assert_eq!(scope.missing_repos, vec!["ghost", "notgit", "escape-link"]);
    }
    let consistency = scope.consistency.as_ref().expect("consistency");
    assert_eq!(consistency.distinct_branches, vec!["main".to_string()]);
    assert!(consistency.branches_aligned);
    let scoped_json = serde_json::to_value(&overview).unwrap();
    assert!(scoped_json["group"]["configuredRepos"].is_array());
    assert!(scoped_json["group"]["consistency"]["distinctBranches"].is_array());
    assert!(scoped_json["group"]["consistency"]
        .get("sharedSubmoduleMismatches")
        .is_none());

    let all = ctx
        .overview(OverviewFilter::All, None, false, None)
        .await
        .unwrap();
    let unscoped_json = serde_json::to_value(&all).unwrap();
    assert!(unscoped_json.get("group").is_none());

    let filtered = ctx
        .overview(OverviewFilter::All, Some("BETA"), false, Some("nearby"))
        .await
        .unwrap();
    assert_eq!(filtered.repositories.len(), 1);
    assert_eq!(filtered.repositories[0].relative_path, "beta");

    let by_name = ctx
        .overview(OverviewFilter::All, None, false, Some("nearby"))
        .await
        .unwrap();
    assert_eq!(by_name.repositories.len(), paths.len());

    let report = ctx.alignment_report(false, Some("nearby")).await.unwrap();
    assert_eq!(report.total_repositories, paths.len());
    assert!(report.group.is_some());
    let markdown = format_report(&report);
    assert!(markdown.contains("## Group scope"));
    assert!(markdown.contains("- Excluded repositories: 1"));
}

#[tokio::test]
async fn shared_submodule_consistency_tracks_divergence_and_detached_members() {
    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let remotes = tempfile::TempDir::new().unwrap();
    let remotes_root = platform::canonicalize_path(remotes.path()).unwrap();

    let shared_bare = remotes_root.join("shared-core.git");
    let project_a_bare = remotes_root.join("project-a.git");
    let project_b_bare = remotes_root.join("project-b.git");
    for bare in [&shared_bare, &project_a_bare, &project_b_bare] {
        fs::create_dir_all(bare).unwrap();
        common::git(bare, &["init", "--bare", "-b", "main"]);
    }
    let shared_url = path_string(&shared_bare);
    let project_a_url = path_string(&project_a_bare);
    let project_b_url = path_string(&project_b_bare);

    let shared = common::init_repo(&fixture.root, "shared-core");
    common::write(&shared.join("README.md"), "# shared\n");
    common::commit(&shared, "shared initial");
    common::git(&shared, &["remote", "add", "origin", &shared_url]);
    common::git(&shared, &["push", "-u", "origin", "main"]);

    let project_a = common::init_repo(&fixture.root, "project-a");
    common::write(&project_a.join("README.md"), "# a\n");
    common::commit(&project_a, "a initial");
    common::git(&project_a, &["remote", "add", "origin", &project_a_url]);
    git_with_file_protocol(
        &project_a,
        &["submodule", "add", "../shared-core.git", "libs/core"],
    );
    common::commit(&project_a, "add core");

    let project_b = common::init_repo(&fixture.root, "project-b");
    common::write(&project_b.join("README.md"), "# b\n");
    common::commit(&project_b, "b initial");
    common::git(&project_b, &["remote", "add", "origin", &project_b_url]);
    git_with_file_protocol(
        &project_b,
        &["submodule", "add", "../shared-core.git", "libs/core"],
    );
    common::commit(&project_b, "add core");

    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([group(
            "shared",
            "Shared",
            &fixture.root,
            &["project-a", "project-b", "shared-core"]
        )]),
        &[],
    );
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();

    let aligned = ctx
        .overview(OverviewFilter::All, None, false, Some("shared"))
        .await
        .unwrap();
    let aligned_scope = aligned.group.as_ref().unwrap();
    let aligned_consistency = aligned_scope.consistency.as_ref().unwrap();
    assert!(aligned_consistency.branches_aligned);
    assert!(aligned_consistency.shared_submodule_mismatches.is_empty());

    // Advance the linked root repository: both consumers now differ from the authoritative HEAD.
    common::write(&shared.join("brand.txt"), "brand\n");
    common::commit(&shared, "advance shared");
    let behind = ctx.alignment_report(false, Some("shared")).await.unwrap();
    let behind_consistency = behind.group.as_ref().unwrap().consistency.as_ref().unwrap();
    assert_eq!(behind_consistency.shared_submodule_mismatches.len(), 1);
    let mismatch = &behind_consistency.shared_submodule_mismatches[0];
    assert!(mismatch.differs_from_linked_head);
    assert!(!mismatch.commits_diverge_between_consumers);
    assert_eq!(mismatch.consumers.len(), 2);
    assert_eq!(
        mismatch.linked_repository_id.as_deref(),
        Some(git::repository_id(&shared).as_str())
    );
    assert_eq!(
        mismatch.linked_repository_name.as_deref(),
        Some("shared-core")
    );
    assert!(mismatch.linked_head_commit.is_some());
    assert!(mismatch
        .consumers
        .iter()
        .all(|consumer| consumer.state == SubmoduleState::Clean));

    // Move only project-b's checkout to a local commit: consumers now carry distinct commits.
    let project_b_core = project_b.join("libs/core");
    common::git(&project_b_core, &["config", "user.name", "Test User"]);
    common::git(
        &project_b_core,
        &["config", "user.email", "test@example.com"],
    );
    common::git(&project_b_core, &["checkout", "-b", "probe"]);
    common::write(&project_b_core.join("probe.txt"), "probe\n");
    common::git(&project_b_core, &["add", "probe.txt"]);
    common::git(&project_b_core, &["commit", "-m", "probe commit"]);

    let diverged = ctx.alignment_report(false, Some("shared")).await.unwrap();
    let diverged_consistency = diverged
        .group
        .as_ref()
        .unwrap()
        .consistency
        .as_ref()
        .unwrap();
    assert_eq!(diverged_consistency.shared_submodule_mismatches.len(), 1);
    let mismatch = &diverged_consistency.shared_submodule_mismatches[0];
    assert!(mismatch.commits_diverge_between_consumers);
    assert!(mismatch.differs_from_linked_head);
    assert!(mismatch
        .consumers
        .iter()
        .any(|consumer| consumer.state == SubmoduleState::Drifted));

    // Detaching a member prevents branch alignment while other members stay on main.
    common::git(&project_a, &["checkout", "--detach", "HEAD"]);
    let detached = ctx.alignment_report(false, Some("shared")).await.unwrap();
    assert_eq!(detached.counts.detached_head, 1);
    let scope = detached.group.as_ref().unwrap();
    let consistency = scope.consistency.as_ref().unwrap();
    assert!(!consistency.branches_aligned);
    assert_eq!(consistency.distinct_branches, vec!["main".to_string()]);

    // A two-repo group (linked submodule + one consumer) must still surface linked-HEAD drift.
    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([group(
            "pair",
            "Pair",
            &fixture.root,
            &["shared-core", "project-a"]
        )]),
        &[],
    );
    let pair_ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();
    let pair_report = pair_ctx
        .alignment_report(false, Some("pair"))
        .await
        .unwrap();
    let pair_consistency = pair_report
        .group
        .as_ref()
        .unwrap()
        .consistency
        .as_ref()
        .unwrap();
    assert_eq!(pair_consistency.shared_submodule_mismatches.len(), 1);
    let pair_mismatch = &pair_consistency.shared_submodule_mismatches[0];
    assert!(pair_mismatch.differs_from_linked_head);
    assert!(!pair_mismatch.commits_diverge_between_consumers);
    assert_eq!(pair_mismatch.consumers.len(), 1);
    assert_eq!(pair_mismatch.consumers[0].relative_path, "project-a");
}

#[tokio::test]
async fn worktrees_are_retained_but_never_expand_agent_anchors_outside_members() {
    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    let outside_root = platform::canonicalize_path(outside.path()).unwrap();
    let app = common::init_repo(&fixture.root, "app");
    common::write(&app.join("README.md"), "# app\n");
    common::commit(&app, "app");
    let outside_worktree = outside_root.join("outside-wt");
    let prunable_worktree = fixture.root.join("app-gone-wt");
    common::git(
        &app,
        &[
            "worktree",
            "add",
            "-b",
            "agent/outside",
            &path_string(&outside_worktree),
            "HEAD",
        ],
    );
    common::git(
        &app,
        &[
            "worktree",
            "add",
            "-b",
            "agent/gone",
            &path_string(&prunable_worktree),
            "HEAD",
        ],
    );
    fs::remove_dir_all(&prunable_worktree).unwrap();

    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([group("app", "App", &fixture.root, &["app"])]),
        &[],
    );
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();

    let overview = ctx
        .overview(OverviewFilter::All, None, false, Some("app"))
        .await
        .unwrap();
    assert_eq!(overview.repositories.len(), 1);
    let summary = &overview.repositories[0].summary;
    assert_eq!(summary.worktrees.len(), 3);
    let external = summary
        .worktrees
        .iter()
        .find(|worktree| worktree.branch.as_deref() == Some("agent/outside"))
        .unwrap();
    assert!(external.outside_root);
    let prunable = summary
        .worktrees
        .iter()
        .find(|worktree| worktree.branch.as_deref() == Some("agent/gone"))
        .unwrap();
    assert!(prunable.prunable);
    assert!(!summary.is_worktree);

    let agents = ctx.active_agents(Some("app")).await.unwrap();
    assert!(agents.group.is_some());
    assert!(agents.sessions.is_empty());
    assert!(agents.unversioned_sessions.is_empty());

    let report = ctx.alignment_report(false, Some("app")).await.unwrap();
    assert_eq!(report.counts.outside_root_worktrees, 1);
    assert_eq!(report.counts.prunable_worktrees, 1);
}

#[cfg(unix)]
#[tokio::test]
async fn worktree_agents_bind_to_members_and_explicit_ids_win() {
    use std::process::Command;
    use std::time::Duration;

    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let bin_dir = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    let unrelated = tempfile::TempDir::new().unwrap();
    let outside_root = platform::canonicalize_path(outside.path()).unwrap();

    // A script-runtime invocation whose argv[1] is named `codex` is classified as a local
    // Codex agent by the existing detector.
    let codex = bin_dir.path().join("codex");
    common::write(&codex, "import time\ntime.sleep(60)\n");

    let app = common::init_repo(&fixture.root, "app");
    common::write(&app.join("README.md"), "# app\n");
    common::commit(&app, "app");
    let app_worktree = fixture.root.join("app-wt");
    common::git(
        &app,
        &[
            "worktree",
            "add",
            "-b",
            "agent/inner",
            &path_string(&app_worktree),
            "HEAD",
        ],
    );
    let outside_worktree = outside_root.join("outside-wt");
    common::git(
        &app,
        &[
            "worktree",
            "add",
            "-b",
            "agent/outside",
            &path_string(&outside_worktree),
            "HEAD",
        ],
    );

    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([group("agents", "Agents", &fixture.root, &["app", "app-wt"])]),
        &[],
    );
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();

    let mut inner = Command::new("python3")
        .arg(&codex)
        .current_dir(&app_worktree)
        .spawn()
        .unwrap();
    let mut external = Command::new("python3")
        .arg(&codex)
        .current_dir(&outside_worktree)
        .spawn()
        .unwrap();
    let mut stranger = Command::new("python3")
        .arg(&codex)
        .current_dir(unrelated.path())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(400));

    let agents = ctx.active_agents(Some("agents")).await.unwrap();
    let inner_id = git::repository_id(&platform::canonicalize_path(&app_worktree).unwrap());
    let app_id = git::repository_id(&app);
    let inner_session = agents
        .sessions
        .iter()
        .find(|session| session.pid == Some(inner.id()))
        .expect("explicit worktree member binds first");
    assert_eq!(inner_session.repository_id, inner_id);
    let external_session = agents
        .sessions
        .iter()
        .find(|session| session.pid == Some(external.id()))
        .expect("outside worktree binds to its member");
    assert_eq!(external_session.repository_id, app_id);
    assert!(!agents
        .sessions
        .iter()
        .any(|session| session.pid == Some(stranger.id())));
    assert!(agents.unversioned_sessions.is_empty());

    let _ = inner.kill();
    let _ = external.kill();
    let _ = stranger.kill();
    let _ = inner.wait();
    let _ = external.wait();
    let _ = stranger.wait();
}

#[cfg(unix)]
#[tokio::test]
async fn worktree_agents_require_marker_and_backlink_proof() {
    use std::process::Command;
    use std::time::Duration;

    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let bin_dir = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    let outside_root = platform::canonicalize_path(outside.path()).unwrap();
    let codex = bin_dir.path().join("codex");
    common::write(&codex, "import time\ntime.sleep(60)\n");

    let app = common::init_repo(&fixture.root, "app");
    common::write(&app.join("README.md"), "# app\n");
    common::commit(&app, "app");

    let add_worktree = |path: &Path, branch: &str| {
        common::git(
            &app,
            &["worktree", "add", "-b", branch, &path_string(path), "HEAD"],
        );
    };
    let inner = fixture.root.join("app-wt");
    add_worktree(&inner, "agent/inner");
    let outside_wt = outside_root.join("outside-wt");
    add_worktree(&outside_wt, "agent/outside");
    // A Git lock only protects the registration from pruning; it is not a live-worktree proof
    // failure. A live locked worktree outside the root must still bind to its member.
    common::git(&app, &["worktree", "lock", &path_string(&outside_wt)]);
    let forged = fixture.root.join("app-forged");
    add_worktree(&forged, "agent/forged");
    let redirected = fixture.root.join("app-redirected");
    add_worktree(&redirected, "agent/redirected");
    let excluded = fixture.root.join("ignored-wt");
    add_worktree(&excluded, "agent/excluded");

    // Replace the forged worktree with a directory whose marker points at the main gitdir.
    fs::remove_dir_all(&forged).unwrap();
    fs::create_dir_all(&forged).unwrap();
    common::write(
        &forged.join(".git"),
        &format!("gitdir: {}\n", app.join(".git").display()),
    );
    // Redirect a real worktree marker to another valid worktree gitdir: the backlink disagrees.
    let inner_marker = fs::read_to_string(inner.join(".git")).unwrap();
    common::write(&redirected.join(".git"), &inner_marker);

    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([group("agents", "Agents", &fixture.root, &["app", "app-wt"])]),
        &["ignored-wt"],
    );
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();

    let overview = ctx
        .overview(OverviewFilter::All, None, false, Some("agents"))
        .await
        .unwrap();
    let app_member = overview
        .repositories
        .iter()
        .find(|repository| repository.relative_path == "app")
        .unwrap();
    assert_eq!(app_member.summary.worktrees.len(), 6);

    let spawn = |path: &Path| {
        Command::new("python3")
            .arg(&codex)
            .current_dir(path)
            .spawn()
            .unwrap()
    };
    let mut inner_proc = spawn(&inner);
    let mut outside_proc = spawn(&outside_wt);
    let mut forged_proc = spawn(&forged);
    let mut redirected_proc = spawn(&redirected);
    let mut excluded_proc = spawn(&excluded);
    std::thread::sleep(Duration::from_millis(400));

    let agents = ctx.active_agents(Some("agents")).await.unwrap();
    let inner_id = git::repository_id(&platform::canonicalize_path(&inner).unwrap());
    let app_id = git::repository_id(&app);
    let inner_session = agents
        .sessions
        .iter()
        .find(|session| session.pid == Some(inner_proc.id()))
        .expect("explicit worktree member binds first");
    assert_eq!(inner_session.repository_id, inner_id);
    let outside_session = agents
        .sessions
        .iter()
        .find(|session| session.pid == Some(outside_proc.id()))
        .expect("live locked external worktree remains admitted");
    assert_eq!(outside_session.repository_id, app_id);
    for process in [
        &mut forged_proc,
        &mut redirected_proc,
        &mut excluded_proc,
    ] {
        assert!(
            !agents
                .sessions
                .iter()
                .any(|session| session.pid == Some(process.id())),
            "unproven worktree record must not become an agent anchor"
        );
    }

    for process in [
        &mut inner_proc,
        &mut outside_proc,
        &mut forged_proc,
        &mut redirected_proc,
        &mut excluded_proc,
    ] {
        let _ = process.kill();
        let _ = process.wait();
    }
}

#[tokio::test]
async fn group_consistency_keeps_real_unknown_branches_and_excludes_errors() {
    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let alpha = common::init_repo(&fixture.root, "alpha");
    common::write(&alpha.join("README.md"), "# alpha\n");
    common::commit(&alpha, "alpha");
    common::git(&alpha, &["checkout", "-q", "-b", "unknown"]);
    let beta = common::init_repo(&fixture.root, "beta");
    common::write(&beta.join("README.md"), "# beta\n");
    common::commit(&beta, "beta");
    common::git(&beta, &["checkout", "-q", "-b", "unknown"]);

    // An unsafe configuration forces a failed summary whose placeholder branch is also `unknown`.
    let broken = common::init_repo(&fixture.root, "broken");
    common::write(&broken.join("README.md"), "# broken\n");
    common::commit(&broken, "broken");
    let mut config = fs::read_to_string(broken.join(".git/config")).unwrap();
    config.push_str("\n[include]\n\tpath = ../outside-config\n");
    fs::write(broken.join(".git/config"), config).unwrap();

    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([
            group(
                "mixed",
                "Mixed",
                &fixture.root,
                &["alpha", "beta", "broken"],
            ),
            group("unknowns", "Unknowns", &fixture.root, &["alpha", "beta"]),
        ]),
        &[],
    );
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();

    let mixed = ctx.alignment_report(false, Some("mixed")).await.unwrap();
    let consistency = mixed.group.as_ref().unwrap().consistency.as_ref().unwrap();
    assert_eq!(consistency.distinct_branches, vec!["unknown".to_string()]);
    assert!(!consistency.branches_aligned);
    let failed = mixed
        .conflicts_or_errors
        .iter()
        .find(|item| item.name == "broken")
        .expect("unsafe config is an explicit error");
    assert_eq!(failed.branch, "unknown");
    assert!(failed.error.is_some());

    let unknowns = ctx.alignment_report(false, Some("unknowns")).await.unwrap();
    let consistency = unknowns
        .group
        .as_ref()
        .unwrap()
        .consistency
        .as_ref()
        .unwrap();
    assert_eq!(consistency.distinct_branches, vec!["unknown".to_string()]);
    assert!(consistency.branches_aligned);
}

#[tokio::test]
async fn empty_and_unknown_groups_are_explicit_and_safe() {
    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let alpha = common::init_repo(&fixture.root, "alpha");
    common::write(&alpha.join("README.md"), "# alpha\n");
    common::commit(&alpha, "alpha");
    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([
            group("empty", "Empty", &fixture.root, &[]),
            group("nearby", "Nearby", &fixture.root, &["alpha"]),
        ]),
        &[],
    );
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();

    let empty = ctx
        .overview(OverviewFilter::All, None, false, Some("empty"))
        .await
        .unwrap();
    assert_eq!(empty.total_repositories, 0);
    assert!(empty.repositories.is_empty());
    let scope = empty.group.as_ref().unwrap();
    assert!(scope.configured_repos.is_empty());
    let consistency = scope.consistency.as_ref().unwrap();
    assert!(!consistency.branches_aligned);
    assert!(consistency.distinct_branches.is_empty());

    let trimmed = ctx
        .overview(OverviewFilter::All, None, false, Some(" nearby "))
        .await
        .unwrap();
    assert_eq!(trimmed.repositories.len(), 1);

    let too_long = "x".repeat(129);
    let long = ctx
        .overview(OverviewFilter::All, None, false, Some(&too_long))
        .await
        .unwrap_err();
    assert!(long.message().contains("observatory_list_groups"));
    assert!(!long.message().contains("xxxx"));

    let missing = ctx
        .overview(OverviewFilter::All, None, false, Some("does-not-exist"))
        .await
        .unwrap_err();
    let message = missing.message();
    assert!(message.contains("observatory_list_groups"));
    assert!(message.contains("groups"));
    assert!(!message.contains("does-not-exist"));

    let invalid = ctx
        .alignment_report(false, Some("bad\nname"))
        .await
        .unwrap_err();
    assert!(invalid.message().contains("observatory_list_groups"));
    assert!(!invalid.message().contains("bad"));

    // No configured root: group-scoped queries fail safely and list_groups keeps load warnings.
    let orphan_dir = tempfile::TempDir::new().unwrap();
    fs::create_dir_all(orphan_dir.path()).unwrap();
    let orphan_settings = json!({
        "repoGroups": [group("nearby", "Nearby", &fixture.root, &["alpha"])],
        "excludedFolders": ["../escape"],
    });
    fs::write(
        orphan_dir.path().join("settings.json"),
        serde_json::to_vec_pretty(&orphan_settings).unwrap(),
    )
    .unwrap();
    let orphan = QueryContext::load(Some(orphan_dir.path()), None).unwrap();
    let listed = orphan.list_groups();
    assert!(listed.root.is_none());
    assert!(listed.groups.is_empty());
    assert!(listed.warnings.len() >= 2);
    assert!(listed
        .warnings
        .iter()
        .any(|warning| warning.contains("No workspace folder")));
    let error = orphan.active_agents(Some("nearby")).await.unwrap_err();
    assert!(error.message().contains("observatory_list_groups"));
    assert!(error.message().contains("groups"));
}

#[tokio::test]
async fn group_scans_never_write_workspace_state() {
    let fixture = Fixture::new();
    let data_dir = tempfile::TempDir::new().unwrap();
    let repo = common::init_repo(&fixture.root, "repo");
    common::write(&repo.join("README.md"), "# repo\n");
    common::commit(&repo, "repo");
    let before = workspace_snapshot(&fixture.root);
    let index_before = fs::read(repo.join(".git/index")).unwrap();
    write_settings(
        data_dir.path(),
        Some(&fixture.root),
        json!([group("one", "One", &fixture.root, &["repo"])]),
        &[],
    );
    let ctx = QueryContext::load(Some(data_dir.path()), Some(&fixture.root)).unwrap();
    let overview = ctx
        .overview(OverviewFilter::All, None, true, Some("one"))
        .await
        .unwrap();
    assert_eq!(overview.repositories.len(), 1);
    assert_eq!(
        Path::new(&overview.repositories[0].summary.path),
        repo.as_path()
    );
    assert_eq!(overview.repositories[0].relative_path, "repo");
    let _ = ctx.alignment_report(true, Some("one")).await.unwrap();
    let _ = ctx.active_agents(Some("one")).await.unwrap();

    assert_eq!(workspace_snapshot(&fixture.root), before);
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index_before);
    assert!(!repo.join(".git/index.lock").exists());
    assert!(!repo.join(".git/HEAD.lock").exists());
}
