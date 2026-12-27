//! One real parent, one witnessed child and one selected lifetime. The
//! subreaper also accounts for children the writer never checkpointed.

use super::*;
use process::Owner;

pub(super) fn run(
    surface: &dyn Surface,
    dir: &Path,
    leaf: Option<&Path>,
    ticket: &Ticket,
    log: &Log,
    output: impl FnOnce(&mut Owner) -> io::Result<Event>,
) -> Observed {
    let start = Instant::now();
    let mut owner = Owner::spawn(dir, leaf, ticket).map_err(|_| Stage::Dispatch)?;
    let gates = owner.gates().map_err(|_| Stage::Dispatch)?;
    let watchdog = Watchdog {
        surface,
        gates,
        start,
        log,
    };
    let live = watchdog.supervise(|watch| {
        let result = observe(surface, start, &mut owner, ticket, watch, log);

        if result.is_err() {
            watch.cancel();
            owner.abort(log).map_err(|_| Stage::Reaping)?;
        }

        process::reap(log).map_err(|_| Stage::Reaping)?;
        result
    });

    if live == Err(Stage::Reaping) {
        return live;
    }

    let end = surface
        .sample(start, Point::Final)
        .map_err(|_| Stage::FinalCounters)?;
    let empty = end.empty();
    log.record(Event::Final(end));

    if !empty {
        return Err(Stage::Reaping);
    }

    // A broken output socket says nothing about the durable checkpoint.
    // Inspect it twice even on capture failure, before considering disposal.
    let captured = output(&mut owner).map(|event| log.record(event));
    reopen(dir, ticket, live.is_err(), log).map_err(|_| Stage::Journal)?;
    captured.map_err(|_| Stage::Output)?;
    live
}

fn observe(
    surface: &dyn Surface,
    start: Instant,
    owner: &mut Owner,
    ticket: &Ticket,
    watch: &Watch,
    log: &Log,
) -> Observed {
    let case = ticket.case;
    watch.issue(Action::Dispatch)?;
    let group = owner.spawned().map_err(|_| Stage::Dispatch)?;
    log.record(Event::Spawned(group));
    owner
        .witness(ticket.attempt_id.as_bytes())
        .map_err(|_| Stage::Membership)?;
    surface.verify(group, case).map_err(|_| Stage::Membership)?;
    log.record(Event::Verified(group));
    watch.issue(Action::Release(group))?;
    let started = owner.checkpoint().map_err(|_| Stage::Checkpoint)?;
    log.record(Event::Checkpoint { started });

    if started != case.started() {
        return Err(Stage::Checkpoint);
    }

    let before = surface
        .sample(start, Point::Before)
        .map_err(|_| Stage::Checkpoint)?;
    let live = before.live(group) && before.below_stop();
    log.record(Event::Before(before));

    if !live {
        return Err(Stage::Checkpoint);
    }

    if case == Case::Healthy {
        owner.close_pipe().map_err(|_| Stage::Checkpoint)?;
        log.record(Event::OwnerClosedPipe);
    } else {
        let status = owner.stop().map_err(|_| Stage::OwnerDeath)?;
        log.record(Event::OwnerExited(status));

        if status != Exit::Signal(libc::SIGKILL) {
            return Err(Stage::OwnerDeath);
        }
    }

    let survived = survivor(surface, start, owner, group, case, log);

    match case {
        Case::Healthy => {
            let finish = survived.and_then(|()| watch.issue(Action::Finish(group)));

            if finish.is_err() {
                watch.cancel();
            }

            // Closing the pipe handed the wait to the owner. Even when the
            // gate closes without a command, collect its child's exit before
            // aborting the owner. A wait cannot turn a refusal into success.
            let waited = owner.completion(log).map_err(|_| Stage::Control);
            finish.and(waited)
        }
        Case::Memory(_) => {
            survived?;
            surface.verify(group, case).map_err(|_| Stage::Membership)?;
            watch.issue(Action::Memory(group))
        }
        Case::Busy(_) | Case::Idle(_) => survived,
    }
}

fn survivor(
    surface: &dyn Surface,
    start: Instant,
    owner: &mut Owner,
    group: i32,
    case: Case,
    log: &Log,
) -> Observed {
    owner.witness(b"S").map_err(|_| Stage::Survivor)?;
    let after = surface
        .sample(start, Point::After)
        .map_err(|_| Stage::Survivor)?;
    let eligible = after.live(group)
        && after.below_stop()
        && after.memory_peak < case.limit()
        && after.memory_events_local == MemoryEvents::default();
    log.record(Event::After(after));

    if eligible {
        Ok(())
    } else {
        Err(Stage::Survivor)
    }
}

fn reopen(dir: &Path, ticket: &Ticket, interrupted: bool, log: &Log) -> Result<()> {
    let journal = fs::read(dir.join(journal::NAME))?;

    for _ in 0..2 {
        let snapshot = Snapshot::inspect(dir)?;

        if interrupted && !snapshot.damaged && snapshot.current().is_none() {
            return Ok(());
        }

        let check = snapshot.current().ok_or(Error::Damaged)?;

        if snapshot.damaged
            || snapshot.history.checks.len() != 1
            || check.groups.len() != 1
            || !check.records.is_empty()
            || check.bundle.is_some()
            || check.cleanup.is_some()
            || check.disposal.is_some()
            || check.frozen() != ticket.manifest()?
            || !check.held()
        {
            return Err(Error::Damaged);
        }

        let receipt = match &check.probe {
            Some(c) if check.unresolved().is_none() => ReceiptState::Completed(c.clone()),
            None if check.unresolved() == Some(&ticket.attempt_id) => ReceiptState::Absent,
            _ => return Err(Error::Damaged),
        };

        let mut writer = Writer::open(dir)?;

        let late = match &receipt {
            ReceiptState::Completed(c) => Fact::ProbeCompleted(c.clone()),
            ReceiptState::Absent => Fact::Started(1),
        };

        let held = matches!(writer.checkpoint(check.owner, late), Err(Error::Lost))
            && matches!(
                writer.claim(ticket.manifest()?, vec![], 0),
                Err(Error::Held)
            );
        log.record(Event::Reopened(Journal {
            attempt_id: check.ids[0].clone(),
            groups: check.groups[0].clone(),
            receipt,
            new_work_held: held,
        }));

        if !held || fs::read(dir.join(journal::NAME))? != journal {
            return Err(Error::Damaged);
        }
    }

    Ok(())
}
