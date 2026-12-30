//! Synthetic observations only. Exercise the ordinary reader without
//! provisioning any reviewed installation or opening a guest.

use super::super::tests::{artifact, measured, selection};
use super::*;
use crate::experiment::process::isolated::toolchain;
use std::{collections::BTreeMap, path::PathBuf};

fn closed(claim: &str, guard: i32) -> Closed {
    Closed {
        claim: claim.into(),
        guard,
        exit: Exit::Code(0),
        disposed: true,
    }
}

fn phase(index: usize, input: Option<&str>, stdout: &[u8]) -> Row {
    let name = if index == 0 {
        "cumulative-1".into()
    } else {
        format!("four-checks-{index}")
    };

    let sha = input.map(|s| digest(s.as_bytes()));
    let image = artifact();
    let mut row = measured(
        Request {
            attempt: &name,
            source_sha256: FIXTURE,
            input_sha256: sha.as_deref(),
            artifact: input.map(|_| image.as_str()),
        },
        stdout.to_vec(),
    );
    row.tree = Some(format!(".tho-synthetic-{index}"));
    row.since_us = 100_000 * index as u64;
    row
}

fn limited() -> Row {
    let mut row = phase(0, None, b"");
    let budget = lowered().budget(true, 0);
    let [compile, link] = &mut row.steps[..] else {
        unreachable!()
    };
    let after = compile.after.as_mut().unwrap();
    after.usage.cpu_us = 13_000;
    after.usage.wall_us = 20_000;
    link.before = after.clone();
    let release = link.released.as_mut().unwrap();
    release.usage.cpu_us = 13_000;
    release.usage.wall_us = 20_100;
    link.left = Some(budget.balance(release));
    compile.left = Some(budget.balance(compile.released.as_ref().unwrap()));
    let mut at = release.clone();
    at.usage.cpu_us = 32_012;
    at.usage.wall_us = 45_000;
    let last = link.after.as_mut().unwrap();
    last.usage.cpu_us = 32_040;
    last.usage.wall_us = 45_100;
    link.reaped = Some(Exit::Signal(9));
    link.product = None;
    row.final_reading = Some(last.clone());
    row.watchdog(Stop::Cpu, Some(at), true);
    row
}

fn plan() -> Plan {
    let mut c = selection().candidate;
    let tools = BTreeMap::from([
        (PathBuf::from("compile"), c.compiler_sha256.clone()),
        (PathBuf::from("link"), c.linker_sha256.clone()),
        (
            PathBuf::from("VERSION"),
            digest(format!("{}\n", policy::RELEASE).as_bytes()),
        ),
        (PathBuf::from("std/os.a"), digest(b"synthetic std")),
    ]);
    c.imports_sha256 = digest(imports(&tools).unwrap().as_bytes());
    c.toolchain = toolchain::fingerprint(policy::RELEASE, &tools).unwrap();
    Plan {
        version: 1,
        candidate: c,
        tools,
        fixture_sha256: FIXTURE.into(),
        cumulative_cpu_ms: 32,
        starts: 7,
    }
}

#[test]
fn reuse_requires_a_new_release_and_exact_prior_prerequisites() {
    let original = plan();
    let tools = &original.tools;
    let prior = &original.candidate;
    let mut next = prior.clone();
    next.revision = "d".repeat(40);
    next.executable_sha256 = digest(b"next release");
    next.instance_sha256 = digest(b"other location");
    let selection = original.clone().for_release(next.clone(), tools).unwrap();
    assert_ne!(selection.check().unwrap(), original.check().unwrap());
    assert_eq!(selection.tools, original.tools);
    let mut changed = tools.clone();
    changed.insert("std/os.a".into(), digest(b"different"));
    assert!(
        original
            .clone()
            .for_release(next.clone(), &changed)
            .is_err()
    );

    for mismatch in 0..8 {
        let mut actual = next.clone();

        match mismatch {
            0 => actual.revision.clone_from(&prior.revision),
            1 => actual
                .executable_sha256
                .clone_from(&prior.executable_sha256),
            2 => actual.instance_sha256.clone_from(&prior.instance_sha256),
            3 => actual.kernel.push('1'),
            4 => actual.helpers_sha256 = digest(b"replacement"),
            5 => actual.distribution_sha256 = digest(b"new archive"),
            6 => actual.policy.swap = 1,
            _ => actual.imports_sha256 = digest(b"new config"),
        }

        assert!(original.clone().for_release(actual, tools).is_err());
    }
}

fn preflight() -> Readiness {
    let host = Readings {
        linux: true,
        cgroup_v2: true,
        read_only: Some(false),
        own_leaf: true,
        create_sibling: true,
        migrate: true,
        memory: true,
        cpu: true,
        pids: true,
        leaf_interfaces: true,
        memory_headroom: true,
        user_namespace: true,
        mount_namespace: true,
        tmpfs: true,
        subreaper_query: true,
        unshare: true,
        mount: true,
        umount: true,
    };
    Readiness {
        host,
        unprivileged_release: true,
        page_bytes: 4096,
        headroom: true,
        network_namespace: true,
        seccomp: true,
        image_descriptor: true,
    }
}

fn synthetic() -> Report {
    let plan = plan();
    let outside = View {
        owner: 21,
        port: 5000,
        nonce: "a".repeat(32),
        outside_file: true,
        outside_peer: true,
        outside_process: true,
        inherited: true,
    };
    let mut view = phase(2, Some(&outside.input()), b"view-ok\n");
    let sample = view.steps[0].after.as_mut().unwrap();
    sample.logical = 8;
    sample.usage.scratch_used = 4096;
    view.final_reading = Some(sample.clone());

    let mut output = phase(3, Some(OVERFLOW), &[b'x'; 4096]);
    let step = &mut output.steps[0];
    step.stderr = b"writer-ready\n".to_vec();
    step.truncated = true;
    step.capture = Some(Capture::BeforeReap);
    step.stdout_discarded = 1;
    step.reaped = Some(Exit::Signal(9));
    output.stop = Some(Stop::Output);
    output.output_request = Some(OutputRequest {
        at: step.released.clone().unwrap(),
        sent: true,
    });

    let mut loss = phase(4, Some(OWNER), b"active\n");
    loss.steps[0].reaped = Some(Exit::Signal(9));
    loss.watchdog(Stop::Owner, loss.steps[0].released.clone(), true);
    let witness = Loss {
        active_pid: 52,
        active_image: artifact(),
        marker_sha256: digest(b"active\n"),
        live_members: vec![52],
        owner_exit: Exit::Signal(9),
        adopted_guard: closed(NORMAL, 42),
        no_children: true,
        leaves_gone: (0..5).map(|n| format!(".tho-synthetic-{n}")).collect(),
        trees_gone: true,
        namespace_gone: true,
    };
    Report {
        approved: plan.check().unwrap(),
        plan,
        mode: Mode::Simulated,
        preflight: preflight(),
        limited: limited(),
        closed: closed(LIMITED, 32),
        build: phase(1, None, b""),
        outside,
        view,
        output,
        loss,
        witness,
    }
}

#[test]
fn all_four_are_required_and_preflight_and_simulation_are_never_approval() {
    let fixture = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/isolated-runner/fixtures/qualification.go"
    ));
    assert_eq!(digest(fixture), FIXTURE);
    let mut report = synthetic();
    report.proofs().unwrap();
    assert!(report.verify().is_err());

    // A wire-format rehearsal in a disposable directory, never installed.
    report.mode = Mode::ReviewedFixture;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.json");
    let plan = dir.path().join("selection.json");
    std::fs::write(&plan, serde_json::to_vec(&report.plan).unwrap()).unwrap();
    let summary = inspect(&plan, &report.approved).unwrap();
    assert!(summary.contains("at most 7 starts in 720 s"));
    assert!(summary.contains("32 ms CPU shared"));
    assert!(inspect(&plan, &digest(b"another plan")).is_err());
    let bytes = serde_json::to_vec(&report).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let pin = digest(&bytes);
    let first = replay(&path, &pin).unwrap();
    assert_eq!(replay(&path, &pin).unwrap(), first);
    let summary = boundary_operation(
        "replay",
        Some(&pin),
        Some(&path),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert!(summary.contains("7 recorded starts · 0 new starts"));
    assert!(summary.contains("compile 13000 µs · link 19040 µs"));
    assert!(replay(&path, &digest(b"wrong pin")).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    report.preflight.host.cpu = false;
    assert!(report.verify().is_err());
    report.preflight.host.cpu = true;
    report.preflight.network_namespace = false;
    assert!(report.verify().is_err());
    report.preflight.network_namespace = true;
    report.preflight.seccomp = false;
    assert!(report.verify().is_err());
    report.preflight.seccomp = true;
    report.preflight.page_bytes = 16384;
    assert!(report.verify().is_err());
    report.preflight.page_bytes = 4096;
    report.plan.candidate.executable_sha256 = digest(b"different guard");
    assert!(report.verify().is_err());
}

#[test]
fn no_missing_setup_reset_budget_unconfirmed_owner_or_natural_drain_can_pass() {
    let controls: &[fn(&mut Report)] = &[
        |r| r.outside.outside_file = false,
        |r| r.outside.outside_process = false,
        |r| r.outside.outside_peer = false,
        |r| r.outside.inherited = false,
        |r| r.view.steps[0].stdout = b"denied".to_vec(),
        |r| r.view.steps[0].reaped = Some(Exit::Signal(-1)),
        |r| {
            r.view.intervention = r.view.steps[0].released.clone();
            r.view.kill_sent = Some(true);
        },
        |r| r.limited.steps[1].left.as_mut().unwrap().cpu_us = 32_000,
        |r| r.limited.steps[1].before.usage.cpu_us = 0,
        |r| r.limited.intervention.as_mut().unwrap().usage.cpu_us = 31_999,
        |r| r.limited.steps[1].after.as_mut().unwrap().usage.cpu_us = 13_100,
        |r| r.limited.steps[1].after.as_mut().unwrap().usage.wall_us = 21_000,
        |r| r.limited.steps[1].product = r.build.steps[1].product.clone(),
        |r| r.closed.disposed = false,
        |r| r.loss.steps[0].started = false,
        |r| r.loss.intervention.as_mut().unwrap().usage.members.clear(),
        |r| r.witness.owner_exit = Exit::Code(0),
        |r| r.witness.adopted_guard.exit = Exit::Signal(9),
        |r| r.witness.leaves_gone.pop().map(drop).unwrap(),
        |r| r.witness.namespace_gone = false,
        |r| r.witness.trees_gone = false,
        |r| r.loss.no_children = false,
        |r| r.output.steps[0].capture = None,
        |r| r.output.steps[0].stderr.clear(),
        |r| r.output.steps[0].stdout.push(b'x'),
        |r| r.output.output_request.as_mut().unwrap().sent = false,
        |r| {
            r.output
                .output_request
                .as_mut()
                .unwrap()
                .at
                .usage
                .members
                .clear()
        },
        |r| r.output.steps[0].reaped = Some(Exit::Code(0)),
        |r| {
            r.output.steps[0].reaped = Some(Exit::Code(0));
            r.output.steps[0].capture = Some(Capture::FinalDrain);
            r.output.output_request = None;
            let record = result(
                &r.plan.candidate,
                &r.output,
                "four-checks-3",
                Some((&artifact(), OVERFLOW)),
            )
            .unwrap();
            assert_eq!(record.status, Status::OutputLimit);
            assert!(!record.clean());
        },
    ];
    let original = synthetic();
    original.proofs().unwrap();
    for (i, change) in controls.iter().enumerate() {
        let mut wrong = original.clone();
        change(&mut wrong);
        assert!(wrong.proofs().is_err(), "control {i}");
    }
}

#[test]
fn no_link_after_exhaustion_and_no_extra_phase_time_at_the_outer_deadline() {
    let policy = lowered();
    let budget = policy.budget(true, 0);
    let mut compiler = limited().steps.remove(0);
    let after = compiler.after.as_mut().unwrap();
    after.usage.cpu_us = 32_000;
    let mut linkers = 0;

    let mut dispatch = || {
        linkers += 1;
        Ok(())
    };

    assert!(budget.handoff(after, &mut dispatch).is_err());
    assert_eq!(budget.check(None, Some(after), true, false), Err(Stop::Cpu));
    assert_eq!(linkers, 0);
    after.usage.cpu_us -= 1;
    budget
        .handoff(after, || {
            linkers += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(linkers, 1);
    let end = WINDOW_MS * 1000;
    assert_eq!(policy.budget(false, end - 10).wall_us, 10);
    assert_eq!(
        policy
            .budget(false, end)
            .check(None, Some(&Reading::default()), true, false),
        Err(Stop::Wall)
    );
}
