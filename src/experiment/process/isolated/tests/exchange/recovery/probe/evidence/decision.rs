//! Match the actual order, including both reopens. A complete set of
//! observations in the wrong order is insufficient.

use super::Event::*;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("missing or out-of-order survival evidence")]
    SurvivalSequence,
    #[error("controls, launch or checkpoint unverified")]
    Launch,
    #[error("survival unverified · owner separation missing")]
    Separation,
    #[error("wrong or missing intervention or reaping")]
    ReapingSequence,
    #[error("wrong workload reaped")]
    ReapedGroup,
    #[error("owner did not complete normally")]
    OwnerExit,
    #[error("wrong workload exit")]
    WorkloadExit,
    #[error("reaping, final readings, journal or cleanup unconfirmed")]
    Cleanup,
    #[error("unexpected output")]
    Output,
    #[error("durable history unverified")]
    History,
    #[error("fresh baseline or empty leaf unverified")]
    Leaf,
    #[error("survival unverified · live membership or task count")]
    Membership,
    #[error("wall timestamps did not increase")]
    WallOrder,
    #[error("counter decrease")]
    CounterDecrease,
    #[error("missing initial CPU charge")]
    InitialCharge,
    #[error("inconsistent counters or premature stop")]
    V2AdjacentCharge,
    #[error("stop threshold reached by a live checkpoint")]
    LiveThreshold,
    #[error("resource ceiling exceeded")]
    Ceiling,
    #[error("After memory peak must be below the case limit")]
    AfterMemory,
    #[error("survival unverified · pressure or clean baseline missing")]
    Pressure,
    #[error("stop threshold reached before finish")]
    FinishThreshold,
    #[error("fresh local memory intervention unverified")]
    LocalOom,
    #[error("unexpected memory intervention")]
    UnexpectedOom,
    #[error("insufficient CPU progress")]
    CpuProgress,
    #[error("live workload unverified at stop")]
    StopMembership,
    #[error("wrong intervention · stop thresholds do not match")]
    StopThreshold,
    #[error("wrong or missing intervention")]
    Intervention,
}

impl Row {
    pub fn check(&self, version: Version) -> Result<(), Problem> {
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
            rest @ ..,
        ] = events.as_slice()
        else {
            return Err(Problem::SurvivalSequence);
        };
        let case = self.ticket.case;

        if !applied.matches(case) || *group <= 0 || member != group || *started != case.started() {
            return Err(Problem::Launch);
        }

        let separated = match case {
            Case::Healthy => matches!(separation, OwnerClosedPipe),
            _ => matches!(separation, OwnerExited(Exit::Signal(9))),
        };

        if !separated {
            return Err(Problem::Separation);
        }

        let [intervention, Reaped { group: child, exit }, tail @ ..] = rest else {
            return Err(Problem::ReapingSequence);
        };

        if child != group {
            return Err(Problem::ReapedGroup);
        }

        let expected = if case == Case::Healthy {
            Exit::Code(0)
        } else {
            Exit::Signal(9)
        };

        if *exit != expected {
            return Err(Problem::WorkloadExit);
        }

        let end = self.final_sample(*group, tail)?;
        let samples = counters::Samples {
            fresh,
            before,
            after,
            end,
        };
        samples.check(version, case, *group)?;
        intervention_check(case, *group, intervention, &samples)
    }

    fn final_sample<'a>(&self, group: i32, tail: &[&'a Event]) -> Result<&'a Sample, Problem> {
        let tail = match (self.ticket.case, tail) {
            (Case::Healthy, [OwnerExited(Exit::Code(0)), rest @ ..]) => rest,
            (Case::Healthy, _) => return Err(Problem::OwnerExit),
            _ => tail,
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
            return Err(Problem::Cleanup);
        };

        if *stdout_bytes > OUTPUT
            || *stderr_bytes > OUTPUT
            || *stderr_bytes != self.ticket.attempt_id.len() as u64 + 2
        {
            return Err(Problem::Output);
        }

        if first != second || !self.consistent(first, group) {
            return Err(Problem::History);
        }

        Ok(end)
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

fn intervention_check(
    case: Case,
    group: i32,
    event: &Event,
    samples: &counters::Samples<'_>,
) -> Result<(), Problem> {
    match (case, event) {
        (Case::Healthy, Finish) | (Case::Memory(_), MemoryStep) => Ok(()),
        (
            Case::Busy(_),
            Stop {
                cause: Cause::Cpu,
                sample: Some(stop),
                sent: true,
            },
        )
        | (
            Case::Idle(_),
            Stop {
                cause: Cause::Wall,
                sample: Some(stop),
                sent: true,
            },
        ) => samples.triggered(case, group, stop),
        _ => Err(Problem::Intervention),
    }
}
