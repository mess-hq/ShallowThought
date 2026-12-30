//! The trusted project adapter is local operator material. No command,
//! path or option from a proposal, provider or socket reaches exec.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::process::Command;
use std::time::{Duration, Instant};

use super::*;
use crate::experiment::{
    evaluate::Object,
    execution::valid_hash,
    private_dir,
    process::{Capture, Local, Running, Status, sample_time},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super::super) struct Setup {
    pub version: u32,
    pub collector_sha256: String,
    pub sweep_revision: String,
    pub sweep_sha256: String,
    pub gdu_revision: String,
    pub gdu_sha256: String,
    pub sampler_sha256: String,
    pub tree_sha256: String,
    pub wide_sha256: String,
    pub host: String,
    pub permissions: String,
    pub filesystem: String,
    pub cache_state: String,
    pub summary_scope: String,
    pub workers: u16,
    pub samples_per_scan: u32,
    pub scan_ms: u64,
    pub total_ms: u64,
}

impl Setup {
    pub fn validate(&self) -> Result<()> {
        let names = [
            &self.host,
            &self.permissions,
            &self.filesystem,
            &self.cache_state,
            &self.summary_scope,
        ];
        let hashes = [
            &self.collector_sha256,
            &self.sweep_sha256,
            &self.gdu_sha256,
            &self.sampler_sha256,
            &self.tree_sha256,
            &self.wide_sha256,
        ];
        ensure(
            self.version == 1
                && hex(&self.sweep_revision, 40)
                && hex(&self.gdu_revision, 40)
                && hashes.iter().all(|s| valid_hash(s))
                && self.tree_sha256 != self.wide_sha256
                && self.sweep_sha256 != self.gdu_sha256
                && names.iter().all(|s| {
                    !s.trim().is_empty()
                        && s.len() <= 128
                        && s.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                })
                && (1..=256).contains(&self.workers)
                && (1..=1_000_000).contains(&self.samples_per_scan)
                && (1..=120_000).contains(&self.scan_ms)
                && (self.scan_ms..=go::WINDOW_MS).contains(&self.total_ms),
            "invalid build, fixture, sampling or budget terms in collection.json",
        )
    }
}

pub(in super::super::super) enum Scan {
    Unstarted(Status),
    Settled(Capture),
    Unsettled(Capture),
}

pub(in super::super::super) trait Collect {
    fn scan(&self, request: &[u8], local: Local<'_>) -> Scan;
}

pub(super) struct Collector {
    pub setup: Setup,
    image: Vec<u8>,
}

impl Collector {
    pub fn open(home: &Path) -> Result<Self> {
        let unavailable = || {
            Failure::Experiment(
                "need a private, operator-pinned collection.json and collector in THO_HOME",
            )
        };

        let bytes = read(&home.join("collection.json"), 16 * 1024).map_err(|_| unavailable())?;
        let Object(setup) =
            serde_json::from_slice::<Object<Setup>>(&bytes).map_err(|_| unavailable())?;
        setup.validate()?;
        let image = read(&home.join("collector"), 64 * 1024 * 1024).map_err(|_| unavailable())?;
        ensure(
            image.starts_with(b"\x7fELF\x02\x01")
                && image.get(18..20) == Some(&[183, 0])
                && digest(&image) == setup.collector_sha256,
            "collector image changed or unsupported",
        )?;
        Ok(Self { setup, image })
    }

    fn launch(&self, request: &[u8], local: &Local<'_>) -> std::result::Result<Running, Status> {
        let scratch = private_dir(local.home())?;
        let mut input = tempfile::tempfile_in(local.home())?;
        input.write_all(request)?;
        input.rewind()?;

        // Execute a private snapshot of the exact approved image. Replacing
        // the operator's file after admission cannot redirect this grant.
        let path = local.home().join("collector");
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o500)
            .open(&path)?
            .write_all(&self.image)?;
        let file = File::open(&path)?;
        fs::remove_file(&path)?;
        let mut command = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()));
        command.env_clear().current_dir(scratch.path());
        local.launch_private(&mut command, scratch, input)
    }
}

impl Collect for Collector {
    fn scan(&self, request: &[u8], mut local: Local<'_>) -> Scan {
        let running = match self.launch(request, &local) {
            Ok(started) => started,
            Err(status) => return Scan::Unstarted(status),
        };

        match local.collect_observed(running) {
            Ok((capture, _)) => Scan::Settled(capture),
            Err(loss) => Scan::Unsettled(Capture {
                status: Status::Io(loss.error.to_string()),
                stdout: loss.stdout,
                stderr: loss.stderr,
            }),
        }
    }
}

pub(super) fn scan_deadline(
    window: &std::ops::Range<u64>,
    elapsed: impl FnOnce() -> u64,
    instant: impl FnOnce() -> Instant,
) -> Option<Instant> {
    let (now, start) = sample_time(elapsed, instant);
    window
        .contains(&now)
        .then(|| start + Duration::from_micros(window.end - now))
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;

    if !meta.is_file()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.nlink() != 1
        || meta.mode() & 0o7077 != 0
        || meta.len() > limit
    {
        return Err(io::Error::other("unsafe collector input"));
    }

    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;

    if bytes.len() as u64 != meta.len() {
        return Err(io::Error::other("changed collector input"));
    }

    Ok(bytes)
}
