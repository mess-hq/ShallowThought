use super::*;
use serde_json::json;

const OK: &str = r#"{"type":"result","subtype":"success","is_error":false,"structured_output":{"claim":"one","source":"two"}}"#;
const REQUESTED: &str = "claude-sonnet-4-6";

fn terminal(more: &str) -> Result<Observation, ProtocolError> {
    let bytes = format!("{},{more}}}", OK.strip_suffix('}').unwrap());
    let mut observation = Observation::default();
    decode(
        REQUESTED,
        bytes.as_bytes(),
        b"auth warning",
        true,
        &mut observation,
    )?;
    Ok(observation)
}

#[test]
fn only_one_complete_structured_terminal_is_an_answer() {
    for bytes in [
        "not json".to_owned(),
        OK.replace(r#""result""#, r#""assistant""#),
        OK.replace(r#""type":"result","#, ""),
        OK.replace(r#""subtype":"success","#, ""),
        OK.replace(r#""is_error":false,"#, ""),
        OK.replace(r#""one""#, r#""one","claim":"one""#),
        OK.replace(r#""two""#, r#""two","extra":1"#),
        OK.replace(r#"{"claim":"one","source":"two"}"#, r#"["one","two"]"#),
        format!("[{OK}]"),
        format!("{OK}{OK}"),
        json!({"type":"result","subtype":"success","is_error":false,"result":r#"{"claim":"one","source":"two"}"#}).to_string(),
    ] {
        assert!(
            decode(REQUESTED, bytes.as_bytes(), &[], true, &mut Observation::default())
                .is_err(),
            "{bytes}"
        );
    }

    for fields in [
        r#""is_error":false"#,
        r#""structured_output":{"claim":"one","source":"two"}"#,
        r#""result":"{\"claim\":\"one\",\"source\":\"other\"}""#,
        r#""errors":["diagnostic-marker"]"#,
        r#""error":{}"#,
        r#""model":"sonnet""#,
        r#""model":"claude-sonnet-4-6","modelUsage":{"claude-opus-4-6":{}}"#,
        r#""modelUsage":{"claude-sonnet-4-6":{},"claude-sonnet-4-6":{}}"#,
        r#""modelUsage":{"claude-sonnet-4-6":{"webSearchRequests":1}}"#,
        r#""usage":{"server_tool_use":{"web_fetch_requests":1}}"#,
        r#""usage":{"inputTokens":1,"input_tokens":1}"#,
        r#""usage":{"input_tokens":18446744073709551615,"cache_read_input_tokens":1,"cache_creation_input_tokens":0}"#,
        r#""usage":{"input_tokens":-1}"#,
        r#""total_cost_usd":-1"#,
    ] {
        assert!(terminal(fields).is_err(), "{fields}");
    }

    terminal(r#""result":"{\"claim\":\"one\",\"source\":\"two\"}""#).unwrap();
}

#[test]
fn partial_usage_preserves_unknowns_and_agreeing_reports_count_once() {
    let unknown = terminal(r#""usage":{},"modelUsage":{}"#).unwrap();
    assert!(unknown.observed_model.is_none());
    assert!(unknown.usage.is_none());
    assert!(unknown.estimated_cost_usd.is_none());

    let partial =
        terminal(r#""usage":{"input_tokens":50,"cache_read_input_tokens":1000}"#).unwrap();
    assert_eq!(
        partial.usage,
        Some(Usage {
            uncached_input_tokens: Some(50),
            cached_input_tokens: Some(1000),
            ..Usage::default()
        })
    );
    let observed = terminal(r#""usage":{"input_tokens":50,"output_tokens":0,"cache_read_input_tokens":1000,"cache_creation_input_tokens":100},"modelUsage":{"claude-sonnet-4-6":{"inputTokens":50,"cacheReadInputTokens":1000,"cacheCreationInputTokens":100,"outputTokens":0,"webSearchRequests":0}}"#).unwrap();
    assert_eq!(
        observed.observed_model.as_deref(),
        Some("claude-sonnet-4-6")
    );
    let usage = observed.usage.unwrap();
    assert_eq!(usage.input_tokens, Some(1150));
    assert_eq!(usage.output_tokens, Some(0));
    assert!(usage.reasoning_output_tokens.is_none());
}

#[test]
fn estimates_retain_the_same_bytes_through_checkpoint_and_publication() {
    for price in [
        "0.1080912147764872355",
        "0.484191059119004841",
        "1.5632410421102084e-7",
        "0.007365000000000002",
        "0.0000123456789101112",
        "0.04320000000000001",
        "0",
    ] {
        let observed = terminal(&format!(r#""total_cost_usd":{price}"#)).unwrap();
        let first = serde_json::to_vec(&observed).unwrap();
        let decoded: Observation = serde_json::from_slice(&first).unwrap();
        assert_eq!(serde_json::to_vec(&decoded).unwrap(), first, "{price}");
    }
}

#[test]
fn helper_models_are_ignored_and_rejected_answers_keep_their_accounting() {
    let observed = terminal(r#""total_cost_usd":0.04,"usage":{"input_tokens":5,"output_tokens":2},"modelUsage":{"claude-haiku-4-5":{"inputTokens":90,"outputTokens":9},"claude-sonnet-4-6":{"inputTokens":5,"outputTokens":2}}"#).unwrap();
    assert_eq!(observed.observed_model.as_deref(), Some(REQUESTED));
    assert_eq!(
        observed.estimated_cost_usd,
        Some(Number::from_f64(0.04).unwrap())
    );
    let usage = observed.usage.unwrap();
    assert_eq!(usage.uncached_input_tokens, Some(5));
    assert_eq!(usage.output_tokens, Some(2));

    let spent = r#"{"total_cost_usd":0.04,"usage":{"input_tokens":5,"output_tokens":2},"#;
    for bytes in [
        // Several reports without the requested model are ambiguous.
        OK.replacen(
            '{',
            &format!(r#"{spent}"modelUsage":{{"claude-haiku-4-5":{{}},"claude-opus-4-6":{{}}}},"#),
            1,
        ),
        // The proposal is rejected after the turn was spent.
        OK.replace(r#""two""#, r#""two","notes":"x""#)
            .replacen('{', spent, 1),
    ] {
        let mut observation = Observation::default();
        assert!(decode(REQUESTED, bytes.as_bytes(), &[], true, &mut observation).is_err());
        assert_eq!(
            observation.estimated_cost_usd,
            Some(Number::from_f64(0.04).unwrap()),
            "{bytes}"
        );
        assert_eq!(observation.usage.unwrap().output_tokens, Some(2), "{bytes}");
    }
}

#[test]
fn categorized_errors_do_not_include_transcript_text() {
    for (fields, expected) in [
        (r#""api_error_status":401"#, ProtocolError::Unauthenticated),
        (r#""api_error_status":429"#, ProtocolError::Quota),
        (
            r#""error":{"message":"refusal diagnostic-marker"}"#,
            ProtocolError::Refused,
        ),
    ] {
        assert_eq!(terminal(fields).unwrap_err(), expected);
    }
}
