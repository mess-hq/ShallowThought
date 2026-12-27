//! Only a new sibling under an already delegated cgroup v2 parent. Never
//! enable controllers, change the parent or adopt a pre-existing leaf.

use std::fs::{File, OpenOptions};

use rustix::fs::{StatVfsMountFlags as Flags, statfs, statvfs};
use rustix::process::{Pid, getpgid};

use super::*;

pub(super) struct Boundary {
    pub root: PathBuf,
    pub leaf: PathBuf,
    kill: Option<File>,
    mounted: bool,
}

impl Boundary {
    pub fn new(parent: &Path) -> io::Result<Self> {
        let temp = private_dir(Path::new("."))?;
        let root = temp.path().canonicalize()?;
        let leaf = parent.join(root.file_name().unwrap());
        fs::create_dir(&leaf)?;
        let _ = temp.keep();
        Ok(Self {
            root,
            leaf,
            kill: None,
            mounted: false,
        })
    }

    pub fn arm(&mut self, case: Case, log: &Log) -> Observed {
        let scratch = self.root.join("scratch");
        fs::create_dir(&scratch).map_err(|_| Stage::ScratchMount)?;
        let mount = Command::new(host::MOUNT)
            .args([
                "-i",
                "-t",
                "tmpfs",
                "-o",
                "size=1M,nr_inodes=8,mode=0700,nosuid,nodev,noexec",
                "tmpfs",
            ])
            .arg(&scratch)
            .status();

        if !mount.is_ok_and(|s| s.success()) {
            return Err(Stage::ScratchMount);
        }

        self.mounted = true;
        let applied = self.configure(case).map_err(|_| Stage::Controls)?;
        let ok = applied.matches(case);
        log.record(Event::Controls(applied));

        if !ok {
            return Err(Stage::Controls);
        }

        Ok(())
    }

    fn configure(&mut self, case: Case) -> io::Result<Applied> {
        let policy = Policy::reviewed();
        self.kill = Some(writable(self.leaf.join("cgroup.kill"))?);
        writable(self.leaf.join("cgroup.procs"))?;

        for (name, value) in [
            ("memory.max", case.limit().to_string()),
            ("memory.swap.max", policy.swap_bytes.to_string()),
            ("pids.max", policy.tasks.to_string()),
            ("cpu.max", policy.cpu_max),
        ] {
            writable(self.leaf.join(name))?.write_all(value.as_bytes())?;
        }

        self.controls()
    }

    fn controls(&self) -> io::Result<Applied> {
        let scratch = self.root.join("scratch");
        let stat = statvfs(&scratch)?;

        if statfs(&scratch)?.f_type != libc::TMPFS_MAGIC
            || !stat
                .f_flag
                .contains(Flags::NOSUID | Flags::NOEXEC | Flags::NODEV)
        {
            return Err(io::Error::other("not a private scratch mount"));
        }

        Ok(Applied {
            memory_max: counter(&self.leaf, "memory.max", "")?,
            swap_max: counter(&self.leaf, "memory.swap.max", "")?,
            pids_max: counter(&self.leaf, "pids.max", "")?,
            cpu_max: fs::read_to_string(self.leaf.join("cpu.max"))?.trim().into(),
            tmpfs_bytes: stat.f_blocks * stat.f_frsize,
            tmpfs_inodes: stat.f_files,
        })
    }

    pub fn dispose(mut self, log: &Log) -> io::Result<()> {
        if counter(&self.leaf, "cgroup.events", "populated ")? != 0
            || counter(&self.leaf, "pids.current", "")? != 0
            || !members(&self.leaf)?.is_empty()
        {
            return Err(io::Error::other("workload may remain"));
        }

        self.kill.take();
        fs::remove_dir(&self.leaf)?;

        if self.leaf.try_exists()? {
            return Err(io::Error::other("group remains"));
        }

        log.record(Event::GroupRemoved);

        if self.mounted
            && !Command::new(host::UMOUNT)
                .arg("-i")
                .arg(self.root.join("scratch"))
                .status()?
                .success()
        {
            return Err(io::Error::other("scratch still mounted"));
        }

        fs::remove_dir_all(&self.root)?;

        if self.root.try_exists()? {
            return Err(io::Error::other("private tree remains"));
        }

        log.record(Event::TreeRemoved);
        Ok(())
    }
}

impl Surface for Boundary {
    fn verify(&self, group: i32, case: Case) -> io::Result<()> {
        let pid = Pid::from_raw(group).ok_or_else(|| io::Error::other("no process"))?;

        if !host::headroom(self.leaf.parent().unwrap())
            || getpgid(Some(pid))? != pid
            || members(&self.leaf)? != [group]
            || !self.controls()?.matches(case)
        {
            return Err(io::Error::other("different workload or controls"));
        }

        Ok(())
    }

    fn sample(&self, start: Instant, _: Point) -> io::Result<Sample> {
        let stat = statvfs(self.root.join("scratch"))?;
        let events = fs::read_to_string(self.leaf.join("memory.events.local"))?;
        Ok(Sample {
            scratch_used: (stat.f_blocks - stat.f_bfree) * stat.f_frsize,
            cpu_us: counter(&self.leaf, "cpu.stat", "usage_usec ")?,
            memory_peak: counter(&self.leaf, "memory.peak", "")?,
            memory_events_local: MemoryEvents {
                max: value(&events, "max ")?,
                oom: value(&events, "oom ")?,
                oom_kill: value(&events, "oom_kill ")?,
            },
            tasks: counter(&self.leaf, "pids.current", "")?,
            peak_tasks: counter(&self.leaf, "pids.peak", "")?,
            populated: counter(&self.leaf, "cgroup.events", "populated ")?,
            members: members(&self.leaf)?,
            wall_us: start.elapsed().as_micros() as u64,
        })
    }

    fn stop(&self) -> bool {
        // The open control file still identifies this leaf after name reuse.
        self.kill.as_ref().is_some_and(kill)
    }
}

pub(super) fn kill(mut file: &File) -> bool {
    file.write_all(b"1").is_ok()
}

fn writable(path: PathBuf) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}

pub(super) fn members(leaf: &Path) -> io::Result<Vec<i32>> {
    fs::read_to_string(leaf.join("cgroup.procs"))?
        .lines()
        .map(|line| line.parse().map_err(io::Error::other))
        .collect()
}

fn counter(leaf: &Path, file: &str, key: &str) -> io::Result<u64> {
    value(&fs::read_to_string(leaf.join(file))?, key)
}

fn value(bytes: &str, key: &str) -> io::Result<u64> {
    let mut matches = bytes.lines().filter_map(|line| line.strip_prefix(key));
    let Some(value) = matches.next().filter(|_| matches.next().is_none()) else {
        return Err(io::Error::other("missing or duplicate counter"));
    };
    value.parse().map_err(io::Error::other)
}

#[test]
fn missing_or_ambiguous_counters_cannot_be_zero() {
    for bad in ["", "max -1", "max 0\nmax 0", "max 0 1", "high 0"] {
        assert!(value(bad, "max ").is_err());
    }

    assert_eq!(value("max 4\noom 3\noom_kill 1", "oom ").unwrap(), 3);
}

#[test]
fn uncertainty_about_any_survivor_preserves_the_private_tree() {
    for (event, members, tasks) in [
        ("populated 1", "", "0"),
        ("populated 0", "41", "0"),
        ("missing", "", "0"),
        ("populated 0", "", "1"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let leaf = dir.path().join("leaf");
        let root = dir.path().join("private");
        fs::create_dir(&leaf).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(leaf.join("cgroup.events"), event).unwrap();
        fs::write(leaf.join("cgroup.procs"), members).unwrap();
        fs::write(leaf.join("pids.current"), tasks).unwrap();
        let boundary = Boundary {
            root: root.clone(),
            leaf,
            mounted: false,
            kill: None,
        };
        let (log, events) = Log::channel();
        assert!(boundary.dispose(&log).is_err());
        assert!(root.is_dir() && events.try_recv().is_err());
    }
}
