use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::contracts::{NonGitFolder, RepositorySummary, SubmoduleHygieneSummary};
use crate::local_agents::DetectedLocalAgent;

use super::playbooks::{
    brief_markdown, find_block_id_for_brief, new_tab_spec, schedule_brief_cleanup_after,
    write_brief_in, BriefGuard, MAX_PROMPT_CHARS,
};
use super::tern::{merge_local_agents, resolve_tern_from};
use super::*;

/// Mirrors production discovery, which stores canonical repository paths.
fn repository(id: &str, path: &Path) -> (String, PathBuf) {
    (
        id.to_string(),
        crate::platform::canonicalize_path(path).unwrap_or_else(|_| path.to_path_buf()),
    )
}

/// Keeps a deliberately symlinked or otherwise non-canonical path for boundary tests.
#[cfg(unix)]
fn raw_repository(id: &str, path: &Path) -> (String, PathBuf) {
    (id.to_string(), path.to_path_buf())
}

fn block(id: u64, cwd: &Path, live: bool) -> Value {
    json!({
        "id": id,
        "title": "omp",
        "cwd": cwd.to_string_lossy(),
        "program": "/bin/zsh",
        "args": [],
        "command": null,
        "live": live,
    })
}

fn pane(id: u64, working: Option<bool>) -> Value {
    json!({
        "pane": id,
        "program": "/bin/zsh",
        "args": [],
        "cwd": "",
        "title": "omp",
        "omp_session_file": format!("/tmp/omp/session-{id}.jsonl"),
        "quiet_ms": 10,
        "working": working,
    })
}

fn launch_args(brief: &str) -> Value {
    json!(["-lc", AGENT_SCRIPT, "_", brief, AGENT_TRIGGER])
}

fn parse(json: &Value, repositories: &[(String, PathBuf)]) -> Vec<ActiveAgentSession> {
    parse_inspect(&json.to_string(), repositories).unwrap()
}

#[test]
fn serializes_contract_names() {
    for (harness, expected) in [
        (HarnessKind::OmpTern, "omp"),
        (HarnessKind::Claude, "claude"),
        (HarnessKind::Codex, "codex"),
        (HarnessKind::OpenCode, "opencode"),
        (HarnessKind::Aider, "aider"),
    ] {
        assert_eq!(serde_json::to_value(harness).unwrap(), json!(expected));
        assert_eq!(
            serde_json::from_value::<HarnessKind>(json!(expected)).unwrap(),
            harness
        );
    }
    for (playbook, expected) in [
        (PlaybookId::FreeSession, "free_session"),
        (PlaybookId::RealignBranches, "realign_branches"),
        (PlaybookId::MigrateMasterToMain, "migrate_master_to_main"),
        (PlaybookId::AuditChanges, "audit_changes"),
        (PlaybookId::PrepareCommitMr, "prepare_commit_mr"),
        (PlaybookId::CreateWorktree, "create_worktree"),
        (PlaybookId::CleanStaleBranches, "clean_stale_branches"),
        (PlaybookId::AlignWorkspace, "align_workspace"),
        (PlaybookId::InitStandardizedRepo, "init_standardized_repo"),
    ] {
        assert_eq!(serde_json::to_value(playbook).unwrap(), json!(expected));
        assert_eq!(
            serde_json::from_value::<PlaybookId>(json!(expected)).unwrap(),
            playbook
        );
    }
    assert!(PlaybookId::AlignWorkspace.is_workspace_scoped());
    assert!(PlaybookId::InitStandardizedRepo.is_workspace_scoped());
    assert!(!PlaybookId::CreateWorktree.is_workspace_scoped());
    assert!(!PlaybookId::FreeSession.is_workspace_scoped());
}

#[test]
fn serializes_active_agents_camel_case() {
    let payload = ActiveAgents::new(
        true,
        vec![ActiveAgentSession {
            repository_id: "repo".to_string(),
            harness: HarnessKind::OmpTern,
            source: AgentSource::Tern,
            block_id: Some(12),
            pid: None,
            tab_name: "Repo // omp".to_string(),
            title: "omp".to_string(),
            state: AgentState::Working,
        }],
    );
    assert_eq!(
        serde_json::to_value(payload).unwrap(),
        json!({
            "ternAvailable": true,
            "sessions": [{
                "repositoryId": "repo",
                "harness": "omp",
                "source": "tern",
                "blockId": 12,
                "tabName": "Repo // omp",
                "title": "omp",
                "state": "working"
            }],
            "unversionedSessions": []
        })
    );
}

#[test]
fn reports_working_idle_and_unknown_states() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let value = json!({
        "sessions": [{
            "tabs": [{
                "name": "omp",
                "blocks": [block(1, &repo, true), block(2, &repo, true), block(3, &repo, true)]
            }]
        }],
        "panes": [pane(1, Some(true)), pane(2, Some(false)), pane(3, None)],
        "detached": []
    });
    let sessions = parse(&value, &repos);
    assert_eq!(sessions.len(), 3);
    assert_eq!(sessions[0].state, AgentState::Working);
    assert_eq!(sessions[1].state, AgentState::Idle);
    assert_eq!(sessions[2].state, AgentState::Unknown);
}

#[test]
fn skips_dead_blocks_and_unmatched_panes() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [block(1, &repo, false), block(2, &repo, true)]
            }]
        }],
        "panes": [pane(1, Some(true)), pane(3, Some(true))]
    });
    assert!(parse(&value, &repos).is_empty());
}

#[test]
fn matches_the_deepest_nested_repository() {
    let temp = tempfile::TempDir::new().unwrap();
    let outer = temp.path().join("outer");
    let inner = outer.join("inner");
    fs::create_dir_all(inner.join("src")).unwrap();
    fs::create_dir_all(outer.join("docs")).unwrap();
    let repos = vec![repository("outer", &outer), repository("inner", &inner)];
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [
                    block(1, &inner.join("src"), true),
                    block(2, &outer.join("docs"), true)
                ]
            }]
        }],
        "panes": [pane(1, Some(true)), pane(2, Some(true))]
    });
    let sessions = parse(&value, &repos);
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].repository_id, "inner");
    assert_eq!(sessions[1].repository_id, "outer");
}

#[test]
fn rejects_cwd_outside_root_siblings_and_relative_paths() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    let sibling = temp.path().join("repo-other");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(&sibling).unwrap();
    let repos = vec![repository("repo", &repo)];
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [
                    block(1, Path::new("repo/src"), true),
                    block(2, &sibling, true),
                    block(3, Path::new("/definitely/not/a/repo"), true)
                ]
            }]
        }],
        "panes": [pane(1, Some(true)), pane(2, Some(true)), pane(3, Some(true))]
    });
    assert!(parse(&value, &repos).is_empty());
}

#[cfg(unix)]
#[test]
fn rejects_symlink_cwd_escaping_the_workspace() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    let outside = temp.path().join("outside");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("escape")).unwrap();
    let repos = vec![repository("repo", &repo)];
    let value = json!({
        "sessions": [{
            "tabs": [{ "blocks": [block(1, &repo.join("escape"), true)] }]
        }],
        "panes": [pane(1, Some(true))]
    });
    assert!(parse(&value, &repos).is_empty());
}

#[test]
fn ignores_non_omp_blocks_and_hostile_argument_paths() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let shell_block = json!({
        "id": 1,
        "title": "company",
        "cwd": repo.to_string_lossy(),
        "program": "/bin/bash",
        "args": ["/usr/local/bin/omp", "/tmp/omp/notes"],
        "command": "echo omp",
        "live": true,
    });
    let value = json!({
        "sessions": [{ "tabs": [{ "blocks": [shell_block] }] }],
        "panes": [{
            "pane": 1,
            "program": "/bin/bash",
            "args": ["/usr/local/bin/omp"],
            "title": "company",
            "omp_session_file": null,
            "working": true
        }]
    });
    assert!(parse(&value, &repos).is_empty());
}

#[test]
fn title_alone_is_not_an_agent_but_exact_signals_are() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let title_block = json!({
        "id": 1,
        "title": "Repo omp notes",
        "cwd": repo.to_string_lossy(),
        "program": "/bin/zsh",
        "args": [],
        "command": null,
        "live": true,
    });
    let command_block = json!({
        "id": 2,
        "title": "shell",
        "cwd": repo.to_string_lossy(),
        "program": "/bin/zsh",
        "args": [],
        "command": "omp @brief.md",
        "live": true,
    });
    let program_block = json!({
        "id": 3,
        "title": "shell",
        "cwd": repo.to_string_lossy(),
        "program": "/opt/omp/bin/OMP",
        "args": [],
        "command": null,
        "live": true,
    });
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [title_block, command_block, program_block]
            }]
        }],
        "panes": [
            { "pane": 1, "program": "/bin/zsh", "args": [], "title": "Repo omp notes", "omp_session_file": null, "working": false },
            { "pane": 2, "program": "/bin/zsh", "args": [], "title": "", "omp_session_file": null, "working": true },
            { "pane": 3, "program": "/opt/omp/bin/OMP", "args": [], "title": "", "omp_session_file": null, "working": true }
        ]
    });
    let sessions = parse(&value, &repos);
    assert_eq!(sessions.len(), 2);
    assert!(sessions.iter().all(|session| session.block_id != Some(1)));
}

#[test]
fn launch_signature_is_recognized_before_a_session_file_exists() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let brief = "/tmp/ro-playbook-abc.md";
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [{
                    "id": 5,
                    "title": "zsh",
                    "cwd": repo.to_string_lossy(),
                    "program": "/bin/zsh",
                    "args": launch_args(brief),
                    "command": null,
                    "live": true
                }]
            }]
        }],
        "panes": [{
            "pane": 5,
            "program": "/bin/zsh",
            "args": [],
            "title": "zsh",
            "omp_session_file": null,
            "working": true
        }]
    });
    let sessions = parse(&value, &repos);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].block_id, Some(5));
}

#[test]
fn pane_cwd_is_authoritative_over_block_cwd() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    let other = temp.path().join("other");
    let outside = temp.path().join("outside");
    for path in [&repo, &other, &outside] {
        fs::create_dir_all(path).unwrap();
    }
    let repos = vec![repository("repo", &repo), repository("other", &other)];
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [
                    block(1, &repo, true),
                    block(2, &repo, true)
                ]
            }]
        }],
        "panes": [
            { "pane": 1, "program": "/bin/zsh", "cwd": other.to_string_lossy(), "omp_session_file": "/tmp/s1", "working": true },
            { "pane": 2, "program": "/bin/zsh", "cwd": outside.to_string_lossy(), "omp_session_file": "/tmp/s2", "working": true }
        ]
    });
    let sessions = parse(&value, &repos);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].block_id, Some(1));
    assert_eq!(sessions[0].repository_id, "other");
}

#[test]
fn exited_and_remote_panes_are_not_live() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [
                    block(1, &repo, true),
                    block(2, &repo, true),
                    block(3, &repo, true)
                ]
            }]
        }],
        "panes": [
            { "pane": 1, "program": "/bin/zsh", "omp_session_file": "/tmp/s1", "working": true, "exited": "2026-01-01T00:00:00Z" },
            { "pane": 2, "program": "/bin/zsh", "omp_session_file": "/tmp/s2", "working": true, "identity": { "hops": [{ "method": "ssh" }] } },
            { "pane": 3, "program": "/bin/zsh", "omp_session_file": "/tmp/s3", "working": true, "identity": { "hops": [{ "method": "local" }] } }
        ]
    });
    let sessions = parse(&value, &repos);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].block_id, Some(3));
}

#[cfg(unix)]
#[test]
fn repository_that_became_a_symlink_is_not_matched() {
    let temp = tempfile::TempDir::new().unwrap();
    let real = temp.path().join("real");
    fs::create_dir_all(&real).unwrap();
    let link = temp.path().join("linked");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let repos = vec![raw_repository("linked", &link)];
    let value = json!({
        "sessions": [{
            "tabs": [{ "blocks": [block(1, &link, true)] }]
        }],
        "panes": [pane(1, Some(true))]
    });
    assert!(parse(&value, &repos).is_empty());
}

#[cfg(unix)]
#[test]
fn rejects_repository_path_diverging_through_an_ancestor_symlink() {
    let temp = tempfile::TempDir::new().unwrap();
    let outside = temp.path().join("outside");
    let workspace = temp.path().join("workspace");
    let repo = workspace.join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(outside.join("repo")).unwrap();
    // The discovered path was canonical at scan time.
    let discovered = fs::canonicalize(&repo).unwrap();
    let repos = vec![raw_repository("repo", &discovered)];

    // Replace an ancestor, not the repository itself, with an out-of-scope symlink.
    fs::remove_dir_all(&workspace).unwrap();
    std::os::unix::fs::symlink(&outside, &workspace).unwrap();
    assert!(fs::symlink_metadata(&discovered).unwrap().is_dir());

    let value = json!({
        "sessions": [{
            "tabs": [{ "blocks": [block(1, &discovered, true)] }]
        }],
        "panes": [pane(1, Some(true))]
    });
    assert!(parse(&value, &repos).is_empty());
}

#[test]
fn session_file_is_the_signal_and_never_leaks() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let session_file = "/private/user/omp/session-123.jsonl";
    let value = json!({
        "sessions": [{
            "tabs": [{
                "name": "shell",
                "blocks": [{
                    "id": 9,
                    "title": "bash",
                    "cwd": repo.to_string_lossy(),
                    "program": "/bin/zsh",
                    "args": [],
                    "command": null,
                    "live": true
                }]
            }]
        }],
        "panes": [{
            "pane": 9,
            "program": "/bin/zsh",
            "args": [],
            "title": "bash",
            "omp_session_file": session_file,
            "working": true
        }],
        "detached": [{"opaque": true}]
    });
    let sessions = parse(&value, &repos);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].tab_name, "shell");
    let serialized = serde_json::to_string(&ActiveAgents::new(true, sessions)).unwrap();
    assert!(!serialized.contains(session_file));
    assert!(!serialized.contains("session-123"));
}

#[test]
fn deduplicates_and_sorts_stably() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repos = vec![repository("repo", &repo)];
    let value = json!({
        "sessions": [{
            "tabs": [
                { "name": "one", "blocks": [block(2, &repo, true)] },
                { "name": "two", "blocks": [block(2, &repo, true), block(1, &repo, true)] }
            ]
        }],
        "panes": [pane(1, Some(false)), pane(2, Some(true))]
    });
    let mut sessions = parse(&value, &repos);
    sessions = ActiveAgents::new(true, sessions).sessions;
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].block_id, Some(1));
    assert_eq!(sessions[1].block_id, Some(2));
}

#[test]
fn merges_local_agents_with_tern_priority_and_unversioned_folders() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    let non_git = temp.path().join("scratch-app");
    let outside = temp.path().join("outside");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(non_git.join("sub")).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let canonical_repo = crate::platform::canonicalize_path(&repo).unwrap();
    let canonical_non_git = crate::platform::canonicalize_path(&non_git).unwrap();
    let canonical_outside = crate::platform::canonicalize_path(&outside).unwrap();
    let repos = vec![("repo-id".to_string(), canonical_repo.clone())];
    let folders = vec![NonGitFolder {
        name: "scratch-app".to_string(),
        path: canonical_non_git.to_string_lossy().into_owned(),
    }];

    let tern_sessions = vec![ActiveAgentSession {
        repository_id: "repo-id".to_string(),
        harness: HarnessKind::OmpTern,
        source: AgentSource::Tern,
        block_id: Some(9),
        pid: None,
        tab_name: "Repo // omp".to_string(),
        title: "omp".to_string(),
        state: AgentState::Working,
    }];

    let detected = vec![
        // Duplicate omp inside the same repo: Tern must win.
        DetectedLocalAgent {
            pid: 101,
            harness: HarnessKind::OmpTern,
            cwd: canonical_repo.clone(),
        },
        // Two claude subprocesses in the same repo: collapse to one (lowest PID).
        DetectedLocalAgent {
            pid: 205,
            harness: HarnessKind::Claude,
            cwd: canonical_repo.join("src"),
        },
        DetectedLocalAgent {
            pid: 202,
            harness: HarnessKind::Claude,
            cwd: canonical_repo.clone(),
        },
        // Codex running inside an unversioned top-level folder.
        DetectedLocalAgent {
            pid: 303,
            harness: HarnessKind::Codex,
            cwd: canonical_non_git.join("sub"),
        },
        // Out-of-scope process must be ignored.
        DetectedLocalAgent {
            pid: 404,
            harness: HarnessKind::Aider,
            cwd: canonical_outside,
        },
    ];

    let merged = merge_local_agents(true, tern_sessions, Vec::new(), &detected, &repos, &folders);
    assert!(merged.tern_available);
    assert_eq!(merged.sessions.len(), 2);
    assert_eq!(merged.sessions[0].source, AgentSource::Tern);
    assert_eq!(merged.sessions[0].harness, HarnessKind::OmpTern);
    assert_eq!(merged.sessions[0].block_id, Some(9));
    assert_eq!(merged.sessions[1].source, AgentSource::Process);
    assert_eq!(merged.sessions[1].harness, HarnessKind::Claude);
    assert_eq!(merged.sessions[1].block_id, None);
    assert_eq!(merged.sessions[1].pid, Some(202));
    assert_eq!(merged.sessions[1].state, AgentState::Unknown);

    assert_eq!(merged.unversioned_sessions.len(), 1);
    assert_eq!(merged.unversioned_sessions[0].folder_name, "scratch-app");
    assert_eq!(merged.unversioned_sessions[0].harness, HarnessKind::Codex);
    assert_eq!(merged.unversioned_sessions[0].source, AgentSource::Process);
    assert_eq!(merged.unversioned_sessions[0].pid, Some(303));
}

#[test]
fn proves_block_id_with_exact_argv_cwd_and_shell() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    let other = temp.path().join("other");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&other).unwrap();
    let brief = "/tmp/ro-playbook-abc.md";
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [
                    {
                        "id": 21,
                        "cwd": repo.to_string_lossy(),
                        "program": "/bin/zsh",
                        "args": launch_args(brief),
                        "live": true
                    },
                    {
                        "id": 22,
                        "cwd": other.to_string_lossy(),
                        "program": "/bin/zsh",
                        "args": launch_args(brief),
                        "live": true
                    },
                    {
                        "id": 23,
                        "cwd": repo.to_string_lossy(),
                        "program": "/bin/bash",
                        "args": launch_args(brief),
                        "live": true
                    },
                    {
                        "id": 24,
                        "cwd": repo.to_string_lossy(),
                        "program": "/bin/zsh",
                        "args": ["-lc", AGENT_SCRIPT, "_", "/tmp/ro-playbook-abc.md.bak", AGENT_TRIGGER],
                        "live": true
                    }
                ]
            }]
        }],
        "panes": [
            pane(21, Some(true)),
            pane(22, Some(true)),
            pane(23, Some(true)),
            pane(24, Some(true))
        ]
    });
    assert_eq!(
        find_block_id_for_brief(&value.to_string(), &repo, brief),
        Some(21)
    );
}

#[test]
fn rejects_ambiguous_brief_proof() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let brief = "/tmp/ro-playbook-abc.md";
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [
                    { "id": 21, "cwd": repo.to_string_lossy(), "program": "/bin/zsh", "args": launch_args(brief), "live": true },
                    { "id": 22, "cwd": repo.to_string_lossy(), "program": "/bin/zsh", "args": launch_args(brief), "live": true }
                ]
            }]
        }],
        "panes": [pane(21, Some(true)), pane(22, Some(true))]
    });
    assert_eq!(
        find_block_id_for_brief(&value.to_string(), &repo, brief),
        None
    );
}

#[test]
fn requires_a_matching_live_local_pane_for_brief_proof() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let brief = "/tmp/ro-playbook-abc.md";
    let matching_block = |id: u64| {
        json!({
            "id": id,
            "cwd": repo.to_string_lossy(),
            "program": "/bin/zsh",
            "args": launch_args(brief),
            "live": true
        })
    };
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [
                    matching_block(31),
                    matching_block(32),
                    matching_block(33),
                    matching_block(34)
                ]
            }]
        }],
        "panes": [
            { "pane": 32, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true, "identity": { "hops": [{ "method": "ssh" }] } },
            { "pane": 33, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true, "exited": "2026-01-01T00:00:00Z" },
            { "pane": 34, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true }
        ]
    });
    assert_eq!(
        find_block_id_for_brief(&value.to_string(), &repo, brief),
        Some(34)
    );
}

#[test]
fn pane_cwd_is_authoritative_for_brief_proof() {
    let temp = tempfile::TempDir::new().unwrap();
    let repo = temp.path().join("repo");
    let other = temp.path().join("other");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&other).unwrap();
    let brief = "/tmp/ro-playbook-abc.md";
    let block_in = |id: u64, cwd: &Path| {
        json!({
            "id": id,
            "cwd": cwd.to_string_lossy(),
            "program": "/bin/zsh",
            "args": launch_args(brief),
            "live": true
        })
    };
    let value = json!({
        "sessions": [{
            "tabs": [{
                "blocks": [block_in(41, &other), block_in(42, &repo)]
            }]
        }],
        "panes": [
            { "pane": 41, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true },
            { "pane": 42, "program": "/bin/zsh", "cwd": other.to_string_lossy(), "working": true }
        ]
    });
    assert_eq!(
        find_block_id_for_brief(&value.to_string(), &repo, brief),
        Some(41)
    );
}

#[test]
fn builds_a_fixed_shell_command_with_positional_paths() {
    let brief = Path::new("/tmp/ro-playbook-; echo pwned.md");
    let repo = Path::new("/tmp/repo with space/$(whoami)");
    let spec = new_tab_spec(Path::new("/fake/tern"), repo, brief).unwrap();
    assert_eq!(spec.program, "/fake/tern");
    assert_eq!(
        spec.args,
        vec![
            "new",
            "tab",
            "--cwd",
            "/tmp/repo with space/$(whoami)",
            "--keep-open",
            "--json",
            "--",
            "/bin/zsh",
            "-lc",
            AGENT_SCRIPT,
            "_",
            "/tmp/ro-playbook-; echo pwned.md",
            AGENT_TRIGGER,
        ]
    );
    assert!(!spec
        .args
        .iter()
        .any(|argument| argument.contains("custom prompt")));
    assert!(!AGENT_SCRIPT.contains("repo with space"));
    assert!(AGENT_SCRIPT.contains("/bin/rm -f -- \"$1\""));
    assert!(AGENT_SCRIPT.contains("omp --approval-mode=always-ask @\"$1\" \"$2\""));
    assert_eq!(spec.cwd, repo);
}

#[test]
fn validates_custom_prompt_bounds() {
    assert!(validate_custom_prompt(None).is_ok());
    assert!(validate_custom_prompt(Some("a\0b")).is_err());
    assert!(validate_custom_prompt(Some(&"a".repeat(MAX_PROMPT_CHARS))).is_ok());
    assert!(validate_custom_prompt(Some(&"a".repeat(MAX_PROMPT_CHARS + 1))).is_err());
}

#[test]
fn writes_a_private_structured_brief() {
    let directory = tempfile::TempDir::new().unwrap();
    let repo = directory.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let content = brief_markdown(
        PlaybookId::PrepareCommitMr,
        "repo",
        &repo,
        Some("Do not touch the main branch."),
        None,
    );
    assert!(content.contains("## Objective"));
    assert!(content.contains("separate and explicit authorization"));
    assert!(content.contains("git push"));
    assert!(content.contains("secret"));
    assert!(content.contains("Do not touch the main branch."));
    assert!(!content.contains("token="));

    let workspace_brief = brief_markdown(
        PlaybookId::AlignWorkspace,
        "Projects",
        directory.path(),
        None,
        Some("- Repositories: 2\n- Legacy master (1): legacy-app"),
    );
    assert!(workspace_brief.contains("- Workspace root: Projects"));
    assert!(workspace_brief.contains("## Workspace summary"));
    assert!(workspace_brief.contains("Legacy master (1): legacy-app"));

    let path = write_brief_in(directory.path(), &content).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    }
    let written = fs::read_to_string(&path).unwrap();
    assert_eq!(written, content);
    fs::remove_file(path).unwrap();
}

#[test]
fn removes_the_brief_when_launch_never_happens() {
    let directory = tempfile::TempDir::new().unwrap();
    let path = directory.path().join("ro-playbook-test.md");
    fs::write(&path, "brief").unwrap();
    {
        let _guard = BriefGuard::new(path.clone());
    }
    assert!(!path.exists());
}

#[tokio::test]
async fn recovery_removes_only_the_indeterminate_brief() {
    let directory = tempfile::TempDir::new().unwrap();
    let interrupted = directory.path().join("ro-playbook-interrupted.md");
    let other = directory.path().join("ro-playbook-other.md");
    fs::write(&interrupted, "brief").unwrap();
    fs::write(&other, "other").unwrap();
    schedule_brief_cleanup_after(interrupted.clone(), Duration::from_millis(20));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!interrupted.exists());
    assert!(other.exists());
}

#[test]
fn resolves_tern_from_absolute_path_then_home() {
    let temp = tempfile::TempDir::new().unwrap();
    let home = temp.path().join("home");
    let path_dir = temp.path().join("path-dir");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    fs::create_dir_all(&path_dir).unwrap();
    let home_tern = home.join(".local/bin/tern");
    fs::write(&home_tern, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&home_tern, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let relative = OsStr::new(".");
    let fallback = resolve_tern_from(Some(relative), Some(&home)).unwrap();
    assert_eq!(fallback, home_tern);

    let tern = path_dir.join("tern");
    fs::write(&tern, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tern, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let from_path = resolve_tern_from(Some(path_dir.as_os_str()), Some(&home)).unwrap();
    assert_eq!(from_path, tern);
}

#[test]
fn formats_workspace_playbook_context_with_escaping_and_caps() {
    use crate::contracts::{BranchHygieneSummary, RepositoryHygiene};

    let root = PathBuf::from("/tmp/ws");
    let repos = vec![
        RepositorySummary {
            id: "aaa".to_string(),
            name: "legacy-app".to_string(),
            path: "/tmp/ws/archive/legacy-app".to_string(),
            branch: "master".to_string(),
            is_agent_branch: false,
            is_worktree: false,
            worktrees: Vec::new(),
            upstream: Some("origin/master".to_string()),
            ahead: 0,
            behind: 3,
            staged: 0,
            unstaged: 1,
            untracked: 0,
            conflicts: 0,
            additions: 2,
            deletions: 1,
            last_fetch: None,
            error: None,
            activity: None,
            local_modification_estimate: None,
            warnings: Vec::new(),
            hygiene: RepositoryHygiene {
                uses_legacy_master: true,
                behind_upstream: true,
                has_detached_head: false,
                can_fast_forward: true,
                has_agents_doc: false,
            },
            branches: BranchHygieneSummary {
                local_count: 3,
                merged_count: 1,
                gone_count: 1,
            },
            submodule_count: 0,
            submodules: SubmoduleHygieneSummary::default(),
            stash_count: 0,
            worktree_overlaps: Vec::new(),
        },
        RepositorySummary {
            id: "bbb".to_string(),
            name: "evil\n# heading".to_string(),
            path: "/tmp/ws/evil\n# heading".to_string(),
            branch: "HEAD".to_string(),
            is_agent_branch: false,
            is_worktree: false,
            worktrees: Vec::new(),
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: 0,
            unstaged: 0,
            untracked: 0,
            conflicts: 1,
            additions: 0,
            deletions: 0,
            last_fetch: None,
            error: None,
            activity: None,
            local_modification_estimate: None,
            warnings: Vec::new(),
            hygiene: RepositoryHygiene {
                uses_legacy_master: false,
                behind_upstream: false,
                has_detached_head: true,
                can_fast_forward: false,
                has_agents_doc: true,
            },
            branches: BranchHygieneSummary::default(),
            submodule_count: 0,
            submodules: SubmoduleHygieneSummary::default(),
            stash_count: 0,
            worktree_overlaps: Vec::new(),
        },
    ];
    let folders = vec![NonGitFolder {
        name: "sandbox".to_string(),
        path: "/tmp/ws/sandbox".to_string(),
    }];
    let agents = ActiveAgents::with_unversioned(
        false,
        Vec::new(),
        vec![UnversionedAgentSession {
            folder_name: "sandbox".to_string(),
            folder_path: "/tmp/ws/sandbox".to_string(),
            harness: HarnessKind::Claude,
            source: AgentSource::Process,
            block_id: None,
            pid: Some(42),
            tab_name: "local".to_string(),
            title: "Claude Code".to_string(),
            state: AgentState::Unknown,
        }],
    );

    assert!(format_workspace_playbook_context(
        PlaybookId::CreateWorktree,
        &root,
        &repos,
        &folders,
        &agents,
    )
    .is_none());

    let align = format_workspace_playbook_context(
        PlaybookId::AlignWorkspace,
        &root,
        &repos,
        &folders,
        &agents,
    )
    .unwrap();
    assert!(align.contains("Repositories: 2"));
    assert!(align.contains("Legacy master (1): archive/legacy\\-app"));
    assert!(align.contains("Behind upstream (1): archive/legacy\\-app \\(\\-3\\)"));
    assert!(align.contains("Unversioned folders with live agents (1): sandbox \\(claude\\)"));
    assert!(align.contains("Stale branches (1): archive/legacy\\-app \\(merged 1, gone 1\\)"));
    assert!(!align.contains("\n# heading"));
    assert!(align.contains("evil\\n\\# heading"));

    let init = format_workspace_playbook_context(
        PlaybookId::InitStandardizedRepo,
        &root,
        &repos,
        &folders,
        &agents,
    )
    .unwrap();
    assert!(init.contains("Tracked Git repositories: 2"));
    assert!(init.contains("Unversioned top-level folders (1): sandbox \\(live agent\\)"));
}
