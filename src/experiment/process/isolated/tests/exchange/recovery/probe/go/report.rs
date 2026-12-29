//! Portable verification. A successful exit belongs to the observer, never
//! to the last saved guard prefix. Only the checker judges the answers.

mod audit;
mod output;
pub(super) mod verify;

use std::fmt::Write as _;

use super::*;
use audit::Audit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Witness {
    pub status: Option<Exit>,
    pub protocol_complete: bool,
}

impl Witness {
    pub const SUCCESS: Self = Self {
        status: Some(Exit::Code(0)),
        protocol_complete: true,
    };
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    pub guard: Guard,
    cold: [Audit; 2],
    pub witness: Option<Witness>,
    pub confirmation: Option<String>,
}

impl Report {
    pub fn collect(dir: &Path, plan: &Plan, witness: Option<Witness>) -> Result<Self> {
        let guard: Guard = serde_json::from_slice(&read(&dir.join(PROGRESS))?)?;
        ensure(&guard.plan == plan && guard.manifest == plan.manifest()?)?;
        let first = Audit::cold(dir, &guard)?;
        let second = Audit::cold(dir, &guard)?;
        ensure(first == second)?;
        let mut report = Self {
            guard,
            cold: [first, second],
            witness,
            confirmation: None,
        };

        if witness == Some(Witness::SUCCESS) {
            report.confirmation = Some(report.binding()?);
        }

        Ok(report)
    }

    pub fn summary(&self) -> Result<String> {
        ensure(self.cold[0] == self.cold[1])?;
        let guard = &self.guard;
        ensure(guard.manifest == guard.plan.manifest()?)?;
        let checked = self.cold[0].replay(guard)?;
        let fixture = guard.plan.fixture();
        let simulated = guard.plan.mode == Mode::Simulated;

        let (expected, checker) = match fixture {
            Fixture::Trial => self.checker(checked.as_ref())?,
            Fixture::Output => output::checker(guard, &self.cold[0], checked.as_ref())?,
        };

        let complete = self.verified()? && expected;

        let outcome = match (complete, simulated) {
            (true, true) if fixture == Fixture::Output => {
                "SIMULATION ONLY · stdout enforcement behaved as expected"
            }
            (true, true) => "SIMULATED · scripted readings",
            (true, false) => "DEMONSTRATED · reviewed_fixture",
            (false, true) => "HOLD · simulated readings",
            (false, false) => "HOLD · reviewed_fixture",
        };

        let launches = describe_launches(guard);
        let count = self.cold[0].receipts.len();

        let mut out = if fixture == Fixture::Output {
            format!("{outcome}\nChecker {checker}\n{launches} · {count}/3 receipts\n")
        } else {
            format!("{outcome} · {launches} · {count}/3 receipts\nChecker · {checker}\n")
        };

        out.push_str(&self.cold[0].trace(fixture));

        if fixture == Fixture::Output {
            output::unreceipted(&mut out, guard, count);
        }

        if !simulated {
            let selected = &guard.plan.selection;
            writeln!(out, "Observation {} · revision {}\nObserver SHA-256 {}\nSelection SHA-256 {}\nPolicy SHA-256 {}\nTools {}",
                selected.observation, selected.revision, selected.executable_sha256,
                guard.plan.approved_sha256, selected.policy_sha256, guard.plan.candidate.toolchain).unwrap();
        }

        for (index, row) in guard.rows.iter().enumerate() {
            describe(&mut out, row, &guard.plan.candidate.policy, index);
        }

        if complete {
            if fixture == Fixture::Output {
                let starts: usize = guard.rows.iter().map(|row| row.groups().len()).sum();

                let label = if simulated {
                    "simulated starts"
                } else {
                    "starts"
                };

                writeln!(
                    out,
                    "{starts} {label} · {count} receipts · 1 artifact · cleanup confirmed"
                )
                .unwrap();
            }

            writeln!(
                out,
                "One artifact · {} · cleanup and guard exit confirmed",
                guard.artifact().ok_or(Error::Damaged)?
            )
            .unwrap();
        } else {
            self.describe_hold(&mut out)?;
        }

        if fixture == Fixture::Output && simulated {
            out.push_str("ARM64 output enforcement UNMEASURED · 0 real Go starts\n");
        }

        out.push_str("Saved evaluator execution remains on hold.\n");
        Ok(out)
    }

    pub(super) fn binding(&self) -> Result<String> {
        hash(&(
            "linux-go-guard-exit-v1",
            &self.guard,
            &self.cold,
            self.witness,
        ))
    }

    fn verified(&self) -> Result<bool> {
        Ok(self.confirmed()?
            && self.cold[0].confirms(&self.guard)
            && verify::exchange(&self.guard).is_ok())
    }

    fn confirmed(&self) -> Result<bool> {
        Ok(self.witness == Some(Witness::SUCCESS)
            && self.confirmation.as_ref() == Some(&self.binding()?))
    }

    fn describe_hold(&self, out: &mut String) -> Result<()> {
        let cleanup = self.cold[0].confirms(&self.guard);
        let exit = self.confirmed()?;
        writeln!(
            out,
            "Cleanup {} · guard exit {} · preserve the directory · no retry",
            if cleanup { "recorded" } else { "unconfirmed" },
            if exit { "recorded" } else { "unconfirmed" },
        )
        .unwrap();

        if let Some(witness) = self.witness {
            let status = match witness.status {
                Some(Exit::Code(code)) => format!("exit {code}"),
                Some(Exit::Signal(signal)) => format!("signal {signal}"),
                None => "spawn failed".into(),
            };

            let protocol = if witness.protocol_complete {
                "complete"
            } else {
                "incomplete"
            };

            writeln!(out, "Observer saw {status} · protocol {protocol}").unwrap();
        }

        writeln!(out, "Last guard stage · {}", self.last_stage()).unwrap();
        Ok(())
    }

    // A closed vocabulary keeps paths and unverified strings out of the
    // console. Report the last durable stage, never guess the failing syscall.
    fn last_stage(&self) -> &'static str {
        let guard = &self.guard;

        match guard.rows.last() {
            None => "guard admission",
            Some(row) if row.applied.is_none() => "boundary setup",
            Some(row) if row.steps.is_empty() => "input staging",
            Some(row) if !row.disposed() => "workload or boundary cleanup",
            Some(row) if row.receipt.is_none() => "receipt",
            _ if guard.bundle.is_none() => "bundle",
            _ if !guard.cleaned => "artifact disposal or cleanup",
            _ => "final verification",
        }
    }

    fn checker(&self, checked: Option<&Replay>) -> Result<(bool, String)> {
        let Some(checked) = checked else {
            return Ok((false, "no complete bundle".into()));
        };

        let finding = checked.findings.first().ok_or(Error::Damaged)?;
        let matched = finding
            .judgments
            .values()
            .filter(|j| **j == Judgment::Matched)
            .count();
        let decision = finding.outcome();
        let why = finding
            .decisive
            .as_ref()
            .map_or(String::new(), |id| format!(" · {id}"));
        let mut verdict = format!("{decision} · {matched}/2{why}");

        for (index, (case, input, _)) in CONTROLS.iter().enumerate() {
            let Some(receipt) = self.cold[0].receipts.get(index + 1) else {
                continue;
            };
            let record = Record::decode(receipt.raw.as_bytes()).map_err(|_| Error::Damaged)?;

            let answer = match record.stdout.as_slice() {
                FAILS => "positive fails · cites n",
                HOLDS => "positive holds · cites n",
                _ => "other response",
            };

            let result = match finding.judgments.get(*case) {
                Some(Judgment::Matched) => "matched",
                Some(Judgment::Mismatch(_)) => "wrong",
                Some(Judgment::Rejected(_)) => "rejected",
                _ => "unfinished",
            };

            write!(verdict, "\n  {case} · {input} · {answer} · {result}").unwrap();
        }

        Ok((matched == 2, verdict))
    }
}

// A saved PID can mean we stopped before the gate or lost the save after
// sending. Only the journal can say which Started groups and receipts survived.
fn describe_launches(guard: &Guard) -> String {
    let controls = guard.plan.fixture().controls();
    let mut spawns = 0;
    let mut releases = 0;
    let mut execs = 0;
    let mut unknown = String::new();

    for (index, row) in guard.rows.iter().enumerate() {
        for step in &row.steps {
            spawns += usize::from(step.spawned.is_some());
            releases += usize::from(step.released.is_some());
            execs += usize::from(step.executed_sha256.is_some());

            let missing = match (step.spawned, &step.released, &step.executed_sha256) {
                (Some(_), None, _) => "release",
                (None, _, _) if !step.spawn_failed => "spawn",
                (_, Some(_), None) if !step.spawn_failed => "exec",
                _ => continue,
            };

            let name = match (index, step.program.as_str()) {
                (0, toolchain::COMPILE) => "compiler",
                (0, toolchain::LINK) => "linker",
                (1, "artifact") => controls[0].0,
                (2, "artifact") => controls[1].0,
                _ => "unknown image",
            };

            write!(unknown, " · {name} {missing} unknown").unwrap();
        }
    }

    let plural = |n| if n == 1 { "" } else { "s" };
    format!(
        "{spawns} confirmed spawn{} · {releases} confirmed release{}{unknown} · {execs}/4 confirmed exec",
        plural(spawns),
        plural(releases)
    )
}

fn describe(out: &mut String, row: &Row, policy: &Policy, index: usize) {
    for (step, delta, gap) in row.charges() {
        if step.truncated {
            writeln!(
                out,
                "  Observed overage · {} B stdout / {} B stderr",
                step.stdout_discarded, step.stderr_discarded
            )
            .unwrap();
        }

        let (Some(left), Some(end), Some(delta)) = (&step.left, &step.after, delta) else {
            continue;
        };

        let name = match step.program.as_str() {
            toolchain::COMPILE | toolchain::LINK | "artifact" => &step.program,
            _ => "unknown image",
        };

        writeln!(out, "  {name} · {} µs CPU / {} µs wall / {} B writable left at release · {delta} µs step including {gap} µs handoff · {} µs cumulative · {} µs throttled · {} B peak · {} B logical / {} B allocated",
            left.cpu_us, left.wall_us, left.writable, end.usage.cpu_us, end.throttled_us,
            end.usage.memory_peak, end.logical, end.usage.scratch_used).unwrap();
    }

    if let Some(end) = &row.final_reading {
        let budget = Budget::new(policy, index, row.since_us);
        let used = &end.usage;
        let cpu_over = used
            .cpu_us
            .saturating_sub(budget.limits.cpu_ms.get() * 1000);
        let wall_over = used.wall_us.saturating_sub(budget.wall_us);
        let memory_over = used
            .memory_peak
            .saturating_sub(budget.limits.memory_bytes.get());
        let bytes_over = used
            .scratch_used
            .max(end.logical)
            .saturating_sub(budget.limits.scratch_bytes.get());
        writeln!(out, "  Final · {} µs CPU · {} µs wall · {} peak tasks · overshoot {cpu_over} µs CPU / {wall_over} µs wall / {memory_over} B memory / {bytes_over} B scratch",
            used.cpu_us, used.wall_us, used.peak_tasks).unwrap();
    }

    if let Some(stop) = row.stop {
        writeln!(out, "  Stopped · {stop:?}").unwrap();
    }
}

pub(super) fn replay_file(bytes: &[u8], trusted: &str) -> Result<String> {
    trusted_report(bytes, trusted)?.summary()
}

// Reopen the actual SQLite copy. Equal summaries alone cannot establish
// that the copied file contains the observation's groups and exact receipts.
pub(super) fn verify_copy(dir: &Path, trusted: &str) -> Result<String> {
    let bytes = read(&dir.join(FINAL))?;
    let report = trusted_report(&bytes, trusted)?;
    ensure(!report.cold[0].damaged)?;
    let plan = &report.guard.plan;
    ensure(read(&dir.join("plan.json"))? == serde_json::to_vec(plan)?)?;
    ensure(read(&dir.join(PROGRESS))? == serde_json::to_vec(&report.guard)?)?;
    let reopened = Report::collect(dir, plan, report.witness)?;
    ensure(serde_json::to_vec(&reopened)? == bytes)?;
    report.summary()
}

fn trusted_report(bytes: &[u8], trusted: &str) -> Result<Report> {
    if bytes.len() as u64 > MAX_FILE || digest(bytes) != trusted {
        return Err(controls::Error::Untrusted.into());
    }

    let report: Report = serde_json::from_slice(bytes)?;
    ensure(serde_json::to_vec(&report)? == bytes)?;
    Ok(report)
}

pub(super) fn inspect(dir: &Path) -> Result<String> {
    let guard: Guard = serde_json::from_slice(&read(&dir.join(PROGRESS))?)?;
    let report = Report::collect(dir, &guard.plan, None)?;
    report.summary()
}
