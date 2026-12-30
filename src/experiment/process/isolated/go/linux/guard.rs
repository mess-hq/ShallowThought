//! The guard is a dedicated subreaper. Its local checkpoints survive
//! owner death, but never grant authority to resume or release a slot.

use super::*;
use crate::experiment::{
    execution::valid_hash,
    process::isolated::artifact::{Artifact, Origin, Pins},
};
use driver::{Phase, Purpose, Reply, Start};
use launch::Progress;
use std::os::unix::fs::PermissionsExt;

pub(in crate::experiment::process::isolated::go) fn run() -> Result<String> {
    let socket = channel::parent(true)?;
    let start: Start = channel::receive(&socket)?;
    let dir = std::env::current_dir()?;
    let lab = dir.parent().ok_or(Error::Lost)?;
    ensure(
        dir.file_name().is_some_and(|n| n == start.claim.as_str())
            && fs::read(dir.join("start.json"))? == serde_json::to_vec(&start)?,
    )?;
    let id = std::process::id();
    channel::reserve(&dir, "guard.json", &id)?;
    channel::subreaper()?;
    let (candidate, tools, imports) = install::identify(lab, &start.candidate.distribution_sha256)?;
    ensure(start.candidate == candidate)?;
    let own = host::membership().ok_or(Error::Lost)?;
    let parent = own.parent().ok_or(Error::Lost)?;
    let cancelled = Arc::new(AtomicBool::new(false));

    for signal in [libc::SIGTERM, libc::SIGINT] {
        signal_hook::flag::register(signal, cancelled.clone())?;
    }

    let boundary = measure::Lab {
        dir: &dir,
        parent,
        owner: &socket,
        tools: &tools,
        imports: &imports,
        start: &start,
        cancel: &cancelled,
    };
    let mut artifact = Handle::new(&candidate)?;
    let outcome = serve(&boundary, &mut artifact);
    artifact.dispose()?;
    ensure(channel::reap()?.is_empty())?;
    channel::reserve(&dir, "disposed.json", &start.claim)?;

    if !timer::connected(&socket) {
        // The independent observer can still collect the final sidecar
        // and this actual exit. No one can acknowledge an absent owner.
        return Ok(String::new());
    }

    outcome?;
    channel::send(&socket, &Reply::Disposed(start.claim))?;
    Ok(String::new())
}

fn serve(lab: &measure::Lab<'_>, artifact: &mut Handle) -> Result<()> {
    let mut next = 1;
    loop {
        // An optional second block can take longer than a single tool
        // phase. Keep the sealed artifact only within the original grant.
        if next == 3 && lab.start.purpose == Purpose::Poll {
            let remaining = lab.start.since().map_or(0, |us| 300_000_000 - us);
            lab.owner
                .set_read_timeout(Some(std::time::Duration::from_micros(
                    remaining.max(1_000_000),
                )))?;
        }

        let Some(phase) = channel::receive::<Option<Phase>>(lab.owner)? else {
            return Ok(());
        };
        ensure(next <= lab.start.phases() && !lab.cancel.load(Ordering::Acquire))?;
        lab.start.since()?;
        verify(lab.start, next, &phase)?;
        let mut ledger = Ledger::new(lab, &phase, next);
        lab.measure(&mut ledger, &phase, artifact)?;
        let done = ledger.current.complete();
        channel::send(lab.owner, &Reply::Result(ledger.current))?;

        // Only a failed build prevents dispatch of fresh, separately
        // bounded trials. The owner decides whether another intent is
        // authorized after verifying this record and its cleanup.
        if (!done && next == 1)
            || lab.start.purpose == Purpose::Cumulative
            || next == lab.start.phases()
        {
            ensure(channel::receive::<Option<Phase>>(lab.owner)?.is_none())?;
            return Ok(());
        }

        next += 1;
    }
}

fn verify(start: &Start, next: usize, phase: &Phase) -> Result<()> {
    let build = next == 1;
    ensure(
        valid_hash(&phase.source)
            && phase.input.is_none() == build
            && phase.artifact.is_none() == build
            && phase.attempt == format!("{}-{next}", start.claim)
            && digest(phase.payload.as_bytes()) == *phase.input.as_ref().unwrap_or(&phase.source)
            && (build || phase.payload.len() <= 4096),
    )?;

    if matches!(start.purpose, Purpose::Cumulative | Purpose::Observation) {
        ensure(
            phase.source == observation::FIXTURE
                && match next {
                    1 => true,
                    2 => observation::View::parse(&phase.payload).is_ok(),
                    3 => phase.payload == observation::OVERFLOW,
                    4 => phase.payload == observation::OWNER,
                    _ => false,
                },
        )?;
    }

    Ok(())
}

pub(super) struct Ledger<'a> {
    dir: &'a Path,
    name: String,
    socket: &'a UnixStream,
    pub current: Row,
    witness: bool,
}

impl<'a> Ledger<'a> {
    fn new(lab: &measure::Lab<'a>, phase: &Phase, next: usize) -> Self {
        Self {
            dir: lab.dir,
            witness: lab.start.purpose == Purpose::Observation && next == 4,
            name: format!("phase-{next}.json"),
            socket: lab.owner,
            current: Row {
                attempt: phase.attempt.clone(),
                input_sha256: phase.input.clone(),
                ..Row::default()
            },
        }
    }

    pub fn save(&self) -> Result<()> {
        channel::save(self.dir, &self.name, &self.current)
    }
}

impl Progress for Ledger<'_> {
    fn row(&mut self) -> Result<&mut Row> {
        Ok(&mut self.current)
    }

    fn started(&mut self) -> Result<()> {
        self.current.step()?.started = true;
        self.persist()
    }

    fn persist(&mut self) -> Result<()> {
        self.save()?;
        channel::send(self.socket, &Reply::Progress(self.current.clone()))?;
        ensure(channel::receive(self.socket)?)
    }

    fn observed(&mut self, bytes: &[u8]) -> Result<()> {
        if self.witness {
            let pid = self.current.step()?.spawned.ok_or(Error::Lost)?;
            channel::save(self.dir, "active.json", &(pid, digest(bytes)))?;
            self.witness = false;
        }

        Ok(())
    }

    fn trace(&self) -> Trace {
        Trace::Bounded
    }
}

pub(super) struct Handle {
    owner: Arc<()>,
    pins: Pins,
    artifact: Option<Artifact>,
}

impl Handle {
    fn new(c: &Candidate) -> Result<Self> {
        Ok(Self {
            owner: Arc::new(()),
            pins: Pins {
                runner: c.executable_sha256.clone(),
                toolchain: c.toolchain.clone(),
                policy: c.sha256()?,
            },
            artifact: None,
        })
    }

    pub fn seal(&mut self, phase: &Phase, dir: &Path, linked: &Path, sha: &str) -> Result<()> {
        ensure(self.artifact.is_none())?;
        let origin = Origin {
            build: &phase.attempt,
            source_sha256: &phase.source,
            pins: &self.pins,
            owner: &self.owner,
        };
        let artifact = Artifact::seal(linked, dir, &origin)?;
        ensure(artifact.sha256() == sha)?;
        self.artifact = Some(artifact);
        Ok(())
    }

    pub fn stage(&self, phase: &Phase, claim: &str, dir: &Path) -> Result<PathBuf> {
        let artifact = self.artifact.as_ref().ok_or(Error::Lost)?;
        let build = format!("{claim}-1");
        let origin = Origin {
            build: &build,
            source_sha256: &phase.source,
            pins: &self.pins,
            owner: &self.owner,
        };
        let sha = phase.artifact.as_deref().ok_or(Error::Damaged)?;
        artifact.admit(&origin, sha).map_err(|_| Error::Damaged)?;
        let path = dir.join("image");
        fs::copy(artifact.path(), &path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500))?;
        ensure(file_sha256(&path)? == sha)?;
        Ok(path)
    }

    fn dispose(self) -> Result<()> {
        if let Some(artifact) = self.artifact {
            artifact.dispose()?;
        }

        Ok(())
    }
}
