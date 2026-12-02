//! How the spool creates a file (#79, #297): with no directory entry where the
//! kernel and the filesystem allow it.

use std::fs::File;
use std::io;
use std::path::Path;

/// A new spool file in `dir`, with no directory entry where the filesystem
/// offers `O_TMPFILE`. Elsewhere (macOS, or a filesystem without it) the file
/// is created with a random name and unlinked at once, so a crash in that
/// instant can leave a `.tmp` file behind.
pub(crate) fn create_unnamed(dir: &Path) -> io::Result<File> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    match open_o_tmpfile(dir) {
        Ok(file) => return Ok(file),
        Err(err) if !o_tmpfile_unsupported(&err) => return Err(err),
        // Not supported here: fall through to the named-then-unlinked file.
        Err(_) => {}
    }
    tempfile::tempfile_in(dir)
}

/// Opens `dir` itself with `O_TMPFILE`. Done here rather than through
/// `tempfile` because that crate only tries `O_TMPFILE` on Linux, so Android
/// (same kernel feature) would always create a named file, and one code path
/// means the Linux CI exercises what Android runs.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn open_o_tmpfile(dir: &Path) -> io::Result<File> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(nix::fcntl::OFlag::O_TMPFILE.bits())
        .open(dir)
}

/// Whether an `O_TMPFILE` open failed because the kernel or the filesystem
/// does not offer it, rather than for a real reason (permissions, a full disk).
/// These are the codes `tempfile` falls back on too: EOPNOTSUPP from a
/// filesystem without support, EISDIR from a kernel that predates the flag
/// (it opens the directory for writing), ENOENT from an old kernel that takes
/// the flag as part of a path lookup.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn o_tmpfile_unsupported(err: &io::Error) -> bool {
    use nix::errno::Errno;

    matches!(
        err.raw_os_error(),
        Some(code)
            if code == Errno::EOPNOTSUPP as i32
                || code == Errno::EISDIR as i32
                || code == Errno::ENOENT as i32
    )
}

#[cfg(test)]
#[path = "unnamed_tests.rs"]
mod tests;
