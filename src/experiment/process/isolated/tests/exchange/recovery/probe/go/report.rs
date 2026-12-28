//! Portable verification. A successful exit belongs to the observer, never
//! to the last saved guard prefix. Only the checker judges the answers.

pub(super) mod verify;

use std::fmt::Write as _;

use super::*;
use recovery::history::{Check, History};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Audit {
    attempts: Vec<String>,
    groups: Vec<Vec<i32>>,
    receipts: Vec<String>,
    unresolved: Option<String>,
    bundle: Option<String>,
    disposal: Option<Disposal>,
    cleanup: Option<bool>,
}

impl Audit {
    fn from(check: &Check, guard: &Guard) -> Result<Self> {
        ensure(
            check.frozen() == guard.manifest
                && check.owner == 1
                && check.home == hash(&guard.plan)?.as_bytes()
                && check.deadline_ms == guard.plan.deadline_ms
                && check.probe.is_none()
                && !check.cleared,
        )?;
        Ok(Self {
            attempts: check.ids.clone(),
            groups: check.groups.clone(),
            receipts: check.records.iter().map(hash).collect::<Result<_>>()?,
            unresolved: check.unresolved().map(str::to_owned),
            bundle: check.bundle.as_ref().map(|(s, _)| digest(s.as_bytes())),
            disposal: check.disposal,
            cleanup: check.cleanup,
        })
    }

    fn cold(dir: &Path, guard: &Guard) -> Result<Self> {
        let snapshot = Snapshot::inspect(dir)?;
        ensure(!snapshot.damaged && snapshot.history.checks.len() == 1)?;
        Self::from(snapshot.current().ok_or(Error::Damaged)?, guard)
    }

    fn trace(&self) -> String {
        let mut out = String::new();

        for (index, name) in ["build", ZERO, ONE].into_iter().enumerate() {
            let status = match (self.receipts.get(index), self.groups.get(index)) {
                (Some(_), _) => "receipt verified",
                (None, Some(_)) => "no receipt · charge possible",
                _ => "unstarted",
            };

            let groups = self.groups.get(index).map_or(0, Vec::len);
            writeln!(out, "{name} · {groups} Started · {status}").unwrap();
        }

        out
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    pub guard: Guard,
    cold: [Audit; 2],
    pub exit: Option<i32>,
    pub confirmation: Option<String>,
}

impl Report {
    pub fn collect(dir: &Path, plan: &Plan, exit: Option<i32>) -> Result<Self> {
        let guard: Guard = serde_json::from_slice(&read(&dir.join(PROGRESS))?)?;
        ensure(&guard.plan == plan && guard.manifest == plan.manifest()?)?;
        let first = Audit::cold(dir, &guard)?;
        let second = Audit::cold(dir, &guard)?;
        ensure(first == second)?;
        let mut report = Self {
            guard,
            cold: [first, second],
            exit,
            confirmation: None,
        };

        if exit == Some(0) {
            report.confirmation = Some(report.binding()?);
        }

        Ok(report)
    }

    pub fn summary(&self) -> Result<String> {
        ensure(self.cold[0] == self.cold[1])?;
        let (passed, checker) = self.checker()?;
        let guard = &self.guard;
        let simulated = guard.plan.mode == Mode::Simulated;

        let complete = self.verified()? && passed;

        let outcome = match (complete, simulated) {
            (true, true) => "SIMULATED · scripted readings",
            (true, false) => "DEMONSTRATED · reviewed_fixture",
            (false, true) => "HOLD · simulated readings",
            (false, false) => "HOLD · reviewed_fixture",
        };

        let steps = || guard.rows.iter().flat_map(|r| &r.steps);
        let spawned = steps().filter(|s| s.spawned.is_some()).count();
        let released = steps().filter(|s| s.released.is_some()).count();
        let reached = steps().filter(|s| s.executed_sha256.is_some()).count();
        let count = self.cold[0].receipts.len();
        let mut out = format!(
            "{outcome} · {spawned} spawned · {released} released · {reached}/4 confirmed exec · {count}/3 receipts\nChecker · {checker}\n"
        );
        out.push_str(&self.cold[0].trace());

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
            writeln!(
                out,
                "One artifact · {} · cleanup and guard exit confirmed",
                guard.artifact().ok_or(Error::Damaged)?
            )
            .unwrap();
        } else {
            let cleanup = self.cold[0].cleanup == Some(true)
                && guard.cleaned
                && guard.rows.iter().all(Row::disposed)
                && self.cold[0].disposal == guard.disposal
                && matches!(
                    guard.disposal,
                    Some(Disposal::Released | Disposal::NoArtifact)
                );
            let exit = self.exit == Some(0) && self.confirmation.as_ref() == Some(&self.binding()?);
            writeln!(
                out,
                "Cleanup {} · guard exit {} · preserve the directory · no retry",
                if cleanup { "recorded" } else { "unconfirmed" },
                if exit { "recorded" } else { "unconfirmed" },
            )
            .unwrap();
        }

        out.push_str("Saved evaluator execution remains on hold.\n");
        Ok(out)
    }

    pub(super) fn binding(&self) -> Result<String> {
        hash(&("linux-go-guard-exit-v1", &self.guard, &self.cold, self.exit))
    }

    fn verified(&self) -> Result<bool> {
        if self.exit != Some(0)
            || self.confirmation.as_ref() != Some(&self.binding()?)
            || self.cold[0] != self.cold[1]
            || !self.reconstruct().is_ok_and(|a| self.cold[0] == a)
        {
            return Ok(false);
        }

        Ok(verify::exchange(&self.guard).is_ok())
    }

    fn reconstruct(&self) -> Result<Audit> {
        let guard = &self.guard;
        let mut history = History::default();
        history.apply(
            1,
            Fact::Claim {
                manifest: guard.manifest.clone(),
                home: hash(&guard.plan)?.into_bytes(),
                deadline_ms: guard.plan.deadline_ms,
            },
        )?;

        for row in &guard.rows {
            history.apply(2, Fact::Dispatch(row.attempt.clone()))?;

            for group in row.groups() {
                history.apply(2, Fact::Started(group))?;
            }

            if let Some(receipt) = &row.receipt {
                history.apply(2, Fact::Received(Box::new(receipt.clone())))?;
            }
        }

        if let Some(raw) = &guard.bundle {
            history.apply(2, Fact::Bundle(raw.clone()))?;
        }

        if let Some(disposal) = guard.disposal {
            history.apply(2, Fact::Disposal(disposal))?;
        }

        if guard.cleaned {
            history.apply(2, Fact::Cleaned(true))?;
        }

        Audit::from(history.checks.first().ok_or(Error::Damaged)?, guard)
    }

    fn checker(&self) -> Result<(bool, String)> {
        let guard = &self.guard;
        ensure(guard.manifest == guard.plan.manifest()?)?;
        let Some(raw) = &guard.bundle else {
            return Ok((false, "no complete bundle".into()));
        };

        // Rebuild from the exact receipts as well as replaying the copy.
        let evidence = Evidence::from_frozen(&guard.manifest)?;
        let mut rows = guard.rows.iter();
        let (expected, _) = evidence.submit(&mut Ledger::default(), |request, _| {
            let row = rows.next().ok_or(Error::Damaged)?;
            let receipt = row.receipt.as_ref().ok_or(Error::Damaged)?;
            ensure(
                row.attempt == request.attempt && receipt.sha256 == digest(receipt.raw.as_bytes()),
            )?;
            Ok::<_, Error>(receipt.delivery())
        })?;
        ensure(expected == raw.as_bytes() && rows.next().is_none())?;
        let checked = replay(&expected, &digest(&expected))?;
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
            let Some(receipt) = guard.rows.get(index + 1).and_then(|r| r.receipt.as_ref()) else {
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

fn describe(out: &mut String, row: &Row, policy: &Policy, index: usize) {
    for step in &row.steps {
        let (Some(left), Some(end)) = (&step.left, &step.after) else {
            continue;
        };

        let name = match step.program.as_str() {
            toolchain::COMPILE | toolchain::LINK | "artifact" => &step.program,
            _ => "unknown image",
        };

        let delta = end.usage.cpu_us.saturating_sub(step.before.usage.cpu_us);
        writeln!(out, "  {name} · {} µs CPU / {} µs wall / {} B writable left at release · {delta} µs step · {} µs cumulative · {} µs throttled · {} B peak · {} B logical / {} B allocated",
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
    if bytes.len() as u64 > MAX_FILE || digest(bytes) != trusted {
        return Err(controls::Error::Untrusted.into());
    }

    let report: Report = serde_json::from_slice(bytes)?;
    ensure(serde_json::to_vec(&report)? == bytes)?;
    report.summary()
}

pub(super) fn inspect(dir: &Path) -> Result<String> {
    let guard: Guard = serde_json::from_slice(&read(&dir.join(PROGRESS))?)?;
    let report = Report::collect(dir, &guard.plan, None)?;
    report.summary()
}
