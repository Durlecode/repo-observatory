use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;

/// A binary invocation with an explicit environment. It is executed directly, never through a
/// shell, with a total lifetime and per-stream size bounds.
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
    pub max_stdout: usize,
    pub max_stderr: usize,
}

/// Minimal macOS environment for external tools and the shells they start. Only non-secret
/// identity and path variables are forwarded, plus stable system defaults when they are absent.
pub fn base_environment() -> Vec<(String, String)> {
    const ALLOWED: [&str; 5] = ["HOME", "USER", "LOGNAME", "TMPDIR", "PATH"];
    let mut environment: Vec<(String, String)> = ALLOWED
        .iter()
        .filter_map(|key| {
            let value = std::env::var(key).ok()?;
            let value = if *key == "PATH" {
                let absolute: Vec<PathBuf> = std::env::split_paths(&value)
                    .filter(|entry| entry.is_absolute())
                    .collect();
                if absolute.is_empty() {
                    return None;
                }
                std::env::join_paths(absolute)
                    .ok()?
                    .to_string_lossy()
                    .into_owned()
            } else {
                value
            };
            (!value.is_empty()).then(|| ((*key).to_string(), value))
        })
        .collect();
    if !environment.iter().any(|(key, _)| key == "PATH") {
        environment.push((
            "PATH".to_string(),
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".to_string(),
        ));
    }
    if !environment.iter().any(|(key, _)| key == "TMPDIR") {
        environment.push(("TMPDIR".to_string(), "/tmp".to_string()));
    }
    environment
}

impl CommandSpec {
    pub fn new(program: impl Into<String>, cwd: PathBuf) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd,
            env: Vec::new(),
            timeout: Duration::from_secs(5),
            max_stdout: 2 * 1024 * 1024,
            max_stderr: 32 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
    pub timed_out: bool,
    pub overflow: bool,
}

#[derive(Default)]
struct Captured {
    bytes: Vec<u8>,
    overflow: bool,
}

/// Runs a command while retaining at most the configured number of bytes per stream. On a cap or
/// deadline the child is killed and waited for, so no process or pipe is left behind.
pub async fn run_command(spec: CommandSpec) -> io::Result<CommandOutput> {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, value) in &spec.env {
        command.env(key, value);
    }

    let mut child = command.spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("command stdout was not captured"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("command stderr was not captured"))?;

    let stdout_state = Arc::new(Mutex::new(Captured::default()));
    let stderr_state = Arc::new(Mutex::new(Captured::default()));
    let (cap_tx, mut cap_rx) = mpsc::channel::<()>(1);
    // Holding one sender keeps the channel open: recv() must stay pending unless a stream really
    // crossed its cap.
    let _hold = cap_tx.clone();

    let mut readers = JoinSet::new();
    readers.spawn(read_capped(
        stdout,
        spec.max_stdout,
        Arc::clone(&stdout_state),
        cap_tx.clone(),
    ));
    readers.spawn(read_capped(
        stderr,
        spec.max_stderr,
        Arc::clone(&stderr_state),
        cap_tx,
    ));

    let mut timed_out = false;
    let status = tokio::select! {
        result = child.wait() => result?,
        _ = tokio::time::sleep(spec.timeout) => {
            timed_out = true;
            let _ = child.start_kill();
            child.wait().await?
        }
        _ = cap_rx.recv() => {
            let _ = child.start_kill();
            child.wait().await?
        }
    };

    let collect = async {
        while let Some(result) = readers.join_next().await {
            result
                .map_err(|error| io::Error::other(error.to_string()))?
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        Ok::<(), io::Error>(())
    };
    let mut incomplete = false;
    match timeout(Duration::from_secs(1), collect).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) | Err(_) => {
            // A reader failed or a descendant inherited a pipe. The captured bytes are partial,
            // so report the output as unusable instead of letting code 0 look complete.
            incomplete = true;
            readers.abort_all();
        }
    }

    let (stdout_bytes, stdout_overflow) = take_captured(&stdout_state);
    let (stderr_bytes, stderr_overflow) = take_captured(&stderr_state);

    Ok(CommandOutput {
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        code: status.code(),
        timed_out,
        overflow: stdout_overflow || stderr_overflow || incomplete,
    })
}

fn take_captured(state: &Arc<Mutex<Captured>>) -> (Vec<u8>, bool) {
    let mut value = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    (std::mem::take(&mut value.bytes), value.overflow)
}

async fn read_capped<R>(
    mut reader: R,
    cap: usize,
    state: Arc<Mutex<Captured>>,
    cap_hit: mpsc::Sender<()>,
) -> io::Result<()>
where
    R: AsyncRead + Unpin,
{
    let mut chunk = [0_u8; 8192];
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }

        let overflow = {
            let mut captured = state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let remaining = cap.saturating_sub(captured.bytes.len());
            if remaining == 0 {
                captured.overflow = true;
                true
            } else if read > remaining {
                captured.bytes.extend_from_slice(&chunk[..remaining]);
                captured.overflow = true;
                true
            } else {
                captured.bytes.extend_from_slice(&chunk[..read]);
                false
            }
        };
        if overflow {
            let _ = cap_hit.try_send(());
            return Ok(());
        }
    }
}
