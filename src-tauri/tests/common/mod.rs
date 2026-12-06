#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

pub struct Fixture {
    pub temp: TempDir,
    pub root: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let temp = TempDir::new().expect("temporary directory");
        let root = std::fs::canonicalize(temp.path()).expect("canonical fixture root");
        Self { temp, root }
    }

    pub fn dir(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::create_dir_all(&path).expect("fixture directory");
        std::fs::canonicalize(path).expect("canonical fixture directory")
    }
}

fn git_command(repo: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(repo)
        .env_clear()
        .env(
            "PATH",
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
        )
        .env("HOME", "/tmp")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

pub fn git_output(repo: &Path, args: &[&str]) -> Output {
    git_command(repo, args).output().expect("run git")
}

pub fn git(repo: &Path, args: &[&str]) -> String {
    let output = git_output(repo, args);
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn git_fails(repo: &Path, args: &[&str]) -> Output {
    let output = git_output(repo, args);
    assert!(
        !output.status.success(),
        "git {:?} unexpectedly succeeded",
        args
    );
    output
}

pub fn metadata_for(fixture: &Fixture, repo: &Path) -> repo_observatory::metadata::GitMetadata {
    repo_observatory::metadata::validate_repository_metadata(repo, &fixture.root)
        .expect("validated repository metadata")
}

pub fn init_repo(root: &Path, name: &str) -> PathBuf {
    let repo = root.join(name);
    std::fs::create_dir_all(&repo).expect("repository directory");
    let repo = std::fs::canonicalize(repo).expect("canonical repository");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "commit.gpgSign", "false"]);
    repo
}

pub fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("parent directory");
    }
    std::fs::write(path, content).expect("write fixture file");
}

pub fn commit(repo: &Path, message: &str) -> String {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", message]);
    git(repo, &["rev-parse", "HEAD"]).trim().to_string()
}

pub fn path_string(path: &Path) -> String {
    path.to_str().expect("UTF-8 fixture path").to_string()
}

#[cfg(unix)]
pub fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = std::fs::metadata(path)
        .expect("script metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("script mode");
}

#[cfg(unix)]
pub fn script(path: &Path, marker: &Path) {
    write(path, &format!("#!/bin/sh\ntouch '{}'\n", marker.display()));
    make_executable(path);
}
