#![cfg_attr(
    not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
    allow(dead_code)
)]

use std::path::{Path, PathBuf};

use crate::harness::HarnessKind;

const MAX_PIDS: usize = 8_192;
#[cfg(target_os = "macos")]
const MAX_PROCARGS_BYTES: usize = 256 * 1024;
const MAX_ARGV_HEAD: usize = 3;
#[cfg(target_os = "windows")]
const MAX_WIN_PATH_CHARS: usize = 4_096;
#[cfg(target_os = "windows")]
const MAX_WIN_CMDLINE_BYTES: usize = 16 * 1024;
#[cfg(target_os = "linux")]
const MAX_LINUX_CMDLINE_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedLocalAgent {
    pub pid: u32,
    pub harness: HarnessKind,
    pub cwd: PathBuf,
}

/// Scans running local processes (macOS `libproc` + bounded `KERN_PROCARGS2` head, Windows
/// Win32/PEB `CurrentDirectory` + bounded `CommandLine` head, or Linux `/proc/<pid>/{exe,cwd,cmdline}`)
/// and returns recognized coding agent processes whose canonical working directory stays strictly
/// inside `root`. Never invokes a shell, never reads session or transcript files, and never
/// inspects process environment variables.
pub fn scan_local_agents(root: &Path) -> Vec<DetectedLocalAgent> {
    scan_local_agents_in(&[root.to_path_buf()])
}

/// Same single PID pass, confined to any of the supplied anchor directories. Anchors are
/// canonicalized up front; a common parent is never substituted for the explicit anchors.
pub fn scan_local_agents_in(anchors: &[PathBuf]) -> Vec<DetectedLocalAgent> {
    let canonical_anchors: Vec<PathBuf> = anchors
        .iter()
        .filter_map(|anchor| crate::platform::canonicalize_path(anchor).ok())
        .collect();
    if canonical_anchors.is_empty() {
        return Vec::new();
    }
    scan_local_agents_platform(&canonical_anchors)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "linux",
    all(target_os = "windows", target_pointer_width = "64")
)))]
fn scan_local_agents_platform(_anchors: &[PathBuf]) -> Vec<DetectedLocalAgent> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn scan_local_agents_platform(anchors: &[PathBuf]) -> Vec<DetectedLocalAgent> {
    let self_pid = std::process::id();
    let pids = list_pids_linux();
    let mut detected = Vec::new();

    for pid in pids {
        if pid <= 1 || pid == self_pid {
            continue;
        }
        let Some(exec_path) = process_exec_path_linux(pid) else {
            continue;
        };

        if let Some(harness) = classify_executable(&exec_path) {
            let Some(cwd) = process_cwd_linux(pid) else {
                continue;
            };
            if let Some(canonical_cwd) = confined_canonical_cwd(&cwd, anchors) {
                detected.push(DetectedLocalAgent {
                    pid,
                    harness,
                    cwd: canonical_cwd,
                });
            }
            continue;
        }

        let Some(runtime_name) = script_runtime_name(&exec_path) else {
            continue;
        };
        // Fast confinement filter: never read `/proc/<pid>/cmdline` for processes outside every
        // anchor.
        let Some(cwd) = process_cwd_linux(pid) else {
            continue;
        };
        let Some(canonical_cwd) = confined_canonical_cwd(&cwd, anchors) else {
            continue;
        };
        let Some(argv_head) = process_argv_head_linux(pid) else {
            continue;
        };
        let argv_refs: Vec<&str> = argv_head.iter().map(String::as_str).collect();
        if let Some(harness) = classify_runtime_argv(&runtime_name, &argv_refs) {
            detected.push(DetectedLocalAgent {
                pid,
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

#[cfg(target_os = "linux")]
fn list_pids_linux() -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        if pids.len() >= MAX_PIDS {
            break;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()) {
            if let Ok(pid) = name.parse::<u32>() {
                pids.push(pid);
            }
        }
    }
    pids
}

#[cfg(target_os = "linux")]
fn process_exec_path_linux(pid: u32) -> Option<String> {
    let target = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let raw = target.to_str()?;
    let cleaned = strip_linux_deleted_suffix(raw).trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

#[cfg(target_os = "linux")]
fn process_cwd_linux(pid: u32) -> Option<PathBuf> {
    let target = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    target.is_absolute().then_some(target)
}

#[cfg(target_os = "linux")]
fn process_argv_head_linux(pid: u32) -> Option<Vec<String>> {
    use std::io::Read;

    let file = std::fs::File::open(format!("/proc/{pid}/cmdline")).ok()?;
    let mut buffer = Vec::new();
    file.take(MAX_LINUX_CMDLINE_BYTES as u64)
        .read_to_end(&mut buffer)
        .ok()?;
    let head = parse_proc_cmdline_head(&buffer, MAX_ARGV_HEAD);
    wipe_bytes(&mut buffer);
    Some(head)
}

#[cfg(target_os = "macos")]
fn scan_local_agents_platform(anchors: &[PathBuf]) -> Vec<DetectedLocalAgent> {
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
            if let Some(canonical_cwd) = confined_canonical_cwd(&cwd, anchors) {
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
        // inside one of the explicit anchors.
        let Some(cwd) = process_cwd(pid) else {
            continue;
        };
        let Some(canonical_cwd) = confined_canonical_cwd(&cwd, anchors) else {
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

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
fn scan_local_agents_platform(anchors: &[PathBuf]) -> Vec<DetectedLocalAgent> {
    let self_pid = std::process::id();
    // Filter candidates from a single Toolhelp32 snapshot before ever calling OpenProcess so
    // unrelated system and background processes are never opened or queried.
    let candidates = list_processes_windows();
    let mut detected = Vec::new();

    for candidate in candidates {
        let pid = candidate.pid;
        if pid <= 4 || pid == self_pid {
            continue;
        }

        if classify_executable(&candidate.exe_name).is_some() {
            // Confirm the full image path only for matching candidates so desktop GUI bundles
            // (such as AnthropicClaude or WindowsApps Claude installs) stay excluded.
            let Some(exec_path) = process_exec_path_windows(pid) else {
                continue;
            };
            let Some(harness) = classify_executable(&exec_path) else {
                continue;
            };
            let Some(peb_info) = read_process_peb_info(pid, anchors, false) else {
                continue;
            };
            detected.push(DetectedLocalAgent {
                pid,
                harness,
                cwd: peb_info.cwd,
            });
            continue;
        }

        let Some(runtime_name) = script_runtime_name(&candidate.exe_name) else {
            continue;
        };
        let Some(peb_info) = read_process_peb_info(pid, anchors, true) else {
            continue;
        };
        let Some(argv_head) = peb_info.argv_head else {
            continue;
        };
        let argv_refs: Vec<&str> = argv_head.iter().map(String::as_str).collect();
        if let Some(harness) = classify_runtime_argv(&runtime_name, &argv_refs) {
            detected.push(DetectedLocalAgent {
                pid,
                harness,
                cwd: peb_info.cwd,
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

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
struct WinProcessHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
impl WinProcessHandle {
    fn open(access: u32, pid: u32) -> Option<Self> {
        let handle = unsafe { windows_sys::Win32::System::Threading::OpenProcess(access, 0, pid) };
        if handle.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn from_snapshot(handle: windows_sys::Win32::Foundation::HANDLE) -> Option<Self> {
        if handle.is_null() || handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(handle))
        }
    }

    fn raw(&self) -> windows_sys::Win32::Foundation::HANDLE {
        self.0
    }
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
impl Drop for WinProcessHandle {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
struct WinProcessCandidate {
    pid: u32,
    exe_name: String,
}

/// Prefix of the 64-bit Windows `RTL_USER_PROCESS_PARAMETERS` up to and including `CommandLine`,
/// intentionally stopping before the `Environment` pointer at offset `0x80` so process environment
/// blocks are never addressed or read.
#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
#[repr(C)]
struct WinProcessParametersPrefix {
    reserved1: [u8; 16],
    console_and_stdio: [usize; 5],
    current_dir_dos_path: windows_sys::Win32::Foundation::UNICODE_STRING,
    current_dir_handle: usize,
    dll_path: windows_sys::Win32::Foundation::UNICODE_STRING,
    image_path_name: windows_sys::Win32::Foundation::UNICODE_STRING,
    command_line: windows_sys::Win32::Foundation::UNICODE_STRING,
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
struct WinProcessPebInfo {
    cwd: PathBuf,
    argv_head: Option<Vec<String>>,
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
fn list_processes_windows() -> Vec<WinProcessCandidate> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let Some(snapshot) = WinProcessHandle::from_snapshot(unsafe {
        CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    }) else {
        return Vec::new();
    };

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    if unsafe { Process32FirstW(snapshot.raw(), &mut entry) } == 0 {
        return Vec::new();
    }

    let mut candidates = Vec::new();
    loop {
        if candidates.len() >= MAX_PIDS {
            break;
        }
        let nul_pos = entry
            .szExeFile
            .iter()
            .position(|ch| *ch == 0)
            .unwrap_or(entry.szExeFile.len());
        let exe_name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
        if !exe_name.is_empty() {
            candidates.push(WinProcessCandidate {
                pid: entry.th32ProcessID,
                exe_name,
            });
        }
        if unsafe { Process32NextW(snapshot.raw(), &mut entry) } == 0 {
            break;
        }
    }
    candidates
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
fn process_exec_path_windows(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::{
        QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = WinProcessHandle::open(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let mut buffer = vec![0_u16; MAX_WIN_PATH_CHARS];
    let mut len = buffer.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle.raw(), 0, buffer.as_mut_ptr(), &mut len) };
    if ok == 0 || len == 0 {
        return None;
    }
    let slice = &buffer[..(len as usize).min(buffer.len())];
    let text = String::from_utf16_lossy(slice);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
fn read_process_peb_info(
    pid: u32,
    anchors: &[PathBuf],
    read_cmdline_head: bool,
) -> Option<WinProcessPebInfo> {
    use std::ffi::c_void;
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
    use windows_sys::Win32::System::Threading::{
        IsWow64Process, PEB, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_VM_READ,
    };

    let handle = WinProcessHandle::open(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, pid)?;

    // Skip 32-bit WoW64 processes because their native PEB layout differs from 64-bit.
    let mut is_wow64 = 0_i32;
    if unsafe { IsWow64Process(handle.raw(), &mut is_wow64) } == 0 || is_wow64 != 0 {
        return None;
    }

    let mut pbi: PROCESS_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let mut return_len = 0_u32;
    let status = unsafe {
        NtQueryInformationProcess(
            handle.raw(),
            ProcessBasicInformation,
            (&mut pbi as *mut PROCESS_BASIC_INFORMATION).cast::<c_void>(),
            std::mem::size_of::<PROCESS_BASIC_INFORMATION>() as u32,
            &mut return_len,
        )
    };
    if status < 0 || pbi.PebBaseAddress.is_null() {
        return None;
    }

    let peb: PEB = read_remote_struct(handle.raw(), pbi.PebBaseAddress.cast::<c_void>())?;
    if peb.ProcessParameters.is_null() {
        return None;
    }

    let params: WinProcessParametersPrefix =
        read_remote_struct(handle.raw(), peb.ProcessParameters.cast::<c_void>())?;

    let cwd_text = read_remote_unicode_string(
        handle.raw(),
        params.current_dir_dos_path,
        MAX_WIN_PATH_CHARS * 2,
    )?;
    let cwd_trimmed = cwd_text.trim();
    if cwd_trimmed.is_empty() {
        return None;
    }
    let raw_cwd = PathBuf::from(cwd_trimmed);
    // Confine CWD before reading remote CommandLine so processes outside every anchor never have
    // their command line inspected.
    let cwd = confined_canonical_cwd(&raw_cwd, anchors)?;

    let argv_head = if read_cmdline_head {
        read_remote_unicode_string(handle.raw(), params.command_line, MAX_WIN_CMDLINE_BYTES).map(
            |mut raw| {
                let parsed = parse_windows_cmdline_head(&raw, MAX_ARGV_HEAD);
                // Wipe raw command-line bytes via volatile stores so trailing arguments never linger.
                unsafe {
                    wipe_bytes(raw.as_bytes_mut());
                }
                parsed
            },
        )
    } else {
        None
    };

    Some(WinProcessPebInfo { cwd, argv_head })
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
fn read_remote_struct<T>(
    handle: windows_sys::Win32::Foundation::HANDLE,
    remote_addr: *const std::ffi::c_void,
) -> Option<T> {
    let mut value: T = unsafe { std::mem::zeroed() };
    let expected = std::mem::size_of::<T>();
    let mut bytes_read = 0_usize;
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            handle,
            remote_addr,
            (&mut value as *mut T).cast::<std::ffi::c_void>(),
            expected,
            &mut bytes_read,
        )
    };
    if ok == 0 || bytes_read < expected {
        return None;
    }
    Some(value)
}

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
fn read_remote_unicode_string(
    handle: windows_sys::Win32::Foundation::HANDLE,
    unicode: windows_sys::Win32::Foundation::UNICODE_STRING,
    max_bytes: usize,
) -> Option<String> {
    if unicode.Length == 0 || unicode.Buffer.is_null() {
        return None;
    }
    let capped_bytes = ((unicode.Length as usize).min(max_bytes)) & !1;
    if capped_bytes == 0 {
        return None;
    }
    let mut wide = vec![0_u16; capped_bytes / 2];
    let mut bytes_read = 0_usize;
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            handle,
            unicode.Buffer.cast::<std::ffi::c_void>(),
            wide.as_mut_ptr().cast::<std::ffi::c_void>(),
            capped_bytes,
            &mut bytes_read,
        )
    };
    if ok == 0 || bytes_read < 2 {
        wipe_u16(&mut wide);
        return None;
    }
    let valid_u16 = (bytes_read / 2).min(wide.len());
    let slice = &wide[..valid_u16];
    let nul_pos = slice.iter().position(|ch| *ch == 0).unwrap_or(slice.len());
    let decoded = String::from_utf16_lossy(&slice[..nul_pos]);
    wipe_u16(&mut wide);
    Some(decoded)
}

fn confined_canonical_cwd(cwd: &Path, anchors: &[PathBuf]) -> Option<PathBuf> {
    if !cwd.is_absolute() {
        return None;
    }
    let canonical = crate::platform::canonicalize_path(cwd).ok()?;
    anchors
        .iter()
        .any(|anchor| crate::platform::path_is_within(anchor, &canonical))
        .then_some(canonical)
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
    // Explicitly wipe the temporary procargs buffer via volatile stores so no process environment bytes linger.
    wipe_bytes(&mut buffer);
    Some(head)
}

/// Parses strictly the first `max_args` entries of `argv` from a macOS `KERN_PROCARGS2` buffer,
/// stopping immediately after `max_args` (or `argc`) so process environment variables are never
/// read or returned.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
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

/// Parses strictly the first `max_args` tokens of a Windows process `CommandLine` using standard
/// Win32 quoting rules (`argv[0]` toggles quotes directly; subsequent tokens honor backslash
/// escapes before quotes) so trailing prompt arguments are never parsed or returned.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn parse_windows_cmdline_head(cmdline: &str, max_args: usize) -> Vec<String> {
    if max_args == 0 {
        return Vec::new();
    }
    let bytes = cmdline.as_bytes();
    let mut cursor = 0_usize;
    let mut args = Vec::with_capacity(max_args);

    while cursor < bytes.len() && args.len() < max_args {
        while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        if cursor >= bytes.len() {
            break;
        }

        let is_program_name = args.is_empty();
        let mut token = String::new();
        let mut in_quotes = false;

        if is_program_name {
            while cursor < bytes.len() {
                let ch = cmdline[cursor..].chars().next().unwrap();
                if ch == '"' {
                    in_quotes = !in_quotes;
                    cursor += ch.len_utf8();
                } else if !in_quotes && matches!(ch, ' ' | '\t') {
                    break;
                } else {
                    token.push(ch);
                    cursor += ch.len_utf8();
                }
            }
        } else {
            while cursor < bytes.len() {
                let ch = cmdline[cursor..].chars().next().unwrap();
                if ch == '\\' {
                    let mut slashes = 0_usize;
                    while cursor < bytes.len() && bytes[cursor] == b'\\' {
                        slashes += 1;
                        cursor += 1;
                    }
                    if cursor < bytes.len() && bytes[cursor] == b'"' {
                        for _ in 0..(slashes / 2) {
                            token.push('\\');
                        }
                        if slashes % 2 == 1 {
                            token.push('"');
                        } else {
                            in_quotes = !in_quotes;
                        }
                        cursor += 1;
                    } else {
                        for _ in 0..slashes {
                            token.push('\\');
                        }
                    }
                } else if ch == '"' {
                    cursor += 1;
                    if in_quotes && cursor < bytes.len() && bytes[cursor] == b'"' {
                        token.push('"');
                        cursor += 1;
                    } else {
                        in_quotes = !in_quotes;
                    }
                } else if !in_quotes && matches!(ch, ' ' | '\t') {
                    break;
                } else {
                    token.push(ch);
                    cursor += ch.len_utf8();
                }
            }
        }

        args.push(token);
    }

    args
}

fn path_basename(raw: &str) -> Option<&str> {
    let trimmed = raw.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|segment| !segment.is_empty())
}

/// Classifies a direct executable path as a known local coding agent CLI.
/// Desktop GUI bundles (e.g. macOS `.app` or Windows Claude Desktop installs) are intentionally
/// ignored.
pub(crate) fn classify_executable(exec_path: &str) -> Option<HarnessKind> {
    let trimmed = exec_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace('\\', "/").to_ascii_lowercase();
    if normalized.contains(".app/contents/macos/")
        || normalized.contains("/anthropicclaude/")
        || normalized.contains("/windowsapps/claude_")
    {
        return None;
    }
    let base = path_basename(trimmed)?;
    classify_agent_token(base)
}

fn script_runtime_name(exec_path: &str) -> Option<String> {
    let base = path_basename(exec_path)?;
    let lower = strip_executable_extension(base).to_ascii_lowercase();
    let is_runtime = matches!(lower.as_str(), "node" | "bun" | "deno" | "python" | "python3")
        || lower
            .strip_prefix("python3.")
            .is_some_and(|suffix| !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()));
    is_runtime.then_some(lower)
}

fn strip_executable_extension(name: &str) -> &str {
    let bytes = name.as_bytes();
    for ext in [".exe", ".cmd", ".bat"] {
        let ext_bytes = ext.as_bytes();
        if bytes.len() > ext_bytes.len()
            && bytes[bytes.len() - ext_bytes.len()..].eq_ignore_ascii_case(ext_bytes)
        {
            return &name[..name.len() - ext_bytes.len()];
        }
    }
    name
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
    if let Some(base) = path_basename(trimmed) {
        if let Some(kind) = classify_agent_token(base) {
            return Some(kind);
        }
    }
    // Check well-known JS package paths when the entrypoint filename is generic (e.g. `cli.js`,
    // `index.js`, `main.mjs`) such as `@anthropic-ai/claude-code/cli.js` or `@openai/codex/bin/codex.js`.
    let lower = trimmed.replace('\\', "/").to_ascii_lowercase();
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
    let bytes = name.as_bytes();
    for ext in [".exe", ".cmd", ".bat", ".ps1", ".mjs", ".cjs", ".js", ".ts", ".py"] {
        let ext_bytes = ext.as_bytes();
        if bytes.len() > ext_bytes.len()
            && bytes[bytes.len() - ext_bytes.len()..].eq_ignore_ascii_case(ext_bytes)
        {
            return &name[..name.len() - ext_bytes.len()];
        }
    }
    name
}

/// Strips the kernel-appended `" (deleted)"` suffix from Linux `/proc/<pid>/exe` readlink paths
/// when an executable was replaced on disk while still running.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn strip_linux_deleted_suffix(path: &str) -> &str {
    path.strip_suffix(" (deleted)").unwrap_or(path)
}

/// Parses strictly the first `max_args` NUL-delimited tokens from Linux `/proc/<pid>/cmdline`
/// without reading trailing prompt arguments.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_proc_cmdline_head(bytes: &[u8], max_args: usize) -> Vec<String> {
    if bytes.is_empty() || max_args == 0 {
        return Vec::new();
    }
    let mut args = Vec::with_capacity(max_args);
    let mut cursor = 0_usize;
    while cursor < bytes.len() && args.len() < max_args {
        let start = cursor;
        while cursor < bytes.len() && bytes[cursor] != 0 {
            cursor += 1;
        }
        if cursor == start && cursor == bytes.len() {
            break;
        }
        let token = String::from_utf8_lossy(&bytes[start..cursor]).into_owned();
        if cursor < bytes.len() {
            cursor += 1;
        }
        if token.is_empty() && cursor >= bytes.len() {
            break;
        }
        args.push(token);
    }
    args
}

#[cfg(any(
    target_os = "macos",
    target_os = "linux",
    all(target_os = "windows", target_pointer_width = "64"),
    test
))]
fn wipe_bytes(bytes: &mut [u8]) {
    for byte in bytes {
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(any(all(target_os = "windows", target_pointer_width = "64"), test))]
fn wipe_u16(words: &mut [u16]) {
    for word in words {
        unsafe {
            std::ptr::write_volatile(word, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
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

    #[test]
    fn classifies_windows_executables_runtimes_and_script_paths() {
        assert_eq!(
            classify_executable(r"C:\Users\dev\.local\bin\claude.exe"),
            Some(HarnessKind::Claude)
        );
        assert_eq!(
            classify_executable(r"C:\Users\dev\AppData\Roaming\npm\codex.cmd"),
            Some(HarnessKind::Codex)
        );
        assert_eq!(
            classify_executable(r"C:\Users\dev\.opencode\bin\opencode.exe"),
            Some(HarnessKind::OpenCode)
        );
        assert_eq!(
            classify_executable(r"C:\Users\dev\AppData\Local\AnthropicClaude\app-0.9.0\claude.exe"),
            None
        );
        assert_eq!(
            classify_executable(r"C:\Program Files\WindowsApps\Claude_0.9.0_x64\app\Claude.exe"),
            None
        );

        assert_eq!(
            script_runtime_name(r"C:\Program Files\nodejs\node.exe"),
            Some("node".to_string())
        );
        assert_eq!(
            script_runtime_name(r"C:\Users\dev\.bun\bin\bun.exe"),
            Some("bun".to_string())
        );
        assert_eq!(
            script_runtime_name(r"C:\Python312\python.exe"),
            Some("python".to_string())
        );
        assert_eq!(
            script_runtime_name(r"C:\Python312\python3.12.exe"),
            Some("python3.12".to_string())
        );

        assert_eq!(
            classify_runtime_argv(
                "node",
                &[
                    r"C:\Program Files\nodejs\node.exe",
                    r"C:\Users\dev\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js",
                ]
            ),
            Some(HarnessKind::Claude)
        );
        assert_eq!(
            classify_runtime_argv(
                "node",
                &[
                    r"C:\Program Files\nodejs\node.exe",
                    r"C:\Users\dev\AppData\Roaming\npm\node_modules\@openai\codex\bin\codex.js",
                ]
            ),
            Some(HarnessKind::Codex)
        );
        assert_eq!(
            classify_runtime_argv(
                "bun",
                &[
                    r"C:\Users\dev\.bun\bin\bun.exe",
                    r"C:\Users\dev\AppData\Roaming\npm\node_modules\opencode-ai\bin\index.js",
                ]
            ),
            Some(HarnessKind::OpenCode)
        );
        assert_eq!(
            classify_runtime_argv("python", &[r"C:\Python312\python.exe", "-m", "aider.main"]),
            Some(HarnessKind::Aider)
        );
    }

    #[test]
    fn parses_windows_cmdline_head_with_quotes_and_bounds() {
        let cmdline = concat!(
            r#""C:\Program Files\nodejs\node.exe" "#,
            r#""C:\Users\Jane Doe\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js" "#,
            r#"--model "claude-sonnet" --secret "never-read""#
        );
        assert_eq!(
            parse_windows_cmdline_head(cmdline, 2),
            vec![
                r"C:\Program Files\nodejs\node.exe",
                r"C:\Users\Jane Doe\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js",
            ]
        );
        assert_eq!(
            parse_windows_cmdline_head(cmdline, 3),
            vec![
                r"C:\Program Files\nodejs\node.exe",
                r"C:\Users\Jane Doe\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js",
                "--model",
            ]
        );
        assert_eq!(
            parse_windows_cmdline_head(r#"python.exe -m aider "quoted \"arg\"""#, 3),
            vec!["python.exe", "-m", "aider"]
        );
        assert_eq!(
            parse_windows_cmdline_head(r#"node "a \"quoted\" path""#, 2),
            vec!["node", r#"a "quoted" path"#]
        );
        assert!(parse_windows_cmdline_head(cmdline, 0).is_empty());
    }

    #[test]
    fn handles_non_ascii_executable_and_script_names_without_panicking() {
        for sample in [
            "/Applications/Été/Été",
            "/usr/local/bin/Météos",
            r"C:\Program Files\Été\Café.exe",
            "Été.js",
            "aééa",
            "Préférences",
        ] {
            assert_eq!(classify_executable(sample), None);
            assert_eq!(script_runtime_name(sample), None);
            assert_eq!(classify_runtime_argv("node", &["node", sample]), None);
        }
        assert_eq!(strip_executable_extension("Café.EXE"), "Café");
        assert_eq!(strip_script_extension("Été.mjs"), "Été");

        let mut raw_bytes = b"sensitive-arg".to_vec();
        wipe_bytes(&mut raw_bytes);
        assert!(raw_bytes.iter().all(|byte| *byte == 0));

        let mut raw_words: Vec<u16> = "secret".encode_utf16().collect();
        wipe_u16(&mut raw_words);
        assert!(raw_words.iter().all(|word| *word == 0));
    }

    #[test]
    fn parses_linux_proc_cmdline_head_and_strips_deleted_suffix() {
        assert_eq!(
            strip_linux_deleted_suffix("/usr/local/bin/claude (deleted)"),
            "/usr/local/bin/claude"
        );
        assert_eq!(
            strip_linux_deleted_suffix("/usr/local/bin/codex"),
            "/usr/local/bin/codex"
        );

        let raw = b"/usr/bin/node\0/home/example/.npm/lib/node_modules/@anthropic-ai/claude-code/cli.js\0--model\0claude-sonnet\0--secret\0never-read\0";
        assert_eq!(
            parse_proc_cmdline_head(raw, 2),
            vec![
                "/usr/bin/node",
                "/home/example/.npm/lib/node_modules/@anthropic-ai/claude-code/cli.js",
            ]
        );
        assert_eq!(
            parse_proc_cmdline_head(raw, 3),
            vec![
                "/usr/bin/node",
                "/home/example/.npm/lib/node_modules/@anthropic-ai/claude-code/cli.js",
                "--model",
            ]
        );
        assert_eq!(
            parse_proc_cmdline_head(b"python3\0-m\0aider.main\0--yes", 3),
            vec!["python3", "-m", "aider.main"]
        );
        assert!(parse_proc_cmdline_head(b"", 3).is_empty());
        assert!(parse_proc_cmdline_head(raw, 0).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_proc_reads_self_pid_exec_cwd_and_cmdline_head() {
        let self_pid = std::process::id();
        let pids = list_pids_linux();
        assert!(
            pids.contains(&self_pid),
            "expected list_pids_linux() to contain current process PID {self_pid}"
        );
        let exec_path =
            process_exec_path_linux(self_pid).expect("process_exec_path_linux for self");
        assert!(!exec_path.is_empty());

        let cwd = process_cwd_linux(self_pid).expect("process_cwd_linux for self");
        let expected_cwd =
            crate::platform::canonicalize_path(std::env::current_dir().unwrap()).unwrap();
        assert_eq!(
            crate::platform::canonicalize_path(&cwd).unwrap(),
            expected_cwd
        );

        let argv = process_argv_head_linux(self_pid).expect("process_argv_head_linux for self");
        assert!(!argv.is_empty());
    }

    #[cfg(all(target_os = "windows", target_pointer_width = "64"))]
    #[test]
    fn windows_peb_reads_self_pid_exec_cwd_and_cmdline_head() {
        use windows_sys::Win32::System::Threading::RTL_USER_PROCESS_PARAMETERS;

        assert_eq!(
            std::mem::offset_of!(WinProcessParametersPrefix, image_path_name),
            std::mem::offset_of!(RTL_USER_PROCESS_PARAMETERS, ImagePathName)
        );
        assert_eq!(
            std::mem::offset_of!(WinProcessParametersPrefix, command_line),
            std::mem::offset_of!(RTL_USER_PROCESS_PARAMETERS, CommandLine)
        );

        let self_pid = std::process::id();
        let processes = list_processes_windows();
        let self_entry = processes
            .iter()
            .find(|candidate| candidate.pid == self_pid)
            .unwrap_or_else(|| {
                panic!("expected list_processes_windows() to contain current process PID {self_pid}")
            });
        assert!(!self_entry.exe_name.is_empty());
        let exec_path =
            process_exec_path_windows(self_pid).expect("process_exec_path_windows for self");
        assert!(!exec_path.is_empty());

        let current_dir = std::env::current_dir().unwrap();
        let peb_info = read_process_peb_info(self_pid, &[current_dir.clone()], true)
            .expect("read_process_peb_info for self");
        let expected_cwd = crate::platform::canonicalize_path(current_dir).unwrap();
        assert_eq!(
            crate::platform::canonicalize_path(&peb_info.cwd).unwrap(),
            expected_cwd
        );
        let argv = peb_info.argv_head.expect("cmdline head for self");
        assert!(!argv.is_empty());
    }
}
