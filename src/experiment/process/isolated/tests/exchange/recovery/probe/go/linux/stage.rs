//! Explicit, trusted, unmeasured preparation. The candidate is inert. The
//! observer only reads the staged tree and a separately supplied selection.

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use super::*;

const DISTRIBUTION: &str = "go1.27.4.linux-arm64.tar.gz";

pub(in super::super) fn prepare(lab: &Path, trusted: &str, fixture: Fixture) -> Result<String> {
    let lab = private(lab)?;
    let archive = lab.join(DISTRIBUTION);

    // Check the proposed delegation before unpacking anything. Observation
    // will still need a new unit, fresh checks and a separate selection.
    if fixture == Fixture::Output {
        let (checks, _) = capabilities();

        for reason in checks.missing() {
            println!("BLOCKED · {reason} · 0 workload starts");
        }

        ensure(checks.missing().is_empty() && rustix::param::page_size() as u64 == PAGE)?;
    }

    ensure(
        std::env::consts::ARCH == "aarch64"
            && fixture.reviewed()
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
    let (candidate, _) = identify(&lab, trusted, fixture)?;
    ensure(candidate.valid())?;
    let bytes = serde_json::to_vec(&candidate)?;
    let mut file = fs::File::create_new(lab.join("candidate.json"))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::File::open(&lab)?.sync_all()?;
    Ok(format!(
        "Candidate only · no observation authorized · 0 workload starts\nCandidate SHA-256 {}\nPolicy SHA-256 {}\nExecutable SHA-256 {}\nRevision {}\n",
        digest(&bytes),
        hash(&candidate.policy)?,
        candidate.build.executable_sha256,
        candidate.build.revision
    ))
}

pub(super) fn private(lab: &Path) -> Result<PathBuf> {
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

fn protect(root: &Path, set: bool) -> Result<()> {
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

fn identify(lab: &Path, distribution: &str, fixture: Fixture) -> Result<(Candidate, Toolchain)> {
    ensure(rustix::param::page_size() as u64 == PAGE)?;
    let root = lab.join("tools");
    protect(&root, false)?;
    let tools = Toolchain::open(&root)?;
    // Keep the guest identifier and private paths out of portable evidence.
    // A second directory with copied tools is not the selected lab.
    let machine = fs::read_to_string("/etc/machine-id")?;
    let id = machine.trim();
    ensure(id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let meta = fs::metadata(lab)?;
    let instance_sha256 = hash(&("st-go-lab-v1", id, meta.dev(), meta.ino(), lab))?;
    let candidate = Candidate {
        instance_sha256,
        build: probe::build()?,
        kernel: fs::read_to_string("/proc/sys/kernel/osrelease")?
            .trim()
            .into(),
        arch: std::env::consts::ARCH.into(),
        distribution_sha256: distribution.into(),
        toolchain: tools.identity().into(),
        importcfg: Product::of_bytes(tools.imports()?.as_bytes()),
        files: tools.inventory().clone(),
        policy: fixture.policy(),
    };
    Ok((candidate, tools))
}

pub(super) fn selected(
    lab: &Path,
    trusted: &str,
    fixture: Fixture,
) -> Result<(Selection, Candidate, Toolchain)> {
    let lab = private(lab)?;
    let raw = read(&lab.join("selection.json"))?;
    ensure(digest(&raw) == trusted)?;
    let selection: Selection = serde_json::from_slice(&raw)?;
    ensure(hash(&selection)? == trusted && valid_hash(&selection.observation))?;
    let listing = read(&lab.join("candidate.json"))?;
    ensure(selection.candidate_sha256 == digest(&listing))?;
    let candidate: Candidate = serde_json::from_slice(&listing)?;
    ensure(
        candidate.valid()
            && candidate.policy.fixture() == fixture
            && selection.candidate_sha256 == hash(&candidate)?
            && selection.executable_sha256 == candidate.build.executable_sha256
            && selection.revision == candidate.build.revision
            && selection.policy_sha256 == hash(&candidate.policy)?,
    )?;
    ensure(fs::symlink_metadata(lab.join(DISTRIBUTION))?.is_file())?;
    let distribution = file_sha256(&lab.join(DISTRIBUTION))?;
    let (actual, tools) = identify(&lab, &distribution, fixture)?;
    ensure(candidate == actual)?;
    Ok((selection, candidate, tools))
}
