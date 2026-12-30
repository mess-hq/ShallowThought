//! Portable counter doubles. No executable, filesystem toolchain or
//! guest is involved and these measurements cannot be installed.

use super::*;
use crate::experiment::controls::Request;

pub fn selection() -> Selection {
    Selection {
        candidate: Candidate {
            target: TARGET.into(),
            revision: "c".repeat(40),
            executable_sha256: digest(b"double"),
            kernel: "synthetic".into(),
            instance_sha256: digest(b"test-home"),
            toolchain: format!("{}+sha256.{}", policy::RELEASE, digest(b"test-inventory")),
            compiler_sha256: digest(b"double-compiler"),
            linker_sha256: digest(b"double-linker"),
            distribution_sha256: digest(b"synthetic-archive"),
            helpers_sha256: digest(b"synthetic-helpers"),
            imports_sha256: digest(b"double-archives"),
            policy: Policy::proposed(),
        },
        report_sha256: digest(b"simulated-boundary"),
    }
}

pub fn artifact() -> String {
    digest(b"one simulated artifact")
}

pub fn measured(request: Request<'_>, stdout: Vec<u8>) -> Row {
    let c = selection().candidate;
    let budget = c.policy.budget(request.artifact.is_none(), 0);
    let mut row = Row {
        attempt: request.attempt.into(),
        input_sha256: request.input_sha256.map(str::to_owned),
        applied: Some(c.policy.applied(&budget.limits)),
        no_children: true,
        leaf_removed: true,
        unmounted: true,
        tree_removed: true,
        ..Row::default()
    };

    let programs = if let Some(sha) = request.artifact {
        vec![("artifact", sha.to_owned(), None)]
    } else {
        vec![
            ("compile", c.compiler_sha256, Some(digest(b"archive"))),
            ("link", c.linker_sha256, Some(artifact())),
        ]
    };

    let mut before = Reading::default();

    for (i, (name, sha, product)) in programs.into_iter().enumerate() {
        let pid = 52 + i as i32;
        let step = row.stage(name, &sha, before.clone()).unwrap();
        let mut live = before.clone();
        let usage = &mut live.usage;
        usage.wall_us += 10;
        usage.members.push(pid);
        usage.tasks = 1;
        usage.peak_tasks = usage.peak_tasks.max(1);
        usage.populated = 1;
        step.left = Some(budget.balance(&live));
        step.released = Some(live);
        step.spawned = Some(pid);
        step.executed_sha256 = Some(sha);
        step.started = true;
        step.reaped = Some(Exit::Code(0));
        step.product = product.map(|sha256| Product {
            bytes: 2048,
            sha256,
        });
        step.capture = Some(Capture::Complete);
        before.usage.cpu_us += 100;
        before.usage.wall_us += 200;
        before.usage.peak_tasks = 4;
        before.usage.memory_peak = 8192;

        if step.product.is_some() {
            before.usage.scratch_used += 4096;
            before.logical += 2048;
        }

        step.after = Some(before.clone());
    }

    row.step().unwrap().stdout = stdout;
    row.final_reading = Some(before);
    row
}

#[test]
fn suspend_and_clock_changes_cannot_extend_the_grant() {
    let origin = policy::Origin {
        issued_ms: 4000,
        issued_tick: 3000,
    };
    let whole = WINDOW_MS * 1000;
    assert_eq!(origin.at(4001, 3000 + whole).unwrap(), whole);
    assert_eq!(origin.at(4000 + WINDOW_MS, 3010).unwrap(), whole);
    assert!(origin.at(3999, 3010).is_err());
    assert!(origin.at(4001, 2999).is_err());
}

#[test]
fn a_shorter_grant_limits_each_tool_release_and_cold_replay() {
    let target = selection();
    let pins = target
        .pins(crate::experiment::execution::Mode::Simulated)
        .unwrap();
    let candidate = target.candidate;
    let policy = &candidate.policy;
    let source = digest(b"source");
    let request = Request {
        attempt: "experiment-build",
        source_sha256: &source,
        input_sha256: None,
        artifact: None,
    };
    let mut row = measured(request, Vec::new());
    row.since_us = 2_500_000;
    let budget = policy.budget_until(true, row.since_us, 3000).unwrap();
    assert_eq!(budget.wall_us, 500_000);
    assert!(policy.budget_until(false, 3_000_000, 3000).is_err());
    assert!(policy.budget_until(true, 0, WINDOW_MS + 1).is_err());
    assert!(row.record(&candidate, &pins, request).is_ok());
    assert!(row.record_until(&candidate, &pins, request, 3000).is_err());

    for step in &mut row.steps {
        step.left = Some(budget.balance(step.released.as_ref().unwrap()));
    }

    assert!(row.record_until(&candidate, &pins, request, 3000).is_ok());
    assert!(row.record(&candidate, &pins, request).is_err());
}
