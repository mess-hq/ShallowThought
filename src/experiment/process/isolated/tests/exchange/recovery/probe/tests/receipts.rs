//! Receipt failures are checked both when writing the test-only fact and
//! on the portable replay path. The ordinary build receipt stays distinct.

use super::*;

#[test]
fn only_one_normal_completion_for_the_reserved_healthy_work_can_be_recorded() {
    let tickets = plan(b"journal").tickets();
    let control = &tickets[0];
    let valid = Completion {
        ticket: control.clone(),
        group: 41,
        exit_code: 0,
    };

    for change in [
        (|c: &mut Completion| c.group = 42) as fn(&mut Completion),
        |c| c.ticket.attempt_id = digest(b"another attempt"),
        |c| c.ticket.case = Case::Busy(Side::After),
        |c| c.exit_code = 1,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = started(dir.path(), control);
        let mut invalid = valid.clone();
        change(&mut invalid);
        assert!(matches!(
            writer.checkpoint(1, Fact::ProbeCompleted(invalid)),
            Err(Error::Damaged)
        ));
        drop(writer);
        let saved = Snapshot::inspect(dir.path()).unwrap();
        assert!(saved.current().unwrap().probe.is_none());
    }

    let dir = tempfile::tempdir().unwrap();
    let mut writer = started(dir.path(), control);
    writer
        .checkpoint(1, Fact::ProbeCompleted(valid.clone()))
        .unwrap();
    assert!(matches!(
        writer.checkpoint(1, Fact::ProbeCompleted(valid.clone())),
        Err(Error::Damaged)
    ));
    drop(writer);
    let bytes = fs::read(dir.path().join(journal::NAME)).unwrap();

    for _ in 0..2 {
        let saved = Snapshot::inspect(dir.path()).unwrap();
        let check = saved.current().unwrap();
        assert!(!saved.damaged && check.records.is_empty() && check.bundle.is_none());
        assert_eq!(check.probe.as_ref(), Some(&valid));
        let mut next = Writer::open(dir.path()).unwrap();
        assert!(matches!(
            next.checkpoint(1, Fact::ProbeCompleted(valid.clone())),
            Err(Error::Lost)
        ));
        assert!(matches!(
            next.claim(tickets[1].manifest().unwrap(), vec![], 0),
            Err(Error::Held)
        ));
        assert_eq!(fs::read(dir.path().join(journal::NAME)).unwrap(), bytes);
    }
}

fn started(dir: &Path, ticket: &Ticket) -> Writer {
    journal::create(dir).unwrap();
    let mut writer = Writer::open(dir).unwrap();
    let mine = writer.claim(ticket.manifest().unwrap(), vec![], 0).unwrap();
    writer
        .checkpoint(mine, Fact::Dispatch(ticket.attempt_id.clone()))
        .unwrap();
    writer.checkpoint(mine, Fact::Started(41)).unwrap();
    writer
}

#[test]
fn loss_cannot_receive_a_completion_even_with_a_matching_started_group() {
    let ticket = plan(b"journal").tickets()[2].clone();
    let dir = tempfile::tempdir().unwrap();
    let mut writer = started(dir.path(), &ticket);
    let receipt = Completion {
        ticket,
        group: 41,
        exit_code: 0,
    };
    assert!(matches!(
        writer.checkpoint(1, Fact::ProbeCompleted(receipt)),
        Err(Error::Damaged)
    ));
}

#[test]
fn a_checkpoint_or_receipt_cannot_substitute_for_identity_success_or_cleanup() {
    let healthy = Case::Healthy;
    reject(healthy, |e| e.insert(3, Spawned(41)));
    reject(healthy, |e| e.insert(5, Released));
    reject(healthy, |e| {
        e[11] = Reaped {
            group: 41,
            exit: Exit::Code(1),
        }
    });
    reject(healthy, |e| e[12] = OwnerExited(Exit::Signal(9)));
    reject(healthy, |e| {
        e.insert(
            10,
            Stop {
                cause: Cause::Cpu,
                sample: None,
                sent: true,
            },
        )
    });
    reject(healthy, |e| e.push(e[16].clone()));

    for change in [
        (|j: &mut Journal| j.receipt = ReceiptState::Absent) as fn(&mut Journal),
        |j| j.attempt_id = digest(b"late"),
        |j| j.groups.push(41),
        |j| j.new_work_held = false,
        |j| {
            let ReceiptState::Completed(c) = &mut j.receipt else {
                unreachable!()
            };
            c.group += 1;
        },
    ] {
        reject(healthy, |events| {
            for e in &mut events[16..18] {
                let Reopened(journal) = e else { unreachable!() };
                change(journal);
            }
        });
    }

    for case in CASES.into_iter().skip(1) {
        reject(case, |e| e[8] = OwnerExited(Exit::Signal(15)));
        reject(case, |e| e[4] = Verified(42));
        reject(case, |e| {
            e[6] = Checkpoint {
                started: !case.started(),
            }
        });
        reject(case, |e| {
            let foreign = events(&plan(b"late").tickets()[0])[16].clone();
            e[15] = foreign.clone();
            e[16] = foreign;
        });
        reject(case, |events| {
            for e in &mut events[15..17] {
                let Reopened(journal) = e else { unreachable!() };
                journal.groups = if case.started() { vec![] } else { vec![41] };
            }
        });
    }
}
