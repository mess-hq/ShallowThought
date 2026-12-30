//! Time a single trusted child, excluding image preparation, cleanup and
//! journal I/O. Never difference cumulative process-wide child counters.

use std::mem::MaybeUninit;
use std::process::ExitStatus;

use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct ChildUsage {
    pub pid: u32,
    pub wall_us: u64,
    pub user_us: u64,
    pub system_us: u64,
    pub max_rss_bytes: u64,
    pub voluntary_switches: u64,
    pub involuntary_switches: u64,
}

impl Local<'_> {
    pub fn collect_measured(
        &mut self,
        running: Running,
    ) -> Result<(Capture, ChildUsage), Unsettled> {
        let mut meter = Meter {
            start: running.started,
            wall: None,
            usage: None,
        };
        let (capture, _) = self.observe(running, Some(&mut meter))?;
        match meter.usage {
            Some(usage) => Ok((capture, usage)),
            None => Err(Unsettled {
                error: io::Error::other("missing child measurement"),
                stdout: capture.stdout,
                stderr: capture.stderr,
            }),
        }
    }
}

pub(super) struct Meter {
    start: Instant,
    wall: Option<u64>,
    usage: Option<ChildUsage>,
}

impl Meter {
    pub fn observed(&mut self) {
        self.wall
            .get_or_insert_with(|| self.start.elapsed().as_micros() as u64);
    }

    pub fn reap(&mut self, pid: Pid) -> io::Result<ExitStatus> {
        let mut raw = 0;
        let mut usage = MaybeUninit::<libc::rusage>::uninit();

        loop {
            // SAFETY: The owner retained this unreaped child with WNOWAIT,
            // and both writable outputs live through the call. Child::wait
            // and rustix waitid do not provide per-child resource counters.
            let waited = unsafe { libc::wait4(pid.as_raw_pid(), &mut raw, 0, usage.as_mut_ptr()) };

            if waited == pid.as_raw_pid() {
                break;
            }

            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }

        // SAFETY: A successful blocking wait4 wrote the rusage for this PID.
        let stats = unsafe { usage.assume_init() };
        let micros = |t: libc::timeval| (t.tv_sec as u64) * 1_000_000 + t.tv_usec as u64;
        self.observed();
        self.usage = Some(ChildUsage {
            pid: pid.as_raw_pid() as u32,
            wall_us: self.wall.unwrap_or_default(),
            user_us: micros(stats.ru_utime),
            system_us: micros(stats.ru_stime),
            max_rss_bytes: stats.ru_maxrss as u64
                * if cfg!(target_os = "linux") { 1024 } else { 1 },
            voluntary_switches: stats.ru_nvcsw as u64,
            involuntary_switches: stats.ru_nivcsw as u64,
        });
        Ok(ExitStatus::from_raw(raw))
    }
}

// Wake at exit instead of rounding short scanner runs up to a 5 ms tick.
// The timeout remains a bound on cancellation and stream-draining latency.
pub(super) struct Wake {
    #[cfg(target_os = "linux")]
    fd: Option<std::os::fd::OwnedFd>,
}

impl Wake {
    pub fn open(_pid: Pid, _measured: bool) -> io::Result<Self> {
        Ok(Self {
            #[cfg(target_os = "linux")]
            fd: _measured
                .then(|| rustix::process::pidfd_open(_pid, rustix::process::PidfdFlags::empty()))
                .transpose()?,
        })
    }

    pub fn wait(&self, _exited: bool) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        if !_exited && let Some(fd) = &self.fd {
            use rustix::event::{PollFd, PollFlags, Timespec, poll};
            let mut events = [PollFd::new(fd, PollFlags::IN)];
            let timeout = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            return match poll(&mut events, Some(&timeout)) {
                Ok(_) | Err(Errno::INTR) => Ok(()),
                Err(error) => Err(error.into()),
            };
        }

        thread::sleep(Duration::from_millis(5));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_reaps_only_the_launched_child_and_drains_its_pipes() {
        let cancelled = AtomicBool::new(false);
        let mut local = Local::new(&cancelled, Instant::now() + Duration::from_secs(20)).unwrap();
        let scratch = tempfile::tempdir_in(local.home()).unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .env_clear()
            .current_dir(scratch.path())
            .args(["--exact", "no-such-test"]);
        let running = local
            .launch_private(&mut command, scratch, Stdio::null())
            .unwrap();
        let pid = running.child.id();
        let (capture, usage) = local
            .collect_measured(running)
            .map_err(|loss| loss.error)
            .unwrap();
        assert_eq!(capture.status, Status::Exit(0));
        assert_eq!(usage.pid, pid);
        assert!(usage.wall_us > 0 && usage.max_rss_bytes > 0);
        assert!(String::from_utf8_lossy(&capture.stdout).contains("running 0 tests"));
        assert!(capture.stderr.is_empty());
    }
}
