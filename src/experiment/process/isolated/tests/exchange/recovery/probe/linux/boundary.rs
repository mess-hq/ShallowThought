//! Only a new sibling under an already delegated cgroup v2 parent. Never
//! enable controllers, change the parent or adopt a pre-existing leaf.

use std::fs::{File, OpenOptions};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};

use rustix::fs::{StatVfsMountFlags, statfs, statvfs};
use rustix::process::{Pid, getpgid};

use super::*;

const CGROUP: &str = "/sys/fs/cgroup";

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

    pub fn arm(&mut self, data: &mut Observations) -> std::result::Result<(), Stage> {
        let scratch = self.root.join("scratch");
        fs::create_dir(&scratch).map_err(|_| Stage::ScratchMount)?;
        let mount = Command::new("/usr/bin/mount")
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
        let applied = self.configure(&scratch).map_err(|_| Stage::Controls)?;
        let ok = applied.matches();
        data.applied = Some(applied);

        if !ok {
            return Err(Stage::Controls);
        }

        Ok(())
    }

    fn configure(&mut self, scratch: &Path) -> io::Result<Applied> {
        let policy = Policy::reviewed();
        self.kill = Some(writable(self.leaf.join("cgroup.kill"))?);
        writable(self.leaf.join("cgroup.procs"))?;

        for (name, value) in [
            ("memory.max", policy.memory_bytes.to_string()),
            ("memory.swap.max", policy.swap_bytes.to_string()),
            ("pids.max", policy.tasks.to_string()),
            ("cpu.max", policy.cpu_max),
        ] {
            writable(self.leaf.join(name))?.write_all(value.as_bytes())?;
        }

        let stat = statvfs(scratch)?;
        let fresh = self.sample(Instant::now())?;

        if statfs(scratch)?.f_type != libc::TMPFS_MAGIC
            || fresh.scratch_used != 0
            || fresh.cpu_us != 0
            || fresh.memory_peak != 0
            || fresh.populated != 0
            || !fresh.members.is_empty()
        {
            return Err(io::Error::other("not a fresh boundary"));
        }

        Ok(Applied {
            memory_max: counter(&self.leaf, "memory.max", "")?,
            swap_max: counter(&self.leaf, "memory.swap.max", "")?,
            pids_max: counter(&self.leaf, "pids.max", "")?,
            cpu_max: fs::read_to_string(self.leaf.join("cpu.max"))?.trim().into(),
            tmpfs_bytes: stat.f_blocks * stat.f_frsize,
        })
    }

    pub fn verify(&self, group: i32) -> io::Result<()> {
        let pid = Pid::from_raw(group).ok_or_else(|| io::Error::other("no process"))?;

        if getpgid(Some(pid))? != pid || members(&self.leaf)? != [group] {
            return Err(io::Error::other("different workload"));
        }

        Ok(())
    }

    pub fn sample(&self, start: Instant) -> io::Result<Sample> {
        let stat = statvfs(self.root.join("scratch"))?;
        Ok(Sample {
            scratch_used: (stat.f_blocks - stat.f_bfree) * stat.f_frsize,
            cpu_us: counter(&self.leaf, "cpu.stat", "usage_usec ")?,
            memory_peak: counter(&self.leaf, "memory.peak", "")?,
            populated: counter(&self.leaf, "cgroup.events", "populated ")?,
            members: members(&self.leaf)?,
            wall_us: start.elapsed().as_micros() as u64,
        })
    }

    pub fn watch(
        &self,
        start: Instant,
        armed: Sender<()>,
        stop: Receiver<()>,
    ) -> (Option<Sample>, bool) {
        let trigger = until_stop(armed, stop, || self.sample(start).ok());

        // An open control file identifies this leaf even if a name is reused.
        let sent = self
            .kill
            .as_ref()
            .is_some_and(|mut fd| fd.write_all(b"1").is_ok());
        (trigger, sent)
    }

    pub fn dispose(mut self, data: &mut Observations) -> io::Result<()> {
        if counter(&self.leaf, "cgroup.events", "populated ")? != 0
            || !members(&self.leaf)?.is_empty()
        {
            return Err(io::Error::other("workload may remain"));
        }

        self.kill.take();
        fs::remove_dir(&self.leaf)?;
        data.group_removed = !self.leaf.try_exists()?;

        if self.mounted
            && !Command::new("/usr/bin/umount")
                .arg("-i")
                .arg(self.root.join("scratch"))
                .status()?
                .success()
        {
            return Err(io::Error::other("scratch still mounted"));
        }

        fs::remove_dir_all(&self.root)?;
        data.tree_removed = !self.root.try_exists()?;
        Ok(())
    }
}

pub(super) fn mount_status() -> (bool, Option<bool>) {
    let v2 = statfs(CGROUP).is_ok_and(|s| s.f_type == libc::CGROUP2_SUPER_MAGIC);
    let read_only = statvfs(CGROUP)
        .ok()
        .map(|s| s.f_flag.contains(StatVfsMountFlags::RDONLY));
    (v2, read_only)
}

pub(super) fn delegation(report: &Report) -> std::result::Result<PathBuf, Stage> {
    if !report.cgroup_v2 {
        return Err(Stage::CgroupV2);
    }

    if report.read_only.ok_or(Stage::CgroupV2)? {
        return Err(Stage::ReadOnlyCgroup);
    }

    let membership = fs::read_to_string("/proc/self/cgroup").map_err(|_| Stage::Delegation)?;
    let rel = membership
        .trim_end()
        .strip_prefix("0::/")
        .ok_or(Stage::Delegation)?;

    if rel.split('/').any(|name| matches!(name, "" | "." | "..")) {
        return Err(Stage::Delegation);
    }

    let own = Path::new(CGROUP).join(rel);
    let parent = own.parent().ok_or(Stage::Delegation)?;
    let enabled =
        fs::read_to_string(parent.join("cgroup.subtree_control")).map_err(|_| Stage::Delegation)?;

    if !members(&own).is_ok_and(|pids| pids.contains(&(std::process::id() as i32)))
        || !["memory", "cpu", "pids"]
            .iter()
            .all(|c| enabled.split_whitespace().any(|e| e == *c))
        || writable(parent.join("cgroup.procs")).is_err()
    {
        return Err(Stage::Delegation);
    }

    Ok(parent.to_owned())
}

fn until_stop(
    armed: Sender<()>,
    stop: Receiver<()>,
    mut next: impl FnMut() -> Option<Sample>,
) -> Option<Sample> {
    let mut sample = next()?;

    if sample.wall_us >= STOP_WALL
        || sample.cpu_us != 0
        || sample.populated != 0
        || !sample.members.is_empty()
    {
        return None;
    }

    armed.send(()).ok()?;

    while sample.cpu_us < STOP_CPU && sample.wall_us < STOP_WALL {
        if stop.recv_timeout(Duration::from_millis(5)) != Err(RecvTimeoutError::Timeout) {
            return None;
        }

        sample = next()?;
    }

    Some(sample)
}

fn writable(path: PathBuf) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}

fn members(leaf: &Path) -> io::Result<Vec<i32>> {
    fs::read_to_string(leaf.join("cgroup.procs"))?
        .lines()
        .map(|line| line.parse().map_err(io::Error::other))
        .collect()
}

fn counter(leaf: &Path, file: &str, key: &str) -> io::Result<u64> {
    let bytes = fs::read_to_string(leaf.join(file))?;
    let mut matches = bytes.lines().filter_map(|line| line.strip_prefix(key));
    let Some(value) = matches.next().filter(|_| matches.next().is_none()) else {
        return Err(io::Error::other("missing or duplicate counter"));
    };
    value.parse().map_err(io::Error::other)
}

#[test]
fn the_first_cumulative_cpu_or_wall_threshold_stops_sampling() {
    for (cpu_us, wall_us) in [(STOP_CPU, STOP_WALL - 1), (STOP_CPU - 1, STOP_WALL)] {
        let mut readings = [
            Sample::default(),
            Sample {
                cpu_us: STOP_CPU - 1,
                wall_us: STOP_WALL - 1,
                ..Sample::default()
            },
            Sample {
                cpu_us,
                wall_us,
                ..Sample::default()
            },
        ]
        .into_iter();
        let (armed, ready) = std::sync::mpsc::channel();
        let (_cancel, stop) = std::sync::mpsc::channel();
        let trigger = until_stop(armed, stop, || readings.next()).unwrap();
        ready.recv().unwrap();
        assert_eq!((trigger.cpu_us, trigger.wall_us), (cpu_us, wall_us));
        assert_eq!(readings.len(), 0);
    }
}

#[test]
fn missing_or_ambiguous_counters_stop_the_original_leaf_without_releasing_work() {
    for cpu in [
        "",
        "usage_usec -1",
        "usage_usec 0\nusage_usec 0",
        "usage_usec 1",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let leaf = dir.path();
        fs::create_dir(leaf.join("scratch")).unwrap();
        fs::write(leaf.join("cpu.stat"), cpu).unwrap();
        fs::write(leaf.join("memory.peak"), "0").unwrap();
        fs::write(leaf.join("cgroup.events"), "populated 0").unwrap();
        fs::write(leaf.join("cgroup.procs"), "").unwrap();
        let control = leaf.join("cgroup.kill");
        let original = leaf.join("original");
        let boundary = Boundary {
            root: leaf.to_owned(),
            leaf: leaf.to_owned(),
            mounted: false,
            kill: Some(File::create_new(&control).unwrap()),
        };
        fs::rename(&control, &original).unwrap();
        fs::write(&control, "replacement").unwrap();
        let (armed, ready) = std::sync::mpsc::channel();
        let (_cancel, stop) = std::sync::mpsc::channel();
        let (trigger, sent) = boundary.watch(Instant::now(), armed, stop);
        assert!(ready.recv().is_err());
        assert!(trigger.is_none() && sent);
        assert_eq!(fs::read(original).unwrap(), b"1");
        assert_eq!(fs::read(control).unwrap(), b"replacement");
    }
}

#[test]
fn uncertainty_about_any_survivor_preserves_the_private_tree() {
    for (event, members) in [("populated 1", ""), ("populated 0", "41"), ("missing", "")] {
        let dir = tempfile::tempdir().unwrap();
        let leaf = dir.path().join("leaf");
        let root = dir.path().join("private");
        fs::create_dir(&leaf).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(leaf.join("cgroup.events"), event).unwrap();
        fs::write(leaf.join("cgroup.procs"), members).unwrap();
        let boundary = Boundary {
            root: root.clone(),
            leaf,
            mounted: false,
            kill: None,
        };
        let mut data = Observations::default();
        assert!(boundary.dispose(&mut data).is_err());
        assert!(root.is_dir() && !data.tree_removed && !data.group_removed);
    }
}
