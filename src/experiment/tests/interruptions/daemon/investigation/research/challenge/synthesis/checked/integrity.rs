//! Damage saved records independently of the writer. Repair outer hashes,
//! and where relevant the response identity, to exercise semantic checks.

use super::*;
use crate::experiment::investigation::{research, synthesis};
use crate::experiment::worker::Runtime;

fn refused(f: &Fixture, changed: &Value) {
    f.replace_record(changed);
    let reason = refuse_before_execution(&f.out);
    verification::refused(&f.out, &reason);
}

#[test]
fn only_a_current_explicitly_eligible_runtime_and_the_matching_version_can_be_read() {
    for (mode, historical) in [("single", 7), ("chain", 8), ("brief", 9)] {
        let f = fixture_for(mode);
        done(&f);
        let original = f.record();
        let runtime = &original["plan"]["effective"]["investigation"]["research"]["runtime"];

        for policy in ["restricted-print-v1", "restricted-print-v3"] {
            let mut edited = runtime.clone();
            edited["provider"]["policy"] = json!(policy);
            let parsed = serde_json::from_value::<Runtime>(edited.clone()).unwrap();
            assert!(parsed.research().is_none());
            let mut record = original.clone();
            record["plan"]["effective"]["investigation"]["research"]["runtime"] = edited;
            refused(&f, &record);
        }

        for version in [historical, 11] {
            let mut changed = original.clone();
            changed["version"] = json!(version);
            refused(&f, &changed);
        }

        let mut changed = original;
        let evidence = &mut changed["investigation"];

        match mode {
            "single" => evidence["turns"] = json!([evidence["research"]]),
            "chain" => evidence["research"] = evidence["turns"][0].clone(),
            _ => {
                evidence.as_object_mut().unwrap().remove("synthesis");
            }
        }

        refused(&f, &changed);
    }

    for runtime in [Runtime::ScriptedOrdered {}, Runtime::ScriptedSorted {}] {
        assert!(runtime.research().is_none());
    }
}

/// The saved level is evidence. Resealing the file cannot revise it, and
/// no view or replay may start anything on the way to refusing it.
#[test]
fn an_edited_effort_is_refused_and_a_bare_copy_still_verifies() {
    let f = fixture_requesting("brief", "high");
    done(&f);
    f.calls(FULL);
    let original = f.record();
    let research = "/plan/effective/investigation/research";

    for value in [
        json!("low"),
        json!("xhigh"),
        json!("ultracode"),
        json!(null),
        json!({"high": null}),
        json!(2),
    ] {
        let mut changed = original.clone();
        changed.pointer_mut(research).unwrap()["runtime"]["provider"]["effort"] = value;
        refused(&f, &changed);
    }

    let mut removed = original.clone();
    let provider = &mut removed.pointer_mut(research).unwrap()["runtime"]["provider"];
    provider.as_object_mut().unwrap().remove("effort").unwrap();
    refused(&f, &removed);

    f.replace_record(&original);
    let tmp = tempdir().unwrap();
    let copy = tmp.path().join("copy");
    copy_files(&f.out, &copy);
    drop(f);
    verification::check_views(&copy);
    assert_eq!(replay_steps(&copy).len(), 9);
}

#[test]
fn a_v10_publication_requires_the_correct_schema_binding_and_brief_checkpoint() {
    let f = fixture_for("brief");
    done(&f);
    let db = Connection::open(f.database()).unwrap();
    let schema: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(schema, 10);

    for wrong in [7, 8, 9, 11] {
        db.pragma_update(None, "user_version", wrong).unwrap();
        assert!(Store::open(&f.out, true).is_err());
    }

    db.pragma_update(None, "user_version", schema).unwrap();
    drop(db);

    for key in ["research_binding_sha256", "synthesis", "ready"] {
        let mut original = String::new();
        f.rewrite_journal(|text| {
            original = text.into();
            let mut j: Value = serde_json::from_str(text).unwrap();

            if key == "ready" {
                j["synthesis"]["state"] = json!("ready");
            } else {
                assert!(j.as_object_mut().unwrap().remove(key).is_some());
            }

            j.to_string()
        });
        assert!(status(&f.out, "inspection", true).is_err(), "{key}");
        f.rewrite_journal(|_| original);
        assert_eq!(f.snapshot()["state"], "finished");
    }

    f.calls(FULL);
}

#[test]
fn a_checked_completion_cannot_claim_an_impossible_observation_or_delivery() {
    let f = fixture_for("brief");
    let view = done(&f);
    let a: synthesis::Attempt = serde_json::from_value(attempt(&view).clone()).unwrap();
    let done = a.completion.as_ref().unwrap();
    let original = f.record();

    for (pointer, value) in [
        ("/delivery", json!("login_unconfirmed")),
        ("/delivery", json!("model_not_started")),
        ("/delivery", json!("paused")),
        ("/delivery", json!("expired")),
        ("/observation/estimated_cost_usd", json!(-1)),
        ("/observation/observed_model", json!("claude-opus-4-6")),
        ("/observation/usage/input_tokens", json!(7)),
        ("/observation/usage/uncached_input_tokens", Value::Null),
        ("/observation/usage/reasoning_output_tokens", json!(4)),
    ] {
        let mut row = json!(done);
        *row.pointer_mut(pointer).unwrap() = value;
        let finished = row["finished_unix_ms"].as_u64().unwrap();
        let edited: synthesis::Completion = serde_json::from_value(row).unwrap();
        let sealed = synthesis::Completion::new(
            &a,
            edited.elapsed_ms,
            finished,
            edited.delivery,
            edited.status,
            edited.observation,
            edited.disposition,
        )
        .unwrap();
        let mut record = original.clone();
        record["investigation"]["synthesis"]["state"]["attempt"]["completion"] = json!(sealed);
        f.replace_record(&record);
        verification::refused(&f.out, "inconsistent synthesis");
    }

    let a: research::Attempt = serde_json::from_value(view["turns"][0].clone()).unwrap();
    let done = a.completion.as_ref().unwrap();

    for delivery in [
        None,
        Some(research::Delivery::LoginUnconfirmed),
        Some(research::Delivery::ModelStarted),
    ] {
        let mut obs = done.observation.clone();

        if delivery == done.delivery {
            obs.usage.as_mut().unwrap().cached_input_tokens = Some(u64::MAX);
        }

        let sealed = research::Completion::new(
            &a,
            done.elapsed_ms,
            done.finished_unix_ms,
            delivery,
            done.status.clone(),
            obs,
            done.disposition.clone(),
        )
        .unwrap();
        let mut record = original.clone();
        record["investigation"]["turns"][0]["completion"] = json!(sealed);
        f.replace_record(&record);
        verification::refused(&f.out, "inconsistent research");
    }

    f.calls(FULL);
}

#[test]
fn direct_records_cannot_acquire_a_checked_delivery_field() {
    let f = enabled();
    completed(&f);
    let original = f.record();

    for value in [Value::Null, json!("model_started")] {
        let mut changed = original.clone();
        changed["investigation"]["turns"][0]["completion"]["delivery"] = value;
        refused(&f, &changed);
    }

    all_calls(&f);
}
