//! A durable Started can lag a real exec. Closing the leaf cannot turn
//! an absent reader into EOF or make an interrupted artifact disposable.

use std::time::Duration;

use super::*;
use crate::experiment::process::isolated::streams::Streams;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    BeforeWitness,
    MissingStderr,
    BeforeCommit,
    LostReply,
}

#[test]
fn a_released_image_needs_both_pipes_even_without_a_started_acknowledgment() -> Result<()> {
    for cut in [
        Cut::BeforeWitness,
        Cut::MissingStderr,
        Cut::BeforeCommit,
        Cut::LostReply,
    ] {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        let report = interrupted(dir, cut)?;
        let row = &report.guard.rows[1];
        let step = &row.steps[0];
        assert!(row.disposed() && !step.started);
        assert_eq!(step.reaped, Some(Exit::Signal(9)));
        assert_eq!(step.capture, None, "{cut:?}");
        assert!(!row.captured(Fixture::Output));

        if cut != Cut::BeforeWitness {
            assert_eq!(step.stdout, b"prefix");
        }

        assert!(row.receipt.is_none() && report.guard.disposal.is_none());
        assert!(!report.guard.cleaned);
        let retained = fs::read_dir(dir)?
            .map(|entry| entry.unwrap().path().join("artifact"))
            .filter(|file| file.is_file())
            .collect::<Vec<_>>();
        assert_eq!(retained.len(), 1);
        assert_eq!(fs::read(&retained[0])?, exercise::LINKED);
        check_reopens(dir, &report, cut)?;
    }

    Ok(())
}

fn interrupted(dir: &Path, cut: Cut) -> Result<Report> {
    let plan = exercise::selected(b"pipe attachment", Fixture::Output);
    let (mut writer, owner) = claim(dir, &plan)?;

    let mut checkpoint = |fact: Fact| {
        if matches!(fact, Fact::Started(43)) {
            if cut == Cut::LostReply {
                writer.checkpoint(owner, fact)?;
            }

            return Err(Error::Lost);
        }

        writer.checkpoint(owner, fact)
    };

    let mut save_progress = |g: &Guard| save(dir, PROGRESS, &serde_json::to_vec(g)?);
    let mut host = Host::new(dir, plan.clone(), &mut checkpoint, &mut save_progress)?;
    let result = host.run(|host, input, _| {
        if input.is_none() {
            return exercise::attempt(host, input, Correct);
        }

        assert_eq!(input, Some(Fixture::Output.controls()[0].1));
        interrupt_run(host, cut)
    });
    assert!(result.is_err());
    drop(host);
    drop(writer);
    Report::collect(dir, &plan, None)
}

fn interrupt_run(host: &mut Host<'_>, cut: Cut) -> Result<()> {
    let phase = tempfile::tempdir_in(host.dir)?;
    let sha = host.copy_program(&phase.path().join("program"))?;
    let mut streams = Streams::new(&host.guard.plan.candidate.policy.run);
    let step = host.row()?.stage("artifact", &sha, Reading::default())?;
    let mut live = Reading::default();
    live.usage.members = vec![43];
    live.usage.tasks = 1;
    live.usage.peak_tasks = 1;
    live.usage.populated = 1;
    step.spawned = Some(43);
    step.released = Some(live);
    let mut held = None;

    if cut != Cut::BeforeWitness {
        step.executed_sha256 = Some(sha);
        let (reader, mut out) = io::pipe()?;
        streams.stdout.attach(Some(reader))?;
        out.write_all(b"prefix")?;
        drop(out);

        if cut == Cut::MissingStderr {
            assert!(streams.stderr.attach(None::<io::PipeReader>).is_err());
        } else {
            let (reader, writer) = io::pipe()?;
            streams.stderr.attach(Some(reader))?;
            held = Some(writer);
            assert!(matches!(host.started(), Err(Error::Lost)));
        }
    }

    let capture = CaptureStart::new(&streams);
    let row = host.row()?;
    row.step()?.reaped = Some(Exit::Signal(9));
    let closed = capture.drain(row, Fixture::Output, &mut streams, Duration::ZERO);
    drop(held);
    phase.close()?;
    row.stop = Some(Stop::Io);
    row.final_reading = Some(Reading::default());
    row.no_children = true;
    row.unmounted = true;
    row.leaf_removed = true;
    row.tree_removed = true;
    host.persist()?;
    closed?;
    Err(Error::Held)
}

fn check_reopens(dir: &Path, report: &Report, cut: Cut) -> Result<()> {
    let bytes = serde_json::to_vec(report)?;
    let summary = replay_file(&bytes, &digest(&bytes))?;
    let started = usize::from(cut == Cut::LostReply);
    assert!(summary.starts_with("HOLD"));
    assert!(summary.contains("unconfirmed EOF · wait signal 9"));
    assert!(summary.contains(&format!(
        "n-is-1 · {started} Started · no receipt · charge possible"
    )));
    assert!(summary.contains("n-is-2 · 0 Started · unstarted"));
    let original = fs::read(dir.join(journal::NAME))?;

    for _ in 0..2 {
        assert_eq!(inspect(dir)?, summary);
        let snapshot = Snapshot::inspect(dir)?;
        let check = snapshot.current().unwrap();
        assert_eq!(check.groups.len(), 2);
        assert_eq!(check.records.len(), 1);
        assert_eq!(check.unresolved(), Some(check.ids[1].as_str()));
        assert!(check.held() && check.bundle.is_none());
        assert_eq!(fs::read(dir.join(journal::NAME))?, original);
    }

    Ok(())
}

#[test]
fn a_known_failed_linker_spawn_keeps_just_the_captured_compiler_charge() -> Result<()> {
    let report = output(LinkerMissing);
    let row = &report.guard.rows[0];
    let compiler = &row.steps[0];
    let linker = &row.steps[1];
    assert_eq!(compiler.capture, Some(Capture::Complete));
    assert!(linker.spawn_failed && linker.spawned.is_none() && linker.capture.is_none());
    assert!(row.stopped_before_link() && row.captured(Fixture::Output));
    let receipt = row.receipt.as_ref().unwrap();
    let record = Record::decode(receipt.raw.as_bytes()).unwrap();
    assert_eq!(receipt.diagnostics.launches.len(), 1);
    assert_eq!(record.cpu_ms, Some(70));
    assert_eq!(record.stdout, b"compiler output");
    assert_eq!(record.status, Status::IoError);
    assert_eq!(report.guard.disposal, Some(Disposal::NoArtifact));
    assert!(report.summary()?.starts_with("HOLD"));
    Ok(())
}
