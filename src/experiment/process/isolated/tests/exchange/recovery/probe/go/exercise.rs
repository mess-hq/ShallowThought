//! No command, tool installation or pressure. Only the observations are
//! injected. The assignment, handle, receipts, journal and checker are real.

mod pipes;

use super::*;
use crate::experiment::process::isolated::streams::Streams;
pub(super) use pipes::{Feed, Reply, check_output, scripted};

// Distinguish the inert products from the tools and each other.
pub(super) const OBJECT: &[u8] = &[0x41; 128];
pub(super) const LINKED: &[u8] = &[0x42; 256];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Double {
    Correct,
    WrongZero,
    CompilerFailed,
    LinkerMissing,
    LinkerSetupFailed,
    LostExecWitness,
    LostBeforeLink,
    LostBeforeStarted,
    LostAfterStarted,
    LostBeforeReceipt,
    ChangedCopy,
    Cancel(usize, bool),
    CancelLink(bool),
    LostCounter,
    SaveFailed(i32),
    Output(Feed, Reply),
    WrongFirst,
    FirstOverflow,
    MissingEof,
}

pub(super) fn plan(seed: &[u8]) -> Plan {
    selected(seed, Fixture::Trial)
}

pub(super) fn selected(seed: &[u8], fixture: Fixture) -> Plan {
    let build = super::super::tests::plan(seed).build;
    let policy = fixture.policy();
    let mut tools = [
        "compile",
        "link",
        "std/encoding/json.a",
        "std/fmt.a",
        "std/io.a",
        "std/os.a",
        "std/runtime.a",
    ]
    .map(|s| (PathBuf::from(s), digest(s.as_bytes())))
    .into_iter()
    .collect::<std::collections::BTreeMap<_, _>>();
    tools.insert("VERSION".into(), digest(format!("{RELEASE}\n").as_bytes()));
    let candidate = Candidate {
        build: Build {
            rustc: "rustc 1.100.1".into(),
            ..build
        },
        kernel: "simulated".into(),
        arch: "aarch64".into(),
        instance_sha256: digest(b"simulated guest and lab"),
        importcfg: Product::of_bytes(b"simulated import map"),
        distribution_sha256: digest(b"simulated distribution"),
        toolchain: toolchain::fingerprint(RELEASE, &tools).unwrap(),
        files: tools,
        policy,
    };
    let selection = Selection {
        observation: digest(seed),
        revision: candidate.build.revision.clone(),
        executable_sha256: candidate.build.executable_sha256.clone(),
        candidate_sha256: hash(&candidate).unwrap(),
        policy_sha256: hash(&candidate.policy).unwrap(),
    };
    Plan {
        mode: Mode::Simulated,
        candidate,
        approved_sha256: hash(&selection).unwrap(),
        selection,
        preflight: super::super::tests::suitable(),
        deadline_ms: 180_000,
    }
}

pub(super) fn check() -> Result<String> {
    let root = tempfile::tempdir()?;
    let report = capture(root.path(), Double::Correct)?;
    let bytes = serde_json::to_vec(&report)?;
    let reopened = replay_file(&bytes, &digest(&bytes))?;
    ensure(reopened == report.summary()? && reopened.starts_with("SIMULATED"))?;
    Ok(format!(
        "{reopened}Linux Go unmeasured · zero real Go workload starts · zero workload helpers\n"
    ))
}

pub(super) fn capture(dir: &Path, double: Double) -> Result<Report> {
    capture_for(dir, Fixture::Trial, double)
}

pub(super) fn capture_for(dir: &Path, fixture: Fixture, double: Double) -> Result<Report> {
    let seed = match fixture {
        Fixture::Trial => format!("{double:?}"),
        Fixture::Output => format!("stdout-{double:?}"),
    };

    let plan = selected(seed.as_bytes(), fixture);
    let (mut writer, owner) = claim(dir, &plan)?;
    let mut checkpoint = |fact| writer.checkpoint(owner, fact);
    let mut persist = |guard: &Guard| save(dir, PROGRESS, &serde_json::to_vec(guard)?);
    let mut host = Host::new(dir, plan.clone(), &mut checkpoint, &mut persist)?;
    let result = host.run(|host, input, _| attempt(host, input, double));
    drop(host);
    drop(writer);
    Report::collect(
        dir,
        &plan,
        result.is_ok().then_some(report::Witness::SUCCESS),
    )
}

pub(super) fn attempt(host: &mut Host<'_>, input: Option<&str>, double: Double) -> Result<()> {
    let index = host.guard.rows.len() - 1;
    let policy = &host.guard.plan.candidate.policy;
    let output = policy.fixture() == Fixture::Output;
    let applied = policy.applied(index);
    let since_us = index as u64 * 200_000;
    let budget = Budget::new(policy, index, since_us);
    let mut streams = Streams::new(&budget.limits);
    let row = host.row()?;
    row.applied = Some(applied);
    row.since_us = since_us;
    let mut reading = Reading::default();

    if index == 0 {
        (reading.logical, reading.usage.scratch_used) = host.guard.plan.candidate.inputs();
    }

    let phase = tempfile::tempdir_in(host.dir)?;

    let programs: &[(i32, &str)] = match index {
        0 => &[(41, "compile"), (42, "link")],
        1 => &[(43, "artifact")],
        2 => &[(44, "artifact")],
        _ => return Err(Error::Damaged),
    };

    for &(group, program) in programs {
        let sha = image(host, phase.path(), program, double)?;
        let link = program == "link";

        if link && double == Double::LostBeforeLink {
            return Err(Error::Lost);
        }

        let cancelled = |live| {
            double == Double::Cancel(index, live) || link && double == Double::CancelLink(live)
        };

        if let Err(stop) = budget.check(None, Some(&reading), true, cancelled(false)) {
            host.row()?.stop = Some(stop);
            break;
        }

        host.row()?.stage(program, &sha, reading.clone())?;

        if !launch(host, group, budget, double, link)? {
            break;
        }

        let lost = link && matches!(double, Double::LostBeforeStarted | Double::LostAfterStarted);
        reading.usage.cpu_us += if link { 20_011 } else { 70_991 };
        reading.usage.wall_us += if link { 30_000 } else { 90_000 };
        reading.usage.peak_tasks = 5;
        reading.usage.memory_peak = 4 << 20;
        reading.throttled_us += 9;
        let stop = budget
            .check(None, Some(&reading), false, cancelled(true))
            .err();

        if lost || stop.is_some() {
            let row = host.row()?;
            row.stop = stop.or(Some(Stop::Owner));
            row.kill_sent = Some(true);
            row.step()?.reaped = Some(Exit::Signal(9));
            row.step()?.after = Some(reading.clone());

            if output {
                pipes::closed(row, &mut streams, &[], &[])?;
            }

            break;
        }

        if double == Double::CompilerFailed {
            let step = host.row()?.step()?;
            step.reaped = Some(Exit::Code(2));
            step.after = Some(reading.clone());

            if output {
                pipes::closed(host.row()?, &mut streams, &[], b"compile failed")?;
            } else {
                step.stderr = b"compile failed".to_vec();
            }

            break;
        }

        product(
            host,
            phase.path(),
            input,
            double,
            &mut reading,
            &mut streams,
        )?;
        host.persist()?;
        reading.usage.wall_us += 500;
    }

    finish(
        host,
        phase,
        reading,
        index == 1 && double == Double::LostBeforeReceipt,
    )
}

fn launch(
    host: &mut Host<'_>,
    group: i32,
    budget: Budget,
    double: Double,
    link: bool,
) -> Result<bool> {
    host.persist()?;
    let launch = host.spawn(|host| {
        match (link, double) {
            // Inject socket and spawn errors without real descriptor pressure.
            (true, Double::LinkerSetupFailed) => Err(io::Error::from_raw_os_error(libc::EMFILE)),
            (true, Double::LinkerMissing) => Err(io::ErrorKind::NotFound.into()),
            _ => Ok(release(host, group, budget, double)),
        }
    });

    match launch {
        Ok(released) => released?,
        Err(Error::Io(_)) => {
            host.row()?.stop = Some(Stop::Io);
            return Ok(false);
        }
        Err(error) => return Err(error),
    }

    if link && double == Double::LostExecWitness {
        let row = host.row()?;
        row.stop = Some(Stop::Io);
        row.step()?.reaped = Some(Exit::Signal(9));
        return Ok(false);
    }

    if !(link && double == Double::LostBeforeStarted) {
        host.started()?;
    }

    Ok(true)
}

fn finish(
    host: &mut Host<'_>,
    phase: tempfile::TempDir,
    reading: Reading,
    lost_receipt: bool,
) -> Result<()> {
    let row = host.row()?;
    row.no_children = true;
    row.final_reading = Some(reading);
    host.persist()?;
    phase.close()?;
    let row = host.row()?;
    row.leaf_removed = true;
    row.unmounted = true;
    row.tree_removed = true;
    let lost = row.stop == Some(Stop::Owner)
        || row.stop == Some(Stop::Io) && !row.stopped_before_link()
        || lost_receipt;
    host.persist()?;

    if lost {
        return Err(Error::Lost);
    }

    Ok(())
}

fn image(host: &Host<'_>, dir: &Path, program: &str, double: Double) -> Result<String> {
    if program != "artifact" {
        return Ok(digest(program.as_bytes()));
    }

    let copy = dir.join("copy");
    let wanted = host.copy_program(&copy)?;

    if double == Double::ChangedCopy {
        fs::write(&copy, b"different")?;
    }

    ensure(file_sha256(&copy)? == wanted)?;
    Ok(wanted)
}

fn release(host: &mut Host<'_>, group: i32, budget: Budget, double: Double) -> Result<()> {
    host.row()?.step()?.spawned = Some(group);
    host.persist()?;
    let step = host.row()?.step()?;
    let mut live = step.before.clone();
    live.usage.members = vec![group];
    live.usage.tasks = 1;
    live.usage.peak_tasks = live.usage.peak_tasks.max(1);
    live.usage.populated = 1;
    live.usage.wall_us += 100;
    let sample = (double != Double::LostCounter).then_some(&live);
    let left = budget
        .check(Some(&step.before), sample, true, false)
        .map_err(|_| Error::Interrupted)?;

    if double == Double::SaveFailed(group) {
        return Err(Error::Interrupted);
    }

    step.released = Some(live);
    step.left = Some(left);

    if step.program != "link" || double != Double::LostExecWitness {
        step.executed_sha256 = Some(step.staged_sha256.clone());
    }

    host.persist()
}

fn product(
    host: &mut Host<'_>,
    dir: &Path,
    input: Option<&str>,
    double: Double,
    reading: &mut Reading,
    streams: &mut Streams,
) -> Result<()> {
    let output = host.guard.plan.fixture() == Fixture::Output;

    if output && let Some(input) = input {
        return pipes::run(host, dir, input, double, reading, streams);
    }

    let step = host.row()?.step()?;
    let product = dir.join(&step.program);

    let bytes = match step.program.as_str() {
        "compile" => OBJECT,
        "link" => LINKED,
        _ => input.ok_or(Error::Damaged)?.as_bytes(),
    };

    fs::write(&product, bytes)?;
    step.product = Some(Product::of(&product)?);
    step.reaped = Some(Exit::Code(0));
    reading.logical += bytes.len() as u64;
    reading.usage.scratch_used += PAGE;
    step.after = Some(reading.clone());

    if let Some(input) = input {
        let n = serde_json::from_str::<Value>(input)?["n"]
            .as_i64()
            .ok_or(Error::Damaged)?;
        step.stdout = if n > 0 || double == Double::WrongZero {
            HOLDS
        } else {
            FAILS
        }
        .to_vec();
        step.stderr = b"scratch held 0 bytes".to_vec();
    } else if step.program == "link" {
        host.seal(&product)?;
    } else if matches!(double, Double::LinkerMissing | Double::LinkerSetupFailed) {
        if output {
            return pipes::closed(host.row()?, streams, b"compiler output", &[]);
        }

        step.stdout = b"compiler output".to_vec();
    }

    if output {
        pipes::closed(host.row()?, streams, &[], &[])?;
    }

    Ok(())
}
