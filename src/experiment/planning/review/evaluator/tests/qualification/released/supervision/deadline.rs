//! Exercise the same stop check as private spawn and every monitor poll.
//! The clock advances during staging or supervision. No process is started.

use super::*;

struct Pause<'a> {
    ms: &'a AtomicU64,
    started: bool,
}

impl Collect for Pause<'_> {
    fn scan(&self, _: &[u8], local: Local<'_>) -> Scan {
        assert_eq!(local.stop(), None);
        assert!(setup().scan_ms < setup().total_ms);
        self.ms.store(setup().scan_ms, Ordering::SeqCst);
        let status = local.stop();
        assert_eq!(status, Some(Status::Timeout));
        let timeout = status.unwrap();

        if self.started {
            Scan::Settled(Capture {
                status: timeout,
                stdout: b"partial".to_vec(),
                stderr: Vec::new(),
            })
        } else {
            Scan::Unstarted(timeout)
        }
    }
}

#[test]
fn scan_clock_limits_staging_and_supervision_inside_a_longer_grant() {
    let (home, lock) = reviewed();
    let lab = &home.lab;

    for started in [false, true] {
        let consent = grant(&home).unwrap();
        let job = claim_experiment(&lock, consent.clone()).unwrap();
        let pause = Pause {
            ms: job.clock(),
            started,
        };
        let mut guard = Guard::default();
        job.execute(&pause, &mut guard).unwrap();
        assert_eq!(guard.calls, 0);
        assert!(idle(&lab.db()).unwrap());
        assert!(claim_experiment(&lock, consent).is_err());
        let report = lab.read().experiment_evidence(&lab.home, false);
        let last = report.rsplit("SYNTHETIC · ").next().unwrap();
        assert!(
            last.contains("timeout") && !last.contains("Expired"),
            "{last}"
        );
        assert!(last.contains(if started {
            "1/4 confirmed"
        } else {
            "0/4 confirmed"
        }));
        assert!(last.contains(if started { "stdout 7 B" } else { "stdout 0 B" }));
        assert!(!last.contains("Verified observations") && !last.contains("HOLD"));
    }
}
