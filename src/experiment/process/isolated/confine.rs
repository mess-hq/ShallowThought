//! What a child does to itself between fork and exec.

use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;

use rustix::process::{Resource, Rlimit, setrlimit};

/// Bound every file the program writes and give it no descriptor but its three
/// streams. The limits survive exec and the program cannot raise them again.
///
/// The standard library already opens everything close-on-exec. This covers
/// what a C library left open. One opened by another thread between this
/// listing and the fork could still slip through.
pub(super) fn confine(command: &mut Command, scratch: u64) -> io::Result<()> {
    let mut inherited = Vec::new();

    for entry in fs::read_dir("/dev/fd")? {
        let name = entry?.file_name();

        if let Some(fd) = name.to_str().and_then(|name| name.parse::<RawFd>().ok())
            && fd > 2
        {
            inherited.push(fd);
        }
    }

    let set = |resource, value| {
        setrlimit(
            resource,
            Rlimit {
                current: Some(value),
                maximum: Some(value),
            },
        )
    };

    let setup = move || {
        set(Resource::Fsize, scratch)?;
        set(Resource::Core, 0)?;
        close_on_exec(&inherited)
    };

    // SAFETY: The child only traverses preallocated data and calls setrlimit
    // and fcntl, both async-signal-safe. It neither allocates nor locks.
    unsafe { command.pre_exec(setup) };
    Ok(())
}

// Sockets, databases and other trials stay with the host. Keep the spawn
// error channel usable until exec instead of closing descriptors outright.
fn close_on_exec(descriptors: &[RawFd]) -> io::Result<()> {
    for &fd in descriptors {
        // SAFETY: F_SETFD takes an integer flag and accepts raw numbers. The
        // listing's own descriptor may already be closed.
        let set = unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };

        if set == -1 {
            let error = io::Error::last_os_error();

            if error.raw_os_error() != Some(libc::EBADF) {
                return Err(error);
            }
        }
    }

    Ok(())
}
