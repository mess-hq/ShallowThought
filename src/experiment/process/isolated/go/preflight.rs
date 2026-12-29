//! A decision over read-only observations. No setup operation or process
//! handle is available here. Never carry a positive result into observe.

#[cfg(test)]
use std::fmt::Write;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Readings {
    pub linux: bool,
    pub cgroup_v2: bool,
    pub read_only: Option<bool>,
    pub own_leaf: bool,
    pub create_sibling: bool,
    pub migrate: bool,
    pub memory: bool,
    pub cpu: bool,
    pub pids: bool,
    pub leaf_interfaces: bool,
    pub memory_headroom: bool,
    pub user_namespace: bool,
    pub mount_namespace: bool,
    pub tmpfs: bool,
    pub subreaper_query: bool,
    pub unshare: bool,
    pub mount: bool,
    pub umount: bool,
}

impl Readings {
    pub fn missing(&self) -> Vec<&'static str> {
        if !self.linux {
            return vec!["Linux required"];
        }

        let mount = match self.read_only {
            Some(true) => "cgroup v2 is read-only",
            _ => "cannot verify a writable cgroup v2 mount",
        };

        [
            (self.cgroup_v2, "unified cgroup v2 mount unavailable"),
            (!self.cgroup_v2 || self.read_only == Some(false), mount),
            (
                !self.cgroup_v2 || self.own_leaf,
                "no verified workload parent or CPU, memory and pids delegation for this leaf",
            ),
            (
                !self.own_leaf || self.create_sibling,
                "no permission to create a sibling",
            ),
            (
                !self.own_leaf || self.migrate,
                "parent cgroup.procs migration permission unverified",
            ),
            (
                !self.own_leaf || self.memory,
                "memory controller not enabled in parent subtree",
            ),
            (
                !self.own_leaf || self.cpu,
                "CPU controller not enabled in parent subtree",
            ),
            (
                !self.own_leaf || self.pids,
                "pids controller not enabled in parent subtree",
            ),
            (
                !self.own_leaf || self.leaf_interfaces,
                "leaf cgroup.kill or required counters unavailable",
            ),
            (
                self.memory_headroom,
                "insufficient or unknown memory headroom",
            ),
            (self.user_namespace, "user namespace prerequisites missing"),
            (
                self.mount_namespace,
                "mount namespace prerequisites missing",
            ),
            (self.tmpfs, "tmpfs support unverified"),
            (
                self.subreaper_query,
                "cannot query child subreaper capability",
            ),
            (self.unshare, "util-linux unshare unavailable"),
            (self.mount, "util-linux mount unavailable"),
            (self.umount, "util-linux umount unavailable"),
        ]
        .into_iter()
        .filter_map(|(ok, why)| (!ok).then_some(why))
        .collect()
    }

    #[cfg(test)]
    pub fn screen(&self) -> String {
        let mut out = String::from("Read-only preflight · 0 workload launches\n");
        let missing = self.missing();

        if missing.is_empty() {
            out.push_str("Prerequisites appear available. No resource bounds verified.\n");
        } else {
            for reason in missing {
                writeln!(out, "BLOCKED · {reason}").unwrap();
            }
        }

        out.push_str(
            "Only observe can test namespace entry and private tmpfs, subreaper setup, \
                      leaf creation, controller writes, migration, termination and cleanup.\n\
                      Saved evaluator execution remains ON HOLD.\n",
        );
        out
    }
}
