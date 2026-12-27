//! A submission valid under the original v4 terms is evidence of past work.
//! It cannot authorize a new call on a suite with too few distinct inputs.

use super::*;
use crate::experiment::planning::review::evaluator::validation::{Authority, GrantUse, settings};

fn undersized(distinct: usize) -> Lab {
    proposed(|suite| {
        for i in distinct..3 {
            let mut copy = suite["cases"][0].clone();
            copy["id"] = json!(format!("copy-{i}"));
            copy["expected"].as_array_mut().unwrap().reverse();
            suite["cases"][i] = copy;
        }
    })
}

#[test]
fn local_shortfall_precedes_profile_selection_and_preserves_the_proposal() {
    for n in [1, 2] {
        let lab = undersized(n);
        let original = lab.saved();
        let review = lab.read();
        let result = decision(&lab);
        assert_eq!((result.distinct, result.total), (n, 3));
        assert!(result.differences.is_empty() && result.coverage.is_none());
        assert_eq!(review.validation_action().unwrap(), Action::Read);
        assert!(
            Preview::validation(&review, &lab.home, Some("absent"))
                .unwrap()
                .is_none()
        );
        assert!(preview_at(&lab, now_ms().unwrap()).is_err());
        let summary = summary(&lab);
        assert!(summary.contains("Coverage requires at least 3 distinct inputs."));
        assert!(!summary.contains("agree") && !summary.contains("pending"));
        let private = view(&lab);
        assert_eq!(private.matches(" · author case ").count(), 3);
        assert!(private.contains("copy-2"));
        assert!(private.contains("No independent review recorded"));
        assert_eq!(original, lab.saved());
    }
}

// Reconstruct an original request without asking today's preview for permission.
fn original_grant(lab: &Lab) -> (Submission, Request) {
    let review = lab.read();
    let basis = review.preparation_basis().unwrap();
    let prior = &review.preparations.list;
    let assigned = DraftSettings::load(&lab.home, &lab.db(), review.draft()).unwrap();
    let launch = Launches::fixture(lab.launch(), Need::Reviewer);
    let path = lab.home.as_os_str();
    let runtime = settings(&assigned, "codex", &launch, path).unwrap();
    let (authority, request) = Authority::derive(
        &review,
        prior,
        &basis,
        &runtime,
        now_ms().unwrap(),
        GrantUse::Recorded,
    )
    .unwrap();
    let history = History::of(prior, &basis);
    let terms = Terms {
        stage: Stage::Validate,
        review_head: review.tip.clone().unwrap(),
        agents_revision: assigned.revision(),
        previous_sha256: Some(hash(prior.last().unwrap()).unwrap()),
        interface: Some(history.contract().unwrap().binding.clone()),
        second: None,
        shared_model: !authority.overlaps.is_empty(),
        parallel: 1,
        ratings: vec![assigned.preferences.cost("codex")],
        validation: Some(authority),
    };
    let inputs = Inputs::bound(&basis, 3, &request, runtime, Some(terms)).unwrap();
    let job = Submission {
        version: 4,
        grant: inputs.grant(&basis).unwrap(),
        basis,
        inputs,
        launch,
        path: path.as_bytes().to_vec(),
    };
    (job, request)
}

#[test]
fn owner_rechecks_the_minimum_before_reserving_a_slot() {
    let eligible = ready();
    let (job, _) = original_grant(&eligible);
    assert!(admit(&eligible, &job).is_ok());

    for n in [1, 2] {
        let lab = undersized(n);
        let (job, _) = original_grant(&lab);
        let original = lab.saved();
        let error = admit(&lab, &job).err().unwrap().to_string();
        assert!(error.contains("no new control review"), "{error}");
        fs::remove_file(lab.home.join("environment.toml")).unwrap();
        assert_eq!(admit(&lab, &job).err().unwrap().to_string(), error);
        assert!(idle(&lab.db()).unwrap());
        assert_eq!(lab.read().preparations.list.len(), 2);
        assert_eq!(original, lab.saved());
    }
}

#[test]
fn recorded_v4_results_replay_without_authorizing_another_review() {
    let lab = undersized(2);

    for incomplete in [false, true] {
        let mut review = lab.read();
        let (job, request) = original_grant(&lab);
        let now = now_ms().unwrap();
        let mut record = Record {
            version: job.version,
            owner: "test-owner".into(),
            build: "v4".into(),
            accepted_ms: now,
            deadline_ms: now + job.inputs.settings.seconds * 1000,
            basis: job.basis,
            inputs: job.inputs,
            grant: job.grant,
            attempt: None,
            draft: None,
            stop: None,
            retired: None,
            products: Some(Default::default()),
        };

        let answer = if incomplete {
            json!({"kind":"inability","reference":"plan.stop","reason":"Private issue."})
        } else {
            derive(&request)
        };

        let timing = Timing {
            elapsed_ms: 1,
            now: now + 1,
            expired: false,
        };
        record.begin(now).unwrap();
        record
            .complete(&request, reply(&answer), timing, None)
            .unwrap();
        record.check().unwrap();
        record.belongs(&review).unwrap();
        let receipt = record.receipt(0).unwrap().unwrap();
        review.preparations.list.push(record);
        let private = review.evaluator(None, Part::Validation);
        assert!(private.contains(&receipt) && private.contains("1 review call"));
        assert!(private.contains("2 distinct inputs · 3 handles"));
        assert_eq!(review.validation_action().unwrap(), Action::Read);

        if incomplete {
            assert!(private.contains("Incomplete") && private.contains("Private issue."));
            assert!(!private.contains("preview a fresh"));
        } else {
            assert!(private.contains("all 3 cases agree · insufficient coverage"));
            assert!(private.contains("no support for ambiguous or missing evidence"));
        }

        let before = review.evaluator(Some(2), Part::Validation);
        assert!(!before.contains(&receipt) && !before.contains("1 review call"));
        assert!(before.contains("No independent review recorded"));
    }
}
