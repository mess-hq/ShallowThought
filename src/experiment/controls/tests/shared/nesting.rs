//! A small file can nest thousands of levels. Refusing it must not take much
//! longer than reading it.

use std::time::{Duration, Instant};

use super::*;

const PLAN: &str = r#""plan":{"#;
const CASE: &str = r#""input":{"n":0"#;

/// This many arrays inside the object that opens the plan or the input. The
/// string before them ends in an escape, which must not hide what follows.
fn nested(place: &str, levels: usize) -> String {
    let arrays = "[".repeat(levels) + &"]".repeat(levels);

    if place == PLAN {
        format!(r#"{place}"text":"\\","deep":{arrays},"#)
    } else {
        format!(r#""input":{{"m":"\\","n":{arrays}"#)
    }
}

/// The common pair with a changed plan or input under renewed digests. Only
/// the one of the input in the index is left, because nesting is refused first.
fn crafted(place: &str, levels: usize) -> Vec<u8> {
    let (whole, _) = pair(BUILD, RUN).unwrap();
    let text = String::from_utf8(whole).unwrap();
    let (head, rest) = text.split_once(r#""manifest":"#).unwrap();
    let (manifest, rest) = rest.split_once(r#","manifest_sha256":""#).unwrap();
    let changed = manifest.replacen(place, &nested(place, levels), 1);
    assert_ne!(changed, manifest);
    let sha256 = digest(changed.as_bytes());
    let rest = &rest[sha256.len()..];
    format!(r#"{head}"manifest":{changed},"manifest_sha256":"{sha256}{rest}"#).into_bytes()
}

/// The same change before anything runs.
fn freeze(place: &str, levels: usize) -> Result<Evidence, Error> {
    let suite = suite(&[case("zero")], &["positive"]);
    let text = serde_json::to_string(&suite).unwrap();
    let text = text.replacen(place, &nested(place, levels), 1);
    let suite = serde_json::from_str(&text).unwrap();
    let sources = [("sign", "source-v1")];
    Evidence::freeze(suite, 1, format(), pins(), sources, attempts())
}

/// The parser of the plan stops at the same level. An input now does too.
#[test]
fn a_plan_and_an_input_may_nest_equally_deep() {
    for place in [PLAN, CASE] {
        assert!(freeze(place, 126).is_ok(), "{place}");

        for levels in [127, 128, 500] {
            let live = freeze(place, levels).unwrap_err().to_string();
            assert!(live.contains("nested too deeply"), "{place}: {live}");
            let bytes = crafted(place, levels);
            let error = replay(&bytes, &digest(&bytes)).unwrap_err();
            assert_eq!(error.to_string(), live);
        }
    }
}

/// An ordinary plan or record may hold more than 127 objects and arrays.
#[test]
fn siblings_and_brackets_inside_a_string_are_not_levels() {
    let wide = format!("[{}[]]", "[],{},".repeat(500));
    let text = format!(r#"["\\\"{}\\"]"#, "[{".repeat(500));

    for (place, value) in [(PLAN, &wide), (CASE, &wide), (PLAN, &text), (CASE, &text)] {
        let changed = nested(place, 1).replace("[]", value);
        let suite = serde_json::to_string(&suite(&[case("zero")], &["positive"])).unwrap();
        let suite: Suite = serde_json::from_str(&suite.replacen(place, &changed, 1)).unwrap();
        assert!(suite.for_format(&format()).is_ok(), "{place}");
    }
}

/// Each level used to be parsed again with all the levels inside it. That
/// took 333 seconds for this plan. The bound only has to tell the two apart.
#[test]
fn a_small_file_cannot_keep_a_replay_busy() {
    for place in [PLAN, CASE] {
        let bytes = crafted(place, 84_000);
        assert!((168_000..175_000).contains(&bytes.len()), "{}", bytes.len());
        let start = Instant::now();
        let error = replay(&bytes, &digest(&bytes)).unwrap_err().to_string();
        assert!(error.contains("nested too deeply"), "{place}: {error}");
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(20), "{place}: {elapsed:?}");
    }
}
