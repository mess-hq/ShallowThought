//! What a child does to itself between fork and exec.

use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;

use rustix::process::{Resource, Rlimit, setrlimit};

/// Limits the kernel applies to the process itself. `RLIMIT_CPU` would add
/// nothing: it sends one signal, and Go programs ignore that one.
pub(super) fn resources(scratch: u64) -> [(Resource, u64); 3] {
    [
        (Resource::Fsize, scratch),
        (Resource::Core, 0),
        (Resource::Nofile, 256),
    ]
}

/// Descriptors other threads may open between the count and the fork.
const SPARE: usize = 1024;

// Sockets, databases and other trials stay with the host. The child looks for
// itself, because the host's other threads can open a descriptor right up to
// the fork. Close on exec rather than now: the spawn error channel is needed
// until then.
#[cfg(target_os = "linux")]
struct Listing;

#[cfg(target_os = "linux")]
impl Listing {
    fn with_room(_: usize) -> Self {
        Self
    }

    fn close_on_exec(&mut self) -> io::Result<()> {
        const FIRST: RawFd = 3;

        // SAFETY: The call takes three integers and only sets descriptor flags.
        let status = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                FIRST,
                libc::c_uint::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            )
        };

        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

#[cfg(target_os = "macos")]
struct Listing(Vec<libc::proc_fdinfo>);

#[cfg(target_os = "macos")]
impl Listing {
    fn with_room(room: usize) -> Self {
        let empty = libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0,
        };
        Self(vec![empty; room])
    }

    fn close_on_exec(&mut self) -> io::Result<()> {
        let size = i32::try_from(size_of_val(self.0.as_slice()))
            .map_err(|_| io::Error::from_raw_os_error(libc::EMFILE))?;
        // SAFETY: The buffer has exactly the size passed along with it.
        let filled = unsafe {
            libc::proc_pidinfo(
                rustix::process::getpid().as_raw_nonzero().get(),
                libc::PROC_PIDLISTFDS,
                0,
                self.0.as_mut_ptr().cast(),
                size,
            )
        };

        // A full buffer may have left some out.
        if filled <= 0 || filled == size {
            return Err(io::Error::from_raw_os_error(libc::EMFILE));
        }

        let count = filled.unsigned_abs() as usize / size_of::<libc::proc_fdinfo>();

        for fd in self.0.iter().take(count).map(|open| open.proc_fd) {
            if fd > 2 {
                close_on_exec(fd)?;
            }
        }

        Ok(())
    }
}

/// Bound what the kernel lets the program use and give it no descriptor but
/// its three streams. The limits survive exec and cannot be raised again.
pub(super) fn confine<const N: usize>(
    command: &mut Command,
    resources: [(Resource, u64); N],
) -> io::Result<()> {
    let mut listing = Listing::with_room(fs::read_dir("/dev/fd")?.count() + SPARE);

    let setup = move || {
        for (resource, value) in resources {
            let limit = Rlimit {
                current: Some(value),
                maximum: Some(value),
            };
            setrlimit(resource, limit)?;
        }

        listing.close_on_exec()
    };

    // SAFETY: The child only writes to memory allocated before the fork and
    // makes system calls. It neither allocates nor locks.
    unsafe { command.pre_exec(setup) };
    Ok(())
}

#[cfg(target_os = "macos")]
fn close_on_exec(fd: RawFd) -> io::Result<()> {
    // SAFETY: F_SETFD takes an integer flag and accepts any number.
    let set = unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };

    if set == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::fd::AsRawFd;

    use super::super::policy::resources;
    use super::*;

    #[test]
    fn a_descriptor_opened_after_the_setup_does_not_reach_the_program() {
        let file = File::open("/dev/null").unwrap();

        for confined in [false, true] {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "[ -e /dev/fd/$0 ] && echo open"]);

            if confined {
                confine(&mut command, resources(4096)).unwrap();
            }

            // As another thread might, and without close-on-exec.
            let late = rustix::io::dup(&file).unwrap();
            command.arg(late.as_raw_fd().to_string());
            let output = command.output().unwrap();
            let expected: &[u8] = if confined { b"" } else { b"open\n" };
            assert_eq!(output.stdout, expected, "confined: {confined}");
        }
    }
}
