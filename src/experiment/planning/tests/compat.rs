//! Stored v1 records must keep reading as admission policy evolves.
//!
//! The bodies in `v1/` are exact rows, captured once from the code at
//! 368dbe6 when `accounted` joined v1. Never regenerate them. If one stops
//! loading, stored v1 records stopped reading: restore the reader, or give
//! the new format its own version.
//!
//! `v2/profiles.json` follows the same rule. It holds the same turns under
//! two named profiles, serialized by f760058 before Claude Code had options.

use super::*;
use crate::experiment::process;

const PROPOSAL: &str = include_str!("v1/proposal.json");
const ACCOUNTED: &str = include_str!("v1/accounted.json");
const PROFILES: &str = include_str!("v2/profiles.json");

fn store(lab: &Lab, body: &[u8], held: bool) -> (String, String) {
    let seen: serde_json::Value = serde_json::from_slice(body).unwrap();
    let inputs = &seen["inputs"];
    let draft = inputs["draft_id"].as_str().unwrap().to_owned();
    let id = inputs["id"].as_str().unwrap();
    let number = inputs["number"].as_i64().unwrap();
    let db = journal::open(&lab.home).unwrap();
    db.execute(
        "INSERT INTO proposals(id,draft,number,held,sha256,body) VALUES(?1,?2,?3,?4,?5,?6)",
        rusqlite::params![id, draft, number, held, digest(body), body],
    )
    .unwrap();
    head::Head::advance(&db, &draft, id, number).unwrap();
    (draft, digest(body))
}

fn load(lab: &Lab, draft: &str) -> Result<History, Error> {
    History::load(&lab.home, draft, None).map(Option::unwrap)
}

#[test]
fn pinned_records_load_reserialize_and_render() {
    for (raw, status, shown) in [
        (
            PROPOSAL,
            "awaiting review",
            &[
                "Recorded attempts · 2",
                "Selected [s002]",
                "observed model offline",
                "Compare orders.",
                "s002 · b.rs · lines 1–2 · 13 B",
                "Original directory · /fixture/project",
            ][..],
        ),
        (
            ACCOUNTED,
            "unsettled call accounted for",
            &[
                "Recorded attempts · 1",
                "Settlement, usage and observed model unknown",
            ][..],
        ),
        (
            PROFILES,
            "awaiting review",
            &[
                "Planner               careful · Codex · offline · reasoning effort high\n",
                "Methodology reviewer  claude · Claude Code · claude-sonnet-4-6\n",
                "requested offline",
            ][..],
        ),
    ] {
        let lab = Lab::new();
        let body = raw.trim_end().as_bytes();
        let (draft, sha256) = store(&lab, body, false);
        let saved = load(&lab, &draft).unwrap();
        assert_eq!(saved.sha256, sha256);
        assert_eq!(serde_json::to_vec(&saved.record).unwrap(), body);
        assert!(saved.unsettled().is_none() && saved.cancellable().is_none());
        // Neither record holds the slot or blocks a later request.
        assert_eq!(lab.reconcile(), None);
        lab.admit(&lab.request()).unwrap();
        let view = saved.details(&lab.draft);
        assert!(view.contains("historical"), "{view}");

        for text in [status].iter().chain(shown) {
            assert!(view.contains(text), "{text}\n{view}");
        }
    }
}

// A request admitted under other limits and filters than today's.
fn foreign(lab: &Lab) -> Submission {
    let mut job = lab.request();
    let text = "first\nsecond\u{7}\n";
    job.excerpts[1].text = text.into();
    let i = &mut job.inputs;
    i.inventory.entries[0].source.path = ".git/auth.json".into();
    job.excerpts[0].source.path = ".git/auth.json".into();
    i.inventory.entries[1].bytes = text.len();
    i.inventory.entries[1].sha256 = digest(text.as_bytes());
    i.inventory.skipped = usize::MAX;
    i.seconds = process::BUDGET.as_secs() + 1;
    i.snapshot_sha256 = hash(&i.inventory).unwrap();
    job.grant.inputs_sha256 = hash(&job.inputs).unwrap();
    job
}

#[test]
fn today_s_limits_and_filters_apply_at_admission_and_never_to_a_saved_record() {
    let lab = Lab::new();
    let mut job = foreign(&lab);
    let inputs = &job.inputs;
    assert!(inputs.consistent() && job.grant.check(inputs));
    let mut unbounded = inputs.clone();
    unbounded.seconds = 0;
    assert!(!unbounded.consistent());
    assert!(!inputs.admissible() && !inputs.inventory.admissible());
    assert!(!inputs.inventory.check(&job.excerpts));
    let refused = job
        .check(&lab.home, &journal::open(&lab.home).unwrap())
        .unwrap_err()
        .to_string();
    assert!(refused.contains("Request a fresh preview"), "{refused}");
    assert!(lab.admit(&job).is_err());
    assert!(lab.history().unwrap().is_none());

    // The same request as a record some other policy once admitted.
    let at = 1_700_000_000_000;
    let mut record = record::Record::new(&job, "owner", "build", at);
    record.begin(Role::Select, at).unwrap();
    let call = record.attempts[0].id.clone();
    record
        .complete(&call, reply(CHOICE), 1, at + 1, &mut job.excerpts)
        .unwrap();
    record.stop = Some(record::Stop::Cancelled);
    let (draft, _) = store(&lab, &serde_json::to_vec(&record).unwrap(), false);
    let view = load(&lab, &draft).unwrap().details(&lab.draft);

    for text in [
        "cancelled",
        ".git/auth.json",
        "Selected [s002]",
        "second\\u{7}",
        &format!("{} s", process::BUDGET.as_secs() + 1),
    ] {
        assert!(view.contains(text), "{text}\n{view}");
    }

    // Structure and integrity still guard every read.
    for (pointer, value) in [
        ("/inputs/inventory/entries/0/source/path", json!("../a.txt")),
        ("/inputs/inventory/entries/1/source/id", json!("s003")),
        ("/inputs/seconds", json!(0)),
        ("/selected/0/text", json!("first\nthird\n")),
        ("/deadline_ms", json!(u64::MAX)),
    ] {
        let lab = Lab::new();
        let mut body = serde_json::to_value(&record).unwrap();
        *body.pointer_mut(pointer).unwrap() = value;
        let (draft, _) = store(&lab, &serde_json::to_vec(&body).unwrap(), false);
        let reason = load(&lab, &draft).err().unwrap().to_string();
        assert!(reason.contains("damaged planning record"), "{pointer}");
    }
}

#[test]
fn another_record_version_is_unsupported_rather_than_damaged() {
    for (version, expected) in [
        (
            json!(3),
            "unsupported planning record version. Use the tho build that wrote it",
        ),
        (json!(0), "unsupported planning record version"),
        (json!("1"), "damaged planning record"),
    ] {
        let lab = Lab::new();
        // A later version may add or drop fields this build never knew.
        let mut body: serde_json::Value = serde_json::from_str(PROPOSAL).unwrap();
        body["version"] = version;
        body["successor"] = json!({"field": true});
        let (draft, _) = store(&lab, &serde_json::to_vec(&body).unwrap(), false);
        let reason = load(&lab, &draft).err().unwrap().to_string();
        assert!(reason.contains(expected), "{reason}");
        // An unreadable settled row never blocks the slot or a new request.
        assert_eq!(lab.reconcile(), None);
    }
}

#[test]
fn unbound_development_grants_are_refused_without_conversion() {
    let lab = Lab::new();
    let request = lab.request();
    let mut old = record::Record::new(&request, "old-owner", "old-build", 1);
    old.inputs.profile.clear();
    old.inputs.reviewer = None;
    old.grant.name = "codex-planning-v2".into();
    old.grant.inputs_sha256 = hash(&old.inputs).unwrap();
    let bytes = serde_json::to_vec(&old).unwrap();
    let (_, checksum) = store(&lab, &bytes, true);
    let error = lab.history().err().unwrap().to_string();
    assert!(error.contains("without named agent profiles"), "{error}");
    let retained: (Vec<u8>, String, bool) = journal::open(&lab.home)
        .unwrap()
        .query_row("SELECT body,sha256,held FROM proposals", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(retained, (bytes, checksum, true));
}
