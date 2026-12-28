//! Conditions for a complete exchange, independent of the answer key.
//! Keep a valid checker result even when a disposal fact is missing.

use super::*;

pub(super) fn exchange(guard: &Guard) -> Result<()> {
    ensure(
        guard.cleaned
            && guard.disposal == Some(Disposal::Released)
            && guard.bundle.is_some()
            && guard.rows.len() == 3,
    )?;
    let artifact = guard.artifact().ok_or(Error::Damaged)?;
    let mut end_us = 0;
    let mut groups = std::collections::BTreeSet::new();

    for (index, row) in guard.rows.iter().enumerate() {
        attempt(&guard.plan, index, row, &artifact)?;
        let last = row.final_reading.as_ref().ok_or(Error::Damaged)?;
        ensure(row.since_us >= end_us && row.groups().into_iter().all(|pid| groups.insert(pid)))?;
        end_us = row
            .since_us
            .checked_add(last.usage.wall_us)
            .ok_or(Error::Damaged)?;
        let delivered = row.delivery(&guard.plan, index, Some(artifact.clone()))?;
        let actual = row.receipt.as_ref().ok_or(Error::Damaged)?;
        ensure(Receipt::copy(&delivered)? == *actual)?;
        let record = Record::decode(&delivered.bytes).map_err(|_| Error::Damaged)?;
        ensure(record.clean() && actual.diagnostics.agree(&record))?;

        if index > 0 {
            ensure(
                record.stdout == [FAILS, HOLDS][index - 1]
                    && record.stderr == b"scratch held 0 bytes",
            )?;
        }
    }

    Ok(())
}

/// Do not advance to another dispatch on a superficially clean exit. The
/// same native evidence must survive both this check and offline replay.
pub(in super::super) fn attempt(
    plan: &Plan,
    index: usize,
    row: &Row,
    artifact: &str,
) -> Result<()> {
    let policy = &plan.candidate.policy;
    let budget = Budget::new(policy, index, row.since_us);
    let last = row.final_reading.as_ref().ok_or(Error::Damaged)?;
    ensure(
        row.complete()
            && row.kill_sent.is_none()
            && row.intervention.is_none()
            && row.applied == Some(policy.applied(index))
            && row.steps.len() == if index == 0 { 2 } else { 1 },
    )?;
    let mut previous = None;

    for (i, step) in row.steps.iter().enumerate() {
        let (program, sha) = if index == 0 {
            let tool = [toolchain::COMPILE, toolchain::LINK][i];
            let sha = plan
                .candidate
                .files
                .get(Path::new(tool))
                .ok_or(Error::Damaged)?;
            (tool, sha.as_str())
        } else {
            ("artifact", artifact)
        };

        ensure(
            step.attempt == row.attempt
                && step.program == program
                && step.staged_sha256 == sha
                && step.executed_sha256.as_deref() == Some(sha)
                && (program == toolchain::LINK || step.object_sha256.is_none()),
        )?;
        previous = Some(launch(&budget, previous, step)?);
    }

    let exit = previous.ok_or(Error::Damaged)?;
    ensure(
        last.follows(exit)
            && last.usage.cpu_us == exit.usage.cpu_us
            && last.usage.memory_peak == exit.usage.memory_peak
            && last.usage.scratch_used == exit.usage.scratch_used
            && last.logical == exit.logical
            && budget.check(Some(exit), Some(last), false, false).is_ok(),
    )?;

    if index == 0 {
        let source = &row.steps[0].before;
        return ensure(
            row.input_sha256.is_none()
                && (plan.mode == Mode::Simulated
                    || source.logical > TRIAL.len() as u64 && source.usage.scratch_used >= 8192)
                && last.logical >= build_bytes(row)?,
        );
    }

    let input = CONTROLS.get(index - 1).ok_or(Error::Damaged)?.1.as_bytes();
    let scratch = row.steps[0].product.as_ref().ok_or(Error::Damaged)?;
    ensure(
        row.steps[0].before.logical == 0
            && row.steps[0].before.usage.scratch_used == 0
            && scratch.sha256 == digest(input)
            && scratch.bytes == input.len() as u64
            && last.logical == scratch.bytes
            && last.usage.scratch_used == 4096
            && row.input_sha256.as_ref() == Some(&scratch.sha256),
    )
}

fn build_bytes(row: &Row) -> Result<u64> {
    let [a, b] = &row.steps[..] else {
        return Err(Error::Damaged);
    };
    let first = a.product.as_ref().ok_or(Error::Damaged)?;
    let second = b.product.as_ref().ok_or(Error::Damaged)?;
    let after = a.after.as_ref().ok_or(Error::Damaged)?;
    ensure(
        a.before.logical.checked_add(first.bytes) == Some(after.logical)
            && b.object_sha256.as_ref() == Some(&first.sha256)
            && b.before.logical.checked_add(second.bytes)
                == row.final_reading.as_ref().map(|s| s.logical)
            && after.logical == b.before.logical
            && after.usage.scratch_used == b.before.usage.scratch_used
            && after.usage.scratch_used > 0
            && b.before.usage.cpu_us >= after.usage.cpu_us,
    )?;
    first.bytes.checked_add(second.bytes).ok_or(Error::Damaged)
}

pub(in super::super) fn launch<'a>(
    budget: &Budget,
    previous: Option<&Reading>,
    step: &'a Step,
) -> Result<&'a Reading> {
    let pid = step.spawned.ok_or(Error::Damaged)?;
    let start = &step.before;
    let release = step.released.as_ref().ok_or(Error::Damaged)?;
    let end = step.after.as_ref().ok_or(Error::Damaged)?;
    let product = step.product.as_ref().ok_or(Error::Damaged)?;
    ensure(
        pid > 0
            && !step.spawn_failed
            && step.started
            && step.reaped == Some(Exit::Code(0))
            && !step.truncated
            && product.bytes > 0
            && valid_hash(&product.sha256)
            && (previous.is_some() || start.fresh())
            && start.usage.empty()
            && release.usage.live(pid)
            && end.usage.empty()
            && end.usage.cpu_us > start.usage.cpu_us
            && end.usage.memory_peak > 0
            && end.usage.wall_us > release.usage.wall_us
            && step.cleanup_us <= end.usage.wall_us.saturating_sub(release.usage.wall_us)
            && start.logical == release.logical
            && start.usage.scratch_used == release.usage.scratch_used
            && budget.check(previous, Some(start), true, false).is_ok()
            && budget
                .check(Some(start), Some(release), true, false)
                .is_ok()
            && step.left == Some(budget.balance(release))
            && budget.check(Some(release), Some(end), false, false).is_ok(),
    )?;
    Ok(end)
}
