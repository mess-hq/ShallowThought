//! A trusted native scanner has the operator's permissions. Its image,
//! arguments, environment and dataset are independent of evaluator output.

use std::cell::OnceCell;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::*;
use crate::experiment::{
    private_dir,
    process::{Capture, Local, Running, Status},
};
use collector::{Scan, read};

impl Setup {
    // This is an operator attestation of the offline builds. Reconstruct it
    // from the approved recipe and the three pins even on a cold read.
    pub(super) fn manifest(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&serde_json::json!({
            "revision":REVISION,
            "tree":"6e515165b00ae9e68a191a9f4b6aef7f2a153ba8",
            "cargo_lock":"c998001cbd2d65ee23128543972254bc636c929438ab02ff36cd3eb75c53fb1d",
            "rustc":self.rustc,
            "target":"aarch64-unknown-linux-gnu",
            "command":"cargo build --locked --offline --release --bin sweep",
            "coordinator":[
                "b2b2b8e9114d16e02eeb4fa1e49c8d4836e0dcf8e731c6840761b8e0583e286f",
                "bb863b1656d82273d932574ae19bcc8acc339a9a93e26039646bcbd10858db53",
                "eeedcc58caaae1e43bacbb0affa3d408d84228f4183fcd79a19acc4064a0ca85"
            ],
            "poll_us":[50,10,25],
            "executables":[self.stock_sha256,self.ten_sha256,self.twenty_five_sha256],
        }))?)
    }
}

struct Image {
    bytes: Vec<u8>,
    snapshot: OnceCell<File>,
}

impl Image {
    // The warm-up and all scored launches of a build use the very same
    // inode. Writing another executable per trial would perturb the cache.
    fn executable(&self, home: &Path) -> io::Result<&File> {
        if let Some(file) = self.snapshot.get() {
            return Ok(file);
        }

        let file = collector::snapshot(home, &self.bytes)?;
        Ok(self.snapshot.get_or_init(|| file))
    }
}

pub(in super::super) struct Images {
    images: BTreeMap<u8, Image>,
    root: PathBuf,
    identity: (u64, u64),
}

impl Images {
    pub(in super::super) fn open(home: &Path, setup: &Setup) -> Result<Self> {
        Self::read_from(&home.join("poll-v1"), setup)
    }

    pub(super) fn read_from(dir: &Path, setup: &Setup) -> Result<Self> {
        let unavailable =
            |_: io::Error| Failure::Experiment("missing or unsafe shorter-poll material");
        let meta = fs::symlink_metadata(dir).map_err(unavailable)?;
        ensure(
            cfg!(all(target_os = "linux", target_arch = "aarch64"))
                && meta.is_dir()
                && meta.uid() != 0
                && meta.uid() == rustix::process::geteuid().as_raw()
                && meta.mode() & 0o7777 == 0o700
                && read(&dir.join("builds.json"), 4096).map_err(unavailable)?
                    == setup.manifest()?,
            "need the reviewed private Linux ARM64 build manifest",
        )?;

        let mut images = BTreeMap::new();

        for (poll, name) in [(50, "stock-50"), (10, "cap-10"), (25, "cap-25")] {
            let image = read(&dir.join(name), 64 * 1024 * 1024).map_err(unavailable)?;
            ensure(
                image.starts_with(b"\x7fELF\x02\x01")
                    && image.get(18..20) == Some(&[183, 0])
                    && Some(digest(&image).as_str()) == setup.image(poll),
                "changed or unsupported Sweep executable",
            )?;
            images.insert(
                poll,
                Image {
                    bytes: image,
                    snapshot: OnceCell::new(),
                },
            );
        }

        let root = dir.join("tree");
        let identity = fixture::verify(&root, setup).map_err(unavailable)?;
        Ok(Self {
            images,
            root,
            identity,
        })
    }

    pub(in super::super) fn intact(&self, setup: &Setup) -> bool {
        fixture::verify(&self.root, setup).is_ok_and(|identity| identity == self.identity)
    }

    pub(in super::super) fn scan(
        &self,
        setup: &Setup,
        request: &[u8],
        mut local: Local<'_>,
    ) -> Scan {
        let (running, poll, executable_sha256) = match self.launch(setup, request, &local) {
            Ok(started) => started,
            Err(status) => return Scan::Unstarted(status),
        };

        match local.collect_measured(running) {
            Ok((capture, usage)) => Scan::Measured(
                capture,
                Measurement {
                    request_sha256: digest(request),
                    executable_sha256,
                    tree_sha256: setup.tree_sha256.clone(),
                    poll,
                    usage,
                },
            ),
            Err(loss) => Scan::Unsettled(Capture {
                status: Status::Io(loss.error.to_string()),
                stdout: loss.stdout,
                stderr: loss.stderr,
            }),
        }
    }

    fn launch(
        &self,
        setup: &Setup,
        bytes: &[u8],
        local: &Local<'_>,
    ) -> std::result::Result<(Running, u8, String), Status> {
        let invalid = || Status::Io("invalid shorter-poll request or fixture".into());
        let request: Request = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        let meta = fixture::root_identity(&self.root, setup)?;

        if (meta.dev(), meta.ino()) != self.identity
            || request.setup_sha256 != hash(setup).map_err(|_| invalid())?
            || request.index >= SCANS
            || !matches!(request.cap, 10 | 25)
            || request.poll != ceiling(request.cap, request.index)
        {
            return Err(invalid());
        }

        let image = self.images.get(&request.poll).ok_or_else(invalid)?;
        let sha = setup.image(request.poll).ok_or_else(invalid)?.to_owned();
        let scratch = private_dir(local.home())?;
        let file = image.executable(local.home())?;
        let mut command = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()));
        command
            .env_clear()
            .current_dir(scratch.path())
            .arg("scan")
            .arg(&self.root)
            .args(["--json", "--no-progress", "--depth", "0", "--workers", "4"]);
        let running = local.launch_private(&mut command, scratch, Stdio::null())?;
        Ok((running, request.poll, sha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::FileExt;

    #[test]
    fn warmup_and_scored_trials_share_the_unlinked_snapshot() {
        let home = tempfile::tempdir().unwrap();
        let image = Image {
            bytes: b"first".to_vec(),
            snapshot: OnceCell::new(),
        };
        let file = image.executable(home.path()).unwrap();
        assert_eq!(file.metadata().unwrap().nlink(), 0);
        let id = file.metadata().unwrap().ino();
        home.close().unwrap();
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("collector"), b"other").unwrap();
        let next = image.executable(other.path()).unwrap();
        assert_eq!(id, next.metadata().unwrap().ino());
        let mut buf = [0; 5];
        next.read_exact_at(&mut buf, 0).unwrap();
        assert_eq!(&buf, b"first");
    }
}
