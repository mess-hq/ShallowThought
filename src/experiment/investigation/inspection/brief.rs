//! Render the already-verified reply as a quotation. The renderer alone
//! supplies headings, line breaks, check labels and citation brackets.

use super::super::synthesis::{Checkpoint, Disposition, Response};
use super::{Error, History, WIDTH};

const QUOTE: &str = "  > ";
const ROOM: usize = WIDTH - QUOTE.len();

pub(super) struct Brief<'a> {
    pub checkpoint: &'a Checkpoint,
    reply: Option<Response>,
}

impl<'a> Brief<'a> {
    pub fn read(checkpoint: &'a Checkpoint) -> Result<Self, Error> {
        let done = checkpoint.attempt().and_then(|a| a.completion.as_ref());

        let reply = match done.map(|d| &d.disposition) {
            Some(Disposition::Accepted { reply } | Disposition::Abstained { reply }) => {
                Some(serde_json::from_str(reply)?)
            }
            _ => None,
        };

        Ok(Self { checkpoint, reply })
    }

    pub fn answer(&self) -> Option<&Response> {
        self.reply.as_ref().filter(|r| r.abstention.is_empty())
    }

    pub fn details(&self, lines: &mut Vec<String>, history: &History<'_>) -> Result<(), Error> {
        let Some(reply) = &self.reply else {
            return Ok(());
        };

        if !reply.abstention.is_empty() {
            lines.push(format!("\nWorker abstention {:?}", reply.abstention));
            return Ok(());
        }

        lines.push("\nCitations · checked relationships only".into());
        references(lines, history, "Answer", &reply.citations)?;

        if let Some(suggestion) = &reply.suggestion {
            references(lines, history, "Suggested check", &suggestion.citations)?;
        }

        Ok(())
    }
}

pub(super) fn interpretation(lines: &mut Vec<String>, history: &History<'_>, response: &Response) {
    lines.push("Worker interpretation · root cause unconfirmed".into());
    quote(
        lines,
        &response.answer,
        &labels(history, &response.citations),
        4,
    );
}

pub(super) fn suggestion(lines: &mut Vec<String>, history: &History<'_>, response: &Response) {
    let Some(check) = &response.suggestion else {
        return;
    };
    lines.push(String::new());
    lines.push("Suggested check from the worker · for human review".into());
    let text = format!("{} {}", check.check, check.uncertainty);
    quote(lines, &text, &labels(history, &check.citations), 3);
}

fn references(
    lines: &mut Vec<String>,
    history: &History<'_>,
    part: &str,
    citations: &[String],
) -> Result<(), Error> {
    for citation in citations {
        let (index, row) = history
            .checks
            .iter()
            .enumerate()
            .find(|(_, check)| check.supports(citation))
            .and_then(|(index, check)| Some((index, check.usable()?)))
            .ok_or_else(|| Error::Invalid("missing synthesis citation".into()))?;
        lines.push(format!(
            "  {part}  {citation} → check {} ({})",
            index + 1,
            row.probe
        ));
        lines.push(format!(
            "    {}.stdout and {}.stdout",
            row.baseline.name(),
            row.candidate.name()
        ));
    }

    Ok(())
}

// Use each check once, in verification order. Long IDs resolve by position
// in --details. Four labels use at most 40 bytes together with punctuation.
fn labels(history: &History<'_>, citations: &[String]) -> String {
    let ids = history
        .checks
        .iter()
        .enumerate()
        .filter(|(_, check)| citations.iter().any(|c| check.supports(c)))
        .map(|(i, check)| {
            if check.probe.len() <= 8 {
                check.probe.to_owned()
            } else {
                format!("#{}", i + 1)
            }
        })
        .collect::<Vec<_>>();
    format!("[{}]", ids.join(", "))
}

// Budget bytes, which bound display columns even for wide characters.
// Prefer spaces, but a single long word must not displace the next section.
// Allow three spare bytes per remaining line for UTF-8 boundaries.
fn quote(lines: &mut Vec<String>, prose: &str, labels: &str, mut rows: usize) {
    let whole = format!("{prose} {labels}");
    let mut rest = whole.as_str();

    while rest.len() > ROOM {
        let end = rest.floor_char_boundary(ROOM);
        rows = rows.saturating_sub(1);
        let minimum = rest.len().saturating_sub(rows * (ROOM - 3));
        let split = rest[..end]
            .rfind(' ')
            .filter(|i| *i >= minimum && *i > 0)
            .unwrap_or(end);
        lines.push(format!("{QUOTE}{}", &rest[..split]));
        rest = rest[split..].trim_start();
    }

    lines.push(format!("{QUOTE}{rest}"));
}
