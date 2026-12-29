//! Inspect the existing delegation as the calling user. In particular,
//! permission checks never open control files for writing.

use rustix::fs::{Access, StatVfsMountFlags, access, statfs, statvfs};
use rustix::process::child_subreaper;

use super::*;

const HEADROOM: u64 = 128 << 20;

const CGROUP: &str = "/sys/fs/cgroup";
pub(in crate::experiment) const UNSHARE: &str = "/usr/bin/unshare";
pub(super) const MOUNT: &str = "/usr/bin/mount";
pub(super) const UMOUNT: &str = "/usr/bin/umount";

pub(in crate::experiment) fn inspect() -> (Readings, Option<PathBuf>) {
    let mut checks = Readings {
        linux: true,
        cgroup_v2: statfs(CGROUP).is_ok_and(|s| s.f_type == libc::CGROUP2_SUPER_MAGIC),
        read_only: statvfs(CGROUP)
            .ok()
            .map(|s| s.f_flag.contains(StatVfsMountFlags::RDONLY)),
        memory_headroom: host_headroom(HEADROOM),
        user_namespace: namespace("user") && unprivileged_users(),
        mount_namespace: namespace("mnt"),
        tmpfs: fs::read_to_string("/proc/filesystems").is_ok_and(|s| {
            s.lines()
                .any(|l| l.split_whitespace().last() == Some("tmpfs"))
        }),
        subreaper_query: child_subreaper().is_ok(),
        unshare: executable(UNSHARE),
        mount: executable(MOUNT),
        umount: executable(UMOUNT),
        ..Readings::default()
    };

    let own = membership();

    if checks.cgroup_v2
        && let Some(own) = &own
    {
        delegation(&mut checks, own);
    }

    let parent = own.and_then(|p| p.parent().map(Path::to_owned));
    (checks, parent)
}

pub(in crate::experiment) fn membership() -> Option<PathBuf> {
    let membership = fs::read_to_string("/proc/self/cgroup").ok()?;
    let rel = membership.trim_end_matches('\n').strip_prefix("0::/")?;

    if rel.contains('\n') || rel.split('/').any(|name| matches!(name, "" | "." | "..")) {
        return None;
    }

    Some(Path::new(CGROUP).join(rel))
}

fn delegation(checks: &mut Readings, own: &Path) {
    let Some(parent) = own.parent() else {
        return;
    };
    let enabled = fs::read_to_string(parent.join("cgroup.subtree_control")).unwrap_or_default();
    let has = |name| enabled.split_whitespace().any(|word| word == name);
    checks.own_leaf =
        boundary::members(own).is_ok_and(|pids| pids.contains(&(std::process::id() as i32)));
    checks.memory_headroom &= ancestor_headroom(parent);
    checks.create_sibling = access(parent, Access::WRITE_OK | Access::EXEC_OK).is_ok();
    checks.migrate = access(parent.join("cgroup.procs"), Access::WRITE_OK).is_ok();
    checks.memory = has("memory");
    checks.cpu = has("cpu");
    checks.pids = has("pids");
    checks.leaf_interfaces = own.join("cgroup.kill").is_file()
        && [
            "memory.peak",
            "memory.events.local",
            "memory.max",
            "memory.swap.max",
            "pids.current",
            "pids.peak",
            "pids.max",
            "cpu.stat",
            "cpu.max",
            "cgroup.events",
        ]
        .iter()
        .all(|name| access(own.join(name), Access::READ_OK).is_ok());
}

fn namespace(name: &str) -> bool {
    fs::metadata(format!("/proc/self/ns/{name}")).is_ok()
        && fs::read_to_string(format!("/proc/sys/user/max_{name}_namespaces"))
            .is_ok_and(|s| s.trim().parse::<u64>().is_ok_and(|n| n > 0))
}

fn unprivileged_users() -> bool {
    match fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone") {
        Ok(value) => value.trim() == "1",
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    }
}

fn executable(file: &str) -> bool {
    Path::new(file).is_file() && access(file, Access::EXEC_OK).is_ok()
}

// Refuse a tight host or ancestor before creating a leaf. The workload
// must encounter its own lower ceiling first. Headroom is a point-in-time
// check, so a dedicated, otherwise idle delegation is still required.
fn host_headroom(required: u64) -> bool {
    fs::read_to_string("/proc/meminfo").is_ok_and(|text| {
        text.lines()
            .find_map(|line| line.strip_prefix("MemAvailable:"))
            .and_then(|rest| rest.trim().strip_suffix(" kB"))
            .and_then(|kb| kb.parse::<u64>().ok())
            .is_some_and(|kb| kb >= required / 1024)
    })
}

#[cfg(test)]
pub(in crate::experiment) fn headroom(parent: &Path) -> bool {
    enough(parent, HEADROOM)
}

pub(in crate::experiment) fn enough(parent: &Path, required: u64) -> bool {
    host_headroom(required) && available(parent, Path::new(CGROUP), required)
}

fn ancestor_headroom(parent: &Path) -> bool {
    visible_headroom(parent, Path::new(CGROUP))
}

fn visible_headroom(parent: &Path, root: &Path) -> bool {
    available(parent, root, HEADROOM)
}

fn available(parent: &Path, root: &Path, required: u64) -> bool {
    parent.starts_with(root)
        && parent
            .ancestors()
            .take_while(|p| p.starts_with(root))
            .all(|dir| {
                let limit = match fs::read_to_string(dir.join("memory.max")) {
                    Ok(limit) => limit,
                    // The root of the unified hierarchy has no memory.max.
                    Err(e) => return dir == root && e.kind() == io::ErrorKind::NotFound,
                };

                if limit.trim() == "max" {
                    return true;
                }

                let current = fs::read_to_string(dir.join("memory.current"))
                    .ok()
                    .and_then(|text| text.trim().parse::<u64>().ok());
                limit
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .zip(current)
                    .is_some_and(|(limit, used)| limit.saturating_sub(used) >= required)
            })
}

#[test]
fn reject_a_tight_or_unreadable_ancestor_even_if_the_parent_is_unlimited() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let inherited = root.join("delegation");
    let parent = inherited.join("parent");
    fs::create_dir_all(&parent).unwrap();
    fs::write(parent.join("memory.max"), "max").unwrap();
    assert!(!visible_headroom(&parent, root));
    fs::write(inherited.join("memory.max"), (2 * HEADROOM).to_string()).unwrap();
    let current = inherited.join("memory.current");
    assert!(!visible_headroom(&parent, root));
    fs::write(&current, (HEADROOM + 1).to_string()).unwrap();
    assert!(!visible_headroom(&parent, root));
    fs::write(&current, HEADROOM.to_string()).unwrap();
    assert!(visible_headroom(&parent, root));
    fs::write(root.join("memory.max"), "unknown").unwrap();
    assert!(!visible_headroom(&parent, root));
}
