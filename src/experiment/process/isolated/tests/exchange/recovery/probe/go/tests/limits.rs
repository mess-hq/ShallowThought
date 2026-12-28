use super::*;
use crate::experiment::process::isolated::streams::Streams;
use std::time::Duration;

fn reading(cpu_us: u64, wall_us: u64) -> Reading {
    Reading {
        usage: Sample {
            cpu_us,
            wall_us,
            ..Sample::default()
        },
        ..Reading::default()
    }
}

#[test]
fn compiler_charge_survives_the_handoff_in_native_units() {
    let mut budget = Budget::new(&Policy::fixed(), 0, 0);
    budget.limits.cpu_ms = 100.try_into().unwrap();
    let compiler = reading(70_000, 90_000);
    let linker = reading(70_000, 150_000);
    let release = |sample: &Reading| budget.check(Some(&compiler), Some(sample), true, false);
    assert_eq!(release(&linker).unwrap().cpu_us, 30_000);
    assert_eq!(release(&reading(70_999, 170_000)).unwrap().cpu_us, 29_001);
    let crossing = reading(100_000, 200_000);
    assert_eq!(
        budget.check(Some(&linker), Some(&crossing), false, false),
        Err(Stop::Cpu)
    );
    let mut starts = 0;

    if release(&crossing).is_ok() {
        starts += 1;
    }

    assert_eq!(starts, 0);
    // Negative control: a fresh counter would wrongly authorize 70 ms
    // more CPU at the exact point where the shared guard has stopped.
    let reset = reading(30_000, 200_000);
    assert_eq!(
        budget
            .check(None, Some(&reset), true, false)
            .unwrap()
            .cpu_us,
        70_000
    );
    assert_eq!(release(&reset), Err(Stop::Counters));
}

#[test]
fn handoff_deadline_counters_peak_and_combined_scratch() {
    let policy = Policy::fixed();

    for index in 0..3 {
        for start in [0, policy.outer_us - 90_000] {
            let budget = Budget::new(&policy, index, start);
            let first = reading(39_997, 50_000);
            let check = |now: &Reading, gate| budget.check(Some(&first), Some(now), gate, false);
            let mut now = reading(40_000, budget.wall_us);
            assert_eq!(check(&now, true), Err(Stop::Wall));
            now.usage.wall_us -= 1;
            assert_eq!(check(&now, true).unwrap().wall_us, 1);
            now.usage.memory_peak = budget.limits.memory_bytes.get();
            assert!(check(&now, false).is_ok());
            now.usage.memory_peak += 1;
            assert_eq!(check(&now, false), Err(Stop::Memory));
            now.usage.memory_peak = 0;
            now.usage.memory_events_local.oom_kill = 1;
            assert_eq!(check(&now, false), Err(Stop::Memory));
            now.usage.memory_events_local = MemoryEvents::default();
            let cap = budget.limits.scratch_bytes.get();

            for (logical, allocated) in [(cap, 0), (0, cap), (cap, cap)] {
                now.logical = logical;
                now.usage.scratch_used = allocated;
                assert_eq!(check(&now, false).unwrap().writable, 0);
                assert_eq!(check(&now, true), Err(Stop::Scratch));
                now.logical += 1;
                now.usage.scratch_used += 1;
                assert_eq!(check(&now, false), Err(Stop::Scratch));
            }

            assert_eq!(budget.check(None, None, false, false), Err(Stop::Counters));
            assert_eq!(
                budget.check(None, Some(&first), true, true),
                Err(Stop::Cancelled)
            );
            assert_eq!(
                budget.check(None, Some(&first), false, true),
                Err(Stop::Cancelled)
            );
        }
    }
}

#[test]
fn both_tools_share_each_stream_down_to_the_last_byte() {
    let limits = Policy::fixed().build;

    for (extra_out, extra_err) in [(0, 0), (1, 0), (0, 1)] {
        let mut streams = Streams::new(&limits);

        for (out, err) in [(2000, 1000), (2096 + extra_out, 3096 + extra_err)] {
            let (stdout, mut a) = io::pipe().unwrap();
            let (stderr, mut b) = io::pipe().unwrap();
            streams.stdout.attach(Some(stdout)).unwrap();
            streams.stderr.attach(Some(stderr)).unwrap();
            a.write_all(&vec![42; out]).unwrap();
            b.write_all(&vec![17; err]).unwrap();
            drop((a, b));
            streams.close(Duration::from_secs(10)).unwrap();
        }

        assert_eq!(streams.mark(), (4096, 4096));
        assert_eq!(streams.stdout.truncated, extra_out != 0);
        assert_eq!(streams.stderr.truncated, extra_err != 0);
        assert_eq!(streams.stdout.discarded, extra_out as u64);
        assert_eq!(streams.stderr.discarded, extra_err as u64);
    }
}
