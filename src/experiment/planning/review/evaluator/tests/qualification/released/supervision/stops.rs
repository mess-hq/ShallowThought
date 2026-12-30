//! Negative and interrupted work retains evidence. Never resume after a loss.

use super::*;

#[test]
fn failed_scan_and_mismatched_pair_stop_before_more_work() {
    let (home, lock) = reviewed();
    let lab = &home.lab;

    for count in [1, 2] {
        let confirmation = grant(&home).unwrap();
        let job = claim_experiment(&lock, confirmation).unwrap();
        let scans = Scans {
            change: Some(&|i, reply| {
                if count == 1 {
                    reply["observation"]["identity_check"] = json!(false);
                } else if i == 1 {
                    reply["observation"]["allocated_bytes"] = json!(8192);
                }
            }),
            ..Default::default()
        };
        let mut guard = Guard::default();
        job.execute(&scans, &mut guard).unwrap();
        assert_eq!(scans.calls.get(), count);
        assert_eq!(guard.calls, 0);
        assert!(idle(&lab.db()).unwrap());
    }

    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(report.contains("automount checks lost"));
    assert!(report.contains("paired allocated totals differ"));
    assert!(!report.contains("Verified observations"));
}

#[test]
fn a_withdrawal_mid_scan_keeps_the_receipt_but_permits_no_second_scan() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let job = claim_experiment(&lock, grant(&home).unwrap()).unwrap();

    let change = |_: usize, _: &mut Value| {
        lab.decide(Choice::Withdraw);
        job.watch();
    };

    let scans = Scans {
        change: Some(&change),
        ..Default::default()
    };
    job.execute(&scans, &mut Guard::default()).unwrap();
    assert_eq!(scans.calls.get(), 1);
    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(
        report.contains("Retired") && report.contains("1/4"),
        "{report}"
    );
    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn collector_loss_is_not_a_cleanup_receipt() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let consent = grant(&home).unwrap();
    let job = claim_experiment(&lock, consent.clone()).unwrap();
    let scans = Scans {
        lose: true,
        ..Default::default()
    };
    assert!(job.execute(&scans, &mut Guard::default()).is_err());
    assert_eq!(scans.calls.get(), 1);
    drop(job);
    assert!(experiment::recover(&mut lab.db()).is_err());
    assert!(claim_experiment(&lock, consent).is_err());
    assert!(slot_free(&lab.db()).is_err());
    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(report.contains("possible charge") && report.contains("LostCollector"));
}

#[test]
fn forged_quantity_or_lost_disposal_or_foreign_row_cannot_publish() {
    for case in ["forged", "lost", "rejected", "reused"] {
        let (home, lock) = reviewed();
        let lab = &home.lab;
        let consent = grant(&home).unwrap();
        let mut guard = Guard {
            id: consent.id().to_owned(),
            forged: case == "forged",
            lost: case == "lost",
            rejected: case == "rejected",
            reused: case == "reused",
            ..Default::default()
        };
        let job = claim_experiment(&lock, consent).unwrap();
        let outcome = job.execute(&Scans::default(), &mut guard);
        assert_eq!(outcome.is_ok(), guard.forged, "{outcome:?}");
        assert_eq!(guard.calls, if guard.rejected { 1 } else { 2 });
        assert_eq!(slot_free(&lab.db()).is_ok(), guard.forged);
        let report = lab.read().experiment_evidence(&lab.home, false);
        assert!(!report.contains("Verified observations"), "{report}");

        let reason = match case {
            "forged" => "disagrees",
            "lost" => "LostDisposal",
            _ => "Rejected guard evidence",
        };

        assert!(report.contains(reason), "{report}");
    }
}
