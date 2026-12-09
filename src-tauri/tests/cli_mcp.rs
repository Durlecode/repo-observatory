mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

#[cfg(unix)]
use repo_observatory::fs_util::{read_bounded_utf8, BoundedRead};
use serde_json::{json, Value};

#[cfg(target_os = "macos")]
use common::make_executable;
use common::{commit, git, git_fails, init_repo, path_string, write, Fixture};

const MAX_LINE_BYTES: usize = 1024 * 1024;

fn test_path_env(prefix: Option<&std::path::Path>) -> String {
    let base = repo_observatory::platform::default_system_path();
    let Some(prefix) = prefix else {
        return base;
    };
    let mut entries = vec![prefix.to_path_buf()];
    entries.extend(std::env::split_paths(&base));
    std::env::join_paths(entries)
        .expect("join PATH")
        .to_string_lossy()
        .into_owned()
}

fn apply_cli_env(command: &mut Command, home: &std::path::Path, path_env: &str) {
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", path_env)
        .env("LC_ALL", "C");
    #[cfg(not(windows))]
    command.env("TMPDIR", "/tmp");
    #[cfg(windows)]
    {
        command.env("USERPROFILE", home);
        command.env("APPDATA", home.join("AppData").join("Roaming"));
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        command.env("SystemRoot", sys_root);
        let temp = std::env::temp_dir();
        command.env("TEMP", &temp);
        command.env("TMP", &temp);
    }
}

struct Workspace {
    _fixture: Fixture,
    root_text: String,
    data: PathBuf,
    data_text: String,
    home: PathBuf,
    path_env: String,
    common_args: Vec<String>,
}

impl Workspace {
    fn new() -> Self {
        let fixture = Fixture::new();
        let root = fixture.dir("workspace");
        let data = fixture.dir("data");
        let home = fixture.dir("home");
        let bin = fixture.dir("bin");
        let root_text = path_string(&root);
        let data_text = path_string(&data);
        let path_env = test_path_env(Some(&bin));

        let mut repositories = BTreeMap::new();
        for name in [
            "alpha",
            "legacy",
            "behind",
            "detached",
            "agentwork",
            "dirty",
            "conflict",
            "nodoc",
            "excluded",
        ] {
            let repo = init_repo(&root, name);
            write(&repo.join("README.md"), "# fixture\n");
            commit(&repo, "initial");
            repositories.insert(name, repo);
        }
        let nested = init_repo(&root, "group/inner");
        write(&nested.join("README.md"), "nested\n");
        commit(&nested, "initial");

        let alpha = repositories["alpha"].clone();
        git(&alpha, &["branch", "baseline"]);
        write(&alpha.join("history.txt"), "history\n");
        commit(&alpha, "history");
        write(&alpha.join("AGENTS.md"), "# agents\n");
        write(&alpha.join("staged.txt"), "staged content\n");
        git(&alpha, &["add", "AGENTS.md", "staged.txt"]);
        write(&alpha.join("staged.txt"), "staged content\n");
        write(&alpha.join("README.md"), "modified\n");
        write(&alpha.join("new.txt"), "untracked\n");

        let legacy = repositories["legacy"].clone();
        git(&legacy, &["branch", "-m", "master"]);

        let behind = repositories["behind"].clone();
        let remotes = fixture.dir("remotes");
        let remote = remotes.join("behind.git");
        git(
            &remotes,
            &["init", "--bare", "-q", path_string(&remote).as_str()],
        );
        git(&remote, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        let remote_text = path_string(&remote);
        git(&behind, &["remote", "add", "origin", &remote_text]);
        git(&behind, &["push", "-q", "-u", "origin", "main"]);
        let seed_parent = fixture.dir("seed");
        let seed_text = path_string(&seed_parent.join("behind-seed"));
        git(
            &seed_parent,
            &["clone", "-q", &remote_text, seed_text.as_str()],
        );
        let seed = seed_parent.join("behind-seed");
        git(&seed, &["config", "user.name", "Seed"]);
        git(&seed, &["config", "user.email", "seed@example.com"]);
        write(&seed.join("remote.txt"), "remote\n");
        git(&seed, &["add", "remote.txt"]);
        git(&seed, &["commit", "-q", "-m", "remote"]);
        git(&seed, &["push", "-q", "origin", "main"]);
        git(&behind, &["fetch", "-q", "origin"]);

        let detached = repositories["detached"].clone();
        git(&detached, &["checkout", "-q", "--detach"]);

        let agentwork = repositories["agentwork"].clone();
        git(&agentwork, &["checkout", "-q", "-b", "agent/test"]);

        let worktree_main = init_repo(&root, "worktree-main");
        write(&worktree_main.join("README.md"), "main\n");
        commit(&worktree_main, "initial");
        let linked = root.join("linked");
        git(
            &worktree_main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "linked-branch",
                path_string(&linked).as_str(),
            ],
        );

        let dirty = repositories["dirty"].clone();
        write(&dirty.join("README.md"), "dirty\n");

        let conflict = repositories["conflict"].clone();
        write(&conflict.join("shared.txt"), "base\n");
        commit(&conflict, "base");
        git(&conflict, &["checkout", "-q", "-b", "side"]);
        write(&conflict.join("shared.txt"), "side\n");
        commit(&conflict, "side");
        git(&conflict, &["checkout", "-q", "main"]);
        write(&conflict.join("shared.txt"), "main\n");
        commit(&conflict, "main");
        git_fails(&conflict, &["merge", "side"]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let unsafe_repo = init_repo(&root, "unsafe");
            write(&unsafe_repo.join("README.md"), "unsafe\n");
            commit(&unsafe_repo, "initial");
            let outside = init_repo(&fixture.root, "outside-repo");
            write(&outside.join("README.md"), "outside\n");
            commit(&outside, "initial");
            let nested_marker = unsafe_repo.join("nested");
            fs::create_dir_all(&nested_marker).unwrap();
            symlink(outside.join(".git"), nested_marker.join(".git")).unwrap();
        }

        write(
            &data.join("settings.json"),
            &json!({
                "root": root_text,
                "excludedFolders": ["excluded"],
                "activityThreshold": "24h",
                "repoGroups": [
                    {
                        "id": "core",
                        "name": "Core",
                        "root": root_text,
                        "repos": ["alpha", "dirty"],
                        "note": "Core stack"
                    },
                    {
                        "id": "archived",
                        "name": "Archived",
                        "root": root_text,
                        "repos": ["missing-repo", "excluded"],
                        "note": "Retained for reference"
                    }
                ]
            })
            .to_string(),
        );
        let alpha_text = path_string(&alpha);
        let fingerprint = "a".repeat(64);
        let observed_now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        write(
            &data.join("activity.json"),
            &json!({
                "version": 1,
                "repositories": {
                    alpha_text: {
                        "firstObservedAt": "2026-01-01T00:00:00.000Z",
                        "lastObservedAt": "2026-01-01T00:00:00.000Z",
                        "lastChangedAt": "2026-01-01T00:00:00.000Z",
                        "fingerprint": fingerprint
                    },
                    path_string(&legacy): {
                        "firstObservedAt": "2026-01-01T00:00:00.000Z",
                        "lastObservedAt": "2026-01-01T00:00:00.000Z",
                        "lastChangedAt": "2999-01-01T00:00:00.000Z",
                        "fingerprint": fingerprint
                    },
                    path_string(&conflict): {
                        "firstObservedAt": observed_now,
                        "lastObservedAt": observed_now,
                        "lastChangedAt": observed_now,
                        "fingerprint": fingerprint
                    },
                    path_string(&detached): {
                        "firstObservedAt": observed_now,
                        "lastObservedAt": observed_now,
                        "lastChangedAt": observed_now,
                        "fingerprint": fingerprint
                    }
                }
            })
            .to_string(),
        );

        #[cfg(target_os = "macos")]
        {
            let tern = bin.join("tern");
            let inspect = json!({
                "sessions": [{
                    "tabs": [{
                        "name": "agent",
                        "blocks": [{
                            "id": 7,
                            "title": "omp fixture",
                            "cwd": path_string(&alpha),
                            "program": "omp",
                            "live": true,
                            "exited": null
                        }, {
                            "id": 8,
                            "title": "unrelated omp fixture",
                            "cwd": path_string(&repositories["nodoc"]),
                            "program": "omp",
                            "live": true,
                            "exited": null
                        }]
                    }]
                }],
                "panes": [{
                    "pane": 7,
                    "program": "omp",
                    "cwd": path_string(&alpha),
                    "exited": null,
                    "working": true
                }, {
                    "pane": 8,
                    "program": "omp",
                    "cwd": path_string(&repositories["nodoc"]),
                    "exited": null,
                    "working": true
                }]
            });
            write(
                &tern,
                &format!(
                    "#!/bin/sh\nprintf '%s\\n' '{}'\n",
                    serde_json::to_string(&inspect).unwrap()
                ),
            );
            make_executable(&tern);
        }
        let common_args = vec![
            "--root".to_string(),
            root_text.clone(),
            "--data-dir".to_string(),
            data_text.clone(),
        ];

        Self {
            _fixture: fixture,
            root_text,
            data,
            data_text,
            home,
            path_env,
            common_args,
        }
    }

    fn args_with(&self, args: &[&str]) -> Vec<String> {
        let mut values: Vec<String> = args.iter().map(|value| (*value).to_string()).collect();
        values.extend(self.common_args.iter().cloned());
        values
    }

    fn run_common(&self, args: &[&str]) -> Output {
        let full = self.args_with(args);
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        self.run(&refs)
    }

    fn run_common_json(&self, args: &[&str]) -> Value {
        let full = self.args_with(args);
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        self.run_json(&refs)
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_with_stdin(args, None)
    }

    fn run_with_stdin(&self, args: &[&str], stdin: Option<&[u8]>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"));
        command.args(args);
        apply_cli_env(&mut command, &self.home, &self.path_env);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        match stdin {
            None => command.output().expect("run cli"),
            Some(input) => {
                command.stdin(Stdio::piped());
                let mut child = command.spawn().expect("spawn cli");
                let mut handle = child.stdin.take().expect("stdin");
                let payload = input.to_vec();
                let writer = std::thread::spawn(move || {
                    let _ = handle.write_all(&payload);
                });
                let output = child.wait_with_output().expect("wait cli");
                writer.join().expect("stdin writer");
                output
            }
        }
    }

    fn run_json(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert_success(&output);
        serde_json::from_slice(&output.stdout).expect("json stdout")
    }

    fn overview(&self) -> Value {
        self.run_common_json(&["overview", "--json"])
    }

    fn report(&self) -> Value {
        self.run_common_json(&["report", "--json"])
    }
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed (status {:?})\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn repositories(value: &Value) -> &[Value] {
    value["repositories"].as_array().expect("repositories")
}

fn find_repo<'a>(value: &'a Value, name: &str) -> &'a Value {
    repositories(value)
        .iter()
        .find(|repository| repository["name"] == name)
        .unwrap_or_else(|| panic!("repository {name} not found"))
}

fn relative_paths(report: &Value, key: &str) -> Vec<String> {
    report[key]
        .as_array()
        .expect("report list")
        .iter()
        .filter_map(|item| item["relativePath"].as_str().map(ToString::to_string))
        .collect()
}

#[test]
fn report_classifies_real_repositories_and_documents() {
    let workspace = Workspace::new();
    let report = workspace.report();
    let counts = &report["counts"];

    assert!(counts["legacyMaster"].as_u64().unwrap() >= 1);
    assert!(counts["behindUpstream"].as_u64().unwrap() >= 1);
    assert!(counts["canFastForward"].as_u64().unwrap() >= 1);
    assert!(counts["detachedHead"].as_u64().unwrap() >= 1);
    assert!(counts["agentBranches"].as_u64().unwrap() >= 1);
    assert!(counts["linkedWorktrees"].as_u64().unwrap() >= 1);
    assert!(counts["dirty"].as_u64().unwrap() >= 1);
    let min_issues = if cfg!(unix) { 2 } else { 1 };
    let expected_sessions = if cfg!(target_os = "macos") { 2 } else { 0 };
    assert!(counts["conflictsOrErrors"].as_u64().unwrap() >= min_issues);
    assert!(counts["missingAgentsDoc"].as_u64().unwrap() >= 1);
    assert_eq!(counts["activeOmpSessions"].as_u64(), Some(expected_sessions));

    assert!(relative_paths(&report, "legacyMaster").contains(&"legacy".to_string()));
    assert!(relative_paths(&report, "behindUpstream").contains(&"behind".to_string()));
    assert!(relative_paths(&report, "detachedHead").contains(&"detached".to_string()));
    let agent_work = relative_paths(&report, "agentWork");
    assert!(agent_work.contains(&"agentwork".to_string()));
    assert!(agent_work.contains(&"linked".to_string()));
    let dirty = relative_paths(&report, "dirty");
    assert!(dirty.contains(&"dirty".to_string()));
    assert!(dirty.contains(&"conflict".to_string()));
    assert!(relative_paths(&report, "missingAgentsDoc").contains(&"nodoc".to_string()));
    let issues = relative_paths(&report, "conflictsOrErrors");
    assert!(issues.contains(&"conflict".to_string()));
    #[cfg(unix)]
    assert!(issues.contains(&"unsafe".to_string()));
    assert!(!agent_work.contains(&"excluded".to_string()));
    assert!(report["totalRepositories"].as_u64().unwrap() > 0);
}

#[test]
fn overview_filters_search_and_reads_activity_and_tern() {
    let workspace = Workspace::new();
    let overview = workspace.overview();

    let excluded = repositories(&overview)
        .iter()
        .any(|repository| repository["name"] == "excluded");
    assert!(!excluded, "excluded fixture must not be scanned");
    let expected_sessions = if cfg!(target_os = "macos") { 2 } else { 0 };
    assert_eq!(
        overview["activeAgents"]["sessions"]
            .as_array()
            .unwrap()
            .len(),
        expected_sessions
    );
    assert_eq!(
        overview["activeAgents"]["ternAvailable"],
        cfg!(target_os = "macos")
    );

    let alpha = find_repo(&overview, "alpha");
    assert_eq!(
        alpha["activeAgents"],
        if cfg!(target_os = "macos") { 1 } else { 0 },
        "the fixture creates a Tern session only on macOS"
    );
    assert_eq!(
        alpha["activity"]["lastChangedAt"],
        "2026-01-01T00:00:00.000Z"
    );
    assert_eq!(alpha["recentlyActive"], false);

    let legacy = find_repo(&overview, "legacy");
    assert_eq!(
        legacy["recentlyActive"], false,
        "a future activity date must not be reported as recent"
    );

    let dirty = find_repo(&overview, "dirty");
    assert_eq!(
        dirty["recentlyActive"], true,
        "a recent local mtime estimate is the fallback without an error"
    );

    let conflict = find_repo(&overview, "conflict");
    assert_eq!(conflict["recentlyActive"], true);
    let names: Vec<&str> = repositories(&overview)
        .iter()
        .filter_map(|repository| repository["name"].as_str())
        .collect();
    let conflict_position = names.iter().position(|name| *name == "conflict").unwrap();
    let live_position = names.iter().position(|name| *name == "detached").unwrap();
    assert!(
        conflict_position < live_position,
        "a conflict outranks a merely live repository"
    );

    let filtered = workspace.run_common_json(&["overview", "--json", "--filter", "dirty"]);
    assert!(repositories(&filtered).iter().all(|repository| {
        repository["staged"].as_u64().unwrap()
            + repository["unstaged"].as_u64().unwrap()
            + repository["untracked"].as_u64().unwrap()
            + repository["conflicts"].as_u64().unwrap()
            > 0
    }));

    let conflicts = workspace.run_common_json(&["overview", "--json", "--filter", "conflicts"]);
    let names: Vec<&str> = repositories(&conflicts)
        .iter()
        .filter_map(|repository| repository["name"].as_str())
        .collect();
    assert!(names.contains(&"conflict"));
    #[cfg(unix)]
    assert!(names.contains(&"unsafe"));

    let searched = workspace.run_common_json(&["overview", "--json", "--query", "-alpha"]);
    assert!(
        repositories(&searched).is_empty(),
        "a leading-dash query is parsed as text, not as an option"
    );

    let searched = workspace.run_common_json(&["overview", "--json", "--query=alpha"]);
    assert_eq!(repositories(&searched).len(), 1);
    assert_eq!(repositories(&searched)[0]["name"], "alpha");

    let without_agents = workspace.run_common_json(&["overview", "--json", "--no-agents"]);
    assert!(without_agents["activeAgents"].is_null());
}

#[test]
fn repository_resolution_ids_names_paths_dot_and_safety() {
    let workspace = Workspace::new();
    let overview = workspace.overview();
    let alpha = find_repo(&overview, "alpha");
    let alpha_id = alpha["id"].as_str().unwrap();

    for selector in [
        alpha_id.to_string(),
        "ALPHA".to_string(),
        "group/inner".to_string(),
    ] {
        let detail = workspace.run_common_json(&["repo", selector.as_str(), "--json"]);
        assert!(!detail["repository"]["name"].as_str().unwrap().is_empty());
    }

    let unstaged = workspace.run_common_json(&["diff", alpha_id, "--mode", "unstaged", "--json"]);
    assert!(unstaged["patch"].as_str().unwrap().contains("README.md"));
    assert_eq!(unstaged["binary"], false);

    let staged = workspace.run_common_json(&["diff", alpha_id, "--mode", "staged", "--json"]);
    assert!(staged["patch"].as_str().unwrap().contains("staged.txt"));

    let untracked = workspace.run_common_json(&[
        "diff",
        alpha_id,
        "--mode",
        "untracked",
        "--file",
        "new.txt",
        "--json",
    ]);
    assert!(untracked["patch"].as_str().unwrap().contains("new.txt"));

    let compared = workspace.run_common_json(&[
        "diff", alpha_id, "--mode", "compare", "--ref", "baseline", "--json",
    ]);
    assert!(compared["patch"].as_str().unwrap().contains("history.txt"));

    let failed = workspace.run_common(&["diff", alpha_id, "--json", "--mode", "untracked"]);
    assert_eq!(failed.status.code(), Some(1));

    let excluded = workspace.run_common(&["repo", "excluded", "--json"]);
    assert_eq!(excluded.status.code(), Some(1));
    assert!(!stderr(&excluded).contains("excluded"));

    for selector in ["../alpha", "/tmp/alpha"] {
        let output = workspace.run_common(&["repo", selector, "--json"]);
        assert_eq!(output.status.code(), Some(1));
        assert!(!stderr(&output).contains(selector));
    }

    let fixture = Fixture::new();
    let root_repo = init_repo(&fixture.root, "");
    write(&root_repo.join("README.md"), "root\n");
    commit(&root_repo, "initial");
    let data = fixture.dir("data");
    let root_text = path_string(&root_repo);
    let data_text = path_string(&data);
    let mut dot_cmd = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"));
    dot_cmd.args([
        "repo",
        ".",
        "--json",
        "--root",
        root_text.as_str(),
        "--data-dir",
        data_text.as_str(),
    ]);
    apply_cli_env(&mut dot_cmd, &fixture.root.join("home"), &test_path_env(None));
    let output = dot_cmd.output().expect("run dot");
    assert_success(&output);
    let detail: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(detail["repository"]["path"], root_text);
}

#[test]
fn ambiguous_and_unknown_repositories_do_not_echo_selectors() {
    let fixture = Fixture::new();
    let root = fixture.dir("workspace");
    for name in ["a/dup", "b/dup"] {
        let repo = init_repo(&root, name);
        write(&repo.join("README.md"), "dup\n");
        commit(&repo, "initial");
    }
    let data = fixture.dir("data");
    let root_text = path_string(&root);
    let data_text = path_string(&data);
    let mut ambiguous_cmd = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"));
    ambiguous_cmd.args([
        "repo",
        "DUP",
        "--json",
        "--root",
        root_text.as_str(),
        "--data-dir",
        data_text.as_str(),
    ]);
    apply_cli_env(
        &mut ambiguous_cmd,
        &fixture.root.join("home"),
        &test_path_env(None),
    );
    let ambiguous = ambiguous_cmd.output().expect("run ambiguous");
    assert_eq!(ambiguous.status.code(), Some(1));
    let message = stderr(&ambiguous);
    assert!(message.contains("Several repositories"));
    assert!(!message.contains("DUP"));
    assert!(message.contains("a/dup") && message.contains("b/dup"));

    let secret = "s3cr3t-selector-value";
    let mut missing_cmd = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"));
    missing_cmd.args([
        "repo",
        secret,
        "--json",
        "--root",
        root_text.as_str(),
        "--data-dir",
        data_text.as_str(),
    ]);
    apply_cli_env(
        &mut missing_cmd,
        &fixture.root.join("home"),
        &test_path_env(None),
    );
    let missing = missing_cmd.output().expect("run missing");
    assert_eq!(missing.status.code(), Some(1));
    assert!(!stderr(&missing).contains(secret));
}

#[test]
fn settings_and_activity_stay_byte_identical_or_absent() {
    let workspace = Workspace::new();
    let settings = workspace.data.join("settings.json");
    let activity = workspace.data.join("activity.json");
    let before_settings = fs::read(&settings).unwrap();
    let before_activity = fs::read(&activity).unwrap();
    std::thread::sleep(Duration::from_millis(1_100));
    let settings_time = fs::metadata(&settings).unwrap().modified().unwrap();
    let activity_time = fs::metadata(&activity).unwrap().modified().unwrap();

    for args in [
        &["overview", "--json"][..],
        &["report", "--json"][..],
        &["repo", "alpha", "--json"][..],
        &["agents", "--json"][..],
        &["groups", "--json"][..],
        &["overview", "--json", "--group", "core"][..],
        &["report", "--json", "--group", "core"][..],
        &["agents", "--json", "--group", "core"][..],
    ] {
        assert_success(&workspace.run_common(args));
    }

    assert_eq!(fs::read(&settings).unwrap(), before_settings);
    assert_eq!(fs::read(&activity).unwrap(), before_activity);
    assert_eq!(
        fs::metadata(&settings).unwrap().modified().unwrap(),
        settings_time
    );
    assert_eq!(
        fs::metadata(&activity).unwrap().modified().unwrap(),
        activity_time
    );

    let malformed = workspace._fixture.dir("malformed-data");
    let malformed_settings = malformed.join("settings.json");
    let malformed_activity = malformed.join("activity.json");
    write(&malformed_settings, "{not json");
    write(&malformed_activity, "not json");
    let bad_settings = fs::read(&malformed_settings).unwrap();
    let bad_activity = fs::read(&malformed_activity).unwrap();
    std::thread::sleep(Duration::from_millis(1_100));
    let bad_settings_time = fs::metadata(&malformed_settings)
        .unwrap()
        .modified()
        .unwrap();
    let bad_activity_time = fs::metadata(&malformed_activity)
        .unwrap()
        .modified()
        .unwrap();
    let malformed_text = path_string(&malformed);
    let output = workspace.run(&[
        "report",
        "--json",
        "--root",
        workspace.root_text.as_str(),
        "--data-dir",
        malformed_text.as_str(),
    ]);
    assert_success(&output);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning.as_str().unwrap().contains("unreadable")));
    assert_eq!(fs::read(&malformed_settings).unwrap(), bad_settings);
    assert_eq!(fs::read(&malformed_activity).unwrap(), bad_activity);
    assert_eq!(
        fs::metadata(&malformed_settings)
            .unwrap()
            .modified()
            .unwrap(),
        bad_settings_time
    );
    assert_eq!(
        fs::metadata(&malformed_activity)
            .unwrap()
            .modified()
            .unwrap(),
        bad_activity_time
    );

    let absent = workspace._fixture.dir("absent-data");
    let absent_text = path_string(&absent);
    let output = workspace.run(&[
        "report",
        "--json",
        "--root",
        workspace.root_text.as_str(),
        "--data-dir",
        absent_text.as_str(),
    ]);
    assert_success(&output);
    assert!(!absent.join("settings.json").exists());
    assert!(!absent.join("activity.json").exists());
}

#[cfg(unix)]
#[test]
fn bounded_reader_rejects_fifo_and_oversized_special_files() {
    use std::sync::mpsc;

    let fixture = Fixture::new();
    let fifo = fixture.root.join("settings.json");
    let status = Command::new("mkfifo").arg(&fifo).status().expect("mkfifo");
    assert!(status.success());
    let (sender, receiver) = mpsc::channel();
    let path = fifo.clone();
    std::thread::spawn(move || {
        let result = read_bounded_utf8(&path, 64);
        let _ = sender.send(matches!(result, BoundedRead::NotRegular));
    });
    assert_eq!(
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("fifo must not block"),
        true
    );

    let oversized = fixture.root.join("activity.json");
    fs::write(&oversized, vec![b'a'; 100]).unwrap();
    assert!(matches!(
        read_bounded_utf8(&oversized, 8),
        BoundedRead::TooLarge
    ));
}

#[test]
fn help_version_and_cli_errors_stay_fixed_and_safe() {
    let workspace = Workspace::new();

    let help = workspace.run(&["--help"]);
    assert_success(&help);
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage"));

    let version = workspace.run(&["--version"]);
    assert_success(&version);
    assert!(String::from_utf8_lossy(&version.stdout).contains(env!("CARGO_PKG_VERSION")));

    let groups_help = workspace.run(&["groups", "--help"]);
    assert_success(&groups_help);
    let groups_help = String::from_utf8_lossy(&groups_help.stdout);
    assert!(groups_help.contains("repo-observatory-cli groups"));
    assert!(groups_help.contains("--data-dir"));

    let scoped_help = workspace.run(&["overview", "--help"]);
    assert_success(&scoped_help);
    assert!(String::from_utf8_lossy(&scoped_help.stdout).contains("--group"));

    let output = workspace.run(&["groups", "--group", "core"]);
    assert_eq!(output.status.code(), Some(2));

    let output = workspace.run(&["overview", "--group", "   "]);
    assert_eq!(output.status.code(), Some(2));

    let output = workspace.run(&["overview", "--group", "--json"]);
    assert_eq!(output.status.code(), Some(2));

    // Validation runs on the raw value: padding cannot buy extra characters, and a control
    // character at either edge is rejected before trimming.
    let padded_over_limit = format!(" {} ", "g".repeat(128));
    let output = workspace.run(&["overview", "--group", padded_over_limit.as_str()]);
    assert_eq!(output.status.code(), Some(2));
    for edge_control in ["\tcore", "core\n", "\rcore"] {
        let output = workspace.run(&["overview", "--group", edge_control]);
        assert_eq!(output.status.code(), Some(2), "{edge_control:?}");
    }

    // Exactly 128 raw characters are accepted and reach the query engine, which reports the
    // unknown group as a runtime error rather than a usage error.
    let boundary = "g".repeat(128);
    let output = workspace.run_common(&["overview", "--json", "--group", boundary.as_str()]);
    assert_eq!(output.status.code(), Some(1));

    let unknown = "s3cr3t-command";
    let output = workspace.run(&[unknown]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("Unknown command"));
    assert!(!stderr(&output).contains(unknown));

    let option = "--s3cr3t-option";
    let output = workspace.run(&["overview", option]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("Unknown option or argument"));
    assert!(!stderr(&output).contains(option));

    let output = workspace.run(&["overview", "--query"]);
    assert_eq!(output.status.code(), Some(2));

    let output = workspace.run(&["overview", "--query", "--filter", "dirty"]);
    assert_eq!(output.status.code(), Some(2));

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let invalid = std::ffi::OsString::from_vec(vec![0xff, 0xfe]);
        let output = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"))
            .arg(invalid)
            .env_clear()
            .env("HOME", &workspace.home)
            .env("PATH", test_path_env(None))
            .output()
            .expect("run non utf8");
        assert_eq!(output.status.code(), Some(2));
        assert!(stderr(&output).contains("UTF-8"));
    }
}

#[test]
fn agents_reads_the_tern_fixture() {
    let workspace = Workspace::new();
    let overview = workspace.overview();
    let alpha_id = find_repo(&overview, "alpha")["id"]
        .as_str()
        .unwrap()
        .to_string();

    let agents = workspace.run_common_json(&["agents", "--json"]);
    assert_eq!(agents["ternAvailable"], cfg!(target_os = "macos"));
    let sessions = agents["sessions"].as_array().unwrap();
    if cfg!(target_os = "macos") {
        assert_eq!(sessions.len(), 2);
        let alpha_session = sessions
            .iter()
            .find(|session| session["repositoryId"] == alpha_id)
            .expect("alpha session");
        assert_eq!(alpha_session["state"], "working");
        assert!(sessions
            .iter()
            .any(|session| session["title"] == "unrelated omp fixture"));
    } else {
        assert!(sessions.is_empty());
    }

    let report = workspace.run_common_json(&["report", "--json", "--no-agents"]);
    assert!(report["activeAgents"].is_null());
    assert_eq!(report["counts"]["activeOmpSessions"], 0);
}

#[test]
fn groups_lists_configured_settings_entries_without_inspection() {
    let workspace = Workspace::new();
    // A real directory that is not a Git repository: listing must echo it verbatim because the
    // command reads settings only and never inspects configured members.
    let non_git = workspace._fixture.dir("workspace/notgit");
    assert!(non_git.is_dir());
    assert!(!non_git.join(".git").exists());
    assert!(!PathBuf::from(workspace.root_text.as_str())
        .join("missing-repo")
        .exists());
    let settings_path = workspace.data.join("settings.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&settings_path).unwrap()).unwrap();
    let archived = settings["repoGroups"]
        .as_array_mut()
        .expect("repoGroups")
        .iter_mut()
        .find(|group| group["id"] == "archived")
        .expect("archived group");
    archived["repos"]
        .as_array_mut()
        .expect("archived repos")
        .push(json!("notgit"));
    fs::write(&settings_path, serde_json::to_vec(&settings).unwrap()).unwrap();

    let groups = workspace.run_common_json(&["groups", "--json"]);
    // GroupsList.root and every RepoGroup.root are native canonical paths.
    assert_eq!(groups["root"], json!(workspace.root_text));
    let list = groups["groups"].as_array().expect("groups array");
    assert_eq!(list.len(), 2);
    let core = list
        .iter()
        .find(|group| group["id"] == "core")
        .expect("core group");
    assert_eq!(core["name"], "Core");
    assert_eq!(core["note"], "Core stack");
    assert_eq!(core["root"], json!(workspace.root_text));
    let repos: Vec<&str> = core["repos"]
        .as_array()
        .expect("configured repos")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(repos.contains(&"alpha") && repos.contains(&"dirty"));

    let archived = list
        .iter()
        .find(|group| group["id"] == "archived")
        .expect("archived group");
    let repos: Vec<&str> = archived["repos"]
        .as_array()
        .expect("archived repos")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(repos, ["missing-repo", "excluded", "notgit"]);
    // Listing exposes stored definitions only; classification and consistency belong to scoped
    // queries, so they must not appear here even for missing or non-Git entries.
    for group in list {
        for key in [
            "configuredRepos",
            "missingRepos",
            "excludedRepos",
            "consistency",
        ] {
            assert!(
                group.get(key).is_none(),
                "groups listing must not compute {key}"
            );
        }
    }
    let top = groups.as_object().expect("groups object");
    for key in [
        "configuredRepos",
        "missingRepos",
        "excludedRepos",
        "consistency",
    ] {
        assert!(
            top.get(key).is_none(),
            "groups listing must not compute {key}"
        );
    }

    let human = workspace.run_common(&["groups"]);
    assert_success(&human);
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("Core"));
    assert!(text.contains("alpha"));
    assert!(text.contains("missing-repo"));
    assert!(text.contains("notgit"));
}

#[test]
fn scoped_cli_and_mcp_commands_share_group_scope() {
    let workspace = Workspace::new();
    let overview = workspace.run_common_json(&["overview", "--json", "--group", "  core  "]);
    let scope = &overview["group"];
    assert_eq!(scope["id"], "core");
    assert_eq!(scope["name"], "Core");
    assert_eq!(scope["note"], "Core stack");
    assert_eq!(overview["totalRepositories"], 2);
    let mut names: Vec<&str> = repositories(&overview)
        .iter()
        .filter_map(|repository| repository["name"].as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["alpha", "dirty"]);

    let report = workspace.run_common_json(&["report", "--json", "--group", "core"]);
    assert_eq!(report["group"]["id"], "core");
    assert_eq!(report["totalRepositories"], 2);

    let agents = workspace.run_common_json(&["agents", "--json", "--group", "core"]);
    assert_eq!(agents["group"]["id"], "core");
    let core_sessions = agents["sessions"].as_array().expect("sessions");
    assert_eq!(
        core_sessions.len(),
        if cfg!(target_os = "macos") { 1 } else { 0 }
    );
    if cfg!(target_os = "macos") {
        assert_ne!(core_sessions[0]["title"], "unrelated omp fixture");
    }

    let archived = workspace.run_common(&["overview", "--json", "--group", "archived"]);
    assert_success(&archived);
    let archived: Value = serde_json::from_slice(&archived.stdout).unwrap();
    assert_eq!(archived["group"]["id"], "archived");
    assert_eq!(archived["totalRepositories"], 0);
    let missing: Vec<&str> = archived["group"]["missingRepos"]
        .as_array()
        .expect("missing repos")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let excluded: Vec<&str> = archived["group"]["excludedRepos"]
        .as_array()
        .expect("excluded repos")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(missing.contains(&"missing-repo"));
    assert!(excluded.contains(&"excluded"));

    for (command, expected) in [("overview", "Core"), ("report", "Core"), ("agents", "Core")] {
        let output = workspace.run_common(&[command, "--group", "core"]);
        assert_success(&output);
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(expected),
            "{command} must display the group scope"
        );
    }

    let root = workspace.root_text.clone();
    let mut payload = Vec::new();
    for (id, name, arguments) in [
        (
            60,
            "observatory_overview",
            json!({"root": root, "group": "core", "includeAgents": false}),
        ),
        (
            61,
            "observatory_alignment_report",
            json!({"root": root, "group": "core", "includeAgents": false}),
        ),
        (
            62,
            "observatory_active_agents",
            json!({"root": root, "group": "core"}),
        ),
        (63, "observatory_list_groups", json!({"root": root})),
    ] {
        payload.extend(mcp_line(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        })));
    }
    let run = run_mcp(&workspace, &payload);
    assert!(run.success);
    assert!(run.stderr.is_empty());
    for id in 60..=62 {
        let result = &response_for(&run, id)["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["structuredContent"]["group"]["id"], "core");
    }
    let structured = &response_for(&run, 60)["result"]["structuredContent"];
    assert_eq!(structured["totalRepositories"], 2);
    let listed = &response_for(&run, 63)["result"]["structuredContent"];
    let core = listed["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["id"] == "core")
        .expect("listed core group");
    assert_eq!(core["name"], "Core");
}

#[test]
fn scoped_cli_accepts_hyphen_prefixed_group_names() {
    let workspace = Workspace::new();
    let settings_path = workspace.data.join("settings.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&settings_path).unwrap()).unwrap();
    settings["repoGroups"]
        .as_array_mut()
        .expect("repoGroups")
        .extend([
            json!({
                "id": "hyphen-prefixed",
                "name": "-Core",
                "root": workspace.root_text.clone(),
                "repos": ["alpha"],
                "note": "Hyphen-prefixed display name"
            }),
            json!({
                "id": "option-name",
                "name": "--json",
                "root": workspace.root_text.clone(),
                "repos": ["dirty"],
                "note": "Name collides with a known option"
            }),
        ]);
    fs::write(&settings_path, serde_json::to_vec(&settings).unwrap()).unwrap();

    // Existing ids and schema are untouched by the hyphen-prefixed entries.
    let core = workspace.run_common_json(&["overview", "--json", "--group", "core"]);
    assert_eq!(core["group"]["id"], "core");

    let overview = workspace.run_common_json(&["overview", "--json", "--group", "-Core"]);
    assert_eq!(overview["group"]["id"], "hyphen-prefixed");
    assert_eq!(overview["group"]["name"], "-Core");
    assert_eq!(overview["totalRepositories"], 1);
    let names: Vec<&str> = repositories(&overview)
        .iter()
        .filter_map(|repository| repository["name"].as_str())
        .collect();
    assert_eq!(names, ["alpha"]);

    let report = workspace.run_common_json(&["report", "--json", "--group", "-Core"]);
    assert_eq!(report["group"]["id"], "hyphen-prefixed");
    let agents = workspace.run_common_json(&["agents", "--json", "--group", "-Core"]);
    assert_eq!(agents["group"]["id"], "hyphen-prefixed");

    let human = workspace.run_common(&["overview", "--group", "-Core"]);
    assert_success(&human);
    assert!(String::from_utf8_lossy(&human.stdout).contains("-Core"));

    // Missing values still fail at EOF and on empty equals forms.
    for args in [&["overview", "--group"][..], &["report", "--group="][..]] {
        let output = workspace.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }

    // A label that collides with a known option name remains reachable through the equals form.
    let collision = workspace.run_common_json(&["overview", "--json", "--group=--json"]);
    assert_eq!(collision["group"]["id"], "option-name");
    assert_eq!(collision["group"]["name"], "--json");
}

#[test]
fn unknown_group_errors_are_sanitized_in_cli_and_mcp() {
    let workspace = Workspace::new();
    let secret = "s3cr3t-group-value";

    for command in ["overview", "report", "agents"] {
        let output = workspace.run_common(&[command, "--json", "--group", secret]);
        assert_eq!(output.status.code(), Some(1), "{command}");
        let message = stderr(&output);
        assert!(!message.contains(secret), "{command} leaked the group name");
        assert!(message.to_lowercase().contains("group"), "{command}");
    }

    let mut payload = Vec::new();
    for (id, name) in [
        (70, "observatory_overview"),
        (71, "observatory_alignment_report"),
        (72, "observatory_active_agents"),
    ] {
        payload.extend(mcp_line(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": name, "arguments": {"group": secret}}
        })));
    }
    let run = run_mcp(&workspace, &payload);
    assert!(run.success);
    for id in 70..=72 {
        let result = &response_for(&run, id)["result"];
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains(secret));
        assert!(text.to_lowercase().contains("group"));
    }
}

#[test]
fn mcp_group_arguments_are_bounded_typed_and_allowlisted() {
    let workspace = Workspace::new();
    let long = "g".repeat(129);
    let padded_over_limit = format!(" {} ", "g".repeat(128));
    let boundary_group = "g".repeat(128);
    let mut payload = Vec::new();
    for (id, name, arguments) in [
        (80, "observatory_overview", json!({"group": 5})),
        (81, "observatory_alignment_report", json!({"group": "   "})),
        (
            82,
            "observatory_active_agents",
            json!({"group": "bad\u{7}"}),
        ),
        (83, "observatory_overview", json!({"group": long})),
        (
            84,
            "observatory_overview",
            json!({"group": "core", "groupName": "core"}),
        ),
        (85, "observatory_list_groups", json!({"root": 5})),
        (86, "observatory_list_groups", json!({"groups": []})),
        (
            88,
            "observatory_overview",
            json!({"group": padded_over_limit}),
        ),
        (89, "observatory_active_agents", json!({"group": "\tcore"})),
        (90, "observatory_overview", json!({"group": "core\n"})),
    ] {
        payload.extend(mcp_line(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        })));
    }
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 87,
        "method": "tools/call",
        "params": {
            "name": "observatory_overview",
            "arguments": {"group": "  core  ", "includeAgents": false}
        }
    })));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 91,
        "method": "tools/call",
        "params": {
            "name": "observatory_overview",
            "arguments": {"group": boundary_group, "includeAgents": false}
        }
    })));
    let run = run_mcp(&workspace, &payload);
    assert!(run.success);
    for id in [80, 81, 82, 83, 84, 85, 86, 88, 89, 90] {
        assert_eq!(error_code(&run, Some(id)), -32602, "id {id}");
    }
    let trimmed = &response_for(&run, 87)["result"];
    assert_eq!(trimmed["isError"], false);
    assert_eq!(trimmed["structuredContent"]["group"]["id"], "core");
    let boundary = response_for(&run, 91);
    assert!(
        boundary.get("error").is_none(),
        "128 raw characters are valid"
    );
    assert_eq!(boundary["result"]["isError"], true);
}

struct McpRun {
    messages: Vec<Value>,
    stdout: String,
    stderr: String,
    success: bool,
}

fn mcp_line(value: &Value) -> Vec<u8> {
    let mut line = serde_json::to_vec(value).unwrap();
    line.push(b'\n');
    line
}

fn run_mcp(workspace: &Workspace, payload: &[u8]) -> McpRun {
    let mut command = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"));
    command.args(["mcp", "--data-dir", workspace.data_text.as_str()]);
    apply_cli_env(&mut command, &workspace.home, &workspace.path_env);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn mcp");
    let mut stdin = child.stdin.take().expect("mcp stdin");
    let payload = payload.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&payload);
    });
    let stdout = child.stdout.take().expect("mcp stdout");
    let stdout_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        BufReader::new(stdout)
            .read_to_end(&mut buffer)
            .expect("read mcp stdout");
        buffer
    });
    let stderr = child.stderr.take().expect("mcp stderr");
    let stderr_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        buf_read_to_end(stderr, &mut buffer);
        buffer
    });
    let status = child.wait().expect("wait mcp");
    writer.join().expect("mcp writer");
    let stdout = stdout_reader.join().expect("mcp stdout reader");
    let stderr = stderr_reader.join().expect("mcp stderr reader");
    let stdout = String::from_utf8(stdout).expect("utf8 stdout");
    let mut messages = Vec::new();
    for line in stdout.lines() {
        messages.push(serde_json::from_str(line).expect("json-rpc line"));
    }
    McpRun {
        messages,
        stdout,
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        success: status.success(),
    }
}

fn buf_read_to_end(mut reader: impl Read, buffer: &mut Vec<u8>) {
    let _ = reader.read_to_end(buffer);
}

fn response_for(run: &McpRun, id: i64) -> &Value {
    run.messages
        .iter()
        .find(|message| message["id"] == json!(id))
        .unwrap_or_else(|| panic!("response for id {id} not found in {:?}", run.stdout))
}

fn error_code(run: &McpRun, id: Option<i64>) -> i64 {
    let error = match id {
        Some(id) => &response_for(run, id)["error"],
        None => run
            .messages
            .iter()
            .find_map(|message| message.get("error"))
            .expect("error response"),
    };
    error["code"].as_i64().expect("error code")
}

#[test]
fn mcp_initialize_notifications_and_tools_list() {
    let workspace = Workspace::new();
    let mut payload = Vec::new();
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}
    })));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    })));
    payload.extend(mcp_line(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
    ));
    let run = run_mcp(&workspace, &payload);
    assert!(run.success);
    assert_eq!(run.messages.len(), 2, "notification must not be answered");
    let initialize = response_for(&run, 1);
    assert_eq!(initialize["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        initialize["result"]["serverInfo"]["name"],
        "repo-observatory"
    );
    assert_eq!(initialize["result"]["capabilities"]["tools"], json!({}));
    assert_eq!(response_for(&run, 2)["result"], json!({}));
    assert!(
        run.stderr.is_empty(),
        "stderr must stay clean: {}",
        run.stderr
    );

    let fallback = run_mcp(
        &workspace,
        &mcp_line(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "initialize",
            "params": {"protocolVersion": "1999-01-01"}
        })),
    );
    assert_eq!(
        response_for(&fallback, 3)["result"]["protocolVersion"],
        "2025-03-26"
    );

    let tools = run_mcp(
        &workspace,
        &mcp_line(&json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list"})),
    );
    let list = response_for(&tools, 4)["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(list.len(), 6);
    let names: Vec<&str> = list
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    for expected in [
        "observatory_overview",
        "observatory_alignment_report",
        "observatory_repo_detail",
        "observatory_repo_diff",
        "observatory_active_agents",
        "observatory_list_groups",
    ] {
        assert!(names.contains(&expected));
    }
    assert_eq!(names.last(), Some(&"observatory_list_groups"));
    for tool in list {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        let annotations = &tool["annotations"];
        assert_eq!(annotations["readOnlyHint"], true);
        assert_eq!(annotations["destructiveHint"], false);
        assert_eq!(annotations["idempotentHint"], true);
        assert_eq!(annotations["openWorldHint"], false);
    }
    for name in ["observatory_repo_detail", "observatory_repo_diff"] {
        let tool = list.iter().find(|tool| tool["name"] == name).unwrap();
        assert_eq!(tool["inputSchema"]["required"], json!(["repository"]));
    }
    for name in [
        "observatory_overview",
        "observatory_alignment_report",
        "observatory_active_agents",
    ] {
        let tool = list.iter().find(|tool| tool["name"] == name).unwrap();
        let group = &tool["inputSchema"]["properties"]["group"];
        assert_eq!(group["type"], "string");
        assert_eq!(group["minLength"], 1);
        assert_eq!(group["maxLength"], 128);
    }
    let groups = list
        .iter()
        .find(|tool| tool["name"] == "observatory_list_groups")
        .unwrap();
    assert_eq!(groups["inputSchema"]["additionalProperties"], false);
    let properties = groups["inputSchema"]["properties"]
        .as_object()
        .expect("group properties");
    assert_eq!(properties.len(), 1);
    assert!(properties.contains_key("root"));
    assert!(groups["inputSchema"].get("required").is_none());
}

#[test]
fn mcp_tool_calls_return_equal_text_and_structured_content() {
    let workspace = Workspace::new();
    let root = workspace.root_text.clone();
    let mut payload = Vec::new();
    let calls = [
        (
            10,
            "observatory_overview",
            json!({"root": root, "filter": "all", "includeAgents": true}),
        ),
        (11, "observatory_alignment_report", json!({"root": root})),
        (
            12,
            "observatory_repo_detail",
            json!({"root": root, "repository": "alpha"}),
        ),
        (
            13,
            "observatory_repo_diff",
            json!({"root": root, "repository": "alpha", "mode": "unstaged"}),
        ),
        (14, "observatory_active_agents", json!({"root": root})),
    ];
    for (id, name, arguments) in calls {
        payload.extend(mcp_line(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        })));
    }
    let run = run_mcp(&workspace, &payload);
    assert!(run.success);
    assert!(run.stderr.is_empty());
    for id in 10..=14 {
        let result = &response_for(&run, id)["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"][0]["type"], "text");
        let text: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().expect("tool text"))
                .expect("tool text json");
        assert_eq!(&text, &result["structuredContent"], "id {id}");
    }
    let overview = response_for(&run, 10);
    let structured = &overview["result"]["structuredContent"];
    assert!(structured["repositories"].as_array().unwrap().len() > 0);
    let expected_sessions = if cfg!(target_os = "macos") { 2 } else { 0 };
    let min_issues = if cfg!(unix) { 2 } else { 1 };
    assert_eq!(
        structured["activeAgents"]["sessions"]
            .as_array()
            .unwrap()
            .len(),
        expected_sessions
    );
    let report = &response_for(&run, 11)["result"]["structuredContent"];
    assert!(report["counts"]["conflictsOrErrors"].as_u64().unwrap() >= min_issues);
    let detail = &response_for(&run, 12)["result"]["structuredContent"]["repository"];
    assert_eq!(detail["name"], "alpha");
    let diff = &response_for(&run, 13)["result"]["structuredContent"];
    assert!(diff["patch"].as_str().unwrap().contains("README.md"));
    let agents = &response_for(&run, 14)["result"]["structuredContent"];
    assert_eq!(
        agents["sessions"].as_array().unwrap().len(),
        expected_sessions
    );
}

#[test]
fn mcp_protocol_errors_are_typed_and_domain_errors_are_safe() {
    let workspace = Workspace::new();
    let root = workspace.root_text.clone();
    let mut payload = Vec::new();
    payload.extend(b"{bad\n");
    payload.extend(b"\n");
    payload.extend(mcp_line(&json!({"jsonrpc": "2.0", "id": 1})));
    payload.extend(mcp_line(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "unknown/method"}),
    ));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {"name": "observatory_repo_detail", "arguments": {"repository": 5}}
    })));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {"name": "observatory_overview", "arguments": {"root": 3}}
    })));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {"name": "observatory_overview", "arguments": {"filter": null}}
    })));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": {"name": "observatory_overview", "arguments": {"unknown": true}}
    })));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": {"name": "observatory_overview", "arguments": "not-an-object"}
    })));
    payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 8,
        "method": "tools/call",
        "params": {"name": "observatory_repo_detail", "arguments": {"repository": "SENSITIVE_SELECTOR", "root": root}}
    })));
    let run = run_mcp(&workspace, &payload);
    assert!(run.success);
    assert_eq!(error_code(&run, None), -32700);
    assert_eq!(error_code(&run, Some(1)), -32600);
    assert_eq!(error_code(&run, Some(2)), -32601);
    assert_eq!(error_code(&run, Some(3)), -32602);
    assert_eq!(error_code(&run, Some(4)), -32602);
    assert_eq!(error_code(&run, Some(5)), -32602);
    assert_eq!(error_code(&run, Some(6)), -32602);
    assert_eq!(error_code(&run, Some(7)), -32602);
    let domain = &response_for(&run, 8)["result"];
    assert_eq!(domain["isError"], true);
    let text = domain["content"][0]["text"].as_str().unwrap();
    assert!(!text.contains("SENSITIVE_SELECTOR"));
    assert_eq!(text, "Repository not found");
}

#[test]
fn mcp_line_limit_accepts_crlf_and_recovers_after_oversize() {
    let workspace = Workspace::new();
    let exact = padded_ping(40, MAX_LINE_BYTES);
    let mut payload = Vec::new();
    payload.extend_from_slice(&exact);
    payload.push(b'\n');
    payload.extend_from_slice(&padded_ping(41, MAX_LINE_BYTES));
    payload.push(b'\r');
    payload.push(b'\n');
    payload.extend(std::iter::repeat(b' ').take(MAX_LINE_BYTES + 1));
    payload.push(b'\n');
    payload.extend(mcp_line(
        &json!({"jsonrpc": "2.0", "id": 42, "method": "ping"}),
    ));

    let run = run_mcp(&workspace, &payload);
    assert!(run.success);
    assert_eq!(response_for(&run, 40)["result"], json!({}));
    assert_eq!(response_for(&run, 41)["result"], json!({}));
    assert_eq!(response_for(&run, 42)["result"], json!({}));
    let too_long = run
        .messages
        .iter()
        .find_map(|message| message.get("error"))
        .expect("oversize error");
    assert_eq!(too_long["code"], -32700);
    assert!(too_long["message"]
        .as_str()
        .unwrap()
        .contains("JSON-RPC line too long (maximum 1 MiB)"));
}

#[test]
fn mcp_batches_drop_notifications_without_pollution() {
    let workspace = Workspace::new();
    let batch = json!([
        {"jsonrpc": "2.0", "id": 51, "method": "ping"},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 52, "method": "unknown/method"}
    ]);
    let run = run_mcp(&workspace, &mcp_line(&batch));
    assert!(run.success);
    assert_eq!(run.messages.len(), 1);
    let responses = run.messages[0].as_array().expect("batch response array");
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0]["id"], 51);
    assert_eq!(responses[1]["id"], 52);
    assert_eq!(responses[1]["error"]["code"], -32601);
    assert!(run.stderr.is_empty());

    let only_notification = run_mcp(
        &workspace,
        &mcp_line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
    );
    assert!(only_notification.messages.is_empty());
    assert!(only_notification.stdout.is_empty());
    assert!(only_notification.stderr.is_empty());
}

#[test]
fn cli_and_mcp_report_and_detail_expose_stale_and_local_branches() {
    let fixture = Fixture::new();
    let ws_root = fixture.dir("workspace");
    let data = fixture.dir("data");
    let home = fixture.dir("home");
    let remote = fixture.dir("remote.git");
    git(&remote, &["init", "-q", "--bare"]);

    let repo = init_repo(&ws_root, "branch-repo");
    write(&repo.join("README.md"), "hello\n");
    commit(&repo, "init");
    git(&repo, &["remote", "add", "origin", &path_string(&remote)]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);

    // Strictly merged local branch.
    git(&repo, &["branch", "agent/merged-done", "main"]);
    // Tracked branch whose upstream is deleted and pruned ([gone]).
    git(&repo, &["checkout", "-q", "-b", "feature/pruned"]);
    write(&repo.join("pruned.txt"), "bye\n");
    commit(&repo, "pruned work");
    git(&repo, &["push", "-q", "-u", "origin", "feature/pruned"]);
    git(&repo, &["checkout", "-q", "main"]);
    git(&repo, &["push", "-q", "origin", "--delete", "feature/pruned"]);
    git(&repo, &["fetch", "-q", "--prune", "origin"]);

    let root_text = path_string(&ws_root);
    let data_text = path_string(&data);
    let run_cli = |args: &[&str], stdin: Option<&[u8]>| -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"));
        command.args(args);
        apply_cli_env(&mut command, &home, &test_path_env(None));
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        match stdin {
            None => command.output().expect("run cli"),
            Some(input) => {
                command.stdin(Stdio::piped());
                let mut child = command.spawn().expect("spawn cli");
                let mut handle = child.stdin.take().expect("stdin");
                let payload = input.to_vec();
                let writer = std::thread::spawn(move || {
                    let _ = handle.write_all(&payload);
                });
                let output = child.wait_with_output().expect("wait cli");
                writer.join().expect("stdin writer");
                output
            }
        }
    };

    // CLI JSON report
    let report_out = run_cli(
        &[
            "report",
            "--no-agents",
            "--json",
            "--root",
            &root_text,
            "--data-dir",
            &data_text,
        ],
        None,
    );
    assert_success(&report_out);
    let report_json: Value = serde_json::from_slice(&report_out.stdout).unwrap();
    assert_eq!(report_json["counts"]["mergedBranches"], json!(1));
    assert_eq!(report_json["counts"]["goneBranches"], json!(1));
    assert_eq!(report_json["staleBranches"].as_array().unwrap().len(), 1);
    assert_eq!(report_json["staleBranches"][0]["name"], json!("branch-repo"));
    assert_eq!(
        report_json["staleBranches"][0]["branches"]["mergedCount"],
        json!(1)
    );
    assert_eq!(
        report_json["staleBranches"][0]["branches"]["goneCount"],
        json!(1)
    );

    // CLI human report
    let report_text_out = run_cli(
        &[
            "report",
            "--no-agents",
            "--root",
            &root_text,
            "--data-dir",
            &data_text,
        ],
        None,
    );
    assert_success(&report_text_out);
    let report_text = String::from_utf8(report_text_out.stdout).unwrap();
    assert!(report_text.contains("Merged local branches: 1"));
    assert!(report_text.contains("Upstream gone branches: 1"));
    assert!(report_text.contains("## Stale branches (1)"));

    // CLI JSON repo detail
    let detail_out = run_cli(
        &[
            "repo",
            "branch-repo",
            "--json",
            "--root",
            &root_text,
            "--data-dir",
            &data_text,
        ],
        None,
    );
    assert_success(&detail_out);
    let detail_json: Value = serde_json::from_slice(&detail_out.stdout).unwrap();
    assert_eq!(detail_json["branchesBaseRef"], json!("main"));
    assert_eq!(detail_json["branchesTruncated"], json!(false));
    assert_eq!(detail_json["branches"].as_array().unwrap().len(), 3);

    // CLI human repo detail
    let detail_text_out = run_cli(
        &[
            "repo",
            "branch-repo",
            "--root",
            &root_text,
            "--data-dir",
            &data_text,
        ],
        None,
    );
    assert_success(&detail_text_out);
    let detail_text = String::from_utf8(detail_text_out.stdout).unwrap();
    assert!(detail_text.contains("## Local branches (3)"));
    assert!(detail_text.contains("[merged into main]"));
    assert!(detail_text.contains("[upstream gone]"));

    // MCP observatory_alignment_report & observatory_repo_detail JSON/structuredContent parity
    let mut mcp_payload = Vec::new();
    mcp_payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "observatory_alignment_report",
            "arguments": { "root": root_text, "includeAgents": false }
        }
    })));
    mcp_payload.extend(mcp_line(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "observatory_repo_detail",
            "arguments": { "repository": "branch-repo", "root": root_text }
        }
    })));
    let mcp_out = run_cli(&["mcp", "--data-dir", &data_text], Some(&mcp_payload));
    assert_success(&mcp_out);
    let messages: Vec<Value> = String::from_utf8(mcp_out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(messages.len(), 2);

    let mcp_report = &messages[0]["result"];
    assert_eq!(mcp_report["isError"], json!(false));
    let mcp_report_text: Value =
        serde_json::from_str(mcp_report["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(mcp_report_text, mcp_report["structuredContent"]);
    assert_eq!(mcp_report["structuredContent"]["counts"]["mergedBranches"], json!(1));
    assert_eq!(mcp_report["structuredContent"]["counts"]["goneBranches"], json!(1));

    let mcp_detail = &messages[1]["result"];
    assert_eq!(mcp_detail["isError"], json!(false));
    let mcp_detail_text: Value =
        serde_json::from_str(mcp_detail["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(mcp_detail_text, mcp_detail["structuredContent"]);
    assert_eq!(mcp_detail["structuredContent"]["branchesBaseRef"], json!("main"));
    assert_eq!(
        mcp_detail["structuredContent"]["branches"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

fn padded_ping(id: i64, target: usize) -> Vec<u8> {
    let empty = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "ping",
        "params": {"_meta": {"pad": ""}}
    });
    let base = serde_json::to_vec(&empty).unwrap();
    let pad = target.checked_sub(base.len()).expect("target too small");
    let value = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "ping",
        "params": {"_meta": {"pad": "x".repeat(pad)}}
    });
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(bytes.len(), target);
    bytes
}

#[test]
fn cli_respects_host_autocrlf_and_local_override_for_crlf_working_tree() {
    let fixture = Fixture::new();
    let root = fixture.dir("workspace");
    let data = fixture.dir("data");
    let home = fixture.dir("home");
    let path_env = test_path_env(None);
    let root_text = path_string(&root);
    let data_text = path_string(&data);

    let future = std::time::SystemTime::now() + Duration::from_secs(60);
    let prepare_crlf_repo = |name: &str| {
        let repo = init_repo(&root, name);
        let tracked = repo.join("tracked.txt");
        write(&tracked, "alpha\nbeta\ngamma\n");
        commit(&repo, "initial");
        fs::remove_file(&tracked).unwrap();
        git(
            &repo,
            &["-c", "core.autocrlf=true", "checkout", "--", "tracked.txt"],
        );
        fs::OpenOptions::new()
            .write(true)
            .open(&tracked)
            .unwrap()
            .set_modified(future)
            .unwrap();
        repo
    };

    let _host_only = prepare_crlf_repo("host-only");
    let local_false = prepare_crlf_repo("local-false");
    git(&local_false, &["config", "core.autocrlf", "false"]);

    let global_config = home.join("custom-global.gitconfig");
    write(&global_config, "[core]\n\tautocrlf = true\n");

    let mut command = Command::new(env!("CARGO_BIN_EXE_repo-observatory-cli"));
    apply_cli_env(&mut command, &home, &path_env);
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", &global_config)
        .args([
            "overview",
            "--root",
            &root_text,
            "--data-dir",
            &data_text,
            "--json",
        ]);
    let output = command.output().expect("run cli overview");
    assert_success(&output);
    let parsed: Value = serde_json::from_slice(&output.stdout).expect("overview json");
    let repos = parsed["repositories"].as_array().expect("repositories");

    let host_repo = repos
        .iter()
        .find(|repo| repo["name"] == "host-only")
        .expect("host-only repo");
    assert_eq!(host_repo["unstaged"], json!(0));
    assert_eq!(host_repo["additions"], json!(0));
    assert_eq!(host_repo["deletions"], json!(0));

    let local_repo = repos
        .iter()
        .find(|repo| repo["name"] == "local-false")
        .expect("local-false repo");
    assert_eq!(local_repo["unstaged"], json!(1));
    assert_eq!(local_repo["additions"], json!(3));
    assert_eq!(local_repo["deletions"], json!(3));
}
