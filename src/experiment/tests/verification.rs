//! Compare complete streams from the public CLI with the established
//! library interface, on the same copy, independently of trusted replay.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

use super::*;
use crate::cli;

const VIEWS: [&str; 4] = ["", "--details", "--verbose", "--json"];

fn invoke(command: &str, bundle: &Path, option: &str) -> (i32, String, String) {
    let mut args = vec![OsStr::new("tho"), OsStr::new(command), bundle.as_os_str()];

    if !option.is_empty() {
        args.push(OsStr::new(option));
    }

    let (mut stdout, mut stderr) = (vec![], vec![]);
    let status = cli::run(args, &cli::Version::default(), &mut stdout, &mut stderr);
    (
        status,
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

fn contents(bundle: &Path) -> BTreeMap<OsString, Vec<u8>> {
    fs::read_dir(bundle)
        .unwrap()
        .map(|entry| {
            let file = entry.unwrap();
            (file.file_name(), fs::read(file.path()).unwrap())
        })
        .collect()
}

pub(super) fn one_screen(text: &str) {
    assert!(text.lines().count() <= 24, "{text}");
    assert!(text.lines().all(|s| s.chars().count() <= 80), "{text}");
}

pub(super) fn check_views(bundle: &Path) {
    let before = contents(bundle);

    let read = |option| {
        let (status, out, err) = invoke("verify", bundle, option);
        assert_eq!(status, 0, "{option}: {err}");
        assert!(err.is_empty());
        out
    };

    let [summary, details, audit, json] = VIEWS.map(read);
    let saved = Saved::open(bundle).unwrap();
    assert_eq!(audit, format!("{}\n", verify(bundle, false).unwrap()));
    assert_eq!(json, format!("{}\n", verify(bundle, true).unwrap()));
    assert_eq!(
        json,
        format!("{}\n", serde_json::to_string(&saved.record).unwrap())
    );
    assert!(audit.starts_with("VERIFIED — saved evidence only\n"));

    let review = Review::saved(&saved).unwrap();

    if let Some(finding) = review.finding() {
        // Each view escapes the text it quotes. The escape of the complete
        // output is a second guard and must leave that text alone.
        for (shown, full) in [(&summary, false), (&details, true)] {
            let failure = review.failure();
            let text = investigation::inspect(&saved.record, finding, failure, full).unwrap();
            assert_eq!(*shown, format!("{text}\n"));
        }

        one_screen(&summary);
        let (body, _) = summary.rsplit_once("Use --details").unwrap();
        assert!(details.starts_with(body));
        assert!(details.contains("Checks in order"));
        assert!(summary.contains("Evidence    VERIFIED"));
        assert!(!summary.contains("Approved plan") && !summary.contains("owner "));
    } else {
        assert_eq!(summary, audit);
        assert_eq!(details, audit);
    }

    std::thread::scope(|scope| {
        for (option, first) in VIEWS.into_iter().zip([summary, details, audit, json]) {
            scope.spawn(move || assert_eq!(first, read(option)));
        }
    });
    assert_eq!(contents(bundle), before);
}

pub(super) fn refused(bundle: &Path, reason: &str) {
    let views = VIEWS.map(|option| ("verify", option));

    for (command, option) in views.into_iter().chain([("replay", "--trust-local")]) {
        let (status, out, err) = invoke(command, bundle, option);
        assert_eq!(status, 1, "{option}: {err}");
        assert!(out.is_empty(), "{option}: {out}");
        assert!(err.contains(reason), "{option}: {err}");
        assert_eq!(err.lines().count(), 1);
        assert!(!err.contains('\u{1b}') && err.len() < 530);
    }
}

#[test]
fn verification_and_replay_bound_untrusted_field_names_in_parse_errors() {
    let f = Fixture::new();
    f.run(passing).unwrap();
    let mut record = f.record();
    record[format!("bad\nclaim\u{1b}[2J{}", "x".repeat(1024))] = json!(true);
    f.replace_record(&record);
    assert!(matches!(verify(&f.out, false), Err(Error::Json(_))));
    assert!(matches!(
        verify_as(&f.out, VerifyView::Summary),
        Err(Error::Json(_))
    ));
    refused(&f.out, r"bad\nclaim\u{1b}[2J");
}

#[test]
fn fixed_experiment_keeps_its_text_and_json_in_a_fresh_directory() {
    let f = Fixture::new();
    f.run(passing).unwrap();
    let copy = tempdir().unwrap();

    for (name, bytes) in contents(&f.out) {
        fs::write(copy.path().join(name), bytes).unwrap();
    }

    drop(f);
    check_views(copy.path());
}
