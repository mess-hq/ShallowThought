//! Copy the measurements onto a new synthetic ticket. No saved row,
//! identity or exit confirmation is reused.

use super::*;

pub(in super::super) fn busy(events: &mut [Event], after_cpu: u64) {
    for event in events {
        match event {
            Armed(s) => s.wall_us = 3_595,
            Spawned(group) | Verified(group) | Reaped { group, .. } => *group = 5301,
            Before(s) => {
                s.members = vec![5301];
                s.wall_us = 38_575;
                s.cpu_us = 2_140;
                s.memory_peak = 10_432_512;
            }
            After(s) => {
                s.members = vec![5301];
                s.wall_us = 39_868;
                s.cpu_us = after_cpu;
                s.memory_peak = 19_345_408;
            }
            Stop {
                sample: Some(s), ..
            } => {
                s.members = vec![5301];
                s.wall_us = 398_215;
                s.cpu_us = 202_800;
                s.memory_peak = 19_345_408;
            }
            Final(s) => {
                s.wall_us = 437_822;
                s.cpu_us = 203_234;
                s.memory_peak = 19_345_408;
            }
            Output { stdout_bytes, .. } => *stdout_bytes = 124,
            Reopened(journal) if !journal.groups.is_empty() => journal.groups = vec![5301],
            _ => {}
        }
    }
}

#[test]
fn only_v2_rejects_the_flat_pair_in_the_busy_reproduction() {
    for case in [Case::Busy(Side::Before), Case::Busy(Side::After)] {
        for (version, cpu, expected) in [
            (Version::V2, 2_140, Some(Problem::V2AdjacentCharge)),
            (Version::V2, 2_141, None),
            (Version::V3, 2_140, None),
            (Version::V3, 2_141, None),
        ] {
            let mut plan = plan(b"busy reproduction");
            plan.version = version;
            let report = changed(plan, case, |e| busy(e, cpu));
            let screen = assert_outcome(&report, case, expected);

            if version == Version::V3 {
                assert!(screen.contains(&format!(
                    "CPU progress · After → live CPU Stop · Before 2140 µs · After {cpu} µs · Stop 202800 µs · Final 203234 µs"
                )));
            } else {
                assert!(!screen.contains("CPU progress"));
            }
        }
    }
}

#[track_caller]
fn check(case: Case, expected: Option<Problem>, edit: impl FnOnce(&mut Vec<Event>)) -> String {
    let report = changed(plan(b"progress"), case, edit);
    assert_outcome(&report, case, expected)
}

fn samples(events: &mut [Event]) -> Vec<&mut Sample> {
    events
        .iter_mut()
        .filter_map(|event| match event {
            Armed(s)
            | Before(s)
            | After(s)
            | Final(s)
            | Stop {
                sample: Some(s), ..
            } => Some(s),
            _ => None,
        })
        .collect()
}

// Charges in order from Before through Final, including any live stop.
fn charges(events: &mut [Event], cpu: &[u64]) {
    let readings = samples(events);
    assert_eq!(readings.len(), cpu.len() + 1);

    for (sample, value) in readings.into_iter().skip(1).zip(cpu) {
        sample.cpu_us = *value;
    }
}

#[test]
fn progress_must_be_visible_at_the_checkpoint_for_this_case() {
    let healthy = Case::Healthy;
    let screen = check(healthy, None, |e| charges(e, &[10, 10, 11]));
    assert!(screen.contains("Before → Final · Before 10 µs · After 10 µs · Final 11 µs"));
    check(healthy, None, |e| charges(e, &[10, 11, 11]));
    check(healthy, Some(Problem::CpuProgress), |e| {
        charges(e, &[10, 10, 10]);
    });

    for side in [Side::Before, Side::After] {
        let idle = Case::Idle(side);
        let screen = check(idle, None, |e| charges(e, &[10, 10, 11, 11]));
        assert!(
            screen.contains("Before → live wall Stop · Before 10 µs · After 10 µs · Stop 11 µs")
        );
        check(idle, None, |e| charges(e, &[10, 11, 11, 11]));
        check(idle, Some(Problem::CpuProgress), |e| {
            charges(e, &[10, 10, 10, 11]);
        });
        let memory = Case::Memory(side);
        let screen = check(memory, None, |e| charges(e, &[10, 10, 11]));
        assert!(screen.contains("After → Final · Before 10 µs · After 10 µs · Final 11 µs"));

        for after in [10, 11] {
            check(memory, Some(Problem::CpuProgress), |e| {
                charges(e, &[10, after, after]);
            });
        }
    }
}

#[test]
fn a_later_total_cannot_repair_a_decrease_or_an_unordered_sample() {
    for case in CASES {
        check(case, Some(Problem::InitialCharge), |e| {
            samples(e)[1].cpu_us = 0
        });

        let count = if matches!(case, Case::Busy(_) | Case::Idle(_)) {
            5
        } else {
            4
        };

        for index in 1..count {
            for offset in [0, 1] {
                check(case, Some(Problem::WallOrder), |e| {
                    let mut s = samples(e);
                    s[0].wall_us = 100;
                    s[index].wall_us = s[index - 1].wall_us - offset;
                });
            }
        }

        for index in 2..count {
            for decrease in [
                (|s: &mut Sample, prior: &Sample| s.cpu_us = prior.cpu_us - 1)
                    as fn(&mut Sample, &Sample),
                |s, prior| s.memory_peak = prior.memory_peak - 1,
                |s, prior| {
                    s.peak_tasks = prior.peak_tasks - 1;
                    s.tasks = s.tasks.min(s.peak_tasks);
                },
            ] {
                check(case, Some(Problem::CounterDecrease), |e| {
                    let mut s = samples(e);
                    let (earlier, next) = s.split_at_mut(index);
                    decrease(next[0], earlier.last().unwrap());
                });
            }
        }
    }
}

#[test]
fn a_live_threshold_must_be_crossed_by_the_right_stop() {
    for side in [Side::Before, Side::After] {
        let busy = Case::Busy(side);
        let idle = Case::Idle(side);
        let wrong = Some(Problem::StopThreshold);
        let short = Some(Problem::CpuProgress);
        check(busy, short, |e| charges(e, &[10, 10, 10, STOP_CPU + 1]));

        for (cpu, busy_result, idle_result) in [
            (STOP_CPU - 1, short, None),
            (STOP_CPU, None, wrong),
            (STOP_CPU + 1, None, wrong),
        ] {
            for (case, expected) in [(busy, busy_result), (idle, idle_result)] {
                check(case, expected, |e| charges(e, &[10, 10, cpu, STOP_CPU + 2]));
            }
        }

        for (wall, busy_result, idle_result) in [
            (STOP_WALL - 1, None, wrong),
            (STOP_WALL, wrong, None),
            (STOP_WALL + 1, wrong, None),
        ] {
            for (case, expected) in [(busy, busy_result), (idle, idle_result)] {
                check(case, expected, |e| {
                    let mut s = samples(e);
                    s[3].wall_us = wall;
                    s[4].wall_us = STOP_WALL + 2;
                });
            }
        }
    }
}

#[test]
fn a_final_total_cannot_substitute_for_the_sent_stop_on_the_same_member() {
    let wrong = Some(Problem::Intervention);

    for side in [Side::Before, Side::After] {
        for (case, other) in [
            (Case::Busy(side), Cause::Wall),
            (Case::Idle(side), Cause::Cpu),
        ] {
            check(case, wrong, |e| {
                let Stop { cause, .. } = &mut e[10] else {
                    unreachable!()
                };
                *cause = other;
            });
            check(case, wrong, |e| {
                let Stop { sent, .. } = &mut e[10] else {
                    unreachable!()
                };
                *sent = false;
            });
            let screen = check(case, wrong, |e| {
                let Stop { sample, .. } = &mut e[10] else {
                    unreachable!()
                };
                *sample = None;
            });
            assert!(screen.contains("Stop missing"));
            check(case, Some(Problem::StopMembership), |e| {
                samples(e)[3].members = vec![42];
            });
            check(case, Some(Problem::WorkloadExit), |e| {
                e[11] = Reaped {
                    group: 41,
                    exit: Exit::Signal(15),
                };
            });
        }
    }
}

#[test]
fn growth_does_not_replace_an_ordered_survival_witness() {
    let missing = Some(Problem::SurvivalSequence);
    let dirty = Some(Problem::Pressure);
    let wrong = Some(Problem::Membership);

    for case in CASES {
        let screen = check(case, missing, |e| {
            e.remove(9);
        });
        assert!(screen.contains("After missing"));
        check(case, missing, |e| e.swap(8, 9));
        check(case, Some(Problem::Separation), |e| {
            e[8] = OwnerExited(Exit::Code(0));
        });

        for (index, minimum) in [(1, 8 << 20), (2, 16 << 20)] {
            check(case, wrong, |e| samples(e)[index].members.push(42));
            check(case, dirty, |e| samples(e)[index].scratch_used -= 1);
            check(case, dirty, |e| samples(e)[index].memory_peak = minimum - 1);
            check(case, dirty, |e| {
                samples(e)[index].memory_events_local.max = 1
            });
        }
    }
}

#[test]
fn live_samples_and_normal_finishes_stay_strictly_below_both_thresholds() {
    let early = Some(Problem::LiveThreshold);
    let late = Some(Problem::FinishThreshold);

    for (cpu, wall, live, finish) in [
        (STOP_CPU - 1, STOP_WALL - 1, None, None),
        (STOP_CPU, STOP_WALL, early, late),
        (STOP_CPU + 1, STOP_WALL + 1, early, late),
    ] {
        for side in [Side::Before, Side::After] {
            let busy = Case::Busy(side);
            let idle = Case::Idle(side);
            check(busy, live, |e| {
                charges(e, &[cpu, cpu, STOP_CPU + 2, STOP_CPU + 3])
            });
            check(idle, live, |e| {
                let mut s = samples(e);
                s[2].wall_us = wall;
                s[3].wall_us = STOP_WALL + 2;
            });
        }

        for case in [
            Case::Healthy,
            Case::Memory(Side::Before),
            Case::Memory(Side::After),
        ] {
            check(case, finish, |e| samples(e)[3].cpu_us = cpu);
            check(case, finish, |e| samples(e)[3].wall_us = wall);
        }
    }
}

#[test]
fn final_overshoot_is_bounded_even_after_a_timely_stop() {
    let exceeded = Some(Problem::Ceiling);

    for case in CASES
        .into_iter()
        .filter(|case| matches!(case, Case::Busy(_) | Case::Idle(_)))
    {
        for (cpu, wall, expected) in [
            (CPU_US - 1, WALL_US - 1, None),
            (CPU_US, WALL_US, None),
            (CPU_US + 1, WALL_US, exceeded),
            (CPU_US, WALL_US + 1, exceeded),
        ] {
            check(case, expected, |e| {
                let mut s = samples(e);
                s[4].cpu_us = cpu;
                s[4].wall_us = wall;
            });
        }
    }
}
