//! One snapshot feeds JSON, one-shot inspection and every attach refresh.

use std::path::PathBuf;

use super::{
    Reply, Request, invalid,
    registry::{Entry, Registry},
};
use serde::{Deserialize, Serialize};

use super::super::{
    Error, Step, Verdict,
    process::Status,
    recovery::{self, Destination, Progress},
    store::{Intent, Managed, Store, now_ms},
    verdict,
};

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Listing {
    Run(Box<Snapshot>),
    Unavailable {
        run_id: String,
        destination: PathBuf,
        diagnostic: String,
    },
}

#[derive(Serialize, Deserialize)]
struct Observation {
    id: String,
    step: Step,
    status: Status,
    elapsed_ms: u64,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Snapshot {
    service_health: String,
    run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan_id: Option<String>,
    state: String,
    destination: PathBuf,
    deadline_unix_ms: u64,
    elapsed_ms: u64,
    remaining_ms: u64,
    completed: Vec<Observation>,
    outstanding: Option<Intent>,
    step: Option<Step>,
    attempt_id: Option<String>,
    required: Option<Step>,
    latest: String,
    pause_requested: bool,
    cancel_requested: bool,
    cleanup: String,
    result: Option<Verdict>,
    publication: Destination,
    next_action: String,
}

impl Snapshot {
    pub fn read(store: &Store, executing: bool, error: Option<&String>) -> Result<Self, Error> {
        let j = &store.journal;
        let progress = recovery::progress(store)?;
        let publication = recovery::destination(store, &progress)?;
        // Freeze the budget display with the evidence. Polling a finished
        // run tomorrow must not add a day to its execution time.
        let time = match j.publication.as_ref().and_then(|p| p.prepared_ms) {
            Some(ms) => ms,
            None => now_ms()?,
        };
        let remaining_ms = j.deadline_ms.saturating_sub(time);
        let elapsed_ms =
            time.saturating_sub(j.deadline_ms.saturating_sub(j.budget().as_millis() as u64));
        let active = executing && store.active;
        let paused = j.managed == Some(Managed::Paused);
        let cancelled = j.managed == Some(Managed::Cancelled);
        let pending = j.pending.is_some();
        let last = j.completed.last();
        let attempt = j.pending.as_ref().or_else(|| last.map(|c| &c.intent));
        let (required, result, detail) = match &progress {
            Progress::Need(step) => (Some(*step), None, None),
            Progress::Done(outcome) => {
                let detail = match &outcome.result {
                    Ok(assessment) => assessment.describe(),
                    Err(e) => e.to_string(),
                };
                (None, Some(verdict(&outcome.result)), Some(detail))
            }
        };
        let latest = error.cloned().or(detail).unwrap_or_else(|| match last {
            None => "inputs frozen".into(),
            Some(c) => format!(
                "{} {} ({} bytes stdout, {} bytes stderr)",
                c.intent.step.name(),
                c.capture.status,
                c.capture.stdout.len(),
                c.capture.stderr.len()
            ),
        });
        let (state, next) = if pending && !active {
            ("blocked", recovery::UNCERTAIN)
        } else if store.active && !executing {
            ("blocked", "wait for the other execution owner")
        } else if publication == Destination::Conflict {
            ("blocked", recovery::CONFLICT)
        } else if publication == Destination::Missing {
            ("blocked", recovery::MISSING)
        } else if active && publication == Destination::Published {
            // The worker may still be removing its tool cache. A final state
            // should be a reliable indication that ordinary stop can succeed.
            ("settling", "wait for the execution owner to finish cleanup")
        } else if publication == Destination::Published {
            (
                if cancelled && result == Some(Verdict::Unresolved) {
                    "cancelled"
                } else if j.closed == Some(Status::Timeout)
                    || last.is_some_and(|c| c.capture.status == Status::Timeout)
                {
                    "expired"
                } else {
                    "finished"
                },
                "inspect the published bundle",
            )
        } else if active && cancelled {
            ("cancelling", "wait for confirmed cleanup")
        } else if result.is_some() {
            if active {
                ("publishing", "wait for publication")
            } else {
                ("interrupted", "attach by ID to reconcile publication")
            }
        } else if active && paused {
            ("pause_pending", "wait for this attempt to settle")
        } else if active && !paused {
            ("running", "observe, pause or cancel by ID")
        } else if remaining_ms == 0 {
            ("expired", "no more launches. Inspect publication")
        } else if cancelled {
            ("cancelled", "admission closed. Inspect publication")
        } else {
            (
                if paused { "paused" } else { "interrupted" },
                "resume --trust-local by ID after checking the original build and tools",
            )
        };
        let cleanup = match (pending, active) {
            (true, false) => "unconfirmed",
            (true, true) if cancelled => "requested",
            (true, true) => "owned",
            (false, _) => "confirmed",
        };
        Ok(Self {
            service_health: "ready".into(),
            run_id: j.run_id.clone(),
            plan_id: j.plan_id(),
            state: state.into(),
            destination: store.out.clone(),
            deadline_unix_ms: j.deadline_ms,
            elapsed_ms,
            remaining_ms,
            completed: j
                .completed
                .iter()
                .map(|c| Observation {
                    id: c.intent.id.clone(),
                    step: c.intent.step,
                    status: c.capture.status.clone(),
                    elapsed_ms: c.elapsed_ms,
                })
                .collect(),
            outstanding: j.pending.clone(),
            step: attempt.map(|i| i.step),
            attempt_id: attempt.map(|i| i.id.clone()),
            required,
            latest: latest.chars().take(512).collect(),
            pause_requested: paused,
            cancel_requested: cancelled,
            cleanup: cleanup.into(),
            result,
            publication,
            next_action: next.into(),
        })
    }

    pub fn recorded(&self) -> bool {
        self.service_health == "offline"
    }

    pub fn unresolved(&self) -> bool {
        self.result == Some(Verdict::Unresolved)
    }

    pub fn complete(&self) -> bool {
        self.publication == Destination::Published
            && self.cleanup == "confirmed"
            && self.state != "blocked"
    }

    fn offline(mut self) -> Self {
        self.service_health = "offline".into();
        if self.publication != Destination::Published
            && self.cleanup == "confirmed"
            && !matches!(
                self.publication,
                Destination::Conflict | Destination::Missing
            )
        {
            self.next_action = format!(
                "tho attach {} to reconcile recorded work without starting another step",
                self.run_id
            );
        }
        self
    }

    pub fn watching(&self) -> bool {
        matches!(
            self.state.as_str(),
            "running" | "cancelling" | "pause_pending" | "publishing" | "settling"
        )
    }

    pub fn render(&self) -> String {
        let mut lines = vec![
            format!(
                "Run          {}    {}{}",
                self.run_id,
                self.state,
                if self.service_health == "offline" {
                    " (last recorded, offline)"
                } else {
                    ""
                }
            ),
            format!(
                "Clock        {} ms elapsed, {} ms remaining (deadline {} Unix ms)",
                self.elapsed_ms, self.remaining_ms, self.deadline_unix_ms
            ),
        ];
        if let Some(id) = &self.plan_id {
            lines.push(format!("Plan ID      {id}"));
        }
        if let (Some(step), Some(id)) = (self.step, &self.attempt_id) {
            let label = if self.outstanding.is_some() {
                "Outstanding"
            } else {
                "Last"
            };
            lines.push(format!("{label:12} {} (attempt {id})", step.name()));
        }
        for item in &self.completed {
            lines.push(format!(
                "Completed    {} {} ({} ms, {})",
                item.step.name(),
                item.status,
                item.elapsed_ms,
                item.id
            ));
        }
        if let Some(step) = self.required {
            lines.push(format!("Required     {}", step.name()));
        }
        lines.push(format!(
            "Control      pause={} cancel={} cleanup={}",
            self.pause_requested, self.cancel_requested, self.cleanup
        ));
        lines.push(format!("Latest       {:?}", self.latest));
        lines.push(format!(
            "Result       {}",
            self.result
                .map_or_else(|| "pending".into(), |v| format!("{v:?}"))
        ));
        lines.push(format!(
            "Publication  {:?} at {:?}",
            self.publication, self.destination
        ));
        lines.push(format!("Next action  {}", self.next_action));
        lines.join("\n")
    }
}

// Share pagination, identity checks and unavailable entries between live and
// recorded views. Only the owner knows whether its worker is still supervising.
pub(super) fn discover(
    index: Option<&Registry>,
    request: &Request,
    snapshot: impl Fn(&Entry) -> Result<Snapshot, Error>,
) -> Result<Reply, Error> {
    match request {
        Request::List { limit, before, .. } => {
            let (page, next) = match index {
                Some(index) => index.page(*limit, before.as_deref())?,
                None if before.is_none() => (Vec::new(), None),
                None => return Err(invalid("unknown run ID for --before. Use tho list")),
            };
            let entries = page
                .into_iter()
                .map(|entry| match snapshot(&entry) {
                    Ok(view) => Listing::Run(Box::new(view)),
                    Err(e) => Listing::Unavailable {
                        run_id: entry.id,
                        destination: entry.out,
                        diagnostic: e.to_string(),
                    },
                })
                .collect();
            Ok(Reply::List { entries, next })
        }
        Request::Status(id) | Request::Attach(id) => {
            let index = index.ok_or_else(|| invalid("unknown managed run ID. Use tho list"))?;
            Ok(Reply::Status(Box::new(snapshot(&index.lookup(id)?)?)))
        }
        _ => Err(invalid("expected an inspection request")),
    }
}

pub(super) fn history(index: Option<&Registry>, request: &Request) -> Result<Reply, Error> {
    discover(index, request, |entry| {
        let store = entry.open(true)?;
        Ok(Snapshot::read(&store, false, None)?.offline())
    })
}

pub(super) fn render(reply: Reply, json: bool, older: bool) -> Result<String, Error> {
    match reply {
        Reply::Accepted {
            run_id,
            deadline_unix_ms,
            plan_id,
        } if json => {
            let mut receipt = serde_json::json!({
                "accepted":true,"run_id":run_id,"deadline_unix_ms":deadline_unix_ms
            });
            if let Some(id) = plan_id {
                receipt["plan_id"] = id.into();
            }
            Ok(receipt.to_string())
        }
        Reply::Accepted { run_id, .. } => Ok(run_id),
        Reply::Status(snapshot) if json => Ok(serde_json::to_string(&snapshot)?),
        Reply::Status(snapshot) => Ok(snapshot.render()),
        Reply::List { entries, .. } if json => Ok(serde_json::to_string(&entries)?),
        Reply::List { entries, .. } if entries.is_empty() => Ok(if older {
            "No older experiments".into()
        } else {
            "No experiments yet. Start one with tho run SUBMISSION --out DIRECTORY".into()
        }),
        Reply::List { entries, next } => {
            let count = entries.len();
            let mut text = entries
                .into_iter()
                .map(|entry| match entry {
                    Listing::Run(view) => view.render(),
                    Listing::Unavailable {
                        run_id,
                        destination,
                        diagnostic,
                    } => format!("{run_id} at {destination:?} unavailable: {diagnostic:?}"),
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            if let Some(id) = next {
                text.push_str(&format!(
                    "\n\nFor older runs, use tho list --limit {count} --before {id}"
                ));
            }
            Ok(text)
        }
        _ => Err(invalid("unexpected experiment reply")),
    }
}

// Leave the prompt in place when only a clock has changed.
pub(super) fn menu(reply: Reply) -> Result<String, Error> {
    let Reply::List { entries, next } = reply else {
        return Err(invalid("unexpected experiment list"));
    };
    if entries.is_empty() {
        return render(Reply::List { entries, next }, false, false);
    }
    let mut lines = vec!["Recent experiments".to_owned()];
    for entry in entries {
        lines.push(match entry {
            Listing::Run(view) => format!(
                "{}  {}{}  {:?}",
                view.run_id,
                view.state,
                if view.recorded() {
                    " (last recorded)"
                } else {
                    ""
                },
                view.destination
            ),
            Listing::Unavailable {
                run_id, diagnostic, ..
            } => format!("{run_id}  unavailable: {diagnostic:?}"),
        });
    }
    if let Some(id) = next {
        lines.push(format!("Older experiments: tho list --before {id}"));
    }
    Ok(lines.join("\n"))
}
