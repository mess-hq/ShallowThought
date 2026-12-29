//! A trusted operator records a reviewed report digest outside the
//! writable home. No success here consumes a grant or creates a pin.

use rustix::process::geteuid;
use std::os::unix::fs::MetadataExt;

use super::*;
use crate::experiment::{
    execution::valid_hash,
    process::isolated::toolchain::{self, Toolchain},
};

const PIN: &str = "/etc/shallowthought/sweep-arm64-v1.sha256";
const MISSING: &str = "No reviewed Linux ARM64 installation for this private THO_HOME. Keep the runner closed pending independent review of all four checks";
const CHANGED: &str = "Cannot match this home, executable, toolchain or boundary to the reviewed report. Recheck the installation";

pub(in crate::experiment) fn reviewed(home: &Path) -> std::result::Result<Selection, &'static str> {
    if std::env::consts::ARCH != "aarch64" {
        return Err(UNSUPPORTED);
    }

    let pin = review_pin().map_err(|_| MISSING)?;
    let lab = lab(home).map_err(|_| CHANGED)?;
    let selection = observation::replay(&lab.join("report.json"), &pin).map_err(|_| CHANGED)?;
    available(&lab, &selection.candidate).map_err(|e| match e {
        Error::Blocked(why) => why,
        _ => CHANGED,
    })?;
    Ok(selection)
}

fn review_pin() -> Result<String> {
    for name in ["/etc", "/etc/shallowthought", PIN] {
        let meta = fs::symlink_metadata(name)?;
        ensure(
            meta.uid() == 0
                && meta.mode() & 0o022 == 0
                && if name == PIN {
                    meta.is_file() && meta.len() <= 65
                } else {
                    meta.is_dir()
                },
        )?;
    }

    let pin = fs::read_to_string(PIN)?;
    let sha = pin.strip_suffix('\n').unwrap_or(&pin);
    ensure(valid_hash(sha))?;
    Ok(sha.to_owned())
}

pub(super) fn lab(home: &Path) -> Result<PathBuf> {
    let home = stage::private(home)?;
    stage::private(&home.join("go-boundary-v1"))
}

pub(super) fn available(lab: &Path, candidate: &Candidate) -> Result<PathBuf> {
    let (_, parent) = preflight(None)?;
    let (actual, _, _) = identify(lab, &candidate.distribution_sha256)?;
    ensure(actual == *candidate)?;
    Ok(parent)
}

pub(super) fn preflight(save: Option<&Path>) -> Result<(observation::Readiness, PathBuf)> {
    use rustix::process::{Resource, getrlimit};

    let (host, parent) = host::inspect();
    let policy = Policy::proposed();
    let readings = observation::Readiness {
        host,
        unprivileged_release: std::env::consts::ARCH == "aarch64"
            && !cfg!(debug_assertions)
            && !geteuid().is_root(),
        page_bytes: rustix::param::page_size() as u64,
        headroom: parent
            .as_deref()
            .is_some_and(|p| host::enough(p, policy.headroom)),
        network_namespace: fs::metadata("/proc/self/ns/net").is_ok()
            && fs::read_to_string("/proc/sys/user/max_net_namespaces")
                .is_ok_and(|n| n.trim().parse::<u64>().is_ok_and(|v| v > 0)),
        seccomp: fs::read_to_string("/proc/sys/kernel/seccomp/actions_avail")
            .is_ok_and(|s| s.split_whitespace().any(|a| a == "errno")),
        image_descriptor: getrlimit(Resource::Nofile).current.is_none_or(|n| n > 256),
    };

    if let Some(lab) = save {
        channel::reserve(lab, "preflight.json", &readings)?;
    }

    if let Some(why) = readings.missing() {
        return Err(Error::Blocked(why));
    }

    Ok((
        readings,
        parent.ok_or(Error::Blocked("no delegated parent"))?,
    ))
}

pub(super) fn identify(lab: &Path, distribution: &str) -> Result<(Candidate, Toolchain, String)> {
    let root = lab.join("tools");
    stage::protect(&root, false)?;
    let tools = Toolchain::open(&root)?;
    let imports = observation::imports(tools.inventory())?;
    let machine = fs::read_to_string("/etc/machine-id")?;
    let id = machine.trim();
    ensure(id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let meta = fs::metadata(lab)?;
    let instance = digest(&serde_json::to_vec(&(
        "sweep-home-v1",
        id,
        meta.dev(),
        meta.ino(),
        lab,
    ))?);
    let helpers = [host::MOUNT, host::UMOUNT].map(|path| file_sha256(Path::new(path)));
    let helpers = helpers.into_iter().collect::<io::Result<Vec<_>>>()?;
    let candidate = Candidate {
        target: TARGET.into(),
        revision: env!("THO_BUILD_COMMIT").into(),
        executable_sha256: file_sha256(Path::new("/proc/self/exe"))?,
        kernel: fs::read_to_string("/proc/sys/kernel/osrelease")?
            .trim()
            .into(),
        instance_sha256: instance,
        distribution_sha256: distribution.into(),
        helpers_sha256: digest(&serde_json::to_vec(&helpers)?),
        toolchain: tools.identity().into(),
        compiler_sha256: tools.sha256(toolchain::COMPILE).into(),
        linker_sha256: tools.sha256(toolchain::LINK).into(),
        imports_sha256: digest(imports.as_bytes()),
        policy: Policy::proposed(),
    };
    candidate.verify()?;
    Ok((candidate, tools, imports))
}
