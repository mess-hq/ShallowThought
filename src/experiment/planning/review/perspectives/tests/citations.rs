//! The frozen input alone decides what a hypothesis may quote.

use super::{
    contract::{Basis, Material, Validation},
    journal::Rounds,
    *,
};
use crate::experiment::planning::{self, Brief, digest};

const CONTEXT: &str = "The slowdown appears only on the first scan.";

fn brief(question: &str, context: Option<&str>) -> String {
    let brief = Brief::new(question, context, false).unwrap();
    brief.definition().unwrap()
}

fn check(brief: &str, reply: &str) -> Validation {
    let material = Material {
        brief,
        excerpts: &[],
    };
    assert_eq!(material.basis(), Basis::Brief);
    material.quotable().unwrap();
    material.validate(reply).0
}

fn quoting(citations: Value) -> String {
    json!({"version":1,"answer":{"kind":"hypothesis",
        "explanation":"The first scan may pay a one-time initialization cost.",
        "prediction":"A second scan in the same process should be faster.",
        "weakened_by":"The same slowdown recurs on every scan in that process.",
        "citations":citations}})
    .to_string()
}

fn passage(field: &str, quote: &str) -> Value {
    json!({"claim":"The delay is tied to one scan.","field":field,"quote":quote})
}

#[test]
fn a_brief_quote_must_occur_in_the_field_it_names() {
    let text = brief("Why is it slow?", Some(CONTEXT));
    let source =
        json!({"claim":"Second line.","source_id":"s002","first":2,"last":2,"quote":"second"});
    let mut labelled = passage("context", "only on the first scan");
    labelled["source_id"] = json!("s001");

    for (citations, expected) in [
        (json!([passage("context", "only on the first scan")]), true),
        (json!([passage("question", "Why is it slow?")]), true),
        (
            json!([passage("question", "slow"), passage("context", "slowdown")]),
            true,
        ),
        (
            json!([passage("question", "only on the first scan")]),
            false,
        ),
        (json!([passage("context", "What could explain it?")]), false),
        (json!([passage("context", "Only on the first scan")]), false),
        (json!([passage("context", " ")]), false),
        (json!([passage("plan", "slow")]), false),
        (json!([passage("review_required", "false")]), false),
        // Its TOML spelling is not what the researcher wrote.
        (json!([passage("question", "question = \"Why")]), false),
        (json!([source]), false),
        (json!([labelled]), false),
        (json!([passage("context", "slowdown"), source]), false),
        (json!([]), false),
        (json!(vec![passage("context", "scan"); 9]), false),
    ] {
        let valid = check(&text, &quoting(citations.clone())) == Validation::Hypothesis;
        assert_eq!(valid, expected, "{citations}");
    }

    let unknown = json!({"version":1,"answer":{"kind":"unknown","reason":"No timing."}});
    assert_eq!(check(&text, &unknown.to_string()), Validation::Unknown);
    let absent = brief("Why is it slow?", None);
    let reply = quoting(json!([passage("context", "slow")]));
    assert_eq!(check(&absent, &reply), Validation::InvalidReply);
}

#[test]
fn quotes_match_decoded_text_and_never_repeat_a_key() {
    let context = "Line \"one\" ends.\r\nLa caché froide: 初回だけ遅い\tC:\\scan\nLast 🐢 line.";
    let text = brief("Why?", Some(context));

    for quote in [
        "\"one\" ends.\r\nLa caché",
        "初回だけ遅い\tC:\\scan",
        "scan\nLast 🐢 line.",
        context,
    ] {
        let reply = quoting(json!([passage("context", quote)]));
        assert_eq!(check(&text, &reply), Validation::Hypothesis, "{quote:?}");
    }

    // A reader could not tell these from the original.
    for quote in [
        "\"one\" ends.\nLa",
        "ends.\r",
        "初回だけ\u{200b}遅い",
        "\\\"one\\\"",
        "C:\\\\scan",
    ] {
        let reply = quoting(json!([passage("context", quote)]));
        assert_eq!(check(&text, &reply), Validation::InvalidReply, "{quote:?}");
    }

    let reply = quoting(json!([passage("context", "Last")]));

    for (once, twice) in [
        (
            r#""field":"context""#,
            r#""field":"question","field":"context""#,
        ),
        (r#""quote":"Last""#, r#""quote":"absent","quote":"Last""#),
        (
            r#""kind":"hypothesis""#,
            r#""kind":"unknown","kind":"hypothesis""#,
        ),
    ] {
        assert_eq!(check(&text, &reply), Validation::Hypothesis);
        let repeated = reply.replacen(once, twice, 1);
        assert_ne!(repeated, reply);
        assert_eq!(check(&text, &repeated), Validation::InvalidReply, "{twice}");
    }

    let long = "é".repeat(600);
    let text = brief("Why?", Some(&long));
    let fits = quoting(json!([passage("context", &"é".repeat(512))]));
    let over = quoting(json!([passage("context", &"é".repeat(513))]));
    assert_eq!(check(&text, &fits), Validation::Hypothesis);
    assert_eq!(check(&text, &over), Validation::InvalidReply);
}

#[test]
fn a_source_rules_out_the_brief_and_blank_material_starts_nothing() {
    let review = pooled().read();
    let material = Material::of(&review);
    assert_eq!(material.basis(), Basis::Excerpts);
    material.quotable().unwrap();
    let words = Brief::recorded(&review.brief).unwrap();
    let own = passage("question", words.question());
    let source = hypothesis("From the top.")["citations"][0].clone();

    for (citations, expected) in [
        (json!([source]), Validation::Hypothesis),
        (json!([own]), Validation::InvalidReply),
        (json!([source, own]), Validation::InvalidReply),
    ] {
        assert_eq!(material.validate(&quoting(citations)).0, expected);
    }

    // The schema a provider enforces offers the same single choice.
    for (basis, key) in [(Basis::Excerpts, "source_id"), (Basis::Brief, "field")] {
        let schema: Value = serde_json::from_str(basis.schema()).unwrap();
        let citation = schema
            .pointer("/properties/answer/anyOf/0/properties/citations/items")
            .unwrap();
        assert_eq!(citation["additionalProperties"], json!(false));
        assert_eq!(citation["required"][1], json!(key));
    }

    for (brief, excerpts) in [
        (brief("\u{200b}", None), &[][..]),
        (brief("\u{200b}", Some("\u{2060}\u{200b}")), &[]),
    ] {
        let hidden = Material {
            brief: &brief,
            excerpts,
        };
        let error = hidden.quotable().unwrap_err().to_string();
        assert!(error.contains("no visible text to quote"), "{error}");
    }

    // The same check runs before anyone is asked for a question.
    let mut review = review;
    review.check_round().unwrap();
    review.selected.clear();
    review.check_round().unwrap();
    review.brief = brief("\u{200b}", None);
    let error = review.check_round().unwrap_err().to_string();
    assert!(error.contains("no visible text to quote"), "{error}");
}

/// The first development build asked for source quotes without a source.
#[test]
fn an_earlier_brief_round_is_refused_but_its_lost_call_can_settle() {
    let lab = pooled();
    let job = preview(&lab, "1").unwrap().grant().unwrap();
    let (mut journal, _) = admit(&lab, &job).unwrap();
    begin(&mut journal, 0);
    let id = journal.record.inputs.id.clone();
    assert_eq!(
        journal.record.inputs.schema_sha256,
        digest(Basis::Excerpts.schema().as_bytes())
    );
    let owner = HomeLock::held(&lab.home);
    assert!(planning::reconcile(&owner).is_some());

    let mut review = lab.read();
    review.selected.clear();
    let saved = Rounds::read(&lab.db(), &review);
    assert!(saved.list.is_empty());
    let reason = saved.intact().unwrap_err().to_string();
    assert!(reason.contains("used earlier citation rules"), "{reason}");
    assert_eq!(saved.unsettled(false), Some(id.as_str()));
    review.rounds = saved;
    let shown = review.open_plan();
    assert!(shown.contains("Its call is unsettled."), "{shown}");
    let history = review.history();
    assert!(history.contains(&id));
    assert!(history.contains("Call accounting only"));
    assert!(history.contains("Elapsed time, observed model and usage unknown"));
    assert!(review.check_round().is_err());

    planning::settle(&owner, &id).unwrap();
    let saved = Rounds::read(&lab.db(), &review);
    assert_eq!((saved.unsettled(true), saved.open()), (None, false));
    assert!(saved.intact().is_err());
    assert!(idle(&lab.db()).unwrap());
}
