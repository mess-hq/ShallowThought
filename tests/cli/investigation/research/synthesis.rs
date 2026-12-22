//! The final turn has its own public contract in the reviewed plan.

use super::*;

#[test]
fn only_an_explicit_challenge_opt_in_can_authorize_a_final_brief() {
    let tmp = research_project();
    let dir = tmp.path();
    let path = dir.join("quoting.toml");
    let challenge = format!("{CAMPAIGN}\npolicy = 'challenge-v1'\n");
    fs::write(&path, &challenge).unwrap();
    let v8 = plan(dir);
    fs::write(&path, format!("{challenge}synthesis = 'brief-v1'\n")).unwrap();
    let preview = plan(dir);
    assert_ne!(v8["plan_id"], preview["plan_id"]);
    assert_eq!(v8["effective"]["steps"], preview["effective"]["steps"]);
    let research = &preview["effective"]["investigation"]["research"];
    assert_eq!(research["max_attempts"], 3);
    let terms = &research["synthesis"];
    assert_eq!(terms["mode"], "brief-v1");
    assert_eq!(terms["record_version"], 9);
    assert_eq!(terms["request_version"], 1);
    assert_eq!(terms["response_version"], 1);
    assert_eq!(terms["max_attempts"], 1);
    assert_eq!(terms["max_elapsed_ms"], 60000);
    assert_eq!(terms["max_request_bytes"], 65536);
    assert_eq!(terms["max_reply_bytes"], 4096);
    assert_eq!(preview["authorization"]["max_worker_attempts"], 4);
    assert_eq!(preview["authorization"]["max_experiments"], 4);
    assert_eq!(preview["authorization"]["synthesis"], *terms);
    let text = inspect(dir, &["plan", "quoting", "--environment", "operator.toml"]);

    for key in ["instructions_sha256", "schema_sha256"] {
        assert_eq!(terms[key].as_str().unwrap().len(), 64);
        assert!(text.contains(terms[key].as_str().unwrap()));
        assert_ne!(research[key], terms[key]);
        assert_eq!(
            research[key],
            v8["effective"]["investigation"]["research"][key]
        );
    }

    for key in ["controls", "cost", "disclosure", "eligibility"] {
        assert!(text.contains(terms[key].as_str().unwrap()), "{key}");
    }

    assert!(text.contains("one optional synthesis"));

    for command in ["plan", "run", "resume", "verify"] {
        assert!(inspect(dir, &[command, "--help"]).contains("brief-v1"));
    }

    untouched(dir);
}

#[test]
fn a_missing_policy_or_unreviewed_option_fails_offline() {
    let tmp = research_project();
    let dir = tmp.path();
    let path = dir.join("quoting.toml");
    let challenge = format!("{CAMPAIGN}\npolicy = 'challenge-v1'\n");

    for invalid in [
        format!("{CAMPAIGN}\nsynthesis='brief-v1'"),
        format!("{challenge}synthesis='brief-v2'"),
        format!("{challenge}synthesis=true"),
        format!("{challenge}synthesis='brief-v1'\nmax_elapsed_ms=100000"),
    ] {
        fs::write(&path, invalid).unwrap();
        for command in [&["validate"][..], &["plan", "quoting"]] {
            let output = offline(
                dir,
                &[command, &["--environment", "operator.toml"]].concat(),
            );
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
        }
    }

    untouched(dir);
}
