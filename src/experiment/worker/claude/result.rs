//! Decode only the terminal JSON object. Free text can explain a failure
//! but can never supply the candidate.

use serde::{
    Deserialize, Deserializer,
    de::{self, IgnoredAny, MapAccess, Visitor},
};
use serde_json::Number;

use crate::experiment::evaluate::Object;
use crate::experiment::worker::{Observation, Proposal, Usage, live::ProtocolError};

#[derive(Deserialize)]
struct ResultMessage {
    #[serde(rename = "type")]
    kind: String,
    subtype: String,
    is_error: bool,
    structured_output: Option<Object<Proposal>>,
    result: Option<String>,
    stop_reason: Option<String>,
    num_turns: Option<u64>,
    model: Option<String>,
    #[serde(rename = "modelUsage")]
    model_usage: Option<ModelUsage>,
    usage: Option<Object<Counts>>,
    total_cost_usd: Option<Number>,
    #[serde(default)]
    earlier_results: Vec<IgnoredAny>,
    #[serde(default)]
    permission_denials: Vec<IgnoredAny>,
    #[serde(default)]
    errors: Vec<String>,
    error: Option<serde_json::Value>,
    refusal: Option<IgnoredAny>,
    api_error_status: Option<u16>,
}

// A map can repeat a key on the wire. A normal map would silently keep
// the last report. This session permits at most one observed model.
struct ModelUsage(Option<(String, Counts)>);

impl<'de> Deserialize<'de> for ModelUsage {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Single;
        impl<'de> Visitor<'de> for Single {
            type Value = ModelUsage;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("zero or one model usage entry")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let model = map.next_entry::<String, Object<Counts>>()?;
                if map.next_key::<IgnoredAny>()?.is_some() {
                    return Err(de::Error::custom("multiple model reports"));
                }
                Ok(ModelUsage(model.map(|(key, Object(value))| (key, value))))
            }
        }
        de.deserialize_map(Single)
    }
}

#[derive(Default, Deserialize)]
struct Counts {
    #[serde(alias = "inputTokens")]
    input_tokens: Option<u64>,
    #[serde(alias = "cacheReadInputTokens")]
    cache_read_input_tokens: Option<u64>,
    #[serde(alias = "cacheCreationInputTokens")]
    cache_creation_input_tokens: Option<u64>,
    #[serde(alias = "outputTokens")]
    output_tokens: Option<u64>,
    server_tool_use: Option<Object<ServerTools>>,
    #[serde(rename = "webSearchRequests")]
    web_search_requests: Option<u64>,
    #[serde(rename = "webFetchRequests")]
    web_fetch_requests: Option<u64>,
}

#[derive(Deserialize)]
struct ServerTools {
    web_search_requests: Option<u64>,
    web_fetch_requests: Option<u64>,
}

fn malformed() -> ProtocolError {
    ProtocolError::Invalid("malformed, incomplete or conflicting Claude result")
}

fn agree<T: Eq>(left: Option<T>, right: Option<T>) -> Result<Option<T>, ProtocolError> {
    if let (Some(a), Some(b)) = (&left, &right)
        && a != b
    {
        return Err(malformed());
    }
    Ok(left.or(right))
}

impl Counts {
    fn used_tools(&self) -> bool {
        self.web_search_requests.unwrap_or(0) > 0
            || self.web_fetch_requests.unwrap_or(0) > 0
            || self.server_tool_use.as_ref().is_some_and(|Object(tools)| {
                tools.web_search_requests.unwrap_or(0) > 0
                    || tools.web_fetch_requests.unwrap_or(0) > 0
            })
    }

    fn combine(self, other: Counts) -> Result<Option<Usage>, ProtocolError> {
        let uncached = agree(self.input_tokens, other.input_tokens)?;
        let read = agree(self.cache_read_input_tokens, other.cache_read_input_tokens)?;
        let write = agree(
            self.cache_creation_input_tokens,
            other.cache_creation_input_tokens,
        )?;
        let output = agree(self.output_tokens, other.output_tokens)?;
        // Claude reports uncached input separately. Cache reads and writes
        // are disjoint. The per-model map is a second view of the same usage.
        let total = match (uncached, read, write) {
            (Some(n), Some(r), Some(w)) => Some(
                n.checked_add(r)
                    .and_then(|v| v.checked_add(w))
                    .ok_or_else(malformed)?,
            ),
            _ => None,
        };
        let usage = Usage {
            input_tokens: total,
            uncached_input_tokens: uncached,
            cached_input_tokens: read,
            cache_write_input_tokens: write,
            output_tokens: output,
            reasoning_output_tokens: None,
        };
        Ok((usage != Usage::default()).then_some(usage))
    }
}

fn classify(text: &str) -> Option<ProtocolError> {
    let lower = text.to_ascii_lowercase();
    let has = |patterns: &[&str]| patterns.iter().any(|p| lower.contains(p));
    if has(&[
        "quota",
        "rate limit",
        "rate_limit",
        "usage limit",
        "usage_limit",
        "out of credits",
        "billing_error",
        "budget_usd",
        "hit your limit",
    ]) {
        Some(ProtocolError::Quota)
    } else if has(&[
        "authentication",
        "not logged in",
        "unauthorized",
        "invalid api key",
        "login required",
        "please run /login",
        "please log in",
    ]) {
        Some(ProtocolError::Unauthenticated)
    } else if has(&[
        "refusal",
        "request refused",
        "model refused",
        "content policy",
    ]) {
        Some(ProtocolError::Refused)
    } else {
        None
    }
}

pub(in crate::experiment::worker) fn decode(
    stdout: &[u8],
    stderr: &[u8],
    success: bool,
    obs: &mut Observation,
) -> Result<Proposal, ProtocolError> {
    let stderr_reason = || {
        if success {
            None
        } else {
            classify(&String::from_utf8_lossy(stderr))
        }
    };
    let Object(result) = serde_json::from_slice::<Object<ResultMessage>>(stdout)
        .map_err(|_| stderr_reason().unwrap_or_else(malformed))?;
    if result.kind != "result" {
        return Err(malformed());
    }
    let (model, by_model) = match result.model_usage {
        Some(ModelUsage(Some((name, counts)))) => (Some(name), counts),
        _ => (None, Counts::default()),
    };
    if let Some(cost) = result.total_cost_usd {
        if !cost.as_f64().is_some_and(|d| d >= 0.0) {
            return Err(malformed());
        }
        obs.estimated_cost_usd = Some(cost);
    }
    let counts = result.usage.map(|Object(c)| c).unwrap_or_default();
    let used_tools = counts.used_tools() || by_model.used_tools();
    obs.usage = counts.combine(by_model)?;
    if let Some(name) = agree(model, result.model)? {
        if !super::model_id(&name) {
            return Err(malformed());
        }
        obs.observed_model = Some(name);
    }
    if result.refusal.is_some() || result.stop_reason.as_deref() == Some("refusal") {
        return Err(ProtocolError::Refused);
    }
    if result.is_error
        || result.subtype != "success"
        || !result.errors.is_empty()
        || result.error.is_some()
        || result.api_error_status.is_some()
    {
        return Err(match result.api_error_status {
            Some(401 | 403) => ProtocolError::Unauthenticated,
            Some(429) => ProtocolError::Quota,
            _ => classify(&result.subtype)
                .or_else(|| result.errors.iter().find_map(|s| classify(s)))
                .or_else(|| result.error.as_ref().and_then(|e| classify(&e.to_string())))
                .or_else(|| result.result.as_deref().and_then(classify))
                .or_else(stderr_reason)
                .unwrap_or(ProtocolError::Invalid("Claude reported a failed turn")),
        });
    }
    if used_tools {
        return Err(ProtocolError::Invalid(
            "Claude reported unexpected tool use",
        ));
    }
    if !result.earlier_results.is_empty()
        || !result.permission_denials.is_empty()
        || result.num_turns.is_some_and(|n| n != 1)
        || !matches!(
            result.stop_reason.as_deref(),
            None | Some("end_turn" | "tool_use")
        )
    {
        return Err(malformed());
    }
    let Object(proposal) = result
        .structured_output
        .ok_or(ProtocolError::Invalid("missing structured Claude proposal"))?;
    if let Some(text) = result.result.filter(|text| !text.trim().is_empty()) {
        // Some builds repeat the answer as a JSON string. A second answer
        // must agree exactly. Never extract a proposal from arbitrary prose.
        let Object(repeated) =
            serde_json::from_str::<Object<Proposal>>(&text).map_err(|_| malformed())?;
        if repeated.claim != proposal.claim || repeated.source != proposal.source {
            return Err(malformed());
        }
    }
    Ok(proposal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OK: &str = r#"{"type":"result","subtype":"success","is_error":false,"structured_output":{"claim":"one","source":"two"}}"#;

    fn terminal(more: &str) -> Result<Observation, ProtocolError> {
        let bytes = format!("{},{more}}}", OK.strip_suffix('}').unwrap());
        let mut observation = Observation::default();
        decode(bytes.as_bytes(), b"auth warning", true, &mut observation)?;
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
            assert!(decode(bytes.as_bytes(), &[], true, &mut Observation::default()).is_err(), "{bytes}");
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
}
