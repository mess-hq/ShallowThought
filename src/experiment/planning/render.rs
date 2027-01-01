//! Only verified, attributed text reaches the terminal. Preserve raw bytes
//! privately, indent every untrusted line and keep native diagnostics out.

mod detail;

use super::{
    Draft, GRANT, History, Need, Preview,
    contract::{Answer, Validation},
    head::Position,
    hold::{PREPARATION, REVIEW, ROUND, kind},
    inventory::{Excerpt, MAX_SELECTED},
    record::Stop,
    review::Standing,
};
use crate::experiment::escape::{diagnostic, displayed};
use detail::calls;
pub(super) use detail::proposal;

const BOUNDARY: &str = "No experiment has run. Nothing has been approved.";

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The offline client still exercises the complete disclosure and grant path"
    )
)]
impl Preview {
    pub fn summary(&self) -> String {
        let input = &self.inputs;

        let scope = if input.inventory.entries.is_empty() {
            "The planner gets the brief alone, with no project filenames or text.".to_owned()
        } else {
            format!(
                "The planner gets the brief and {} eligible names with line ranges, then the brief and up to {MAX_SELECTED} selected excerpts.",
                input.inventory.entries.len()
            )
        };

        let mut lines = vec![
            format!(
                "{}\nup to {} calls · {} seconds total",
                input.settings().disclosure(Need::Both, &self.costs),
                input.calls,
                input.seconds
            ),
            format!(
                "Planning and methodology review · {GRANT} · revision {} · request {}",
                input.revision, input.number
            ),
            scope,
            "Includes one fresh read-only methodology review only if a plan is saved.\nThe reviewer gets the frozen brief, plan and selected excerpts, if any.".into(),
            "Usage may be billed. Cost unknown. Source and filenames can contain secrets.".into(),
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

        // The grant retires any existing approval even on failure.
        if let Standing::Approved(receipt) = &self.standing {
            lines.push(format!(
                "Granting this request retires {receipt}, even if the request fails."
            ));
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

// Only for checked records with an attempt that has no completion.
pub(super) fn call_label(request: &str, stop: Option<Stop>, offline: bool) -> String {
    let state = match stop {
        Some(Stop::Accounted) => "Accounted",
        Some(Stop::Uncertain) => "Unsettled",
        _ if offline => "Unsettled",
        _ => "Pending",
    };

    format!("{state} {} request {request}", kind(request))
}

impl History {
    pub fn summary<'a>(&self, draft: impl Into<Option<&'a Draft>>) -> String {
        let r = &self.record;
        let i = &r.inputs;

        let position = match self.position {
            Position::Current => "current",
            Position::Historical => "historical",
            Position::Unknown(_) => "latest request unknown",
        };

        let mut lines = vec![format!(
            "Proposal {} · draft revision {} · {position} · {}",
            i.number,
            i.revision,
            self.status()
        )];

        if let Position::Unknown(reason) = &self.position
            && self.review.is_none()
        {
            lines.push(diagnostic(reason, 512));
        }

        match draft.into() {
            Some(draft) if draft.revision != i.revision => {
                lines.push(format!("Saved draft · revision {}", draft.revision));
            }
            None => lines.push(
                "Cannot verify the editable draft. This request cannot establish current approval."
                    .into(),
            ),
            _ => {}
        }

        match self.record.answer() {
            Some(Answer::Proposal(_)) => {
                if let Some(review) = &self.review {
                    lines.push(review.summary());
                    lines.push(format!("Plan · tho history {}", i.id));
                    lines.push(format!("Calls and decisions · tho history {} review", i.id));
                }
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

        lines.push(self.boundary().into());
        lines.push(format!(
            "Request {} · tho history {} request {}",
            i.id, i.draft_id, i.number
        ));

        if let Some(request) = self.unsettled() {
            let kind = kind(request);

            // The review log includes all participants, even when the round
            // cannot be replayed against this plan. Never name its parent as
            // the request to account for.
            let view = match kind {
                REVIEW | ROUND => "review",
                PREPARATION => "preparations",
                _ => "request",
            };

            lines.extend([
                format!("Unsettled {kind} request {request}"),
                format!("Inspect every attempt · tho history {} {view}", i.id),
                "A process may still be running. Check each one independently and review possible disclosure and billing. See tho account --help.".into(),
            ]);
        } else if let Some(request) = self.cancellable() {
            lines.push(format!(
                "Pending {} request {request}. The owner continues independently. Cancellation requires a compatible client. History is read-only.",
                kind(request)
            ));
        }

        lines.join("\n")
    }

    pub fn details<'a>(&self, draft: impl Into<Option<&'a Draft>>) -> String {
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

        if !i.profile.is_empty() {
            lines.push(i.settings().assignments(Need::Both));
        }

        if let Some(runtime) = i.runtime.live() {
            lines.push(format!(
                "{} CLI {} (declared) · requested {} · {} s · {} call(s) maximum",
                runtime.provider.info().label,
                diagnostic(runtime.cli_version, 128),
                diagnostic(runtime.model, 128),
                i.seconds,
                i.calls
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

        match self.record.answer() {
            Some(Answer::Proposal(p)) => {
                lines.push("Original agent proposal · v1".into());
                proposal(&p, &mut lines);
            }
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

        lines.push(self.boundary().into());
        lines.join("\n")
    }

    fn boundary(&self) -> &'static str {
        match self.has_reviews {
            Some(true) => "Review grants no authority to generate code or run experiments.",
            Some(false) => BOUNDARY,
            None => {
                "Cannot verify review history. Preserve the journal. Approval status is unknown."
            }
        }
    }

    fn status(&self) -> &'static str {
        let r = &self.record;

        match self.stop() {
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
            Some(Stop::Accounted) => {
                return "unsettled call accounted for. Its result, cost and disclosure stay unknown.";
            }
            None => {}
        }

        match r
            .attempts
            .last()
            .and_then(|a| a.completion.as_ref())
            .map(|c| &c.validation)
        {
            Some(Validation::Proposal) if self.has_reviews == Some(true) => "see plan status below",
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

pub(super) fn source(excerpt: &Excerpt) -> String {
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

    rendered.push_str(&numbered(&displayed(text), s.first));

    if !text.ends_with('\n') {
        rendered.push_str("\n      [no final newline]");
    }

    rendered
}

/// Number already escaped excerpts or validated evaluator source. Escaping
/// the latter again would change valid UTF-8 such as combining accents.
pub(super) fn numbered(text: &str, first: usize) -> String {
    text.split_inclusive('\n')
        .enumerate()
        .map(|(offset, line)| {
            let visible = line.trim_end_matches('\n');
            format!("\n  {:>3} │ {visible}", first + offset)
        })
        .collect()
}

pub(super) fn field(label: &str, text: &str) -> String {
    format!("{label}\n{}", quote(text))
}

pub(super) fn quote(text: &str) -> String {
    format!("  │ {}", displayed(text).replace('\n', "\n  │ "))
}

pub(super) fn short(label: &str, text: &str) -> String {
    format!("{label} · {}", diagnostic(text, 180))
}
