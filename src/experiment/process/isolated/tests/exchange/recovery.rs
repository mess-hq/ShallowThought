//! Durable ownership rehearsal for the fixed shell doubles only. No product
//! database, draft, provider, new runner policy or command participates.

mod damage;
mod history;
mod journal;
mod losses;
mod probe;
mod process;

use std::cell::RefCell;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use super::assignment::{CONTROLS, THREE, correct, freeze};
use super::*;
use crate::experiment::{private_dir, store::now_ms};
use history::{Disposal, Fact, Receipt};
use journal::{SimulatedCleanup, Snapshot, Writer};

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
enum Error {
    #[error(transparent)]
    Guard(crate::experiment::process::go::Error),
    #[error("another owner or unconfirmed cleanup")]
    Held,
    #[error("attempt already reserved")]
    Spent,
    #[error("no authority over this assignment")]
    Lost,
    #[error("inconsistent rehearsal state")]
    Damaged,
    #[error("no receipt for {0}")]
    Awaiting(String),
    #[error("simulated interruption")]
    Interrupted,
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Data(#[from] serde_json::Error),
    #[error(transparent)]
    Checker(#[from] controls::Error),
    #[error(transparent)]
    Host(#[from] Failed),
}

impl From<crate::experiment::process::go::Error> for Error {
    fn from(error: crate::experiment::process::go::Error) -> Self {
        use crate::experiment::process::go::Error as Guard;
        match error {
            #[cfg(target_os = "linux")]
            Guard::Interrupted => Self::Interrupted,
            Guard::Lost => Self::Lost,
            Guard::Held => Self::Held,
            Guard::Damaged => Self::Damaged,
            Guard::Io(e) => Self::Io(e),
            other => Self::Guard(other),
        }
    }
}

enum Point<'a> {
    Intent(&'a str),
    Returned(i64, &'a str, &'a Receipt),
    Recorded(&'a str),
    Saved,
}

/// A new host gets an empty in-memory ledger and its own disposable tree.
fn fixture(dir: &Path, source: &str) -> (Host<Double>, tempfile::TempDir) {
    let bench = Bench::at(private_dir(dir).unwrap(), &[source]);
    let host = Host::over(bench.runner, source, [bench.limits; 2], bench.deadline);
    (host, bench.root)
}

fn assignment(host: &Host<Double>, controls: &[Control<'_>], prefix: &str) -> Evidence {
    freeze(controls, host.selection(), ("double", &host.source), prefix).unwrap()
}

/// The in-memory artifact belongs to exactly this invocation. There is no
/// entry point that accepts a previous assignment's home or digest to run.
fn execute(
    dir: &Path,
    mut host: Host<Double>,
    evidence: Evidence,
    mut pause: impl FnMut(Point<'_>) -> Result<()>,
) -> Result<Replay> {
    let failure = witness(dir, &host)?;

    for id in evidence.attempts() {
        host.runner.unused(id).map_err(Failed::from)?;
    }

    let home = host.runner.home().to_owned();
    let deadline = now_ms().map_err(|_| Error::Damaged)?
        + host
            .deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u64;
    let mut writer = Writer::open(dir)?;
    let owner = writer.claim(
        evidence.frozen(&host.selection(), &host.source)?,
        home.as_os_str().as_bytes().to_vec(),
        deadline,
    )?;
    let journal = Rc::new(RefCell::new(writer));
    let at_start = Rc::clone(&journal);

    on_start(&host, Rc::clone(&failure), move |group| {
        at_start
            .borrow_mut()
            .checkpoint(owner, Fact::Started(group))
    });

    let save = |fact| journal.borrow_mut().checkpoint(owner, fact);
    let (bytes, live) = evidence.submit(&mut Ledger::default(), |request, input| {
        let id = request.attempt;
        save(Fact::Dispatch(id.into()))?;
        pause(Point::Intent(id))?;
        let delivered = host.dispatch(request, input)?;

        if let Some(error) = failure.take() {
            return Err(error);
        }

        let receipt = Receipt::copy(&delivered)?;
        pause(Point::Returned(owner, id, &receipt))?;
        save(Fact::Received(Box::new(receipt)))?;
        pause(Point::Recorded(id))?;
        Ok(delivered)
    })?;

    save(Fact::Bundle(
        String::from_utf8(bytes).map_err(|_| Error::Damaged)?,
    ))?;
    pause(Point::Saved)?;

    let disposal = match host.built.take().map(|(_, artifact)| artifact.dispose()) {
        None => Disposal::NoArtifact,
        Some(Ok(())) => Disposal::Released,
        Some(Err(_)) => Disposal::Failed,
    };

    save(Fact::Disposal(disposal))?;
    let settled = host.runner.blocked().is_none();
    drop(host);
    save(Fact::Cleaned(settled && !home.try_exists().unwrap_or(true)))?;
    Ok(live)
}

/// This independent witness counts spawns, even if SQLite never learns of
/// one. Command construction would count launches that didn't happen.
fn witness(dir: &Path, host: &Host<Double>) -> Result<Rc<Cell<Option<Error>>>> {
    let witness = fs::OpenOptions::new()
        .append(true)
        .open(dir.join("starts"))?;
    let failure = Rc::new(Cell::new(None));

    on_start(host, Rc::clone(&failure), move |group| {
        (&witness).write_all(&group.to_ne_bytes())?;
        Ok(())
    });

    Ok(failure)
}

fn on_start(
    host: &Host<Double>,
    failed: Rc<Cell<Option<Error>>>,
    save: impl Fn(i32) -> Result<()> + 'static,
) {
    let cancel = Arc::clone(&host.cancel);
    let observe = host.runner.backend().hook.take();

    host.hook(move |event| {
        if let Event::Started(pid) = event
            && let Err(error) = save(pid.as_raw_nonzero().get())
        {
            cancel.store(true, Ordering::Release);
            failed.set(Some(error));
        }

        if let Some(observe) = &observe {
            observe(event);
        }
    });
}

fn starts(dir: &Path) -> Vec<i32> {
    let bytes = fs::read(dir.join("starts")).unwrap();
    let (groups, partial) = bytes.as_chunks::<4>();
    assert!(partial.is_empty());
    groups.iter().copied().map(i32::from_ne_bytes).collect()
}

fn new_slot() -> tempfile::TempDir {
    let root = private_dir(&std::env::temp_dir()).unwrap();
    journal::create(root.path()).unwrap();
    fs::File::create_new(root.path().join("starts")).unwrap();
    root
}

fn run(dir: &Path, controls: &[Control<'_>], prefix: &str) -> Result<Replay> {
    let (host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, controls, prefix);
    execute(dir, host, evidence, |_| Ok(()))
}
