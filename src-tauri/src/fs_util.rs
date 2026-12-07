use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Outcome of one bounded read-only open. The file is opened once, its type and size are checked
/// on that descriptor, and at most `max_bytes + 1` bytes are read. FIFOs are opened non-blocking
/// on Unix and rejected as non-regular before any read.
pub enum BoundedRead {
    Missing,
    NotRegular,
    TooLarge,
    Text(String),
    Unreadable,
}

pub fn read_bounded_utf8(path: &Path, max_bytes: u64) -> BoundedRead {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let handle = match options.open(path) {
        Ok(handle) => handle,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return BoundedRead::Missing,
        #[cfg(unix)]
        Err(error) if error.raw_os_error() == Some(libc::EISDIR) => {
            return BoundedRead::NotRegular;
        }
        Err(_) => return BoundedRead::Unreadable,
    };
    let metadata = match handle.metadata() {
        Ok(metadata) => metadata,
        Err(_) => return BoundedRead::Unreadable,
    };
    if !metadata.is_file() {
        return BoundedRead::NotRegular;
    }
    let limit = max_bytes.saturating_add(1);
    let mut bytes = Vec::with_capacity(metadata.len().min(limit) as usize);
    if handle.take(limit).read_to_end(&mut bytes).is_err() {
        return BoundedRead::Unreadable;
    }
    if bytes.len() as u64 > max_bytes {
        return BoundedRead::TooLarge;
    }
    match String::from_utf8(bytes) {
        Ok(text) => BoundedRead::Text(text),
        Err(_) => BoundedRead::Unreadable,
    }
}

pub fn create_private_dir(directory: &Path) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a private temporary file and renames it over the destination, so readers see either
/// the previous complete file or the new complete file, never a partial payload.
pub fn write_atomic(directory: &Path, file: &Path, payload: &[u8]) -> io::Result<()> {
    create_private_dir(directory)?;
    let name = file
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".to_string());
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temporary = directory.join(format!(".{name}.{}.{stamp}.tmp", std::process::id()));

    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut handle = options.open(&temporary)?;
        handle.write_all(payload)?;
        handle.flush()?;
        drop(handle);
        rename_replacing(&temporary, file)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn rename_replacing(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        // On Windows, a transient antivirus or concurrent reader handle can briefly cause
        // AccessDenied / sharing violations during atomic replacement. Retry a few times cleanly.
        for attempt in 0..5 {
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(error)
                    if attempt < 4
                        && matches!(
                            error.kind(),
                            io::ErrorKind::PermissionDenied | io::ErrorKind::AlreadyExists
                        ) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(15 * (attempt as u64 + 1)));
                }
                Err(error) => return Err(error),
            }
        }
    }
    fs::rename(from, to)
}
