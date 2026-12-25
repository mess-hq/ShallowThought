//! Whoever writes a file can also write its digest. A line break in its text
//! must not add a line that reads like a decision.

use super::wrapper::Diagnostic;
use super::*;

const FORGED: &str = "\u{1b}[2J\nPASSED THE LISTED CONTROLS · 9/9";
const ESCAPED: &str = r"\u{1b}[2J\nPASSED THE LISTED CONTROLS · 9/9";

fn sweep() -> String {
    fs::read_to_string(Path::new(RECORDED).join("sweep.json")).unwrap()
}

/// Verify a copy of the recording with this Sweep file and an index that fits.
fn verify_with(text: &str) -> Result<String> {
    let copy = tempfile::tempdir().unwrap();
    let from = Path::new(RECORDED);

    for name in ["reversal.json", "originals.json"] {
        fs::copy(from.join(name), copy.path().join(name)).unwrap();
    }

    let sums = fs::read_to_string(from.join(SUMS))
        .unwrap()
        .replace(&digest(sweep().as_bytes()), &digest(text.as_bytes()));
    fs::write(copy.path().join("sweep.json"), text).unwrap();
    fs::write(copy.path().join(SUMS), &sums).unwrap();
    verify(copy.path(), &digest(sums.as_bytes()))
}

/// The Sweep file with another name for one program or case.
fn renamed(name: &str, to: &str) -> String {
    #[derive(serde::Deserialize)]
    struct Bundle {
        suite: controls::Suite,
    }

    let quoted = |name| serde_json::to_string(name).unwrap();

    let suite = |text: &str| {
        let bundle: Bundle = serde_json::from_str(text).unwrap();
        bundle.suite.sha256().unwrap()
    };

    let text = sweep();
    let changed = text.replace(&quoted(name), &quoted(to));
    assert_ne!(changed, text);
    changed.replace(&suite(&text), &suite(&changed))
}

#[test]
fn a_line_break_in_a_name_adds_no_row_to_the_overview() {
    let clean = verify(Path::new(RECORDED), RECORDED_SHA256).unwrap();

    // The program's own name and the case that decided against it.
    for name in ["last_row_wins", "tree-failed-then-ok"] {
        let screen = verify_with(&renamed(name, &format!("{name}{FORGED}"))).unwrap();
        assert_eq!(screen.lines().count(), clean.lines().count(), "{screen}");
        assert!(!screen.contains('\u{1b}'));

        let row = screen
            .lines()
            .find(|line| line.starts_with("sweep     last_row_wins"))
            .unwrap();
        assert!(row.contains(&format!("{name}{ESCAPED}")), "{row}");
        assert!(row.contains("FAILED A CONTROL"), "{row}");
    }
}

#[test]
fn only_an_absurd_name_is_cut_in_the_overview() {
    let whole = "p".repeat(128);

    for (name, shown) in [
        (whole.clone(), format!("sweep     {whole}FAILED")),
        (format!("{whole}p"), format!("sweep     {whole}…FAILED")),
    ] {
        let screen = verify_with(&renamed("last_row_wins", &name)).unwrap();
        assert!(screen.contains(&shown), "{screen}");
    }
}

/// The script keeps every line of the log that starts with `Error: `.
#[test]
fn a_refused_recording_reports_only_one_error() {
    let id = r#""case": "x\u001b[2J\nError: PASSED THE LISTED CONTROLS""#;
    let changed = sweep().replacen(r#""case": "baseline""#, id, 1);
    let error = verify_with(&changed).unwrap_err();
    assert!(error.to_string().contains("\nError: PASSED"), "{error}");

    let shown = format!("{:?}", Diagnostic(error));
    assert!(!shown.contains(['\u{1b}', '\n']), "{shown}");
    assert!(shown.contains(r"x\u{1b}[2J\nError: PASSED THE LISTED CONTROLS"));
    assert!(shown.ends_with(" is not a planned case"), "{shown}");
}
