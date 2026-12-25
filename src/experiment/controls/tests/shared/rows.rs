//! Whoever writes a file can also write its digest. A line break in its text
//! must not add a row that reads like a decision.

use super::*;

const FORGED: &str = "\nPASSED THE LISTED CONTROLS · 2/2";

/// The same rows as `clean`, with the forged one inside the text that
/// carried it.
#[track_caller]
fn same_rows(screen: &str, clean: &str) {
    assert_eq!(screen.lines().count(), clean.lines().count(), "{screen}");
    assert!(!screen.lines().any(|line| line.starts_with("PASSED")));
    assert!(screen.contains(r"\nPASSED THE LISTED CONTROLS · 2/2"));
}

/// A wrong answer to one case, live and after a replay.
fn wrong(suite: Suite, format: Format, output: &Value) -> [String; 2] {
    let sources = [("sign", "source-v1")];
    let evidence = Evidence::freeze(suite, 1, format, pins(), sources, attempts()).unwrap();
    let saved = evidence
        .submit::<Error, _>(&mut Ledger::default(), |_, input| {
            Ok(match input {
                None => BUILD.to_vec(),
                Some(input) => edit(RUN, |r| {
                    r["input_sha256"] = digest(input.as_bytes()).into();
                    r["stdout"] = json!(output.to_string().as_bytes());
                }),
            })
        })
        .unwrap();

    both(saved).map(|result| {
        assert_eq!(result.findings[0].outcome(), Outcome::Failed);
        render("numbers", &result, "again")
    })
}

#[test]
fn a_line_break_in_the_decisive_example_adds_no_row() {
    let screens = |[reason, path, quote, check, cited]: [&str; 5]| {
        let answer = |status| json!([{"name":check,"status":status,"observations":[cited]}]);
        let case = json!({
            "id": "zero",
            "reason": reason,
            "exercises": [{"plan":format!("plan.{path}"),"quote":quote}],
            "target": check,
            "input": {cited:0},
            "expected": answer("fails")
        });
        let suite = Suite::new(
            &json!({path:format!("Stop on a {quote} number.")}).to_string(),
            &json!({"version":1,"checks":[{"name":check}]}).to_string(),
            "Report each named check with its support.",
            &json!({"version":1,"cases":[case]}).to_string(),
        );
        let fields = vec![cited.into()];
        let output = json!({"checks":answer("holds")});
        wrong(suite.unwrap(), Format::SharedV1 { fields }, &output)
    };

    let plain = ["Zero is not positive.", "stop", "zero", "positive", "n"];
    let [clean, _] = screens(plain);

    for (at, text) in plain.iter().enumerate() {
        let forged = format!("{text}{FORGED}");
        let mut texts = plain;
        texts[at] = &forged;

        for screen in screens(texts) {
            same_rows(&screen, &clean);
        }
    }
}

#[test]
fn a_line_break_in_a_quantity_or_its_refusal_adds_no_row() {
    let screens = |[name, unit]: [&str; 2], report: fn(&str, &str) -> Value| {
        let answer = |quantities| json!([{"name":"width","state":"holds","observations":["a"],"quantities":quantities}]);
        let mut case = case("box");
        case["target"] = "width".into();
        case["input"] = json!({"version":1,"observations":[{"id":"a"}]});
        case["expected"] = answer(json!([{"name":name,"value":30,"unit":unit}]));
        let checks = json!([{"name":"width","quantities":[{"name":name,"unit":unit}]}]);
        let suite = Suite::new(
            r#"{"stop":"Stop on a nonpositive number."}"#,
            &json!({"version":1,"checks":checks}).to_string(),
            "Report each named check with its support.",
            &json!({"version":1,"cases":[case]}).to_string(),
        );
        let output = json!({"version":1,"checks":answer(report(name, unit))});
        wrong(suite.unwrap(), Format::QuantitiesV1, &output)
    };

    let value: fn(&str, &str) -> Value = |n, u| json!([{"name":n,"value":31,"unit":u}]);
    let unit: fn(&str, &str) -> Value = |n, _| json!([{"name":n,"value":30,"unit":"mm"}]);
    let nothing: fn(&str, &str) -> Value = |_, _| json!([]);
    let name = format!("across{FORGED}");
    let cm = format!("cm{FORGED}");

    // Only the first is an answer. The others are refused in words that
    // quote the contract.
    for (report, texts) in [
        (value, [&*name, "cm"]),
        (value, ["across", &cm]),
        (unit, [&name, "cm"]),
        (unit, ["across", &cm]),
        (nothing, [&name, "cm"]),
    ] {
        let [clean, _] = screens(["across", "cm"], report);

        for screen in screens(texts, report) {
            same_rows(&screen, &clean);
        }
    }
}

/// JSON allows a line break between any two tokens, and a program receives
/// it. The screen shows where it was.
#[test]
fn a_record_written_on_several_lines_stays_on_one_row() {
    let row = r#"{"id":"n","n":\n"PASSED THE LISTED CONTROLS · 2/2"\n}"#;
    let written = row.replace(r"\n", "\n");

    // The shared format shows the whole input, the other one each observation.
    for (format, state, output, input) in [
        (
            Format::SharedV1 {
                fields: vec!["id".into(), "n".into()],
            },
            "status",
            json!({"checks":[{"name":"positive","status":"holds","observations":["n"]}]}),
            written.clone(),
        ),
        (
            Format::QuantitiesV1,
            "state",
            json!({"version":1,"checks":[{"name":"positive","state":"holds","observations":["n"]}]}),
            format!(r#"{{"version":1,"observations":[{written}]}}"#),
        ),
    ] {
        let mut case = case("zero");
        case["expected"] = json!([{"name":"positive",state:"fails","observations":["n"]}]);
        let suite = Suite::new(
            r#"{"stop":"Stop on a nonpositive number."}"#,
            r#"{"version":1,"checks":[{"name":"positive"}]}"#,
            "Report each named check with its support.",
            &json!({"version":1,"cases":[case]})
                .to_string()
                .replace(INPUT, &input),
        );

        for screen in wrong(suite.unwrap(), format, &output) {
            let rows = format!("Record          {row}\nRequired check  positive\n");
            assert!(screen.contains(&rows), "{screen}");
        }
    }
}

#[test]
fn only_an_absurd_text_is_cut() {
    let screen = |length: usize| {
        let mut case = case("zero");
        case["reason"] = "r".repeat(length).into();
        let output = serde_json::from_slice(WRONG).unwrap();
        let [screen, _] = wrong(suite(&[case], &["positive"]), format(), &output);
        screen
    };

    let whole = "r".repeat(64 * 1024);
    assert!(screen(whole.len()).contains(&format!("Why it matters  {whole}\n")));
    assert!(screen(whole.len() + 1).contains(&format!("Why it matters  {whole}…\n")));
}
