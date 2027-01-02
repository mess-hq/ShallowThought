//! A prior qualification can explain an earlier comparison without
//! establishing authority for a new one.

use super::*;

#[test]
fn reapproval_requires_preparation_even_after_a_passing_qualification() {
    let (home, _lock, receipt) = settled_comparison();
    check_reapproval(
        &home,
        &receipt,
        receipt["qualification_id"].as_str().unwrap(),
    );
}

#[test]
fn a_failed_requalification_or_withdrawal_never_falls_back_to_the_first_pass() {
    let (home, lock, receipt) = settled_comparison();
    let failed = qualify(&home, &lock, true);
    let report = check_retained(&home.lab, &receipt, "evaluator_unavailable");
    assert_eq!(report["qualification_id"], failed);
    assert_eq!(report["reason_code"], "qualification_failed");
    assert_eq!(report["comparison"]["historical"], true);
    assert!(grant(&home).is_err());
    check_reapproval(&home, &receipt, &failed);
}

fn check_reapproval(home: &Home, receipt: &Value, previous: &str) {
    let lab = &home.lab;
    lab.decide(Choice::Withdraw);
    check_retained(lab, receipt, "design_approval_required");
    lab.decide(Choice::Approve);
    let next = check_retained(lab, receipt, "evaluator_unavailable");
    assert_eq!(next["reason_code"], "preparation_required");
    assert_eq!(next["phase"], "awaiting_approval");
    assert_eq!(
        next["action"],
        json!({"kind": "human_decision", "actor": "human", "target": "preparation"})
    );
    assert_eq!(next["qualification_id"], previous);
    assert_eq!(
        next["qualification"]["decision_id"],
        receipt["providers"]["decision_id"]
    );
    assert_eq!(
        next["qualification"]["preparation_id"],
        receipt["providers"]["preparation_id"]
    );
    assert_ne!(
        next["providers"]["decision_id"],
        receipt["providers"]["decision_id"]
    );
    assert_eq!(next["comparison"]["historical"], true);
    assert!(next["job_id"].is_null());
    assert!(grant(home).is_err());
}

#[test]
fn damage_to_an_earlier_bundle_does_not_hide_an_intact_qualification_hold() {
    let (home, lock, receipt) = settled_comparison();
    let lab = &home.lab;
    let consent = disclosed(&home).confirm();
    let job = claim(&home, &lock, &consent).unwrap();
    assert_eq!(
        lab.db()
            .execute(
                "UPDATE simulations SET bundle=x'00' WHERE id=?",
                [receipt["qualification_id"].as_str().unwrap()],
            )
            .unwrap(),
        1
    );

    let check = |state| {
        let report = check_blocked_status(&lab.home, &lab.proposal, state);
        assert_eq!(report["history_problem"], "history_unverified");
        assert_eq!(report["qualification_id"], consent.id());
        assert_eq!(report["job_id"], consent.id());
        assert!(report["evidence_sha256"].is_null());
        assert!(report["comparison"].is_null());

        for key in ["passed", "matched", "attempts", "remaining_ms"] {
            assert!(report["qualification"][key].is_null());
        }

        assert!(grant(&home).is_err());
        let pin = receipt["evidence_sha256"].as_str().unwrap();
        assert!(lab.read().verified_result(&lab.db(), pin).is_err());
        report
    };

    let active = check("accepted");
    assert_eq!(active["action"]["kind"], "wait");
    assert_eq!(active["qualification"]["execution"], "running");
    drop(job);
    drop(lock);
    let lost = check("unresolved");
    assert_eq!(lost["unsettled_id"], consent.id());
    assert_eq!(lost["qualification"]["execution"], "unresolved");
    assert_eq!(
        lost["action"],
        json!({"kind":"reconcile","actor":"human","target":"checks"})
    );
    assert_eq!(home.counts(), (2, 36, 1));
}
