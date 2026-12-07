mod common;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use repo_observatory::local_modification::{estimate_local_modification, is_safe_relative_path};
use repo_observatory::process::{run_command, CommandSpec};

use common::{write, Fixture};

#[test]
fn estimate_uses_metadata_only_and_reports_partial_paths() {
    let fixture = Fixture::new();
    let repo = fixture.root.clone();
    let file = repo.join("file.txt");
    write(&file, "content\n");
    let two_hours = UNIX_EPOCH + Duration::from_secs(7_200);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(two_hours)
        .unwrap();

    let estimate = estimate_local_modification(&repo, &["file.txt".to_string()]);
    let value = estimate.estimate.expect("estimate");
    assert!(value.at.starts_with("1970-01-01T02:"));
    assert!(!value.partial);
    assert!(estimate.warnings.is_empty());

    let missing = estimate_local_modification(&repo, &["missing.txt".to_string()]);
    assert!(missing.estimate.is_none());
    assert!(missing.warnings.is_empty());

    let directory = estimate_local_modification(&repo, &[".".to_string()]);
    assert!(directory.estimate.is_none());
    assert_eq!(directory.warnings.len(), 1);

    let outside = fixture.root.join("outside.txt");
    write(&outside, "outside\n");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, repo.join("link.txt")).unwrap();
        let linked = estimate_local_modification(&repo, &["link.txt".to_string()]);
        assert!(linked.estimate.is_none());
        assert!(linked
            .warnings
            .iter()
            .any(|warning| warning.contains("skipped")));
    }

    let future = repo.join("future.txt");
    write(&future, "future\n");
    let future_time = SystemTime::now() + Duration::from_secs(3_600);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&future)
        .unwrap()
        .set_modified(future_time)
        .unwrap();
    let ignored = estimate_local_modification(&repo, &["future.txt".to_string()]);
    assert!(ignored.estimate.is_none());
    assert!(ignored
        .warnings
        .iter()
        .any(|warning| warning.contains("future-dated")));

    let many = vec!["file.txt".to_string(); 1_001];
    let bounded = estimate_local_modification(&repo, &many);
    let bounded_estimate = bounded.estimate.expect("bounded estimate");
    assert!(bounded_estimate.partial);
    assert!(bounded
        .warnings
        .iter()
        .any(|warning| warning.contains("first 1000")));
}

#[test]
fn relative_path_policy_blocks_metadata_and_escapes() {
    assert!(is_safe_relative_path("src/file.ts"));
    assert!(is_safe_relative_path("src/é space.ts"));
    for invalid in [
        "",
        "/etc/passwd",
        "../x",
        "a/../b",
        "a//b",
        ".git/config",
        "C:file",
    ] {
        assert!(
            !is_safe_relative_path(invalid),
            "{invalid:?} should be rejected"
        );
    }
    assert!(!is_safe_relative_path("bad\0name"));
}

#[tokio::test]
async fn process_runner_caps_output_and_time() {
    let fixture = Fixture::new();
    #[cfg(unix)]
    let mut spec = CommandSpec::new("/usr/bin/yes", fixture.root.clone());
    #[cfg(windows)]
    let mut spec = {
        let mut s = CommandSpec::new("cmd.exe", fixture.root.clone());
        s.args = vec![
            "/C".to_string(),
            "for /L %i in (1,0,2) do @echo y".to_string(),
        ];
        s.env = repo_observatory::platform::base_environment();
        s
    };
    spec.timeout = Duration::from_secs(2);
    spec.max_stdout = 1_000;
    spec.max_stderr = 100;
    let started = Instant::now();
    let output = run_command(spec).await.unwrap();
    assert!(output.overflow);
    assert!(output.stdout.len() <= 1_000);
    assert!(started.elapsed() < Duration::from_secs(2));

    #[cfg(unix)]
    let mut sleep = {
        let mut s = CommandSpec::new("/bin/sleep", fixture.root.clone());
        s.args.push("2".to_string());
        s
    };
    #[cfg(windows)]
    let mut sleep = {
        let mut s = CommandSpec::new("powershell.exe", fixture.root.clone());
        s.args = vec![
            "-NoProfile".to_string(),
            "-Command".to_string(),
            "Start-Sleep -Seconds 2".to_string(),
        ];
        s.env = repo_observatory::platform::base_environment();
        s
    };
    sleep.timeout = Duration::from_millis(150);
    let started = Instant::now();
    let output = run_command(sleep).await.unwrap();
    assert!(output.timed_out);
    assert!(output.code.is_none());
    assert!(started.elapsed() < Duration::from_secs(3));

    #[cfg(unix)]
    let mut echo = {
        let mut s = CommandSpec::new("/bin/echo", fixture.root.clone());
        s.args.push("hello".to_string());
        s
    };
    #[cfg(windows)]
    let mut echo = {
        let mut s = CommandSpec::new("cmd.exe", fixture.root.clone());
        s.args = vec!["/C".to_string(), "echo hello".to_string()];
        s.env = repo_observatory::platform::base_environment();
        s
    };
    echo.env
        .push(("FIXTURE_VALUE".to_string(), "present".to_string()));
    let output = run_command(echo).await.unwrap();
    assert_eq!(output.code, Some(0));
    assert_eq!(output.stdout.trim_end(), "hello");
    assert!(!output.overflow);
    assert!(!output.timed_out);
}
