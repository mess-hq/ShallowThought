//! Trusted, unmeasured preparation. No user source or fixture enters the
//! standard library cache. Observation requires separate approval.

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use super::super::{
    policy::RELEASE,
    recipe::{LIST, package, setup_environment},
};
use super::*;
use crate::experiment::{execution::valid_hash, process::isolated::toolchain};

pub(in crate::experiment) const DISTRIBUTION: &str = "go1.27.4.linux-arm64.tar.gz";

pub(in crate::experiment) fn prepare(lab: &Path, trusted: &str) -> Result<()> {
    let archive = lab.join(DISTRIBUTION);
    ensure(
        std::env::consts::ARCH == "aarch64"
            && valid_hash(trusted)
            && !rustix::process::geteuid().is_root()
            && fs::symlink_metadata(&archive)?.is_file()
            && file_sha256(&archive)? == trusted,
    )?;
    let setup = lab.join("preparation");
    fs::create_dir(&setup)?;
    let unpack = Command::new("/usr/bin/tar")
        .current_dir(&setup)
        .env_clear()
        .arg("-xzf")
        .arg(archive)
        .stdin(Stdio::null())
        .status()?;
    ensure(unpack.success())?;
    let distribution = setup.join("go");
    ensure(
        fs::read_to_string(distribution.join("VERSION"))?
            .lines()
            .next()
            == Some("go1.27.4"),
    )?;
    let cache = setup.join("cache");
    fs::create_dir(&cache)?;
    let listed = Command::new(distribution.join("bin/go"))
        .current_dir(&setup)
        .env_clear()
        .envs(setup_environment(setup.to_str().ok_or(Error::Damaged)?))
        .args(LIST)
        .stdin(Stdio::null())
        .output()?;
    ensure(listed.status.success())?;
    let tools = lab.join("tools");
    fs::create_dir(&tools)?;
    fs::write(tools.join("VERSION"), format!("{RELEASE}\n"))?;

    for tool in [toolchain::COMPILE, toolchain::LINK] {
        let source = distribution.join("pkg/tool/linux_arm64").join(tool);
        fs::copy(source, tools.join(tool))?;
    }

    let listing = str::from_utf8(&listed.stdout).map_err(|_| Error::Damaged)?;

    for line in listing.lines().filter(|line| !line.is_empty()) {
        let (import, file) = line.split_once('=').ok_or(Error::Damaged)?;
        let archive = Path::new(file).canonicalize()?;
        ensure(package(import) && archive.starts_with(&cache) && archive.is_file())?;
        let path = tools.join("std").join(format!("{import}.a"));
        fs::create_dir_all(path.parent().ok_or(Error::Damaged)?)?;
        ensure(!path.try_exists()?)?;
        fs::copy(archive, path)?;
    }

    protect(&tools, true)?;
    Ok(())
}

pub(in crate::experiment) fn private(lab: &Path) -> Result<PathBuf> {
    let root = lab.canonicalize()?;
    let meta = fs::symlink_metadata(lab)?;
    ensure(
        root == lab
            && meta.is_dir()
            && meta.mode() & 0o077 == 0
            && meta.uid() == rustix::process::geteuid().as_raw()
            && root.to_str().is_some_and(|p| {
                p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
            }),
    )?;
    Ok(root)
}

pub(in crate::experiment) fn protect(root: &Path, set: bool) -> Result<()> {
    let meta = fs::symlink_metadata(root)?;
    let executable = root.ends_with(toolchain::COMPILE) || root.ends_with(toolchain::LINK);

    let mode = if meta.is_dir() || executable {
        0o500
    } else {
        0o400
    };

    ensure(meta.uid() == rustix::process::geteuid().as_raw())?;

    if meta.is_dir() {
        for entry in fs::read_dir(root)? {
            protect(&entry?.path(), set)?;
        }
    } else {
        ensure(meta.is_file() && meta.nlink() == 1)?;
    }

    if set {
        fs::set_permissions(root, fs::Permissions::from_mode(mode))?;
    } else {
        ensure(meta.mode() & 0o7777 == mode)?;
    }

    Ok(())
}
