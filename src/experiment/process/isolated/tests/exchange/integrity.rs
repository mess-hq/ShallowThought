//! Runner-made evidence that somebody changed afterwards. The outer digest
//! is computed again each time, so the checks inside have to notice.

use std::sync::atomic::Ordering;

use serde_json::json;

use super::super::at_least_one;
use super::assignment::*;
use super::*;
use crate::experiment::execution::Phase;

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

    // A clean trial that was held to its limits. Each edit denies one part.
    for change in [
        |d: &mut Value| d["effective"]["wall_ms"] = 3_600_000.into(),
        |d: &mut Value| d["effective"] = Value::Null,
        |d: &mut Value| d["boundary"] = Value::Null,
        |d: &mut Value| d["launches"] = json!([]),
        |d: &mut Value| d["launches"][0]["reached"] = false.into(),
        |d: &mut Value| d["reason"] = "the host has no isolation".into(),
        |d: &mut Value| d["retained"] = "left/behind".into(),
    ] {
        let changed = tampered(&bytes, |v| {
            change(&mut v[FIRST]["recorded"]["runner"]["diagnostics"]);
        });
        refused(&changed, "runner diagnostics contradict execution");
    }

    // A program that ended with 3 was reached. One that had to be stopped was
    // at least launched, and a refusal has a reason.
    let (mut host, _root) = Host::simulated(&acting("answer; exit 3"));
    let ended = host.submit(&CONTROLS, "x").unwrap().bytes;
    let (mut host, _root) = Host::simulated(&correct());
    host.runner.backend().missing.set(Some(Phase::Run));
    let refusal = host.submit(&CONTROLS, "x").unwrap().bytes;
    let (mut host, _root) = Host::simulated(&acting("exec /bin/sleep 60"));
    host.run.wall_ms = at_least_one(100);
    let late = host.submit(&CONTROLS, "x").unwrap().bytes;
    let nobody = json!({
        "reason": null, "boundary": null, "effective": null, "launches": [],
        "scratch_bytes": null, "scratch_allocated": null, "retained": null
    });

    for (bytes, attempt, account) in [
        (&ended, FIRST, nobody.clone()),
        (&late, FIRST, nobody.clone()),
        (&refusal, FIRST, nobody.clone()),
        (&bytes, "x-build", nobody),
    ] {
        let changed = tampered(bytes, |v| {
            v[attempt]["recorded"]["runner"]["diagnostics"] = account;
        });
        refused(&changed, "runner diagnostics contradict execution");
    }

    for change in [
        // The launcher alone, and still an exit code of the program.
        |d: &mut Value| {
            d["launches"][0]["reached"] = false.into();
            d["boundary"] = Value::Null;
            d["effective"] = Value::Null;
        },
        // One launch too many for one instance.
        |d: &mut Value| {
            let launch = d["launches"][0].clone();
            d["launches"].as_array_mut().unwrap().push(launch);
        },
    ] {
        let changed = tampered(&ended, |v| {
            change(&mut v[FIRST]["recorded"]["runner"]["diagnostics"]);
        });
        refused(&changed, "runner diagnostics contradict execution");
    }

    // A clean build without its linker, and a refusal that launched something.
    let short = tampered(&bytes, |v| {
        let account = &mut v["x-build"]["recorded"]["runner"]["diagnostics"];
        account["launches"].as_array_mut().unwrap().pop();
    });
    refused(&short, "runner diagnostics contradict execution");
    let busy = tampered(&refusal, |v| {
        let mut account = v["x-build"]["recorded"]["runner"]["diagnostics"].clone();
        account["launches"].as_array_mut().unwrap().pop();
        account["reason"] = "refused".into();
        v[FIRST]["recorded"]["runner"]["diagnostics"] = account;
    });
    refused(&busy, "runner diagnostics contradict execution");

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
