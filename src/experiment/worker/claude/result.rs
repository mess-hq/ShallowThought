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
struct ResultMessage<T> {
    #[serde(rename = "type")]
    kind: String,
    subtype: String,
    is_error: bool,
    structured_output: Option<T>,
    result: Option<String>,
    stop_reason: Option<String>,
    num_turns: Option<u64>,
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

// Only the accounting fields, read before the strict pass so that a spent
// turn keeps its estimate and usage even when its answer is rejected.
#[derive(Deserialize)]
struct Report {
    #[serde(rename = "type")]
    kind: String,
    model: Option<String>,
    #[serde(rename = "modelUsage")]
    model_usage: Option<ModelUsage>,
    usage: Option<Object<Counts>>,
    total_cost_usd: Option<Number>,
}

// A map can repeat a key on the wire. A normal map would silently keep
// the last report. Helper models can report beside the requested one.
struct ModelUsage(Vec<(String, Counts)>);

impl<'de> Deserialize<'de> for ModelUsage {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Entries;

        impl<'de> Visitor<'de> for Entries {
            type Value = ModelUsage;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("model usage entries with distinct names")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, Counts)> = Vec::new();

                while let Some((name, Object(counts))) =
                    map.next_entry::<String, Object<Counts>>()?
                {
                    if entries.iter().any(|(seen, _)| *seen == name) {
                        return Err(de::Error::custom("repeated model report"));
                    }

                    entries.push((name, counts));
                }

                Ok(ModelUsage(entries))
            }
        }
        de.deserialize_map(Entries)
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

// The cost estimate covers every model. Only the requested model's entry is
// a second view of the top-level usage. Without it, several entries are
// ambiguous and cannot identify the answering model.
fn observe(report: Report, requested: &str, obs: &mut Observation) -> Result<bool, ProtocolError> {
    if let Some(cost) = report.total_cost_usd {
        if !cost.as_f64().is_some_and(|d| d >= 0.0) {
            return Err(malformed());
        }

        obs.estimated_cost_usd = Some(cost);
    }

    let mut entries = report.model_usage.map_or_else(Vec::new, |ModelUsage(e)| e);
    let counts = report.usage.map(|Object(c)| c).unwrap_or_default();
    let used_tools = counts.used_tools() || entries.iter().any(|(_, c)| c.used_tools());

    let selected = match entries.iter().position(|(name, _)| name == requested) {
        Some(index) => Some(entries.swap_remove(index)),
        None if entries.len() > 1 => {
            obs.usage = counts.combine(Counts::default())?;
            return Err(malformed());
        }
        None => entries.pop(),
    };

    let (model, by_model) = selected.map_or_else(
        || (None, Counts::default()),
        |(name, counts)| (Some(name), counts),
    );
    obs.usage = counts.combine(by_model)?;

    if let Some(name) = agree(model, report.model)? {
        if !super::model_id(&name) {
            return Err(malformed());
        }

        obs.observed_model = Some(name);
    }

    Ok(used_tools)
}

fn terminal<T: de::DeserializeOwned>(
    requested: &str,
    stdout: &[u8],
    stderr: &[u8],
    success: bool,
    obs: &mut Observation,
) -> Result<(T, Option<String>), ProtocolError> {
    let stderr_reason = || {
        if success {
            None
        } else {
            classify(&String::from_utf8_lossy(stderr))
        }
    };

    // Account for the turn before the strict pass can reject its answer,
    // for example for an unexpected key in the structured proposal.
    let observed = match serde_json::from_slice::<Object<Report>>(stdout) {
        Ok(Object(report)) if report.kind == "result" => Some(observe(report, requested, obs)),
        _ => None,
    };

    let Object(result) = serde_json::from_slice::<Object<ResultMessage<T>>>(stdout)
        .map_err(|_| stderr_reason().unwrap_or_else(malformed))?;

    if result.kind != "result" {
        return Err(malformed());
    }

    // Both passes read the same object. Only an invalid or repeated
    // accounting field can fail the first one here.
    let used_tools = observed.ok_or_else(|| stderr_reason().unwrap_or_else(malformed))??;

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

    let output = result
        .structured_output
        .ok_or(ProtocolError::Invalid("missing structured Claude output"))?;
    Ok((output, result.result.filter(|s| !s.trim().is_empty())))
}

/// Keep the exact inner bytes. Round-tripping through Value here would
/// silently collapse duplicate keys before the role's strict validator.
pub(in crate::experiment::worker) fn read_only_message(
    requested: &str,
    stdout: &[u8],
    stderr: &[u8],
    success: bool,
    obs: &mut Observation,
) -> Result<String, ProtocolError> {
    let (raw, repeated) =
        terminal::<Box<serde_json::value::RawValue>>(requested, stdout, stderr, success, obs)?;

    if !raw.get().starts_with('{') || repeated.is_some_and(|s| s.trim() != raw.get()) {
        return Err(malformed());
    }

    Ok(raw.get().to_owned())
}

pub(in crate::experiment::worker) fn decode(
    requested: &str,
    stdout: &[u8],
    stderr: &[u8],
    success: bool,
    obs: &mut Observation,
) -> Result<Proposal, ProtocolError> {
    let (Object(proposal), repeated) =
        terminal::<Object<Proposal>>(requested, stdout, stderr, success, obs)?;

    if let Some(text) = repeated {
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
mod tests;
