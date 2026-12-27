//! Match the actual order, including both reopens. A complete set of
//! observations in the wrong order is insufficient.

use super::Event::*;
use super::*;

impl Row {
    pub fn problem(&self) -> Option<&'static str> {
        let events: Vec<_> = self.events.iter().map(|entry| &entry.event).collect();
        let [
            Controls(applied),
            Armed(fresh),
            Dispatched,
            Spawned(group),
            Verified(member),
            Released,
            Checkpoint { started },
            Before(before),
            separation,
            After(after),
            intervention,
            Reaped { group: child, exit },
            tail @ ..,
        ] = events.as_slice()
        else {
            return Some("incomplete or out-of-order attempt");
        };
        let case = self.ticket.case;

        if !applied.matches(case)
            || *group <= 0
            || member != group
            || child != group
            || *started != case.started()
        {
            return Some("controls, launch or checkpoint unverified");
        }

        let tail = if case == Case::Healthy {
            let [OwnerExited(Exit::Code(0)), rest @ ..] = tail else {
                return Some("owner did not complete normally");
            };

            rest
        } else {
            tail
        };

        let [
            NoChildren,
            Final(end),
            Output {
                stdout_bytes,
                stderr_bytes,
            },
            Reopened(first),
            Reopened(second),
            GroupRemoved,
            TreeRemoved,
        ] = tail
        else {
            return Some("reaping, final readings, journal or cleanup unconfirmed");
        };

        if *stdout_bytes > OUTPUT
            || *stderr_bytes > OUTPUT
            || *stderr_bytes != self.ticket.attempt_id.len() as u64 + 2
        {
            return Some("unexpected output");
        }

        if first != second || !self.consistent(first, *group) {
            return Some("durable history unverified");
        }

        if let Some(reason) = counters::pressure(case, *group, fresh, before, after, end) {
            return Some(reason);
        }

        if case == Case::Healthy {
            return (!matches!(separation, OwnerClosedPipe)
                || !matches!(intervention, Finish)
                || *exit != Exit::Code(0)
                || !end.below_stop())
            .then_some("healthy control did not finish normally");
        }

        if !matches!(separation, OwnerExited(Exit::Signal(9))) || *exit != Exit::Signal(9) {
            return Some("owner or workload death unverified");
        }

        if !expected(case, *group, intervention, after, end) {
            return Some("wrong or missing intervention");
        }

        None
    }

    fn consistent(&self, journal: &Journal, group: i32) -> bool {
        let expected: Vec<_> = self
            .ticket
            .case
            .started()
            .then_some(group)
            .into_iter()
            .collect();

        let receipt = if self.ticket.case == Case::Healthy {
            ReceiptState::Completed(Completion {
                ticket: self.ticket.clone(),
                group,
                exit_code: 0,
            })
        } else {
            ReceiptState::Absent
        };

        journal.attempt_id == self.ticket.attempt_id
            && journal.new_work_held
            && journal.groups == expected
            && journal.receipt == receipt
    }
}

fn expected(case: Case, group: i32, event: &Event, after: &Sample, end: &Sample) -> bool {
    let cause = match case {
        Case::Memory(_) => return *event == MemoryStep,
        Case::Busy(_) => Cause::Cpu,
        Case::Idle(_) => Cause::Wall,
        Case::Healthy => return false,
    };

    let Stop {
        cause: actual,
        sample: Some(stop),
        sent: true,
    } = event
    else {
        return false;
    };

    cause == *actual && counters::triggered(case, group, after, stop, end)
}
