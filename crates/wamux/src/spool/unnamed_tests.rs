//! #297: a spool file never has a name where `O_TMPFILE` exists (Linux and
//! Android), and only the "not supported" errors fall back to a named file.

use std::io::{Read, Seek, SeekFrom, Write};

use super::create_unnamed;

#[test]
fn an_unnamed_file_reads_back_and_leaves_the_dir_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut file = create_unnamed(dir.path()).expect("create");
    file.write_all(b"spool").expect("write");
    file.seek(SeekFrom::Start(0)).expect("seek");
    let mut back = String::new();
    file.read_to_string(&mut back).expect("read");
    assert_eq!(back, "spool");
    let entries = std::fs::read_dir(dir.path()).expect("read_dir").count();
    assert_eq!(entries, 0, "the spool dir has no entry");
}

/// `/proc/self/fd/N` names an `O_TMPFILE` file `#<inode> (deleted)`; a file
/// created with a name and unlinked keeps that name, `.tmpXXXX (deleted)`.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn the_file_never_had_a_name() {
    use std::os::fd::AsRawFd;

    let dir = tempfile::tempdir().expect("tempdir");
    let file = create_unnamed(dir.path()).expect("create");
    let link = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).expect("link");
    let name = link.file_name().expect("a file name").to_string_lossy();
    assert!(
        name.starts_with('#') && name.ends_with(" (deleted)"),
        "an O_TMPFILE file reads '#<inode> (deleted)', got {link:?}"
    );
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn only_the_not_supported_errors_fall_back() {
    use nix::errno::Errno;

    use super::o_tmpfile_unsupported;

    for errno in [Errno::EOPNOTSUPP, Errno::EISDIR, Errno::ENOENT] {
        let err = std::io::Error::from(errno);
        assert!(o_tmpfile_unsupported(&err), "{errno:?} means not supported");
    }
    for errno in [Errno::EACCES, Errno::ENOSPC, Errno::EROFS] {
        let err = std::io::Error::from(errno);
        assert!(!o_tmpfile_unsupported(&err), "{errno:?} is a real failure");
    }
}
