//! Runner-made evidence that somebody changed afterwards. The outer digest
//! is computed again each time, so the checks inside have to notice.

use serde_json::json;

use super::assignment::*;
use super::*;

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

/// Rewrite one record and renew the digest that names it.
fn rewrite(entry: &mut Value, change: impl FnOnce(&mut Value)) {
    let raw = changed(
        entry["recorded"]["raw"].as_str().unwrap().as_bytes(),
        change,
    );
    entry["recorded"]["sha256"] = digest(&raw).into();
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
        let bytes = host.dispatch(request, input)?;

        match request.attempt {
            FIRST => first = Some(bytes.clone()),
            SECOND => return first.clone().ok_or(Failed::Handle),
            _ => {}
        }

        Ok(bytes)
    });
    let error = result.unwrap_err();
    assert!(error.to_string().contains("wrong attempt"), "{error}");
}
