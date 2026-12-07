#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::harness::HarnessKind;

const MAX_PIDS: usize = 8_192;
const MAX_PROCARGS_BYTES: usize = 256 * 1024;
const MAX_ARGV_HEAD: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedLocalAgent {
    pub pid: u32,
    pub harness: HarnessKind,
    pub cwd: PathBuf,
}

/// Scans running local processes (macOS `libproc` + bounded `KERN_PROCARGS2` head only) and
/// returns recognized coding agent processes whose canonical working directory stays strictly
/// inside `root`. Never invokes a shell, never reads session or transcript files, and never
/// inspects process environment variables.
pub fn scan_local_agents(root: &Path) -> Vec<DetectedLocalAgent> {
    let Ok(canonical_root) = crate::platform::canonicalize_path(root) else {
        return Vec::new();
    };
    scan_local_agents_platform(&canonical_root)
}

#[cfg(not(target_os = "macos"))]
fn scan_local_agents_platform(_canonical_root: &Path) -> Vec<DetectedLocalAgent> {
    Vec::new()
}

#[cfg(target_os = "macos")]
fn scan_local_agents_platform(canonical_root: &Path) -> Vec<DetectedLocalAgent> {
    let self_pid = std::process::id() as i32;
    let pids = list_pids();
    let mut detected = Vec::new();

    for pid in pids {
        if pid <= 1 || pid == self_pid {
            continue;
        }
        let Some(exec_path) = process_exec_path(pid) else {
            continue;
        };

        if let Some(harness) = classify_executable(&exec_path) {
            let Some(cwd) = process_cwd(pid) else {
                continue;
            };
            if let Some(canonical_cwd) = confined_canonical_cwd(&cwd, canonical_root) {
                detected.push(DetectedLocalAgent {
                    pid: pid as u32,
                    harness,
                    cwd: canonical_cwd,
                });
            }
            continue;
        }

        let Some(runtime_name) = script_runtime_name(&exec_path) else {
            continue;
        };
        // Fast filter: only read the process argv head when this runtime's cwd actually sits
        // inside the active workspace root.
        let Some(cwd) = process_cwd(pid) else {
            continue;
        };
        let Some(canonical_cwd) = confined_canonical_cwd(&cwd, canonical_root) else {
            continue;
        };
        let Some(argv_head) = process_argv_head(pid) else {
            continue;
        };
        let argv_refs: Vec<&str> = argv_head.iter().map(String::as_str).collect();
        if let Some(harness) = classify_runtime_argv(&runtime_name, &argv_refs) {
            detected.push(DetectedLocalAgent {
                pid: pid as u32,
                harness,
                cwd: canonical_cwd,
            });
        }
    }

    detected.sort_by(|left, right| {
        left.cwd
            .cmp(&right.cwd)
            .then_with(|| left.harness.cmp(&right.harness))
            .then_with(|| left.pid.cmp(&right.pid))
    });
    detected
}

fn confined_canonical_cwd(cwd: &Path, canonical_root: &Path) -> Option<PathBuf> {
    if !cwd.is_absolute() {
        return None;
    }
    let canonical = crate::platform::canonicalize_path(cwd).ok()?;
    if crate::platform::path_is_within(canonical_root, &canonical) {
        Some(canonical)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn list_pids() -> Vec<i32> {
    // On macOS, `proc_listallpids(NULL, 0)` returns the estimated PID count (not bytes).
    let estimated_count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if estimated_count <= 0 {
        return Vec::new();
    }
    let pid_size = std::mem::size_of::<i32>();
    let capacity = ((estimated_count as usize).saturating_add(128)).min(MAX_PIDS);
    let mut pids = vec![0_i32; capacity];
    let buffer_bytes = (pids.len() * pid_size).min(i32::MAX as usize) as libc::c_int;
    let count =
        unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<libc::c_void>(), buffer_bytes) };
    if count <= 0 {
        return Vec::new();
    }
    let count = (count as usize).min(pids.len());
    pids.truncate(count);
    pids
}

#[cfg(target_os = "macos")]
fn process_exec_path(pid: i32) -> Option<String> {
    let mut buffer = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let written = unsafe {
        libc::proc_pidpath(
            pid,
            buffer.as_mut_ptr().cast::<libc::c_void>(),
            buffer.len() as u32,
        )
    };
    if written <= 0 {
        return None;
    }
    let len = (written as usize).min(buffer.len());
    let slice = &buffer[..len];
    let nul_trimmed = slice
        .iter()
        .position(|byte| *byte == 0)
        .map_or(slice, |index| &slice[..index]);
    std::str::from_utf8(nul_trimmed)
        .ok()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

#[cfg(target_os = "macos")]
fn process_cwd(pid: i32) -> Option<PathBuf> {
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let expected = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast::<libc::c_void>(),
            expected,
        )
    };
    if written <= 0 {
        return None;
    }
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(
            info.pvi_cdir.vip_path.as_ptr().cast::<u8>(),
            std::mem::size_of_val(&info.pvi_cdir.vip_path),
        )
    };
    let nul_pos = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    if nul_pos == 0 {
        return None;
    }
    let text = std::str::from_utf8(&bytes[..nul_pos]).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(PathBuf::from(text))
}

#[cfg(target_os = "macos")]
fn process_argv_head(pid: i32) -> Option<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size < 4 || size > MAX_PROCARGS_BYTES {
        return None;
    }
    let mut buffer = vec![0_u8; size];
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buffer.as_mut_ptr().cast::<libc::c_void>(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size < 4 {
        return None;
    }
    buffer.truncate(size);
    let head = parse_procargs2_argv_head(&buffer, MAX_ARGV_HEAD);
    // Explicitly wipe the temporary procargs buffer so no process environment bytes linger.
    buffer.fill(0);
    Some(head)
}

/// Parses strictly the first `max_args` entries of `argv` from a macOS `KERN_PROCARGS2` buffer,
/// stopping immediately after `max_args` (or `argc`) so process environment variables are never
/// read or returned.
pub(crate) fn parse_procargs2_argv_head(bytes: &[u8], max_args: usize) -> Vec<String> {
    if bytes.len() < 4 || max_args == 0 {
        return Vec::new();
    }
    let argc = i32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if argc <= 0 || argc > 4_096 {
        return Vec::new();
    }
    let limit = (argc as usize).min(max_args);

    let mut cursor = 4_usize;
    // Skip the null-terminated exec_path.
    while cursor < bytes.len() && bytes[cursor] != 0 {
        cursor += 1;
    }
    // Skip one or more NUL padding bytes between exec_path and argv[0].
    while cursor < bytes.len() && bytes[cursor] == 0 {
        cursor += 1;
    }

    let mut argv = Vec::with_capacity(limit);
    while cursor < bytes.len() && argv.len() < limit {
        let start = cursor;
        while cursor < bytes.len() && bytes[cursor] != 0 {
            cursor += 1;
        }
        if let Ok(value) = std::str::from_utf8(&bytes[start..cursor]) {
            argv.push(value.to_string());
        } else {
            argv.push(String::new());
        }
        // Advance past the terminating NUL.
        if cursor < bytes.len() {
            cursor += 1;
        }
    }
    argv
}

/// Classifies a direct executable path as a known local coding agent CLI.
/// macOS `.app` GUI bundles (e.g. Claude Desktop) are intentionally ignored.
pub(crate) fn classify_executable(exec_path: &str) -> Option<HarnessKind> {
    let trimmed = exec_path.trim();
    if trimmed.is_empty() || trimmed.contains(".app/Contents/MacOS/") {
        return None;
    }
    let base = Path::new(trimmed).file_name().and_then(OsStr::to_str)?;
    classify_agent_token(base)
}

fn script_runtime_name(exec_path: &str) -> Option<String> {
    let base = Path::new(exec_path.trim())
        .file_name()
        .and_then(OsStr::to_str)?;
    let lower = base.to_ascii_lowercase();
    let is_runtime = matches!(lower.as_str(), "node" | "bun" | "deno" | "python" | "python3")
        || lower
            .strip_prefix("python3.")
            .is_some_and(|suffix| !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()));
    is_runtime.then_some(lower)
}

/// Classifies a script-runtime invocation (`node`, `bun`, `deno`, `python*`) from its `argv` head
/// (`argv[0..=2]`) without inspecting arbitrary flags or prompts.
pub(crate) fn classify_runtime_argv(runtime_name: &str, argv: &[&str]) -> Option<HarnessKind> {
    if argv.len() < 2 {
        return None;
    }
    if runtime_name.starts_with("python") && argv[1] == "-m" {
        let module = argv.get(2).copied()?;
        return classify_python_module(module);
    }
    classify_script_target(argv[1])
}

fn classify_python_module(module: &str) -> Option<HarnessKind> {
    let trimmed = module.trim();
    let root_module = trimmed.split('.').next().unwrap_or("");
    if root_module.eq_ignore_ascii_case("aider") {
        Some(HarnessKind::Aider)
    } else {
        None
    }
}

fn classify_script_target(arg: &str) -> Option<HarnessKind> {
    let trimmed = arg.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    let path = Path::new(trimmed);
    if let Some(base) = path.file_name().and_then(OsStr::to_str) {
        if let Some(kind) = classify_agent_token(base) {
            return Some(kind);
        }
    }
    // Check well-known JS package paths when the entrypoint filename is generic (e.g. `cli.js`,
    // `index.js`, `main.mjs`) such as `@anthropic-ai/claude-code/cli.js` or `@openai/codex/bin/codex.js`.
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("/@anthropic-ai/claude-code/") || lower.ends_with("/claude-code/cli.js") {
        return Some(HarnessKind::Claude);
    }
    if lower.contains("/@openai/codex/") || lower.ends_with("/codex/bin/codex.js") {
        return Some(HarnessKind::Codex);
    }
    if lower.contains("/opencode-ai/") || lower.contains("/opencode/bin/") {
        return Some(HarnessKind::OpenCode);
    }
    if lower.contains("/oh-my-pi/") || lower.contains("/@oh-my-pi/") {
        return Some(HarnessKind::OmpTern);
    }
    None
}

fn classify_agent_token(token: &str) -> Option<HarnessKind> {
    let stem = strip_script_extension(token);
    if stem.eq_ignore_ascii_case("claude") || stem.eq_ignore_ascii_case("claude-code") {
        Some(HarnessKind::Claude)
    } else if stem.eq_ignore_ascii_case("codex") {
        Some(HarnessKind::Codex)
    } else if stem.eq_ignore_ascii_case("opencode") {
        Some(HarnessKind::OpenCode)
    } else if stem.eq_ignore_ascii_case("aider") {
        Some(HarnessKind::Aider)
    } else if stem.eq_ignore_ascii_case("omp") {
        Some(HarnessKind::OmpTern)
    } else {
        None
    }
}

fn strip_script_extension(name: &str) -> &str {
    for ext in [".exe", ".mjs", ".cjs", ".js", ".ts", ".py"] {
        if name.len() > ext.len()
            && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
        {
            return &name[..name.len() - ext.len()];
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_direct_cli_executables_and_ignores_gui_bundles() {
        assert_eq!(
            classify_executable("/opt/homebrew/bin/claude"),
            Some(HarnessKind::Claude)
        );
        assert_eq!(
            classify_executable("/usr/local/bin/codex"),
            Some(HarnessKind::Codex)
        );
        assert_eq!(
            classify_executable("/opt/homebrew/bin/opencode"),
            Some(HarnessKind::OpenCode)
        );
        assert_eq!(
            classify_executable("/Users/example/.local/bin/aider"),
            Some(HarnessKind::Aider)
        );
        assert_eq!(
            classify_executable("/Users/example/.local/bin/omp"),
            Some(HarnessKind::OmpTern)
        );
        assert_eq!(
            classify_executable("/Applications/Claude.app/Contents/MacOS/Claude"),
            None
        );
        assert_eq!(classify_executable("/usr/bin/company"), None);
        assert_eq!(classify_executable("/bin/zsh"), None);
    }

    #[test]
    fn classifies_runtime_wrapped_agents_without_false_positives() {
        assert_eq!(
            classify_runtime_argv(
                "node",
                &[
                    "node",
                    "/opt/homebrew/lib/node_modules/@anthropic-ai/claude-code/cli.js"
                ]
            ),
            Some(HarnessKind::Claude)
        );
        assert_eq!(
            classify_runtime_argv("node", &["node", "/opt/homebrew/bin/codex"]),
            Some(HarnessKind::Codex)
        );
        assert_eq!(
            classify_runtime_argv("bun", &["bun", "/usr/local/lib/opencode-ai/index.js"]),
            Some(HarnessKind::OpenCode)
        );
        assert_eq!(
            classify_runtime_argv("python3.12", &["python3", "-m", "aider.main"]),
            Some(HarnessKind::Aider)
        );
        assert_eq!(
            classify_runtime_argv("python3", &["python3", "/opt/venv/bin/aider"]),
            Some(HarnessKind::Aider)
        );
        assert_eq!(
            classify_runtime_argv("bun", &["bun", "/Users/example/.local/bin/omp"]),
            Some(HarnessKind::OmpTern)
        );
        assert_eq!(
            classify_runtime_argv("node", &["node", "scripts/dev.js", "--claude"]),
            None
        );
        assert_eq!(
            classify_runtime_argv("node", &["node", "-e", "console.log('claude')"]),
            None
        );
        assert_eq!(
            classify_runtime_argv("python3", &["python3", "-m", "http.server"]),
            None
        );
    }

    #[test]
    fn parses_procargs2_argv_head_and_stops_before_env() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&3_i32.to_ne_bytes());
        bytes.extend_from_slice(b"/opt/homebrew/bin/node\0\0\0");
        bytes.extend_from_slice(b"node\0");
        bytes.extend_from_slice(b"/opt/homebrew/bin/claude\0");
        bytes.extend_from_slice(b"--model\0");
        bytes.extend_from_slice(b"SECRET_KEY=never_read\0");

        assert_eq!(
            parse_procargs2_argv_head(&bytes, 2),
            vec!["node", "/opt/homebrew/bin/claude"]
        );
        assert_eq!(
            parse_procargs2_argv_head(&bytes, 3),
            vec!["node", "/opt/homebrew/bin/claude", "--model"]
        );
        // Never reads envp even when max_args exceeds argc.
        assert_eq!(
            parse_procargs2_argv_head(&bytes, 10),
            vec!["node", "/opt/homebrew/bin/claude", "--model"]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_libproc_reads_self_pid_exec_cwd_and_argv_head() {
        let self_pid = std::process::id() as i32;
        let pids = list_pids();
        assert!(
            pids.contains(&self_pid),
            "expected list_pids() to contain current process PID {self_pid}"
        );
        let exec_path = process_exec_path(self_pid).expect("process_exec_path for self");
        assert!(!exec_path.is_empty());
        let cwd = process_cwd(self_pid).expect("process_cwd for self");
        let expected_cwd =
            crate::platform::canonicalize_path(std::env::current_dir().unwrap()).unwrap();
        assert_eq!(
            crate::platform::canonicalize_path(cwd).unwrap(),
            expected_cwd
        );
        let argv = process_argv_head(self_pid).expect("process_argv_head for self");
        assert!(!argv.is_empty());
    }
}
