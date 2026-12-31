//! One snapshot feeds JSON, one-shot inspection and every attach refresh.

use std::path::PathBuf;

use super::{
    Reply, Request, invalid,
    registry::{Entry, Registry},
};
use serde::{Deserialize, Serialize};

use super::super::{
    Error, Step, Verdict,
    investigation::{Finding, costs, research, synthesis},
    process::Status,
    recovery::{self, Destination, Inspection, Progress},
    store::{Intent, Managed, Store, now_ms},
    worker,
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
#[serde(untagged)]
enum Outstanding {
    Evaluator(Intent),
    Worker {
        id: String,
        step: String,
        started_ms: u64,
        owner: String,
    },
}

#[derive(Serialize, Deserialize)]
struct WorkerView {
    #[serde(flatten)]
    runtime: worker::Runtime,
    assignment_id: String,
    attempts: Vec<WorkerAttempt>,
    candidate_sha256: Option<String>,
    claim: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct WorkerAttempt {
    id: String,
    owner: String,
    started_ms: u64,
    elapsed_ms: Option<u64>,
    status: Option<Status>,
    disposition: Option<worker::Disposition>,
    diagnostic: String,
    // Historical status snapshots show unknown model and usage as null.
    usage: Option<worker::Usage>,
    observed_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    estimated_cost_usd: Option<serde_json::Number>,
}

impl WorkerView {
    fn read(store: &Store) -> Option<Self> {
        let j = &store.journal;
        let assignment = j.assignment()?;
        Some(Self {
            runtime: assignment.runtime.clone(),
            assignment_id: j.plan_id()?,
            attempts: j
                .worker_attempts
                .iter()
                .map(|attempt| {
                    let done = attempt.completion.as_ref();
                    WorkerAttempt {
                        id: attempt.id.clone(),
                        owner: attempt.owner.clone(),
                        started_ms: attempt.started_ms,
                        elapsed_ms: done.map(|c| c.elapsed_ms),
                        status: done.map(|c| c.status.clone()),
                        disposition: attempt.disposition().cloned(),
                        diagnostic: done
                            .map(|c| {
                                String::from_utf8_lossy(c.stderr.bytes())
                                    .chars()
                                    .take(512)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        usage: attempt.observation.usage,
                        observed_model: attempt.observation.observed_model.clone(),
                        estimated_cost_usd: attempt.observation.estimated_cost_usd.clone(),
                    }
                })
                .collect(),
            candidate_sha256: j.input_sha256.get("candidate").cloned(),
            claim: store.experiment().ok().map(|e| e.claim.clone()),
        })
    }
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
    outstanding: Option<Outstanding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worker: Option<WorkerView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    finding: Option<Box<Finding>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    research_runtime: Option<worker::Runtime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    adaptive: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    research: Option<Box<research::Attempt>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    turns: Vec<research::Attempt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    synthesis: Option<synthesis::Checkpoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    approved_candidate_sha256: Option<String>,
    step: Option<String>,
    attempt_id: Option<String>,
    required: Option<String>,
    latest: String,
    pause_requested: bool,
    cancel_requested: bool,
    cleanup: String,
    result: Option<Verdict>,
    publication: Destination,
    next_action: String,
}

impl Snapshot {
    pub(super) fn by_path(inspection: Inspection) -> Result<Self, Error> {
        // The directory lock tells us whether an owner holds this run.
        // A path inspection never contacts the service to check its health.
        let executing = inspection.store.active;
        let mut view = Self::read(inspection, executing, None)?;
        view.service_health = "unknown".into();
        Ok(view)
    }

    pub fn read(
        inspection: Inspection,
        executing: bool,
        error: Option<&String>,
    ) -> Result<Self, Error> {
        let Inspection {
            ref store,
            progress,
            publication,
        } = inspection;
        let j = &store.journal;
        let policy = j.plan.as_ref().and_then(|p| p.effective.research());

        let grant = || {
            policy
                .map(research::Policy::grant)
                .ok_or(Error::ResearchApproval)
        };

        // Freeze the budget display with the evidence. Polling a finished
        // run tomorrow must not add a day to its execution time.
        let worker_failure = j.worker_failed();
        let writer = j.worker_attempts.last();
        let finished = writer.and_then(|a| {
            a.completion
                .as_ref()
                .map(|c| a.started_ms.saturating_add(c.elapsed_ms))
        });
        let time = match j.publication.as_ref().and_then(|p| p.prepared_ms) {
            Some(ms) => ms,
            None if worker_failure => finished.unwrap_or(now_ms()?).min(j.deadline_ms),
            None => now_ms()?,
        };
        let remaining_ms = j.deadline_ms.saturating_sub(time);
        let elapsed_ms =
            time.saturating_sub(j.deadline_ms.saturating_sub(j.budget().as_millis() as u64));
        let active = executing && store.active;
        let paused = j.managed == Some(Managed::Paused);
        let cancelled = j.managed == Some(Managed::Cancelled);
        let pending = j.outstanding();
        let last = j.completed.last();
        let attempt = j.pending.as_ref().or_else(|| last.map(|c| &c.intent));

        let (required, result, detail, finding) = match progress {
            Progress::Awaiting => {
                let detail = Some(
                    writer
                        .map_or("assignment frozen, candidate pending", |a| {
                            a.disposition()
                                .map_or("worker attempt outstanding", |d| d.explanation())
                        })
                        .to_owned(),
                );
                (
                    None,
                    worker_failure.then_some(Verdict::Unresolved),
                    detail,
                    None,
                )
            }
            Progress::Research(finding) => {
                let stage = finding.pending_research.map_or("research", |s| s.name());

                let role = if finding.pending_research == Some(research::Stage::Direct) {
                    "director".to_owned()
                } else {
                    format!("{stage} worker")
                };

                let detail = if j.pending_research().is_some() {
                    format!("{role} intent recorded, completion pending")
                } else {
                    format!("verified observation, {role} pending")
                };

                (
                    Some("research".to_owned()),
                    None,
                    Some(detail),
                    Some(finding),
                )
            }
            Progress::Synthesis(review) => {
                let phase = j
                    .synthesis
                    .as_ref()
                    .map_or_else(|| "recording final result".into(), |s| s.description());
                (
                    Some("synthesis".into()),
                    Some(review.verdict()),
                    Some(format!("experiments finished, synthesis {phase}")),
                    review.into_finding(),
                )
            }
            Progress::Need(step, finding) => {
                let detail = finding
                    .as_ref()
                    .and_then(|f| f.latest_selection())
                    .filter(|s| s.response_id.is_some())
                    .map(|s| {
                        format!(
                            "research selected {} after {}, {} pending",
                            s.probe,
                            s.parent,
                            step.name()
                        )
                    });
                (Some(step.name().to_owned()), None, detail, finding)
            }
            Progress::Done(outcome) => {
                let review = outcome.review;
                (
                    None,
                    Some(review.verdict()),
                    Some(review.describe()),
                    review.into_finding(),
                )
            }
        };
        let latest = error.cloned().or(detail).unwrap_or_else(|| match last {
            None if j.assignment().is_some() => "candidate frozen for evaluation".into(),
            None => "inputs frozen".into(),
            Some(c) => format!(
                "{} {} ({} bytes stdout, {} bytes stderr)",
                c.intent.step.name(),
                c.capture.status,
                c.capture.stdout.len(),
                c.capture.stderr.len()
            ),
        });
        let retry = j
            .retry_id()
            .map(|attempt| format!("tho retry --trust-local {} {attempt}", j.run_id));
        let resting = if paused { "paused" } else { "interrupted" };
        let instruction;
        let (state, next) = if pending && !active {
            (
                "blocked",
                if j.worker_outstanding() {
                    worker::UNCERTAIN
                } else {
                    recovery::UNCERTAIN
                },
            )
        } else if store.active && !executing {
            ("blocked", "wait for the other execution owner")
        } else if publication == Destination::Conflict {
            ("blocked", recovery::CONFLICT)
        } else if publication == Destination::Missing {
            ("blocked", recovery::MISSING)
        } else if active && (publication == Destination::Published || worker_failure) {
            // The worker may still be removing its tool cache. A final state
            // should be a reliable indication that ordinary stop can succeed.
            ("settling", "wait for the execution owner to finish cleanup")
        } else if publication == Destination::Published {
            (
                if cancelled && result == Some(Verdict::Unresolved) {
                    "cancelled"
                } else if j.closed == Some(Status::Timeout)
                    || j.research_attempts()
                        .last()
                        .and_then(|a| a.completion.as_ref())
                        .is_some_and(|c| matches!(c.disposition, research::Disposition::Expired))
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
        } else if worker_failure {
            match j.closed {
                Some(Status::Timeout) => {
                    ("expired", "worker deadline expired. No candidate admitted")
                }
                Some(Status::Cancelled) => ("cancelled", "admission permanently closed"),
                _ => (
                    "worker_failed",
                    writer.and_then(worker::Attempt::disposition).map_or(
                        "inspect the worker failure",
                        worker::Disposition::after_failure,
                    ),
                ),
            }
        } else if required.as_deref() == Some("synthesis") && active {
            (
                "synthesizing",
                "experiments finished. Wait for the optional explanation",
            )
        } else if required.as_deref() == Some("synthesis") {
            instruction = format!(
                "tho resume --trust-local {} publishes without synthesis. To authorize it, add {} with the matching environment",
                j.run_id,
                grant()?
            );
            (resting, instruction.as_str())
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
        } else if let Some(retry) = &retry
            && !paused
        {
            ("retryable", retry.as_str())
        } else if j.needs_research_grant(finding.as_deref()) {
            instruction = format!(
                "unstarted research turn. Only with approval and the original environment use tho resume --trust-local {} {}",
                grant()?,
                j.run_id
            );
            (resting, instruction.as_str())
        } else if let Some(live) = j.assignment().and_then(|task| task.runtime.live()) {
            instruction = if j.input_sha256.contains_key("candidate") {
                format!(
                    "review tho candidate {} and verify SHA-256. Only after approval use tho resume --trust-local --candidate-sha256 SHA {}",
                    j.run_id, j.run_id
                )
            } else {
                format!(
                    "generation never started. Only with approval and the original environment use tho resume --allow-provider {} {}",
                    live.provider.info().name,
                    j.run_id
                )
            };
            (resting, instruction.as_str())
        } else {
            (
                resting,
                "resume --trust-local by ID after checking the original build and tools",
            )
        };
        let cleanup = match (pending, active) {
            (true, false) => "unconfirmed",
            (true, true) if cancelled => "requested",
            (true, true) => "owned",
            (false, _) => "confirmed",
        };

        let recent_turn = j.research_attempts().last().filter(|turn| {
            j.pending.is_none()
                && last.is_some_and(|c| {
                    turn.parent_attempt_id
                        .as_ref()
                        .map_or(c.intent.step == Step::Candidate, |id| c.intent.id == *id)
                })
        });
        let synthesis_attempt = j.synthesis.as_ref().and_then(|s| s.attempt());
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
            worker: WorkerView::read(store),
            research_runtime: policy.map(|p| p.runtime.clone()),
            adaptive: policy.filter(|p| p.adaptive()).map(|_| true),
            research: j.research.clone(),
            turns: j.turns.clone(),
            synthesis: j.synthesis.clone(),
            finding,
            approved_candidate_sha256: j.approved_candidate_sha256.clone(),
            outstanding: match j.pending_worker() {
                Some(a) => Some(Outstanding::Worker {
                    id: a.id.clone(),
                    step: "worker".into(),
                    started_ms: a.started_ms,
                    owner: a.owner.clone(),
                }),
                None => j
                    .pending_research()
                    .map(|a| Outstanding::Worker {
                        id: a.id.clone(),
                        step: "research".into(),
                        started_ms: a.started_unix_ms,
                        owner: a.owner.clone(),
                    })
                    .or_else(|| {
                        j.pending_synthesis().map(|a| Outstanding::Worker {
                            id: a.id.clone(),
                            step: "synthesis".into(),
                            started_ms: a.started_unix_ms,
                            owner: a.owner.clone(),
                        })
                    })
                    .or_else(|| j.pending.clone().map(Outstanding::Evaluator)),
            },
            step: synthesis_attempt
                .map(|_| "synthesis".into())
                .or_else(|| recent_turn.map(|_| "research".into()))
                .or_else(|| attempt.map(|i| i.step.name().into()))
                .or_else(|| writer.map(|_| "worker".into())),
            attempt_id: synthesis_attempt
                .map(|a| a.id.clone())
                .or_else(|| recent_turn.map(|a| a.id.clone()))
                .or_else(|| attempt.map(|i| i.id.clone()))
                .or_else(|| writer.map(|a| a.id.clone())),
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
        (self.publication == Destination::Published
            || (self.worker.is_some()
                && self.unresolved()
                && matches!(
                    self.state.as_str(),
                    "worker_failed" | "expired" | "cancelled"
                )))
            && self.cleanup == "confirmed"
            && self.state != "blocked"
    }

    pub(super) fn offline(mut self) -> Self {
        self.service_health = "offline".into();

        if !self.complete()
            && self.required.as_deref() != Some("synthesis")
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
            "running" | "synthesizing" | "cancelling" | "pause_pending" | "publishing" | "settling"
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

        if let Some(worker) = &self.worker {
            let kind = match worker.runtime.live() {
                Some(settings) => format!(
                    "CLI {} declared, requested {}{}, {}",
                    settings.cli_version,
                    settings.model,
                    settings.requested(),
                    settings.provider.info().controls
                ),
                None => "scripted fixture".into(),
            };
            lines.push(format!(
                "Worker       {} ({kind}, {} of {} attempts)",
                worker.runtime.name(),
                worker.attempts.len(),
                worker.runtime.attempts()
            ));

            for a in &worker.attempts {
                let disposition = a
                    .disposition
                    .as_ref()
                    .map_or("outstanding", |d| d.explanation());
                let elapsed = a
                    .elapsed_ms
                    .map_or("pending".into(), |ms| format!("{ms} ms"));
                lines.push(format!(
                    "Attempt      {} {disposition} (owner {}, elapsed {elapsed}, usage {})",
                    a.id,
                    a.owner,
                    worker::Usage::describe(a.usage)
                ));

                if let Some(live) = worker.runtime.live() {
                    lines.push(format!(
                        "{:12} observed model {}, termination {}, CLI estimate (USD) {}, billed charges unknown",
                        live.provider.info().label, a.observed_model.as_deref().unwrap_or("unknown"),
                        a.status
                            .as_ref()
                            .map_or_else(|| "unknown".into(), ToString::to_string), a.estimated_cost_usd.as_ref().map_or_else(|| "unknown".into(), ToString::to_string)
                    ));
                }

                if !a.diagnostic.is_empty() {
                    lines.push(format!("Diagnostic   {:?}", a.diagnostic));
                }
            }

            lines.push(format!(
                "Candidate    {}",
                worker
                    .candidate_sha256
                    .as_deref()
                    .unwrap_or(if self.unresolved() {
                        "none accepted"
                    } else {
                        "pending"
                    })
            ));

            if let Some(claim) = &worker.claim {
                lines.push(format!("Worker claim {claim:?}"));
            }

            if worker.runtime.live().is_some() {
                lines.push(format!(
                    "Local trust  {}",
                    self.approved_candidate_sha256
                        .as_deref()
                        .unwrap_or("not granted")
                ));
            }
        }

        if let Some(runtime) = &self.research_runtime
            && let Some(live) = runtime.live()
        {
            lines.push(format!(
                "Research     {}, CLI {} (declared)",
                runtime.description(),
                live.cli_version
            ));
        }

        if self.adaptive == Some(true)
            && let Some(finding) = &self.finding
        {
            lines.extend(finding.adaptive_status());
            lines.extend(costs(
                &self.turns,
                self.completed.len()
                    + usize::from(matches!(self.outstanding, Some(Outstanding::Evaluator(_)))),
            ));
        }

        for turn in self.research.as_deref().into_iter().chain(&self.turns) {
            lines.push(turn.describe());
        }

        if let Some(checkpoint) = &self.synthesis {
            lines.push(checkpoint.audit());
        }

        if let Some(finding) = &self.finding
            && self.adaptive != Some(true)
        {
            lines.push(finding.describe());
        }

        if let (Some(step), Some(id)) = (&self.step, &self.attempt_id)
            && step != "worker"
        {
            let label = if self.outstanding.is_some() {
                "Outstanding"
            } else {
                "Last"
            };
            lines.push(format!("{label:12} {step} (attempt {id})"));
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

        if let Some(step) = &self.required {
            lines.push(format!("Required     {step}"));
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
                    Ok(mut view) => {
                        // Full observations belong to the single-run view.
                        // Keep a page of 100 listings within the wire bound.
                        view.finding = None;
                        view.research = None;
                        view.turns.clear();
                        view.synthesis = None;
                        Listing::Run(Box::new(view))
                    }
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
        Request::Candidate(id) => {
            let index = index.ok_or_else(|| invalid("unknown managed run ID. Use tho list"))?;
            let store = index.lookup(id)?.open(true)?;

            if !worker::accepted(&store.journal.worker_attempts) {
                return Err(invalid("no accepted worker candidate"));
            }

            let source = std::str::from_utf8(&store.experiment()?.inputs.candidate)
                .map_err(|_| invalid("invalid candidate encoding"))?;
            Ok(Reply::Candidate(source.to_owned()))
        }
        _ => Err(invalid("expected an inspection request")),
    }
}

pub(super) fn history(index: Option<&Registry>, request: &Request) -> Result<Reply, Error> {
    discover(index, request, |entry| {
        let inspection = Inspection::read(entry.open(true)?)?;
        Ok(Snapshot::read(inspection, false, None)?.offline())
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

// One line per run, or nothing before the first one.
pub(super) fn menu(reply: Reply) -> Result<Option<String>, Error> {
    let Reply::List { entries, next } = reply else {
        return Err(invalid("unexpected experiment list"));
    };

    if entries.is_empty() {
        return Ok(None);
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

    Ok(Some(lines.join("\n")))
}
