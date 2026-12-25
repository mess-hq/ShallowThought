//! Runner-made evidence that somebody changed afterwards. The outer digest
//! is computed again each time, so the checks inside have to notice.

mod accounts;

use std::sync::atomic::Ordering;

use serde_json::json;

use super::super::at_least_one;
use super::assignment::*;
use super::observed::{EARLIER, RECORDED};
use super::*;
use crate::experiment::controls::Outcome;
use crate::experiment::execution::{Phase, Status};

const BUILD: &str = "x-build";
const FIRST: &str = "x-trial-1";
const SECOND: &str = "x-trial-2";

fn saved() -> Vec<u8> {
    let (mut host, _root) = Host::simulated(&correct());
    host.submit(&CONTROLS, "x").unwrap().bytes
}

fn changed(bytes: &[u8], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value = serde_json::from_slice(bytes).unwrap();
    change(&mut value);
    serde_json::to_vec(&value).unwrap()
}

/// Change what was captured and leave the frozen assignment byte for byte.
fn tampered(bytes: &[u8], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    const CAPTURES: &str = r#","captures":"#;
    let text = std::str::from_utf8(bytes).unwrap();
    let (frozen, captures) = text.split_once(CAPTURES).unwrap();
    let captures = captures.strip_suffix("}\n").unwrap();
    let captures = changed(captures.as_bytes(), change);
    [frozen.as_bytes(), CAPTURES.as_bytes(), &captures, b"}\n"].concat()
}

/// No replay means no finding, for any case.
#[track_caller]
fn refused(bytes: &[u8], reason: &str) {
    let error = replay(bytes, &digest(bytes)).unwrap_err();
    assert!(matches!(error, controls::Error::Inconsistent(_)), "{error}");
    assert!(error.to_string().contains(reason), "{error}");
}

/// Change what the runner says about one attempt and nothing else.
fn retold(bytes: &[u8], attempt: &str, change: impl FnOnce(&mut Value)) -> Vec<u8> {
    tampered(bytes, |v| {
        change(&mut v[attempt]["recorded"]["runner"]["diagnostics"]);
    })
}

#[track_caller]
fn contradicts(bytes: &[u8], attempt: &str, change: impl FnOnce(&mut Value)) {
    let changed = retold(bytes, attempt, change);
    refused(&changed, "runner diagnostics contradict execution");
}

/// Rewrite one record and renew both digests that name it.
fn rewrite(entry: &mut Value, change: impl FnOnce(&mut Value)) {
    let raw = changed(
        entry["recorded"]["raw"].as_str().unwrap().as_bytes(),
        change,
    );
    let sha256 = digest(&raw);
    entry["recorded"]["runner"]["record_sha256"] = sha256.as_str().into();
    entry["recorded"]["sha256"] = sha256.into();
    entry["recorded"]["raw"] = String::from_utf8(raw).unwrap().into();
}

#[test]
fn an_altered_byte_is_refused_under_either_digest() {
    let bytes = saved();
    let trusted = digest(&bytes);
    let altered = tampered(&bytes, |v| {
        let raw = &mut v[FIRST]["recorded"]["raw"];
        // The last letter of the first answer's check name.
        *raw = raw
            .as_str()
            .unwrap()
            .replacen("118,101", "118,102", 1)
            .into();
    });
    assert_ne!(altered, bytes);
    let error = replay(&altered, &trusted).unwrap_err();
    assert!(matches!(error, controls::Error::Untrusted), "{error}");
    refused(&altered, "changed execution record");
}

#[test]
fn a_record_that_names_another_program_input_or_attempt_is_refused() {
    let bytes = saved();
    let other = digest(b"another");

    for (field, value, reason) in [
        ("artifact_sha256", other.as_str(), "another build artifact"),
        ("source_sha256", &other, "program source"),
        ("input_sha256", &other, "wrong case input"),
        ("attempt", SECOND, "wrong attempt"),
        ("mode", "isolated", "mixed execution provenance"),
        ("policy", "looser", "mixed execution provenance"),
    ] {
        let changed = tampered(&bytes, |v| {
            rewrite(&mut v[FIRST], |r| r[field] = value.into())
        });
        refused(&changed, reason);
    }

    // The trial's own record in the place of its neighbour's.
    let repeated = tampered(&bytes, |v| v[SECOND] = v[FIRST].clone());
    refused(&repeated, "wrong attempt");
}

#[test]
fn a_changed_assignment_is_refused() {
    // Only the assignment has this spelling. A record is a quoted string.
    let text = String::from_utf8(saved()).unwrap();
    let before = r#""attempt":"x-trial-2""#;
    assert_eq!(text.matches(before).count(), 1);
    let renamed = text.replace(before, r#""attempt":"x-trial-1""#);
    refused(renamed.as_bytes(), "changed frozen manifest");

    // With its digest renewed as well, two trials still cannot share an ID.
    let manifest = |text: &str| {
        let (_, rest) = text.split_once(r#""manifest":"#).unwrap();
        let (manifest, _) = rest.split_once(r#","manifest_sha256":"#).unwrap();
        digest(manifest.as_bytes())
    };

    assert!(text.contains(&manifest(&text)));
    let sealed = renamed.replace(&manifest(&text), &manifest(&renamed));
    let error = replay(sealed.as_bytes(), &digest(sealed.as_bytes())).unwrap_err();
    assert!(error.to_string().contains("repeated attempt"), "{error}");
}

#[test]
fn a_missing_record_or_stop_reason_is_no_interruption() {
    let bytes = saved();
    let missing = tampered(&bytes, |v| {
        v.as_object_mut().unwrap().remove(SECOND);
    });
    refused(&missing, "missing execution record");

    let excused = tampered(&bytes, |v| {
        v[SECOND] = json!({"unstarted": {"because": "the host was busy"}});
    });
    refused(&excused, "missing execution record");

    let (mut host, _root) = Host::simulated(&correct());
    host.runner.backend().stuck.set(true);
    let stopped = host.submit(&CONTROLS, "x").unwrap().bytes;

    for change in [
        |v: &mut Value| {
            v.as_object_mut().unwrap().remove(SECOND);
        },
        |v: &mut Value| v[SECOND]["unstarted"]["because"] = "other".into(),
    ] {
        refused(&tampered(&stopped, change), "missing stop reason");
    }
}

#[test]
fn the_checker_refuses_a_substitution_on_arrival_too() {
    let (mut host, _root) = Host::simulated(&correct());
    let evidence = freeze(&CONTROLS, host.selection(), ("double", &correct()), "x").unwrap();
    let mut first = None;
    let result = evidence.submit(&mut Ledger::default(), |request, input| {
        let sent = host.dispatch(request, input)?;

        match request.attempt {
            FIRST => first = Some(sent.bytes.clone()),
            SECOND => return first.clone().map(Delivery::from).ok_or(Failed::Handle),
            _ => {}
        }

        Ok(sent)
    });
    let error = result.unwrap_err();
    assert!(error.to_string().contains("wrong attempt"), "{error}");
}

#[test]
fn diagnostics_cannot_describe_another_record_or_contradict_their_own() {
    let bytes = saved();
    let swapped = tampered(&bytes, |v| {
        let first = v[FIRST]["recorded"]["runner"].take();
        v[FIRST]["recorded"]["runner"] = v[SECOND]["recorded"]["runner"].take();
        v[SECOND]["recorded"]["runner"] = first;
    });
    refused(&swapped, "diagnostics of another record");

    // The same mix-up with each account naming the record it was put beside.
    // Two clean trials look alike, but not in what they measured.
    let swapped = tampered(EARLIER, |v| {
        let [first, second] = ["exchange-trial-1", "exchange-trial-2"];
        let mut account = |id: &str| v[id]["recorded"]["runner"]["diagnostics"].take();
        let accounts = [account(first), account(second)];
        let [one, two] = accounts;
        v[first]["recorded"]["runner"]["diagnostics"] = two;
        v[second]["recorded"]["runner"]["diagnostics"] = one;
    });
    refused(&swapped, "runner diagnostics contradict execution");

    // A clean trial that was held to its limits. Each edit denies one part.
    for change in [
        |d: &mut Value| d["effective"]["wall_ms"] = 3_600_000.into(),
        |d: &mut Value| d["effective"] = Value::Null,
        |d: &mut Value| d["boundary"] = Value::Null,
        |d: &mut Value| d["launches"] = json!([]),
        |d: &mut Value| d["launches"][0]["reached"] = Value::Null,
        |d: &mut Value| d["reason"] = "the host has no isolation".into(),
        |d: &mut Value| d["retained"] = "left/behind".into(),
    ] {
        contradicts(&bytes, FIRST, change);
    }

    let extended = tampered(&bytes, |v| {
        v[FIRST]["recorded"]["runner"]["diagnostics"]["home"] = "elsewhere".into();
    });
    let error = replay(&extended, &digest(&extended)).unwrap_err();
    assert!(error.to_string().contains("unknown field"), "{error}");
}

#[test]
fn a_refusal_cannot_arrive_with_the_account_of_a_clean_run() {
    let (mut host, _root) = Host::simulated(&correct());
    let evidence = freeze(&CONTROLS, host.selection(), ("double", &correct()), "x").unwrap();
    let mut clean = None;
    let result = evidence.submit(&mut Ledger::default(), |request, input| {
        host.cancel
            .store(request.attempt == SECOND, Ordering::Relaxed);
        let mut sent = host.dispatch(request, input)?;

        if request.attempt == SECOND {
            sent.notes = clean.take().ok_or(Failed::Handle)?;
        } else {
            clean = Some(sent.notes.clone());
        }

        Ok::<_, Failed>(sent)
    });
    let error = result.unwrap_err();
    assert!(error.to_string().contains("contradict"), "{error}");
}

/// The program and its launcher are different programs. Neither may answer
/// for the other, and the compiler may not answer for the linker.
#[test]
fn an_ending_belongs_to_a_program_that_was_reached() {
    let clean = saved();
    let failing = "#compile exit 0\n#link exit 2";

    let submit = |source: &str| {
        let (mut host, _root) = Host::simulated(source);
        host.submit(&CONTROLS, "x").unwrap().bytes
    };

    let (unlinked, ended) = (submit(failing), submit(&acting("answer; exit 3")));

    for (bytes, launch) in [(&clean, 0), (&clean, 1), (&unlinked, 0), (&unlinked, 1)] {
        for reached in [Value::Null, false.into()] {
            contradicts(bytes, BUILD, |d| d["launches"][launch]["reached"] = reached);
        }
    }

    contradicts(&ended, FIRST, |d| {
        d["reason"] = "nothing was launched".into()
    });
    contradicts(&ended, FIRST, |d| {
        d["launches"][0]["reached"] = false.into();
        d["boundary"] = Value::Null;
        d["effective"] = Value::Null;
    });

    // One instance has one launch, and a clean build has two.
    contradicts(&ended, FIRST, |d| {
        let launch = d["launches"][0].clone();
        d["launches"].as_array_mut().unwrap().push(launch);
    });
    contradicts(&clean, BUILD, |d| {
        d["launches"].as_array_mut().unwrap().pop();
    });

    // One stopped at a limit may be gone before anybody identified it.
    let verbose = submit(&acting("printf '%05000d' 0"));
    let unknown = |d: &mut Value| d["launches"][0]["reached"] = Value::Null;
    let legal = retold(&verbose, FIRST, unknown);
    let status = trial(&replay(&legal, &digest(&legal)).unwrap(), ZERO).status;
    assert_eq!(status, Status::OutputLimit);
    contradicts(&verbose, FIRST, |d| d["reason"] = "too much".into());
}

#[test]
fn an_attempt_that_launched_nothing_has_a_reason_and_no_boundary() {
    let nobody = json!({
        "reason": null, "boundary": null, "effective": null, "launches": [],
        "scratch_bytes": null, "scratch_allocated": null, "retained": null
    });
    let (mut host, _root) = Host::simulated(&correct());
    host.runner.backend().missing.set(Some(Phase::Run));
    let refusal = host.submit(&CONTROLS, "x").unwrap().bytes;
    let (mut host, _root) = Host::simulated(&acting("exec /bin/sleep 60"));
    host.run.wall_ms = at_least_one(100);
    let late = host.submit(&CONTROLS, "x").unwrap().bytes;

    for bytes in [&refusal, &late] {
        contradicts(bytes, FIRST, |d| *d = nobody.clone());
    }

    // Something ran here, and the host still owes the cause.
    let (mut host, _root) = Host::simulated(&correct());
    host.runner.backend().unlaunched.set(Some(2));
    let unlinked = host.submit(&CONTROLS, "x").unwrap().bytes;
    contradicts(&unlinked, BUILD, |d| d["reason"] = Value::Null);

    contradicts(&refusal, FIRST, |d| {
        let launch = json!({
            "program": "artifact", "group": 7, "reached": true, "end": "exit 0",
            "cleanup_ms": 0, "cpu_ms": null, "peak_bytes": null
        });
        d["launches"] = json!([launch]);
        d["boundary"] = json!({"controls": [], "system": null, "components": []});
        d["effective"] = json!({
            "wall_ms": 1, "cpu_ms": 1, "memory_bytes": 1, "scratch_bytes": 1,
            "processes": 1, "stdout_bytes": 1, "stderr_bytes": 1
        });
    });
}

/// Fixed bytes from today's runner and host, both simulated. Later rules and
/// later wording have to leave the decisions in such files as they were.
#[test]
fn evidence_that_was_saved_earlier_keeps_its_decision() {
    for (bytes, sha256, why) in [
        (
            &include_bytes!("saved/refused.json")[..],
            "cb9ce77c807e540d5a8b5487a85fc5c601264aa391b154e14c3644d62d735649",
            "build did not succeed (unavailable · cleanup not_started)",
        ),
        (
            &include_bytes!("saved/uncertain.json")[..],
            "73a05959fc4bcdf16417b06564f801b431b816eebf3868aaf99deade79a5167c",
            "cleanup unknown after x-trial-1",
        ),
    ] {
        let replay = replay(bytes, sha256).unwrap();
        assert_eq!(finding(&replay).outcome(), Outcome::Incomplete);
        let second = &replay.observations[&finding(&replay).program].runs[ONE];
        assert_eq!(second.reason(), format!("unstarted · {why}"));
    }
}
