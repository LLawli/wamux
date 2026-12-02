//! How a group lookup's answer is read (#296). Bionic's `getgrnam_r` returns
//! ENOENT for an unknown name and puts `errno` back to what it was before the
//! call, so `nix` hands back a stale errno: 0 ("Success") in the emulator,
//! anything a previous syscall left in general.

use nix::errno::Errno;
use nix::unistd::Gid;

use super::{BindError, GroupLookupLibc, read_group_lookup};

const GROUP: &str = "wamux-296-no-such-group";
const BOTH: [GroupLookupLibc; 2] = [GroupLookupLibc::Bionic, GroupLookupLibc::Other];

fn assert_not_found(result: Result<Gid, BindError>, case: &str) {
    match result {
        Err(BindError::GroupNotFound { group }) => assert_eq!(group, GROUP, "{case}"),
        other => panic!("{case}: expected GroupNotFound, got {other:?}"),
    }
}

#[test]
fn bionic_reads_any_lookup_error_as_group_not_found() {
    for errno in [Errno::UnknownErrno, Errno::ENOENT, Errno::EAGAIN] {
        let result = read_group_lookup(GROUP, Err(errno), GroupLookupLibc::Bionic);
        assert_not_found(result, &format!("bionic, {errno:?}"));
    }
}

#[test]
fn other_libc_keeps_a_lookup_error_as_io() {
    let result = read_group_lookup(GROUP, Err(Errno::EIO), GroupLookupLibc::Other);
    match result {
        Err(BindError::Io { step, path, source }) => {
            assert_eq!(step, "look up group");
            assert_eq!(path, GROUP);
            assert_eq!(source.raw_os_error(), Some(Errno::EIO as i32));
        }
        other => panic!("expected Io, got {other:?}"),
    }
}

#[test]
fn a_missing_group_is_group_not_found_on_every_libc() {
    for libc in BOTH {
        let result = read_group_lookup(GROUP, Ok(None), libc);
        assert_not_found(result, &format!("{libc:?}"));
    }
}

#[test]
fn a_found_group_gives_its_gid_on_every_libc() {
    let gid = Gid::from_raw(4296);
    for libc in BOTH {
        let result = read_group_lookup(GROUP, Ok(Some(gid)), libc);
        assert_eq!(result.ok(), Some(gid), "{libc:?}");
    }
}
