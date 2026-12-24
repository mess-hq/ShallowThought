//! Would this evaluator have caught a bad observation? Compiled only inside
//! the library tests, so no command can reach a rehearsal.

mod domain;
mod rehearse;
mod tests;

use std::fs;
use std::path::Path;

use super::bundle::digest;
use super::controls::{self, Evidence, Replay};
use domain::{DOMAINS, Domain};
use rehearse::Go;

const SUMS: &str = "SHA256SUMS";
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
    let mut sums = String::new();
    fs::create_dir(out)?;

    for domain in &DOMAINS {
        let bytes = record(domain, &go)?;
        let name = file(domain.name);
        fs::write(out.join(&name), &bytes)?;
        sums.push_str(&format!("{}  {name}\n", digest(&bytes)));
    }

    fs::write(out.join(SUMS), &sums)?;
    verify(out, &digest(sums.as_bytes()))
}

fn record(domain: &Domain, go: &Go) -> Result<Vec<u8>> {
    let suite = domain.suite()?;
    let controls = suite.controls()?;
    let mut evidence = Evidence::new(suite, go.execution()?)?;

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
    let mut out = String::new();

    for (domain, replay) in replays(dir, trusted)? {
        let command = format!("{WRAPPER} replay {} {trusted}", dir.display());
        out.push_str(&controls::render(domain.name, &replay, &command));
        out.push('\n');
    }

    Ok(out)
}

fn replays(dir: &Path, trusted: &str) -> Result<Vec<(&'static Domain, Replay)>> {
    let sums = fs::read_to_string(dir.join(SUMS))?;

    if digest(sums.as_bytes()) != trusted {
        return Err(controls::Error::Untrusted.into());
    }

    let mut lines = sums.lines();
    let mut found = Vec::new();

    for domain in &DOMAINS {
        let name = file(domain.name);
        let sha256 = lines
            .next()
            .and_then(|line| line.strip_suffix(&name)?.strip_suffix("  "))
            .ok_or(Error::Invalid(SUMS))?;
        let bytes = fs::read(dir.join(&name))?;
        found.push((domain, controls::replay(&bytes, sha256)?));
    }

    match lines.next() {
        Some(_) => Err(Error::Invalid(SUMS)),
        None => Ok(found),
    }
}

fn file(name: &str) -> String {
    format!("{name}.json")
}

// The shell wrapper supplies only these paths. No source, recipe or program
// name can arrive from outside.
#[test]
#[ignore = "use examples/evaluator-controls/run.sh. A new directory needs an installed Go"]
fn offline() -> Result<()> {
    let path = |key| {
        std::env::var_os(key)
            .map(std::path::PathBuf::from)
            .ok_or(Error::Invalid("the wrapper's environment"))
    };
    let dir = path("CONTROLS_DIR")?;

    let output = match std::env::var("CONTROLS_SHA") {
        Ok(trusted) => verify(&dir, &trusted)?,
        Err(std::env::VarError::NotPresent) => rehearse(&dir)?,
        Err(_) => return Err(controls::Error::Untrusted.into()),
    };

    fs::write(path("CONTROLS_SCREEN")?, output)?;
    Ok(())
}
