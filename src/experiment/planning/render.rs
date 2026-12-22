//! Only verified, attributed text reaches the terminal. Preserve raw bytes
//! privately, indent every untrusted line and keep native diagnostics out.

use super::{
    Draft, GRANT, History, Preview,
    contract::{self, Answer, Proposal, Validation},
    inventory::{Excerpt, MAX_SELECTED},
    record::{Record, Stop},
};
use crate::experiment::{
    escape::{diagnostic, displayed},
    worker::Usage,
};

const BOUNDARY: &str = "No experiment has run. Nothing has been approved.";

impl Preview {
    pub fn summary(&self) -> String {
        let input = &self.inputs;

        let scope = if input.calls == 1 {
            "Share only the brief, with no project filenames or text.".to_owned()
        } else {
            format!(
                "Share the brief and {} eligible names with line ranges, then the brief and up to {MAX_SELECTED} selected excerpts.",
                input.inventory.entries.len()
            )
        };

        let mut lines = vec![
            format!(
                "Codex · {} · up to {} {} · {} seconds total",
                input.model(),
                input.calls,
                if input.calls == 1 { "call" } else { "calls" },
                input.seconds
            ),
            format!(
                "Planning only · {GRANT} · revision {} · request {}",
                input.revision, input.number
            ),
            scope,
            "Usage may be billed. Source and filenames can contain secrets.".into(),
            "Read-only CLI controls cannot guarantee isolation. No tool use is authorized.".into(),
            format!("Brief SHA-256 {}", input.brief_sha256),
            quote(&input.brief),
        ];

        if input.inventory.inspected {
            lines.push(format!(
                "Omitted {} entries or trees · {} shortened · traversal or size limit reached: {}",
                input.inventory.skipped, input.inventory.shortened, input.inventory.limit_reached
            ));
            lines.push(format!("Inventory SHA-256 {}", input.snapshot_sha256));
        }

        if !self.excerpts.is_empty() {
            lines.push("[I] Inspect exact eligible files and text   [Enter] Cancel".into());
        } else {
            lines.push("[Enter] Cancel".into());
        }

        lines.join("\n")
    }

    pub fn inspect(&self) -> String {
        let mut lines = vec!["Eligible material · the agent may select a subset".to_owned()];

        for x in &self.excerpts {
            lines.push(source(x));
        }

        lines.join("\n")
    }
}

impl History {
    pub fn summary(&self, draft: &Draft) -> String {
        let r = &self.record;
        let i = &r.inputs;

        let current = if self.current && i.matches(draft) {
            "current"
        } else {
            "historical"
        };

        let mut lines = vec![format!(
            "Proposal {} · draft revision {} · {current} · {}",
            i.number,
            i.revision,
            self.status()
        )];

        if draft.revision != i.revision {
            lines.push(format!("Draft on screen · revision {}", draft.revision));
        }

        match self.answer() {
            Some(Answer::Proposal(p)) => {
                lines.push(short("Decision", &p.decision));
                lines.push(short("First test", &p.first_test));
                lines.push(short("Why", &p.rationale));
                lines.push(short("Unknown", &p.unknowns));
                lines.push(short("Permission needed", &p.permissions));
            }
            Some(Answer::Clarification { question, why }) => {
                lines.push(short("Missing fact", &question));
                lines.push(short("Why", &why));
                lines.push("Edit the draft and request a fresh proposal when ready.".into());
            }
            None if !r.held() => {
                lines.push("Inspect this attempt before making a fresh request.".into());
            }
            _ => {}
        }

        lines.push(BOUNDARY.into());
        lines.push("[V] View proposal and sources   [V N] View request N".into());

        if self.cancellable().is_some() {
            lines.push("[X] Cancel this request   [L] Reload".into());
        }

        lines.join("\n")
    }

    pub fn details(&self, draft: &Draft) -> String {
        let r = &self.record;
        let i = &r.inputs;
        let mut lines = vec![
            self.summary(draft),
            format!(
                "{} · verified locally · record SHA-256 {}",
                i.id, self.sha256
            ),
            format!(
                "Original brief · revision {} · SHA-256 {}",
                i.revision, i.brief_sha256
            ),
            quote(&i.brief),
        ];

        if let Some(dir) = &i.directory {
            lines.push(format!("Original directory · {}", diagnostic(dir, 4096)));
        }

        if let super::Origin::File { path, sha256 } = &i.origin {
            lines.push(format!(
                "Imported from {} · SHA-256 {sha256}",
                diagnostic(path.as_deref().unwrap_or("file"), 4096)
            ));
        }

        if let Some(runtime) = i.runtime.live() {
            lines.push(format!(
                "Codex CLI {} (declared) · requested {} · {} s · {} call(s) maximum",
                runtime.cli_version, runtime.model, i.seconds, i.calls
            ));
        }

        lines.push(format!(
            "{} · {} · deadline {} Unix ms",
            diagnostic(&r.build, 128),
            r.grant.name,
            r.deadline_ms
        ));
        lines.push(format!("Inventory SHA-256 {}", i.snapshot_sha256));

        for entry in &i.inventory.entries {
            let s = &entry.source;
            lines.push(format!(
                "  {}  {}  lines {}–{} · {} B",
                s.id,
                displayed(&s.path),
                s.first,
                s.last,
                entry.bytes
            ));
        }

        calls(r, &mut lines);

        match self.answer() {
            Some(Answer::Proposal(p)) => proposal(&p, &mut lines),
            Some(Answer::Clarification { question, why }) => {
                lines.push(field("Agent question", &question));
                lines.push(field("Why it matters", &why));
            }
            None => {}
        }

        if !r.selected.is_empty() {
            lines.push(
                "Retained excerpts · a citation locates text and cannot prove a claim.".into(),
            );
            lines.extend(r.selected.iter().map(source));
        }

        lines.push(BOUNDARY.into());
        lines.join("\n")
    }

    fn answer(&self) -> Option<Answer> {
        if self.record.stop.is_some() {
            return None;
        }

        let done = self.record.attempts.last()?.completion.as_ref()?;

        if !matches!(
            done.validation,
            Validation::Proposal | Validation::Clarification
        ) {
            return None;
        }

        contract::answer(done.message.as_ref().ok()?)
    }

    fn status(&self) -> &'static str {
        let r = &self.record;

        let stop = if self.offline {
            Some(r.interrupted())
        } else {
            r.stop
        };

        match stop {
            Some(Stop::Uncertain) => {
                return "owner lost or cleanup uncertain. Account for the process and cost. Do not retry.";
            }
            Some(Stop::Cancelled) if r.outstanding() => {
                return "cancelling. Reopen to check cleanup.";
            }
            Some(Stop::Cancelled) => return "cancelled",
            Some(Stop::Expired) => return "deadline expired",
            Some(Stop::Interrupted) => {
                return "interrupted before dispatch. Check the settled calls before a fresh request.";
            }
            None => {}
        }

        match r
            .attempts
            .last()
            .and_then(|a| a.completion.as_ref())
            .map(|c| &c.validation)
        {
            Some(Validation::Proposal) => "awaiting review",
            Some(Validation::Clarification) => "clarification requested",
            Some(Validation::InvalidSelection) => "invalid selection",
            Some(Validation::InvalidReply) => "invalid reply or citation",
            Some(Validation::Oversized) => "reply too large",
            Some(Validation::Failed) => "provider attempt failed",
            _ => "planning in progress. You can leave and reopen this draft.",
        }
    }
}

fn calls(record: &Record, lines: &mut Vec<String>) {
    lines.push(format!(
        "Recorded attempts · {} · billed cost unknown",
        record.attempts.len()
    ));

    for (index, attempt) in record.attempts.iter().enumerate() {
        lines.push(format!(
            "Call {} · {:?} · stdin SHA-256 {}",
            index + 1,
            attempt.request.role,
            attempt.stdin_sha256
        ));

        if let Some(done) = &attempt.completion {
            let obs = &done.observation;
            lines.push(format!(
                "  {} · {} ms · observed model {} · {}",
                done.status,
                done.elapsed_ms,
                obs.observed_model.as_deref().unwrap_or("unknown"),
                Usage::describe(obs.usage)
            ));

            if let Err(reason) = done.message {
                lines.push(format!("  {reason}"));
            } else if let Validation::Selected(ids) = &done.validation {
                lines.push(format!("  Selected [{}]", ids.join(", ")));
            }
        } else {
            lines.push("  Settlement, usage and observed model unknown.".into());
        }
    }
}

fn proposal(p: &Proposal, lines: &mut Vec<String>) {
    lines.push("Agent proposal · unapproved".into());

    for (label, text) in [
        ("Decision", &p.decision),
        ("Constraints", &p.constraints),
        (
            "User statements as understood by the agent",
            &p.user_statements,
        ),
        ("First test", &p.first_test),
        ("Rationale", &p.rationale),
    ] {
        lines.push(field(label, text));
    }

    for observation in &p.observations {
        let o = &observation.0;
        lines.push(field(
            &format!(
                "Agent observation · {} lines {}–{}",
                o.source_id, o.first, o.last
            ),
            &o.claim,
        ));
        lines.push(field("Quoted text", &o.quote));
    }

    for (index, explanation) in p.hypotheses.iter().enumerate() {
        lines.push(field(&format!("Hypothesis {}", index + 1), explanation));
    }

    for (index, comparison) in p.comparisons.iter().enumerate() {
        let c = &comparison.0;
        lines.push(format!("Comparison {}", index + 1));

        for (label, text) in [
            ("Vary", &c.vary),
            ("Hold fixed", &c.hold_fixed),
            ("Measure", &c.measure),
            ("Correctness", &c.correctness),
        ] {
            lines.push(field(label, text));
        }

        for (n, prediction) in c.predictions.iter().enumerate() {
            lines.push(field(&format!("Favors hypothesis {}", n + 1), prediction));
        }
    }

    for (label, text) in [
        ("Stop or reconsider", &p.stop),
        ("Unknowns", &p.unknowns),
        ("Reuse", &p.reuse),
        ("Evaluator work", &p.evaluator_work),
        ("Resource estimate", &p.resources),
        ("Assumptions", &p.assumptions),
        ("Permissions still needed", &p.permissions),
        ("Suggested thresholds", &p.suggested_thresholds),
    ] {
        lines.push(field(label, text));
    }
}

fn source(excerpt: &Excerpt) -> String {
    let s = &excerpt.source;
    let text = &excerpt.text;
    let mut rendered = format!(
        "{} · {} · lines {}–{} · {} B · SHA-256 {}",
        s.id,
        displayed(&s.path),
        s.first,
        s.last,
        text.len(),
        super::digest(text.as_bytes()),
    );

    for (offset, line) in text.split_inclusive('\n').enumerate() {
        let number = s.first + offset;
        let visible = displayed(line.trim_end_matches('\n'));
        rendered.push_str(&format!("\n  {number:>3} │ {visible}"));
    }

    if !text.ends_with('\n') {
        rendered.push_str("\n      [no final newline]");
    }

    rendered
}

fn field(label: &str, text: &str) -> String {
    format!("{label}\n{}", quote(text))
}

fn quote(text: &str) -> String {
    format!("  │ {}", displayed(text).replace('\n', "\n  │ "))
}

fn short(label: &str, text: &str) -> String {
    format!("{label} · {}", diagnostic(text, 180))
}
