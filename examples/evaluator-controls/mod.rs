//! Would this evaluator have caught a bad observation? Compiled only inside
//! the library tests, so no command can reach a rehearsal.

mod domain;
mod originals;
mod rehearse;
mod tests;

use std::fs;
use std::path::Path;

use super::bundle::digest;
use super::controls::{self, Evidence, Execution, Replay};
use domain::{DOMAINS, Domain};
use originals::Reading;
use rehearse::Go;

/// The committed rehearsal. Its digest lives here, apart from the files.
const RECORDED: &str = "examples/evaluator-controls/recorded";
const RECORDED_SHA256: &str = "1a2969ad7a678c29aba74289b8ce813f1d5a7001b03e8793703c01576930d70d";
const SUMS: &str = "SHA256SUMS";
const ORIGINALS: &str = "originals";
const WRAPPER: &str = "examples/evaluator-controls/run.sh";

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("a reviewed file differs from its pinned SHA-256")]
    Drift,
    #[error("no working go on PATH. The real rehearsal stays open")]
    NoGo,
    #[error("{0} is not as expected")]
    Invalid(&'static str),
    #[error(transparent)]
    Controls(#[from] controls::Error),
    #[error(transparent)]
    Data(#[from] serde_json::Error),
    #[error(transparent)]
    File(#[from] std::io::Error),
}

/// Run every pinned program on every record, then judge only what was saved.
fn rehearse(out: &Path) -> Result<String> {
    let go = Go::find()?;
    // Ask Go for its version first. Without an answer nothing is created.
    let execution = go.execution()?;
    let mut sums = String::new();
    fs::create_dir(out)?;

    let mut save = |name: &str, bytes: Vec<u8>| {
        let name = file(name);
        sums.push_str(&format!("{}  {name}\n", digest(&bytes)));
        fs::write(out.join(&name), bytes)
    };

    for domain in &DOMAINS {
        save(domain.name, record(domain, &go, execution.clone())?)?;
    }

    save(ORIGINALS, originals::record(&go, execution)?)?;
    fs::write(out.join(SUMS), &sums)?;
    verify(out, &digest(sums.as_bytes()))
}

fn record(domain: &Domain, go: &Go, execution: Execution) -> Result<Vec<u8>> {
    let suite = domain.suite()?;
    let controls = suite.controls()?;
    let mut evidence = Evidence::new(suite, execution)?;

    for program in domain.programs()? {
        let (built, build) = go.build(program.source)?;
        evidence.submit(
            &controls,
            &program.entry.name,
            program.source.as_bytes(),
            build,
            |input| go.run(&built, input),
        )?;
    }

    Ok(evidence.to_bytes()?)
}

/// Reach every conclusion again. Neither Go nor a provider is involved.
fn verify(dir: &Path, trusted: &str) -> Result<String> {
    let saved = Saved::open(dir, trusted)?;
    let reproduce = format!("{WRAPPER} replay {} {trusted}", dir.display());
    let mut out = String::from("What each program did on the fixed controls\n");

    for (domain, replay) in &saved.replays {
        for finding in &replay.findings {
            let row = format!(
                "{:<10}{:<17}{:<28}{}",
                domain.name,
                finding.program,
                finding.outcome().to_string(),
                finding.decisive.as_deref().unwrap_or_default(),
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

        let mut replays = Vec::new();

        for domain in &DOMAINS {
            let (bytes, sha256) = next(domain.name)?;
            replays.push((domain, controls::replay(&bytes, sha256)?));
        }

        let (bytes, sha256) = next(ORIGINALS)?;
        let originals = originals::replay(&bytes, sha256)?;

        match lines.next() {
            Some(_) => Err(Error::Invalid(SUMS)),
            None => Ok(Self { replays, originals }),
        }
    }
}

fn file(name: &str) -> String {
    format!("{name}.json")
}

// The shell wrapper supplies only these paths. No source, recipe or program
// name can arrive from outside.
#[test]
#[ignore = "use examples/evaluator-controls/run.sh. Only `rehearse` needs an installed Go"]
fn offline() -> std::result::Result<(), String> {
    present().map_err(|error| error.to_string())
}

fn present() -> Result<()> {
    let set = |key| std::env::var(key).ok();

    let output = match (set("CONTROLS_DIR"), set("CONTROLS_SHA")) {
        (None, None) => verify(Path::new(RECORDED), RECORDED_SHA256)?,
        (Some(dir), Some(trusted)) => verify(Path::new(&dir), &trusted)?,
        (Some(dir), None) => rehearse(Path::new(&dir))?,
        (None, Some(_)) => return Err(Error::Invalid("the wrapper's environment")),
    };

    fs::write(
        set("CONTROLS_SCREEN").ok_or(Error::Invalid("the wrapper's environment"))?,
        output,
    )?;
    Ok(())
}
