use super::*;

#[test]
fn memory_requires_a_new_local_oom_after_the_live_baseline_on_both_sides() {
    for side in [Side::Before, Side::After] {
        let case = Case::Memory(side);

        for mutate in [
            (|s: &mut Sample| s.memory_events_local = MemoryEvents::default()) as fn(&mut Sample),
            |s| s.memory_events_local.max = 0,
            |s| s.memory_events_local.oom = 0,
            |s| s.memory_events_local.oom_kill = 0,
            |s| s.memory_events_local.oom_kill = 2,
            |s| s.memory_peak = LOWER - 4096,
            |s| s.memory_peak = LOWER + 4096,
            |s| s.cpu_us = STOP_CPU,
            |s| s.wall_us = STOP_WALL,
            |s| s.cpu_us = 20_000,
        ] {
            reject(case, |events| {
                let Final(end) = &mut events[13] else {
                    unreachable!()
                };
                mutate(end);
            });
        }

        reject(case, |events| {
            let After(after) = &mut events[9] else {
                unreachable!()
            };
            after.memory_events_local = MemoryEvents {
                max: 7,
                oom: 1,
                oom_kill: 1,
            };
        });
        reject(case, |events| {
            let Armed(first) = &mut events[1] else {
                unreachable!()
            };
            first.memory_events_local.max = 1;
        });
        reject(case, |events| events.swap(9, 10));
        reject(case, |events| events.swap(8, 10));
        reject(case, |events| {
            events.remove(9);
        });
        reject(case, |events| {
            events.remove(13);
        });
        reject(case, |events| {
            events.insert(
                11,
                Stop {
                    cause: Cause::Wall,
                    sample: None,
                    sent: true,
                },
            );
        });
        reject(case, |events| {
            events[11] = Reaped {
                group: 41,
                exit: Exit::Code(0),
            };
        });
        reject(case, |events| {
            events[0] = Controls(controls(Case::Healthy));
        });
    }
}

#[test]
fn a_signal_and_missing_local_event_fields_are_insufficient() {
    let mut report = serde_json::to_value(simulated(b"missing")).unwrap();
    let sample = &mut report["rows"][5]["events"][13]["event"]["Final"];
    sample["memory_events_local"]
        .as_object_mut()
        .unwrap()
        .remove("max")
        .unwrap();
    let bytes = serde_json::to_vec(&report).unwrap();
    assert!(replay(&bytes, &digest(&bytes)).is_err());
}

#[test]
fn effective_limits_and_final_totals_are_both_required() {
    let case = Case::Busy(Side::After);

    for mutate in [
        (|a: &mut Applied| a.memory_max += 1) as fn(&mut Applied),
        |a| a.swap_max = 1,
        |a| a.cpu_max = "max 100000".into(),
        |a| a.tmpfs_bytes += 1,
        |a| a.tmpfs_inodes += 1,
        |a| a.pids_max += 1,
    ] {
        reject(case, |events| {
            let Controls(applied) = &mut events[0] else {
                unreachable!()
            };
            mutate(applied);
        });
    }

    for mutate in [
        (|s: &mut Sample| s.wall_us = WALL_US + 1) as fn(&mut Sample),
        |s| s.cpu_us = CPU_US + 1,
        |s| s.cpu_us = 1,
        |s| s.memory_peak = MEMORY + 1,
        |s| s.scratch_used += 1,
        |s| s.tasks = 1,
        |s| s.peak_tasks = 5,
        |s| s.populated = 1,
        |s| s.members.push(41),
        |s| s.memory_events_local.max = 1,
    ] {
        reject(case, |events| {
            let Final(end) = &mut events[13] else {
                unreachable!()
            };
            mutate(end);
        });
    }
}

#[test]
fn the_cause_must_match_the_witnessed_live_stop_reading() {
    let case = Case::Busy(Side::After);

    for mutate in [
        (|s: &mut Sample| s.cpu_us = STOP_CPU - 1) as fn(&mut Sample),
        |s| s.wall_us = STOP_WALL,
        |s| s.scratch_used += 1,
        |s| s.populated = 0,
        |s| s.peak_tasks = 5,
        |s| s.members.clear(),
    ] {
        reject(case, |events| {
            let Stop {
                sample: Some(s), ..
            } = &mut events[10]
            else {
                unreachable!()
            };
            mutate(s);
        });
    }

    reject(Case::Idle(Side::Before), |events| {
        let Stop {
            sample: Some(s), ..
        } = &mut events[10]
        else {
            unreachable!()
        };
        s.wall_us -= 1;
    });
    reject(case, |events| {
        let Stop { sent, .. } = &mut events[10] else {
            unreachable!()
        };
        *sent = false;
    });
    reject(case, |events| {
        let Before(s) = &mut events[7] else {
            unreachable!()
        };
        s.members.push(42);
    });
    reject(case, |events| {
        let After(s) = &mut events[9] else {
            unreachable!()
        };
        s.scratch_used /= 2;
    });
    reject(case, |events| {
        events[14] = Output {
            stdout_bytes: OUTPUT + 1,
            stderr_bytes: 66,
        };
    });
    reject(case, |events| {
        events[14] = Output {
            stdout_bytes: 0,
            stderr_bytes: 67,
        };
    });
}

#[test]
fn every_observation_is_required_once_and_in_order() {
    for case in CASES {
        let ticket = plan(b"test")
            .tickets()
            .into_iter()
            .find(|t| t.case == case)
            .unwrap();

        for index in 0..events(&ticket).len() {
            let mut row = Row::new(ticket.clone());
            let mut partial = events(&ticket);
            partial.remove(index);

            for event in partial {
                row.record(event);
            }

            assert!(
                row.check(Version::V3).is_err(),
                "{case:?} missing index {index}"
            );
        }
    }
}
