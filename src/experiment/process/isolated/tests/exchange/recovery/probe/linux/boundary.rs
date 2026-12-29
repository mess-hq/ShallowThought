//! The owner-loss controls use the same cgroup and mount as Go.

use super::*;
use crate::experiment::process::go::linux::boundary::Setup;
pub(in crate::experiment) use crate::experiment::process::go::linux::boundary::{
    Boundary, counter, kill, members,
};
use rustix::process::{Pid, getpgid};

impl Boundary {
    pub(super) fn arm(&mut self, case: Case, log: &Log) -> Observed {
        let policy = Policy::reviewed();
        let applied = self
            .apply(&Applied {
                memory_max: case.limit(),
                swap_max: policy.swap_bytes,
                pids_max: policy.tasks,
                cpu_max: policy.cpu_max,
                tmpfs_bytes: SCRATCH,
                tmpfs_inodes: 8,
            })
            .map_err(|e| match e {
                Setup::Mount => Stage::ScratchMount,
                Setup::Controls => Stage::Controls,
            })?;
        let ok = applied.matches(case);
        log.record(Event::Controls(applied));

        if !ok {
            return Err(Stage::Controls);
        }

        Ok(())
    }

    pub(super) fn dispose(self, log: &Log) -> io::Result<()> {
        self.remove(|| log.record(Event::GroupRemoved))?;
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
        self.reading(start)
    }

    fn stop(&self) -> bool {
        self.terminate()
    }
}
