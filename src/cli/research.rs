//! Only question commands opt into structured diagnostics. In particular,
//! a campaign can have a TOML environment and a JSON output mode of its own.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;

use clap::CommandFactory;
use serde_json::json;

use super::{Command, EXIT_ERROR, EXIT_USAGE, Error, submission};
use crate::experiment::{
    Error as Failure,
    questions::{Action, Step},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Operation {
    Plan,
    Submit,
    Status,
    Experiment,
    Result,
}

pub(super) struct Request {
    operation: Operation,
    id: Option<String>,
}

impl Request {
    pub(super) fn new(operation: Operation, id: Option<&str>) -> Self {
        Self {
            operation,
            id: id.and_then(|s| submission::proposal_id(s).ok()),
        }
    }

    pub(super) fn parsed(command: &Command) -> Option<Self> {
        match command {
            Command::Plan(plan) => plan.research(),
            Command::Run(run) => run.research(),
            Command::Experiment(experiment) => experiment.research(),
            Command::Status { out, json: true } => {
                let id = submission::proposal_id(out.to_str()?).ok()?;
                Some(Self::new(Operation::Status, Some(&id)))
            }
            Command::History { id, json: true, .. } => {
                Some(Self::new(Operation::Result, id.as_deref()))
            }
            _ => None,
        }
    }

    // Clap can reject the grant combination before there is a Command.
    // Use only the command family and a validated locator for diagnostics.
    // This fallback cannot select an operation for execution.
    pub(super) fn rejected(args: &[OsString]) -> Option<Self> {
        let [_, command, args @ ..] = args else {
            return None;
        };
        // A missing option value (e.g. --sha256 --json) must not consume
        // the request for a structured error. After -- even flags are paths.
        let options = &args[..args.iter().position(|s| s == "--").unwrap_or(args.len())];

        if !options
            .iter()
            .any(|a| a == "--json" || a.as_encoded_bytes().starts_with(b"--json="))
        {
            return None;
        }

        let command = command.to_str()?;
        let positional = first_argument(command, args);
        let question = positional.is_some_and(|s| submission::question_file(Path::new(s)));
        let id = positional.and_then(OsStr::to_str);
        let submitting = options.iter().any(|s| {
            s == "--request"
                || s == "--grant-planning"
                || s.as_encoded_bytes().starts_with(b"--request=")
        });
        let request = options
            .iter()
            .enumerate()
            .find_map(|(i, s)| match s.to_str()? {
                "--request" => options.get(i + 1)?.to_str(),
                option => option.strip_prefix("--request="),
            });

        match command {
            "plan" if question => Some(Self::new(Operation::Plan, None)),
            "run" if question || submitting => Some(Self::new(Operation::Submit, request)),
            "history" => Some(Self::new(Operation::Result, id)),
            "experiment" => Some(Self::new(Operation::Experiment, id)),
            "status" if submission::proposal_id(id?).is_ok() => {
                Some(Self::new(Operation::Status, id))
            }
            _ => None,
        }
    }

    pub(super) fn usage(&self, args: &[OsString], err: &mut impl Write) -> i32 {
        let (step, message) = match self.operation {
            Operation::Submit
                if self.id.is_some() && !args.iter().any(|s| s == "--grant-planning") =>
            {
                (
                    Step::new(
                        "awaiting_approval",
                        "planning_grant_required",
                        Action::Decide("planning_grant"),
                    ),
                    "Planning requires separate permission for the reviewed disclosure.",
                )
            }
            Operation::Experiment
                if args.iter().any(|s| s == "--detach")
                    && !args.iter().any(|s| {
                        s.to_str()
                            .is_some_and(|a| a.starts_with("--grant-experiment"))
                    }) =>
            {
                (
                    Step::new(
                        "awaiting_approval",
                        "experiment_grant_required",
                        Action::Decide("experiment_grant"),
                    ),
                    "Execution requires separate permission for the reviewed comparison.",
                )
            }
            _ => (
                Step::new("failed", "usage", Action::Inspect("help")),
                "Invalid research command. Inspect the command's --help and the required arguments.",
            ),
        };

        self.write(err, EXIT_USAGE, &step, message)
    }

    pub(super) fn failure(&self, error: &Error, args: &[OsString], err: &mut impl Write) -> i32 {
        let (step, message) = match error {
            Error::HistoryUsage | Error::SubmissionUsage(_) => return self.usage(args, err),
            Error::Experiment(Failure::Question(problem)) => {
                return self.write(err, EXIT_ERROR, &problem.step, &problem.to_string());
            }
            Error::ReceiptOutput { request, .. } => {
                let step = Step::new(
                    "accepted",
                    "receipt_output_failed",
                    Action::Reconcile("status"),
                );
                let message =
                    format!("Owner accepted. Check tho status {request} --json. Do not retry.");
                return self.write(err, EXIT_ERROR, &step, &message);
            }
            Error::Output(_) => (
                Step::new("failed", "output_failed", Action::Inspect("output")),
                "Cannot write the requested output.",
            ),
            _ => self.fallback(),
        };

        self.write(err, EXIT_ERROR, &step, message)
    }

    fn fallback(&self) -> (Step, &'static str) {
        let (code, target, message) = match self.operation {
            Operation::Result => (
                "verification_failed",
                "journal",
                "Cannot verify the requested evidence. Preserve the journal and check the saved pin.",
            ),
            Operation::Plan => (
                "preview_failed",
                "question",
                "Cannot preview the question TOML. Inspect the file, attachments and private settings.",
            ),
            Operation::Status => (
                "history_unverified",
                "journal",
                "Cannot verify this request. Preserve the journal. Do not retry.",
            ),
            Operation::Submit | Operation::Experiment => (
                "request_refused",
                "status",
                "Request refused. Check the original request and current terms before taking action.",
            ),
        };

        (Step::new("failed", code, Action::Inspect(target)), message)
    }

    fn write(&self, err: &mut impl Write, exit: i32, step: &Step, message: &str) -> i32 {
        let verification = (self.operation == Operation::Result
            && exit == EXIT_ERROR
            && step.code != "output_failed")
            .then_some("failed");
        let fields = json!({
            "request_id": self.id, "exit_code": exit, "message": message,
            "verification": verification,
        });

        if let Ok(text) = step.render("error", fields, true) {
            let _ = writeln!(err, "{text}");
        }

        exit
    }
}

// Use the real option declarations to skip values. In particular, a
// campaign's --project or --environment path can also end in .toml.
fn first_argument<'a>(command: &str, args: &'a [OsString]) -> Option<&'a OsStr> {
    let root = super::Cli::command();
    let spec = root.find_subcommand(command)?;
    let mut values = args.iter().peekable();
    let mut ambiguous = false;

    while let Some(arg) = values.next() {
        if arg == "--" {
            return values.next().map(OsString::as_os_str);
        }

        if !arg.as_encoded_bytes().starts_with(b"-") {
            // An unknown option can be followed by its own value. Only
            // a recognizable question locator resolves that ambiguity.
            let locator = match command {
                "plan" | "run" => submission::question_file(Path::new(arg)),
                _ => arg
                    .to_str()
                    .is_some_and(|s| submission::proposal_id(s).is_ok()),
            };

            if !ambiguous || locator {
                return Some(arg);
            }

            continue;
        }

        if arg.as_encoded_bytes().contains(&b'=') {
            continue;
        }

        let known = arg
            .to_str()
            .and_then(|s| s.strip_prefix("--"))
            .and_then(|name| spec.get_arguments().find(|a| a.get_long() == Some(name)));

        match known {
            Some(a) if a.get_action().takes_values() => {
                values.next_if(|s| !s.as_encoded_bytes().starts_with(b"-"));
            }
            Some(_) => {}
            None => ambiguous = true,
        }
    }

    None
}
