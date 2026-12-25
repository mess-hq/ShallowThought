//! macOS on Apple silicon. `sandbox-exec` applies a deny-by-default Seatbelt
//! policy, `taskpolicy` adds a fatal memory limit, then the program replaces
//! both in the same process. The supervisor holds it to CPU and wall time and
//! measures its scratch file.

use std::ffi::{CStr, OsStr};
use std::fs;
use std::io;
use std::mem::{MaybeUninit, size_of};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use rustix::process::Pid;

use super::admission::{Refusal, live};
use super::backend::{Backend, Launch, PROGRAM, Usage};
use super::policy::{self, LAUNCHER, LIMITER};
use super::streams::Streams;
use super::supervise::GRACE;
use super::toolchain::file_sha256;
use super::{Control, describe};
use crate::experiment::execution::diagnostics::{Boundary, Component};
use crate::experiment::execution::{Mode, Phase};
use crate::experiment::private_dir;

/// A system program that opens the files it is given and nothing else.
const PROBE: &str = "/bin/cat";
const PROBE_BUDGET: Duration = Duration::from_secs(10);
/// Room for a complaint about both files, each with the longest path there is.
const PROBE_OUTPUT: u64 = 4096;
const MIB: u64 = 1024 * 1024;

pub(super) struct Seatbelt;

impl Backend for Seatbelt {
    fn mode(&self) -> Mode {
        Mode::Isolated
    }

    fn policy(&self) -> String {
        policy::identity()
    }

    fn preflight(
        &self,
        phase: Phase,
        home: &Path,
        control: &Control<'_>,
    ) -> Result<Boundary, Refusal> {
        let lost = |what: &str, e: io::Error| {
            Refusal::Enforcement(format!("cannot identify {what}: {}", describe(&e)))
        };

        for tool in [LAUNCHER, LIMITER, PROBE] {
            let meta = fs::metadata(tool).map_err(|e| lost(tool, e))?;

            if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
                return Err(Refusal::Enforcement(format!("{tool} is not a system file")));
            }
        }

        let mut components = Vec::new();

        for name in [LAUNCHER, LIMITER] {
            let sha256 = file_sha256(Path::new(name)).map_err(|e| lost(name, e))?;
            components.push(Component {
                name: name.into(),
                sha256,
            });
        }

        let system = system().map_err(|e| lost("the system build", e))?;
        probe(phase, home, control, &system)?;
        Ok(Boundary {
            controls: policy::controls(),
            system: Some(system),
            components,
        })
    }

    fn command(&self, launch: &Launch<'_>) -> io::Result<Command> {
        let program = launch.dir.canonicalize()?.join(PROGRAM);
        // A relative name keeps the private directory out of raw output.
        let name = Path::new(".").join(PROGRAM);
        sandboxed(launch, &program, name.as_os_str())
    }

    fn reached(&self, pid: Pid) -> io::Result<bool> {
        let info = process_info(pid)?;
        let name = info.pbi_comm.iter().map(|&c| c.cast_unsigned());
        Ok(name.take_while(|&byte| byte != 0).eq(PROGRAM.bytes()))
    }

    fn usage(&self, pid: Pid) -> io::Result<Option<Usage>> {
        let mut info = MaybeUninit::<libc::rusage_info_v4>::zeroed();
        // SAFETY: The buffer has the size of the requested flavor. The call
        // takes any process ID and reports one that does not exist.
        let status = unsafe {
            libc::proc_pid_rusage(
                pid.as_raw_nonzero().get(),
                libc::RUSAGE_INFO_V4,
                info.as_mut_ptr().cast(),
            )
        };

        if status != 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: The structure holds only integers, was zeroed and the
        // successful call filled it.
        let info = unsafe { info.assume_init() };
        Ok(Some(Usage {
            cpu: elapsed(info.ri_user_time.saturating_add(info.ri_system_time))?,
            peak_bytes: info.ri_lifetime_max_phys_footprint,
        }))
    }
}

// The kernel compares resolved paths.
fn sandboxed(launch: &Launch<'_>, program: &Path, name: &OsStr) -> io::Result<Command> {
    let dir = launch.dir.canonicalize()?;
    let launch = Launch {
        dir: &dir,
        ..*launch
    };
    let mut command = Command::new(LAUNCHER);
    command.args(policy::arguments(&launch, program, name));
    Ok(command)
}

/// The system build, which decides what the policy text means.
pub(super) fn system() -> io::Result<String> {
    let mut build = [0_u8; 32];
    let mut size = build.len();
    // SAFETY: The name is a C string and the buffer has the size passed along
    // with it. Nothing is written to the kernel.
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.osversion".as_ptr(),
            build.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };

    if status != 0 {
        return Err(io::Error::last_os_error());
    }

    let build = CStr::from_bytes_until_nul(&build).map_err(io::Error::other)?;
    Ok(format!("macOS build {}", build.to_string_lossy()))
}

// Show that the policy loads and holds on this host before trusting it with a
// program. One system program must read its own file and fail on a canary next
// to its directory. No workload byte is involved.
fn probe(phase: Phase, home: &Path, control: &Control<'_>, system: &str) -> Result<(), Refusal> {
    let dir = private_dir(home).map_err(host)?;
    let canary = private_dir(home).map_err(host)?;
    let inside = dir.path().join("inside");
    let outside = canary.path().join("outside");
    fs::write(&inside, "inside").map_err(host)?;
    fs::write(&outside, "outside").map_err(host)?;

    let mut command = sandboxed(
        &Launch {
            phase,
            dir: dir.path(),
            args: &[inside.clone().into(), outside.into()],
            writable: &inside,
            library: Some(dir.path()),
            memory_bytes: 64 * MIB,
        },
        Path::new(PROBE),
        OsStr::new(PROBE),
    )
    .map_err(host)?;
    command
        .current_dir(dir.path())
        .env_clear()
        .envs(policy::ENVIRONMENT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    live(control)?;
    let mut child = command.spawn().map_err(host)?;
    let until = control.deadline.min(Instant::now() + PROBE_BUDGET);
    let mut streams = Streams::capped(PROBE_OUTPUT, PROBE_OUTPUT);

    if let Err(e) = streams.attach(&mut child) {
        return Err(stop(child, host(e)));
    }

    // The output is a few lines, so the pipes cannot fill up meanwhile.
    let status = loop {
        if let Some(status) = child.try_wait().map_err(host)? {
            break status;
        }

        if let Err(refusal) = live(control) {
            return Err(stop(child, refusal));
        }

        if Instant::now() >= until {
            let hung = format!("the policy probe hung on {system}");
            return Err(stop(child, Refusal::Enforcement(hung)));
        }

        std::thread::sleep(Duration::from_millis(2));
    };

    // Another thread's child may hold a copy of a pipe for a moment.
    streams
        .close(until.saturating_duration_since(Instant::now()).min(GRACE))
        .map_err(host)?;

    if streams.stdout.bytes == b"inside" && status.code() == Some(1) {
        return Ok(());
    }

    let home = home.canonicalize().map_err(host)?;
    Err(disproved(&home, system, status, &streams))
}

// What the launcher said tells a changed policy from a nested sandbox. The
// probe names its files, so their private directory has to go.
fn disproved(home: &Path, system: &str, status: ExitStatus, streams: &Streams) -> Refusal {
    let said = String::from_utf8_lossy(&streams.stderr.bytes);
    let said = said.replace(&*home.to_string_lossy(), "<home>");
    Refusal::Enforcement(format!(
        "the policy probe on {system} ended with {status} after {} bytes. {}",
        streams.stdout.bytes.len(),
        said.trim()
    ))
}

// The probe is a single system process that cannot fork.
fn stop(mut child: Child, refusal: Refusal) -> Refusal {
    let _ = child.kill();
    child.wait().map_or_else(host, |_| refusal)
}

fn host(error: io::Error) -> Refusal {
    Refusal::Host(describe(&error))
}

fn process_info(pid: Pid) -> io::Result<libc::proc_bsdinfo> {
    /// Also look among children that exited and await their parent.
    const ZOMBIES: u64 = 1;

    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdinfo>()).map_err(io::Error::other)?;
    // SAFETY: The buffer has exactly the size passed along with it. The call
    // takes any process ID and reports one that does not exist.
    let filled = unsafe {
        libc::proc_pidinfo(
            pid.as_raw_nonzero().get(),
            libc::PROC_PIDTBSDINFO,
            ZOMBIES,
            info.as_mut_ptr().cast(),
            size,
        )
    };

    if filled != size {
        return Err(io::Error::last_os_error());
    }

    // SAFETY: The structure holds only integers, was zeroed and the call
    // reported it as completely filled.
    Ok(unsafe { info.assume_init() })
}

// Process times come in ticks of the Mach clock.
#[expect(
    deprecated,
    reason = "libc points to another crate for these two integers"
)]
fn elapsed(ticks: u64) -> io::Result<Duration> {
    let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: The call only writes the two integers it is given.
    let status = unsafe { libc::mach_timebase_info(&raw mut base) };

    if status != 0 || base.denom == 0 {
        return Err(io::Error::other("the process clock has no known unit"));
    }

    let nanos = u128::from(ticks) * u128::from(base.numer) / u128::from(base.denom);
    Ok(Duration::from_nanos(
        u64::try_from(nanos).unwrap_or(u64::MAX),
    ))
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    #[test]
    fn a_failed_probe_is_explained_without_a_private_path() {
        let mut streams = Streams::capped(PROBE_OUTPUT, PROBE_OUTPUT);
        streams.stderr.bytes = b"cat: /some/home/.tho-1/inside: Operation not permitted\n".into();
        let status = ExitStatus::from_raw(1 << 8);
        let refusal = disproved(Path::new("/some/home"), "macOS build 1", status, &streams);
        let said = "ended with exit status: 1 after 0 bytes. \
                    cat: <home>/.tho-1/inside: Operation not permitted";
        assert!(refusal.to_string().ends_with(said), "{refusal}");
    }
}
