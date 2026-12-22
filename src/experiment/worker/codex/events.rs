//! Read the documented JSONL protocol, not arbitrary strings that happen
//! to contain JSON. A turn can report success before its process exits.

use serde::Deserialize;

use super::{Observation, Proposal, ProtocolError, identifier};
use crate::experiment::evaluate::Object;
use crate::experiment::worker::Usage;

#[derive(Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum Event {
    #[serde(rename = "thread.started")]
    Thread {
        thread_id: String,
        model: Option<String>,
    },
    #[serde(rename = "turn.started")]
    Start { model: Option<String> },
    #[serde(rename = "item.completed")]
    Item { item: Object<Item> },
    #[serde(rename = "turn.completed")]
    Complete {
        usage: Option<Object<Usage>>,
        model: Option<String>,
    },
    #[serde(rename = "turn.failed")]
    Failed { error: Object<Failure> },
    #[serde(rename = "error")]
    Error { message: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failure {
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
    phase: Option<String>,
    severity: Option<String>,
    message: Option<String>,
}

// Provider error text can contain paths or credentials. Retain only known
// categories, never the matching line or an excerpt of the transcript.
pub(super) fn classify(message: &str) -> Option<ProtocolError> {
    let text = message.to_ascii_lowercase();
    let contains = |patterns: &[&str]| patterns.iter().any(|p| text.contains(p));
    if contains(&[
        "quota",
        "usage limit",
        "rate limit",
        "rate_limit",
        "insufficient credits",
        "too many requests",
    ]) {
        Some(ProtocolError::Quota)
    } else if contains(&[
        "unauthenticated",
        "unauthorized",
        "authentication",
        "not logged in",
        "sign in",
        "login required",
        "please log in",
        "invalid_api_key",
    ]) {
        Some(ProtocolError::Unauthenticated)
    } else if contains(&[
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

fn problem(message: &str) -> ProtocolError {
    classify(message).unwrap_or(ProtocolError::Invalid(
        "Codex reported a failed turn or a model switch",
    ))
}

fn observe(model: Option<String>, obs: &mut Observation) -> Result<(), ProtocolError> {
    if let Some(model) = model {
        if !identifier(&model) || obs.observed_model.as_ref().is_some_and(|m| *m != model) {
            return Err(ProtocolError::Invalid(
                "invalid or conflicting Codex model observations",
            ));
        }

        obs.observed_model = Some(model);
    }

    Ok(())
}

fn malformed() -> ProtocolError {
    ProtocolError::Invalid("malformed, incomplete or unexpected Codex event stream")
}

fn decode(bytes: &[u8], obs: &mut Observation) -> Result<Vec<Event>, ProtocolError> {
    // Account for an unambiguous usage report even when another event
    // precludes acceptance. Never combine contradictory terminal reports.
    let mut completed = false;
    let mut events = Vec::new();
    let mut invalid = false;

    for line in bytes.split_inclusive(|b| *b == b'\n') {
        let Ok(Object(event)) = serde_json::from_slice::<Object<Event>>(line) else {
            invalid = true;
            continue;
        };

        if !line.ends_with(b"\n") {
            return Err(malformed());
        }

        if let Event::Complete { usage, .. } = &event {
            if completed {
                obs.usage = None;
                return Err(malformed());
            }

            completed = true;
            if let Some(Object(counts)) = usage {
                // The CLI emits default zero counters without a usage
                // notification. They do not establish a zero-cost turn.
                if counts.valid_legacy() {
                    obs.usage = Some(*counts);
                } else if !counts.empty() {
                    return Err(malformed());
                }
            }
        }

        events.push(event);
    }

    if invalid {
        return Err(malformed());
    }

    Ok(events)
}

pub(super) fn message(bytes: &[u8], obs: &mut Observation) -> Result<String, ProtocolError> {
    enum State {
        Initial,
        Thread,
        Turn,
        Done,
    }
    let mut state = State::Initial;
    let mut answer = None;

    for event in decode(bytes, obs)? {
        match event {
            Event::Thread { thread_id, model }
                if matches!(state, State::Initial) && !thread_id.trim().is_empty() =>
            {
                observe(model, obs)?;
                state = State::Thread;
            }
            Event::Start { model } if matches!(state, State::Thread) => {
                observe(model, obs)?;
                state = State::Turn;
            }
            Event::Item { item: Object(item) }
                if !item.id.is_empty() && !matches!(state, State::Done) =>
            {
                // 0.179.0 emits configuration warnings even before the
                // thread, and represents model reroutes as non-warning errors.
                match item.kind.as_str() {
                    "error"
                        if item.severity.as_deref() == Some("warning")
                            && item.message.is_some()
                            && item.text.is_none()
                            && item.phase.is_none() => {}
                    "error" => return Err(problem(&item.message.unwrap_or_default())),
                    "refusal" => return Err(ProtocolError::Refused),
                    _ if !matches!(state, State::Turn) || answer.is_some() => {
                        return Err(malformed());
                    }
                    _ if item.message.is_some() || item.severity.is_some() => {
                        return Err(malformed());
                    }
                    "reasoning" if item.text.is_some() && item.phase.is_none() => {}
                    "agent_message" => {
                        let message = item.text.ok_or_else(malformed)?;
                        match item.phase.as_deref() {
                            Some("commentary" | "partial_answer") => {}
                            Some("final_answer") | None => answer = Some(message),
                            _ => return Err(malformed()),
                        }
                    }
                    _ => return Err(malformed()),
                }
            }
            Event::Complete { model, .. } if matches!(state, State::Turn) => {
                observe(model, obs)?;
                state = State::Done;
            }
            Event::Failed {
                error: Object(Failure { message }),
            }
            | Event::Error { message } => return Err(problem(&message)),
            _ => return Err(malformed()),
        }
    }

    if !matches!(state, State::Done) {
        return Err(malformed());
    }

    answer.ok_or(ProtocolError::Invalid("missing Codex proposal"))
}

pub(super) fn parse(bytes: &[u8], obs: &mut Observation) -> Result<Proposal, ProtocolError> {
    let message = message(bytes, obs)?;
    let Object(proposal): Object<Proposal> = serde_json::from_str(&message)
        .map_err(|_| ProtocolError::Invalid("invalid Codex claim or source"))?;

    if proposal.claim.trim().is_empty() || proposal.source.trim().is_empty() {
        return Err(ProtocolError::Invalid("empty Codex claim or source"));
    }

    Ok(proposal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_and_commentary_do_not_supply_the_proposal() {
        let stream = concat!(
            r#"{"type":"item.completed","item":{"id":"a","type":"error","severity":"warning","message":"notice"}}"#,
            "\n",
            r#"{"type":"thread.started","thread_id":"one"}"#,
            "\n",
            r#"{"type":"turn.started"}"#,
            "\n",
            r#"{"type":"item.completed","item":{"id":"b","type":"agent_message","phase":"commentary","text":"working"}}"#,
            "\n",
            r#"{"type":"item.completed","item":{"id":"c","type":"agent_message","text":"{\"claim\":\"answer\",\"source\":\"file\"}"}}"#,
            "\n",
            r#"{"type":"turn.completed","usage":{"input_tokens":0,"cached_input_tokens":0,"cache_write_input_tokens":0,"output_tokens":0,"reasoning_output_tokens":0}}"#,
            "\n"
        );
        let mut obs = Observation::default();
        let proposal = parse(stream.as_bytes(), &mut obs).unwrap();
        assert_eq!(proposal.claim, "answer");
        assert_eq!(proposal.source, "file");
        assert_eq!(obs.usage, None);
        assert_eq!(obs.observed_model, None);

        for invalid in [
            stream.trim_end().to_owned(),
            stream.replace(
                "\"turn.started\"",
                "\"turn.started\",\"type\":\"turn.started\"",
            ),
            stream.replace("\"warning\"", "\"error\""),
            stream.replace("\"thread_id\":\"one\"", "\"thread_id\":\"\""),
            stream.replace("\"input_tokens\":0", "\"input_tokens\":-1"),
            stream.replace(
                "\"cache_write_input_tokens\":0",
                "\"cache_write_input_tokens\":1",
            ),
            stream.replace(
                "\"input_tokens\":0",
                "\"input_tokens\":0,\"input_tokens\":1",
            ),
            stream.replace("\"agent_message\"", "\"new_event\""),
            stream.replace(
                "\"turn.started\"",
                "\"turn.started\",\"model\":\"private/path\"",
            ),
        ] {
            assert!(parse(invalid.as_bytes(), &mut Observation::default()).is_err());
        }

        assert_eq!(classify("connection refused"), None);
    }
}
