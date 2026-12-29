//! Would this evaluator have caught a bad observation? Compiled only inside
//! the library tests, so no command can reach a rehearsal.

mod domain;
mod originals;
mod rehearse;
mod tests;
mod wrapper;

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;

use super::bundle::digest;
use super::controls::{self, Delivery, Evidence, Execution, Format, Ledger, Pins, Replay, Request};
use super::escape::diagnostic;
pub(super) use domain::Fixture;
use domain::{DOMAINS, Domain};
use originals::Reading;
use rehearse::{Go, verify_recorded_recipe};

/// The committed rehearsal. Its digest lives here, apart from the files.
const RECORDED: &str = "examples/evaluator-controls/recorded";
const RECORDED_SHA256: &str = "20a307389220d9e4d6b8cbcb2946f76d8c01d4ac6a8198c0df68e433c63308ec";
const SUMS: &str = "SHA256SUMS";
const ORIGINALS: &str = "originals";
const WRAPPER: &str = "examples/evaluator-controls/run.sh";

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("a reviewed file differs from its pinned SHA-256")]
    Drift,
    #[error("the Go build recipe differs from its pinned SHA-256")]
    Recipe,
    #[error("no working go on PATH. The real rehearsal stays open")]
    NoGo,
    #[error(
        "child cleanup unconfirmed. Rehearsal stopped. Workspace retained at {workspace:?}. {source}"
    )]
    Cleanup {
        workspace: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("{cause}. Partial result saved. Replay with {command}")]
    Partial { cause: Box<Error>, command: String },
    #[error("{cause}replay unavailable. {source}")]
    Unavailable { cause: String, source: Box<Error> },
    #[error("{0} is not as expected")]
    Invalid(&'static str),
    #[error(transparent)]
    Controls(#[from] controls::Error),
    #[error(transparent)]
    Data(#[from] serde_json::Error),
    #[error(transparent)]
    File(#[from] std::io::Error),
}

/// Everything one rehearsal kept, checked against one digest.
struct Saved {
    replays: Vec<(&'static Domain, Replay)>,
    originals: Vec<Reading>,
}

impl Saved {
    fn open(dir: &Path, trusted: &str) -> Result<Self> {
        let sums = fs::read_to_string(dir.join(SUMS))?;

        if digest(sums.as_bytes()) != trusted {
            return Err(controls::Error::Untrusted.into());
        }

        let mut lines = sums.lines();

        let mut next = |name: &str| {
            let name = file(name);
            let sha256 = lines
                .next()
                .and_then(|line| line.strip_suffix(&name)?.strip_suffix("  "))
                .ok_or(Error::Invalid(SUMS))?;
            Ok::<_, Error>((fs::read(dir.join(&name))?, sha256))
        };

        let mut ledger = Ledger::default();
        let mut replays = Vec::new();
        let mut execution = None;

        for domain in &DOMAINS {
            let (bytes, sha256) = next(domain.name)?;
            let replay = controls::replay_with(&bytes, sha256, &mut ledger)?;

            // The filename selects a slot. Only its approved plan identifies
            // the domain, even when an older set of controls is replayed.
            if replay.plan_sha256 != domain.plan.sha256 {
                return Err(Error::Invalid("recorded plan for this domain"));
            }

            if execution.get_or_insert_with(|| replay.execution.clone()) != &replay.execution {
                return Err(Error::Invalid("rehearsal provenance"));
            }

            verify_recorded_recipe(&replay.execution)?;
            replays.push((domain, replay));
        }

        let (bytes, sha256) = next(ORIGINALS)?;
        let execution = execution.ok_or(Error::Invalid("empty rehearsal"))?;
        let originals = originals::replay(&bytes, sha256, &execution, &mut ledger)?;

        match lines.next() {
            Some(_) => Err(Error::Invalid(SUMS)),
            None => Ok(Self { replays, originals }),
        }
    }
}

/// Reconstruct the catalog in tests from the original file and suite pins.
/// No program roster or recording participates.
pub(super) fn catalog_inputs() -> impl Iterator<Item = (&'static str, &'static str)> {
    DOMAINS.iter().map(|domain| {
        let suite = domain.suite().unwrap();
        let reviewed = super::reviewed_controls::matching(&suite.plan_sha256()).unwrap();
        assert_eq!(suite.sha256().unwrap(), reviewed.suite_sha256);
        (domain.plan.read().unwrap(), domain.cases.read().unwrap())
    })
}

/// Run every pinned program on every record, then judge only what was saved.
fn rehearse(out: &Path) -> Result<String> {
    let mut go = Go::find()?;
    // Ask Go for its version first. Without an answer nothing is created.
    let pins = go.pins()?;
    // A fresh namespace keeps even identical inputs in separate rehearsals
    // from sharing an attempt ID. This is an identifier, not a trust anchor.
    let prefix = format!("{:016x}-", RandomState::new().hash_one(()));
    rehearse_with(out, &mut go, &pins, &prefix, Go::dispatch)
}

fn rehearse_with(
    out: &Path,
    go: &mut Go,
    pins: &Pins,
    prefix: &str,
    mut dispatch: impl FnMut(&mut Go, &Pins, Request<'_>, &str) -> Result<Delivery>,
) -> Result<String> {
    let saved = record(out, pins, prefix, |request, data| {
        dispatch(go, pins, request, data)
    })
    .and_then(|trusted| Ok((verify(out, &trusted)?, trusted)));

    match (saved, go.cleanup_error.take()) {
        (Ok((report, _)), None) => Ok(report),
        (Ok((_, trusted)), Some(cause)) => Err(Error::Partial {
            cause: Box::new(cause),
            command: wrapper::reproduce(out, &trusted),
        }),
        (Err(source), cleanup) => Err(Error::Unavailable {
            cause: cleanup
                .map(|error| format!("{error}. "))
                .unwrap_or_default(),
            source: Box::new(source),
        }),
    }
}

fn record(
    out: &Path,
    pins: &Pins,
    prefix: &str,
    mut dispatch: impl FnMut(Request<'_>, &str) -> Result<Delivery>,
) -> Result<String> {
    // Both requests sent the corrected plan at revision two. Check all
    // sources, controls and historical examples before the first build.
    let mut suites = Vec::new();

    for domain in &DOMAINS {
        let programs = domain.programs()?;
        let sources = programs.iter().map(|p| (p.entry.name.as_str(), p.source));
        let mut next = 0;
        let evidence = Evidence::freeze(
            domain.suite()?,
            2,
            Format::QuantitiesV1,
            pins.clone(),
            sources,
            |_| {
                next += 1;
                format!("{prefix}{}-{next}", domain.name)
            },
        )?;
        suites.push((domain, programs, evidence));
    }

    let originals = originals::freeze(pins, prefix)?;
    let mut sums = String::new();
    let mut ledger = Ledger::default();
    fs::create_dir(out)?;

    let mut save = |name: &str, bytes: Vec<u8>| {
        let name = file(name);
        sums.push_str(&format!("{}  {name}\n", digest(&bytes)));
        fs::write(out.join(&name), bytes)
    };

    for (domain, programs, evidence) in suites {
        let (bytes, _) = evidence.submit(&mut ledger, |request, input| {
            let source = programs
                .iter()
                .find(|p| p.entry.sha256 == request.source_sha256)
                .ok_or(Error::Drift)?
                .source;
            dispatch(request, input.unwrap_or(source))
        })?;
        save(domain.name, bytes)?;
    }

    save(
        ORIGINALS,
        originals::record(originals, prefix, &mut ledger, dispatch)?,
    )?;
    let trusted = digest(sums.as_bytes());
    fs::write(out.join(SUMS), sums)?;
    Ok(trusted)
}

/// Reach every conclusion again. Neither Go nor a provider is involved.
fn verify(dir: &Path, trusted: &str) -> Result<String> {
    let saved = Saved::open(dir, trusted)?;
    let reproduce = wrapper::reproduce(dir, trusted);
    let mut out = String::from("What each program did on the fixed controls\n");

    for (domain, replay) in &saved.replays {
        for finding in &replay.findings {
            // Both names come from the file. The report cuts them here too.
            let decisive = finding.decisive.as_deref().unwrap_or_default();
            let row = format!(
                "{:<10}{:<17}{:<28}{}",
                domain.name,
                diagnostic(&finding.program, 128),
                finding.outcome().to_string(),
                diagnostic(decisive, 128),
            );
            out.push_str(row.trim_end());
            out.push('\n');
        }
    }

    out.push('\n');

    for (domain, replay) in &saved.replays {
        out.push_str(&controls::render(domain.name, replay, &reproduce));
        out.push_str(match current(domain, replay)? {
            true => "Checkout        Holds the same controls and programs\n\n",
            false => "Checkout        Holds other controls or programs than this record\n\n",
        });
    }

    out.push_str(&originals::render(&saved.originals));
    Ok(out)
}

/// A record can be sound and still describe an earlier suite.
fn current(domain: &Domain, replay: &Replay) -> Result<bool> {
    let programs = domain.programs()?;
    Ok(replay.suite_sha256 == domain.suite()?.sha256()?
        && replay.findings.len() == programs.len()
        && programs.iter().all(|program| {
            replay.findings.iter().any(|finding| {
                finding.program == program.entry.name
                    && finding.source_sha256 == digest(program.source.as_bytes())
            })
        }))
}

fn file(name: &str) -> String {
    format!("{name}.json")
}

// The shell wrapper supplies only these paths. No source, recipe or program
// name can arrive from outside.
#[test]
#[ignore = "use examples/evaluator-controls/run.sh. Only `rehearse` needs an installed Go"]
fn offline() -> std::result::Result<(), wrapper::Diagnostic> {
    wrapper::present().map_err(wrapper::Diagnostic)
}
