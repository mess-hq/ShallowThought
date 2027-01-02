//! Command-line interface: argument parsing and command dispatch.
//!
//! [`run`] takes its arguments and output streams explicitly so that every
//! command can be tested in-process without spawning the binary.

mod research;
mod submission;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::error::ErrorKind;
use clap::{Parser, Subcommand};

use crate::experiment::{
    VerifyView,
    definition::{self, Selected},
    escape::displayed,
    questions,
    service::{self, Control, Request},
    session::history,
    worker::Provider,
};

/// Successful run.
pub const EXIT_OK: i32 = 0;
/// The command failed at runtime.
pub const EXIT_ERROR: i32 = 1;
/// The command line could not be parsed.
pub const EXIT_USAGE: i32 = 2;

/// Build metadata reported by `tho version`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Version {
    /// Package version (`CARGO_PKG_VERSION`).
    pub version: String,
    /// Git commit the binary was built from; empty when unknown.
    pub commit: String,
    /// Commit date (`YYYY-MM-DD`); empty when unknown.
    pub date: String,
    /// Compiler that built the binary, e.g. `rustc 1.100.1`; empty when unknown.
    pub rustc: String,
}

impl Version {
    /// One-line, human-readable description of the build.
    pub fn render(&self) -> String {
        let mut line = format!("tho {}", self.version);
        let commit: String = self.commit.chars().take(12).collect();
        let details: Vec<&str> = [commit.as_str(), self.date.as_str(), self.rustc.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();

        if !details.is_empty() {
            line.push_str(" (");
            line.push_str(&details.join(", "));
            line.push(')');
        }

        line
    }
}

/// Errors a command can fail with at runtime.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Question and campaign flags do not confer authority on each other.
    #[error("{0}")]
    SubmissionUsage(&'static str),
    /// No record was opened.
    #[error(
        "use tho history DRAFT_ID [request [N]] or tho history PROPOSAL_ID [VIEW [N]]. See tho history --help"
    )]
    HistoryUsage,
    /// The experiment could not be completed or verified.
    #[error(transparent)]
    Experiment(#[from] crate::experiment::Error),
    /// The caller lost the receipt after a confirmed admission.
    #[error(
        "receipt output failed ({source}). The owner accepted this step. Check tho status {request} --json. Do not retry"
    )]
    ReceiptOutput { request: String, source: io::Error },
    /// The owner may already have recorded this decision.
    #[error(
        "accounting receipt unconfirmed for {0}. Check tho history DRAFT_ID and the saved attempt details. Do not repeat the command"
    )]
    AccountingUnconfirmed(String),
    /// The owner confirmed the decision before the output stream failed.
    #[error(
        "accounting decision recorded for {request}, but receipt output failed ({source}). Check tho history DRAFT_ID and the saved attempt details. Do not repeat the command"
    )]
    AccountingOutput { request: String, source: io::Error },
    /// Writing to the output stream failed.
    #[error("cannot write output: {0}")]
    Output(#[from] io::Error),
}

#[derive(Debug, Parser)]
#[command(
    name = "tho",
    about = "The second greatest computer of all time.",
    after_help = "Commands never prompt. Preview a question with tho plan FILE.toml --json. Inspect saved work with tho history.\nCampaigns wait by default. Questions require --detach. Use tho status ID --json for one snapshot.",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Daemon {
    /// Start the private service and wait for readiness.
    Start,
    /// Stop an idle service. Active work must first settle.
    Stop,
    /// Check availability without starting anything.
    Status,
    #[command(hide = true)]
    Serve,
}

#[derive(Debug, clap::Args)]
struct Selection {
    /// Select this project file instead of the nearest ancestor tho.toml.
    #[arg(long, value_name = "FILE")]
    project: Option<PathBuf>,
    /// Use only this operator file instead of environment.toml in ~/.tho or THO_HOME.
    #[arg(long, value_name = "FILE")]
    environment: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
#[group(id = "generation", multiple = false)]
struct Generation {
    /// Authorize one generation or the reviewed research turns (up to three with challenge-v1).
    /// An approved brief-v1 plan also permits one final read-only interpretation.
    /// An adaptive-v1 grant covers up to two worker and two director attempts.
    #[arg(long, value_enum)]
    allow_provider: Option<Provider>,
    /// Legacy Codex generation alias. Research requires a named --allow-provider grant.
    #[arg(long)]
    allow_codex: bool,
}

impl Generation {
    fn grant(self) -> Option<Provider> {
        self.allow_provider
            .or(self.allow_codex.then_some(Provider::Codex))
    }
}

#[derive(Debug, clap::Args)]
#[group(id = "view", multiple = false)]
struct VerifyOptions {
    /// Show explanations, citations, checks, predictions, selection scores and attempts.
    #[arg(long)]
    details: bool,
    /// Show the original audit report with provenance and limitations.
    #[arg(long)]
    verbose: bool,
    /// Print only the checked record as JSON for automation.
    #[arg(long)]
    json: bool,
}

impl VerifyOptions {
    fn view(self) -> VerifyView {
        if self.json {
            VerifyView::Json
        } else if self.verbose {
            VerifyView::Verbose
        } else if self.details {
            VerifyView::Details
        } else {
            VerifyView::Summary
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print version and build information.
    Version,
    #[command(hide = true)]
    ScriptedWorker,
    #[command(hide = true)]
    Boundary {
        operation: String,
        pin: Option<String>,
        report: Option<PathBuf>,
    },
    /// Create an editable dedup project here, preserving existing files.
    Init,
    /// Check all local definitions and referenced inputs offline.
    Validate {
        #[command(flatten)]
        selection: Selection,
        /// Print campaign identifiers and research approvals as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check the selected CLI login without sending a prompt.
    Preflight {
        /// Provider with a built-in login check (currently claude).
        #[arg(value_enum, hide_possible_values = true)]
        provider: Provider,
        /// Operator file selecting the trusted CLI executable. Defaults to
        /// environment.toml in ~/.tho or THO_HOME.
        #[arg(long, value_name = "FILE")]
        environment: Option<PathBuf>,
    },
    /// Preview a named campaign or a question FILE.toml locally.
    ///
    /// A question saves a private draft. Inspect the brief, eligible text,
    /// recipients and limits before separately authorizing planning. Save
    /// request_id from --json before disclosure. Treat the preview as private.
    ///
    /// With challenge-v1, synthesis = "brief-v1" adds one optional final
    /// interpretation. With adaptive-v1, a director can propose testing surviving
    /// predictions, requesting one rival or stopping. Review both roles and limits.
    Plan(submission::Plan),
    /// Run a campaign or JSON submission, or submit a reviewed question.
    ///
    /// Campaigns and JSON files require --out and wait by default. With
    /// --detach, save the receipt and use tho attach RUN_ID to observe.
    /// A question requires FILE.toml --request ID --grant-planning --detach.
    /// Use tho status ID --json even if the receipt was lost. Do not retry.
    /// Question --json writes one v1 receipt to stdout or one error to stderr.
    Run(submission::Run),
    /// Preview one eligible Sweep experiment or authorize that exact preview.
    ///
    /// Requires a current approved design, qualified evaluator, any required
    /// human review and the reviewed installation. The deadline starts at
    /// preview. After review and separate permission, use --grant-experiment
    /// SHA256 --detach. A question ID alone never grants execution.
    Experiment(submission::Experiment),
    /// Troubleshoot the user-local service.
    Daemon {
        #[command(subcommand)]
        action: Daemon,
    },
    /// Read private drafts and proposals offline. Without an ID, list recent drafts.
    ///
    /// Use DRAFT_ID request [N] for a planning request. Use PROPOSAL_ID to read
    /// its current status. Plan, method and diff take an optional revision.
    /// Perspectives needs a round number. Evaluator views take an optional
    /// preparation number. Controls, validation and raw evidence are private.
    /// Check attachments --sha256 against the preview manifest. Check
    /// evidence --sha256 against a separately saved experiment digest.
    /// Add --json to that pinned evidence read for the verified result,
    /// including a HOLD or rejection. No provider, collector or saved code runs.
    /// Qualification checks this installation and discards the preview.
    /// For a lost call, inspect DRAFT_ID and the attempts it names before
    /// considering tho account. A live call cannot be accounted for.
    /// Reading never grants calls or authorizes execution.
    History {
        /// A complete draft or proposal ID.
        #[arg(value_parser=history::id)]
        id: Option<String>,
        /// Which part of the saved record to read.
        #[arg(value_enum, requires = "id")]
        view: Option<history::View>,
        /// Request, revision, round or preparation number, starting at 1.
        #[arg(requires="view", value_parser=clap::value_parser!(u32).range(1..))]
        number: Option<u32>,
        /// List older drafts, excluding this draft.
        #[arg(long,conflicts_with="id",value_name="DRAFT_ID",value_parser=history::draft_id)]
        before: Option<String>,
        /// Check evidence or the attachment manifest against a saved digest.
        #[arg(long,requires="view", value_parser=parse_digest)]
        sha256: Option<String>,
        /// Print research JSON v1. Requires PROPOSAL_ID evidence --sha256 SHA256.
        #[arg(long, requires = "sha256")]
        json: bool,
    },
    /// Record a human accounting decision for one unsettled planning request.
    ///
    /// Read tho history DRAFT_ID and inspect every attempt first. Use the
    /// exact proposal-, review-, round- or prepare- ID shown as unsettled.
    /// An absent owner, a PID or a deadline cannot prove a process stopped.
    /// Never delegate this decision to an agent or automate it.
    /// This cannot stop a process, retry a call, approve a plan or start work.
    Account {
        /// Full unsettled request ID, including its prefix.
        #[arg(value_name = "REQUEST_ID", value_parser = history::accounting_id)]
        request: String,
        /// I independently checked that every outstanding process has stopped
        /// and accept the uncertainty about disclosure, usage and possible billing.
        #[arg(long, required = true)]
        acknowledge_uncertainty: bool,
    },
    /// List managed runs, newest submissions first.
    List {
        /// Print this page as a JSON array.
        #[arg(long)]
        json: bool,
        /// Maximum runs per page (1 to 100).
        #[arg(long, default_value_t = service::DEFAULT_LIST_LIMIT,
            value_parser = clap::value_parser!(u16).range(1..=i64::from(service::MAX_LIST_LIMIT)))]
        limit: u16,
        /// Show runs submitted before this ID, excluding the ID itself.
        #[arg(long, value_name = "RUN_ID", value_parser = parse_run_id)]
        before: Option<String>,
    },
    /// Observe a managed run. Ctrl-C detaches only this observer.
    ///
    /// A successful observation exits 0 for any verdict. Use tho status RUN_ID
    /// --json for a single snapshot and tho cancel RUN_ID to request cancellation.
    Attach {
        #[arg(value_parser=parse_run_id)]
        run_id: String,
    },
    /// Pause after the current step. The deadline continues.
    Pause {
        #[arg(value_parser=parse_run_id)]
        run_id: String,
    },
    /// Close admission permanently and stop owned work.
    Cancel {
        #[arg(value_parser=parse_run_id)]
        run_id: String,
    },
    /// Inspect a destination, managed run or question request ID without execution.
    Status {
        #[arg(value_name = "OUT_OR_ID")]
        out: PathBuf,
        /// Print a machine-readable snapshot. For a proposal ID, research JSON v1
        /// reports progress, next action and the last comparison pin.
        #[arg(long)]
        json: bool,
    },
    /// Write the exact frozen worker source to stdout without running it.
    Candidate {
        #[arg(value_parser=parse_run_id)]
        run_id: String,
    },
    /// Continue a managed assignment, trusted local run or publication.
    ///
    /// After research finishes, --trust-local alone publishes without an unstarted
    /// brief. Add --allow-provider <PROVIDER> with the matching environment to request it.
    /// In adaptive-v1 a committed pair needs local trust alone. Renew both grants
    /// at an unstarted director or worker turn.
    Resume {
        /// Allow the frozen code to execute with your local permissions.
        #[arg(
            long,
            required_unless_present = "generation",
            conflicts_with = "allow_codex"
        )]
        trust_local: bool,
        /// Bind local execution to the SHA-256 of the source you reviewed.
        #[arg(long, requires = "trust_local", conflicts_with = "generation", value_name = "SHA", value_parser=parse_digest)]
        candidate_sha256: Option<String>,
        #[command(flatten)]
        generation: Generation,
        /// Match the original operator settings for an unstarted worker turn.
        /// Defaults to environment.toml in ~/.tho or THO_HOME.
        #[arg(long, requires = "generation", value_name = "FILE")]
        environment: Option<PathBuf>,
        #[arg(value_name = "OUT_OR_RUN_ID")]
        out: PathBuf,
    },
    /// Authorize one retry of a specific, cleanly failed worker attempt.
    Retry {
        #[arg(long, required = true)]
        trust_local: bool,
        #[arg(value_parser=parse_run_id)]
        run_id: String,
        attempt_id: String,
    },
    /// Check saved evidence without execution. Summarize investigations (v6–v11).
    ///
    /// Fixed experiments (v1–v5) keep their audit report in all text views.
    /// Success means the saved evidence checks out, even for a rejection
    /// or an unresolved run. Choose at most one output option.
    /// Adaptive-v1 reconstructs the director actions, worker predictions and owner checks.
    /// A saved brief-v1 answer is worker interpretation. Verification checks
    /// its citations. The cause remains unconfirmed. No view contacts a provider.
    Verify {
        bundle: PathBuf,
        #[command(flatten)]
        output: VerifyOptions,
    },
    /// Verify saved evidence and repeat the trusted correctness checks.
    Replay {
        /// Allow the retained code to execute with your local permissions.
        #[arg(long, required = true)]
        trust_local: bool,
        bundle: PathBuf,
    },
}

fn parse_run_id(text: &str) -> Result<String, &'static str> {
    service::run_id(text.as_ref()).ok_or("expected a managed run ID from tho list")
}

fn parse_digest(text: &str) -> Result<String, &'static str> {
    (text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| text.to_ascii_lowercase())
        .ok_or("expected a 64-digit hexadecimal SHA-256")
}

/// Parses `args` (including the program name), runs the command and returns
/// the process exit status.
pub fn run<I, T>(args: I, version: &Version, out: &mut impl Write, err: &mut impl Write) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    run_with_cancel(args, version, out, err, &AtomicBool::new(false))
}

/// Like [`run`], with a cancellation flag supplied by the process owner.
pub fn run_with_cancel<I, T>(
    args: I,
    version: &Version,
    out: &mut impl Write,
    err: &mut impl Write,
    cancel: &AtomicBool,
) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    run_with_signals(args, version, out, err, cancel, &AtomicBool::new(false))
}

/// Like [`run_with_cancel`] for the executable's signal handlers.
/// Only a passive observer can exit inside a write without cleanup.
pub fn run_with_signals<I, T>(
    args: I,
    version: &Version,
    out: &mut impl Write,
    err: &mut impl Write,
    cancel: &AtomicBool,
    observing: &AtomicBool,
) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();

    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error)
            if !matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            if let Some(request) = research::Request::rejected(&args) {
                return request.usage(&args, err);
            }

            return usage(&error, out, err);
        }
        Err(error) => return usage(&error, out, err),
    };

    let attaching = matches!(cli.command, Command::Attach { .. });
    let research = research::Request::parsed(&cli.command);

    match execute(cli.command, version, out, cancel, observing) {
        Ok(()) => EXIT_OK,
        Err(error) => {
            if let Some(request) = research {
                return request.failure(&error, &args, err);
            }

            // An error can quote a damaged file, a path or a tool's output.
            let diagnostic = format!("tho: {}", displayed(&error.to_string()));

            if attaching {
                // The stale-view diagnostic may share a stalled pipe with stdout.
                let _ = service::write_observation(err, &diagnostic, cancel, observing);

                if cancel.load(Ordering::SeqCst) {
                    return EXIT_OK;
                }
            } else {
                let _ = writeln!(err, "{diagnostic}");
            }

            // Resolved by changing the arguments rather than the inputs.
            match error {
                Error::HistoryUsage | Error::SubmissionUsage(_) => EXIT_USAGE,
                Error::Experiment(
                    crate::experiment::Error::CampaignOptionsOnFile
                    | crate::experiment::Error::PlanApproval
                    | crate::experiment::Error::ResearchApproval
                    | crate::experiment::Error::ResearchMismatch(..)
                    | crate::experiment::Error::ResearchGrantRequired(_)
                    | crate::experiment::Error::EnvironmentRequired
                    | crate::experiment::Error::UnexpectedPlanApproval
                    | crate::experiment::Error::ManagedIdRequired
                    | crate::experiment::Error::AmbiguousSubmission { .. },
                ) => EXIT_USAGE,
                _ => EXIT_ERROR,
            }
        }
    }
}

fn execute(
    command: Command,
    version: &Version,
    out: &mut impl Write,
    cancel: &AtomicBool,
    observing: &AtomicBool,
) -> Result<(), Error> {
    let message = match command {
        Command::Version => version.render(),
        Command::Boundary {
            operation,
            pin,
            report,
        } => crate::experiment::boundary_operation(
            &operation,
            pin.as_deref(),
            report.as_deref(),
            cancel,
        )?,
        Command::ScriptedWorker => return Ok(crate::experiment::worker::scripted_worker(out)?),
        Command::Init => definition::init(".".as_ref())?,
        Command::Validate { selection, json } => definition::validate(
            selection.project,
            &Selected::resolve(selection.environment)?,
            json,
        )?,
        Command::Preflight {
            provider,
            environment,
        } => definition::launch(&Selected::resolve(environment)?, provider)?.preflight(cancel)?,
        Command::Plan(plan) => plan.preview()?,
        Command::Run(run) => return run.submit(version, out, cancel),
        Command::Experiment(comparison) => return comparison.execute(out, cancel),
        Command::Daemon { action } => match action {
            Daemon::Start => service::admin(Request::Start)?,
            Daemon::Stop => service::admin(Request::Stop)?,
            Daemon::Status => service::admin(Request::Hello)?,
            Daemon::Serve => return Ok(service::serve(&version.render(), cancel)?),
        },
        Command::History {
            id: Some(id),
            view: Some(history::View::Evidence),
            number: None,
            before: None,
            sha256: Some(pin),
            json: true,
        } if id.starts_with("proposal-") => history::result(&id, &pin)?,
        Command::History { json: true, .. } => return Err(Error::HistoryUsage),
        Command::History {
            id,
            view,
            number,
            before,
            sha256,
            json: false,
        } => {
            use history::View::*;
            let draft = id.as_deref().is_some_and(|id| id.starts_with("draft-"));

            if (draft && !matches!(view, None | Some(Request)))
                || (number.is_some()
                    && (matches!(
                        view,
                        Some(Sources | Review | Raw | Evidence | Qualification | Attachments)
                    ) || (!draft && view == Some(Request))))
                || (view == Some(Perspectives) && number.is_none())
                || (sha256.is_some() && !matches!(view, Some(Evidence | Attachments)))
            {
                return Err(Error::HistoryUsage);
            }

            let text = history::inspect(
                id.as_deref(),
                before.as_deref(),
                view,
                number,
                sha256.as_deref(),
            )?;

            if text.is_empty() {
                return Ok(());
            }

            text
        }
        Command::Account { request, .. } => return account(request, out),
        Command::List {
            json,
            limit,
            before,
        } => service::request(
            Request::List {
                limit,
                before,
                watch: false,
            },
            json,
        )?,
        Command::Attach { run_id } => return Ok(service::attach(run_id, out, cancel, observing)?),
        Command::Pause { run_id } => {
            service::request(Request::control(run_id, Control::Pause), false)?
        }
        Command::Cancel { run_id } => {
            service::request(Request::control(run_id, Control::Cancel), false)?
        }
        Command::Status { ref out, json }
            if out
                .to_str()
                .is_some_and(|s| submission::proposal_id(s).is_ok()) =>
        {
            questions::status(&out.to_string_lossy(), json)?
        }
        Command::Status { out, json } => match service::run_id(&out) {
            Some(id) => service::request(Request::Status(id), json)?,
            None => crate::experiment::status(&out, &version.render(), json)?,
        },
        Command::Candidate { run_id } => {
            out.write_all(service::candidate(run_id)?.as_bytes())?;
            return Ok(());
        }
        Command::Resume {
            out,
            trust_local,
            candidate_sha256,
            environment,
            generation,
        } => match (service::run_id(&out), generation.grant()) {
            (Some(id), grant) => {
                let action = resumption(trust_local, candidate_sha256, environment, grant)?;
                service::request(Request::control(id, action), false)?
            }
            // A grant cannot stand in for the local trust a path requires.
            (None, grant) if grant.is_some() || candidate_sha256.is_some() => {
                return Err(crate::experiment::Error::ManagedIdRequired.into());
            }
            (None, _) => crate::experiment::resume(&out, &version.render(), cancel)?,
        },
        Command::Retry {
            run_id,
            attempt_id,
            trust_local,
        } => service::request(
            Request::control(
                run_id,
                Control::Retry {
                    trust_local,
                    attempt_id,
                },
            ),
            false,
        )?,
        Command::Verify { bundle, output } => crate::experiment::verify_as(&bundle, output.view())?,
        Command::Replay { bundle, .. } => crate::experiment::replay(&bundle, cancel)?,
    };
    writeln!(out, "{message}")?;
    Ok(())
}

fn account(request: String, out: &mut impl Write) -> Result<(), Error> {
    match service::settle_planning(&request) {
        Ok(()) => {}
        Err(crate::experiment::Error::PlanningReceiptUnconfirmed(_)) => {
            return Err(Error::AccountingUnconfirmed(request));
        }
        Err(error) => return Err(error.into()),
    }

    // A broken pipe after confirmation must not invite a second write.
    writeln!(
        out,
        "Accounting decision recorded for {request}. Missing results and usage remain unknown. Nothing was retried or authorized."
    )
    .and_then(|()| out.flush())
    .map_err(|source| Error::AccountingOutput { request, source })
}

/// Chooses the authority a managed resume carries. Only a fresh provider
/// grant needs operator settings. Local recovery uses frozen evidence and
/// must work even if the default settings are gone or unusable.
fn resumption(
    trust_local: bool,
    candidate_sha256: Option<String>,
    environment: Option<PathBuf>,
    grant: Option<Provider>,
) -> Result<Control, crate::experiment::Error> {
    let Some(provider) = grant else {
        return Ok(Control::Resume {
            trust_local,
            candidate_sha256,
        });
    };

    let selected = Selected::resolve(environment)?;
    let launch = definition::launch(&selected, provider)?;

    if trust_local {
        return Ok(Control::Research {
            trust_local,
            environment: selected
                .path()
                .ok_or(crate::experiment::Error::EnvironmentRequired)?
                .to_owned(),
            launch,
        });
    }

    Ok(Control::Generate(launch))
}

/// Reports a parse result that is not a command: help goes to `out` with
/// success, anything else to `err` as a usage error.
fn usage(error: &clap::Error, out: &mut impl Write, err: &mut impl Write) -> i32 {
    let text = error.render().to_string();
    match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            if write!(out, "{text}").is_err() {
                return EXIT_ERROR;
            }

            EXIT_OK
        }
        _ => {
            let _ = write!(err, "{}", displayed(&text));

            if matches!(
                error.kind(),
                ErrorKind::InvalidSubcommand | ErrorKind::UnknownArgument
            ) {
                let _ = writeln!(
                    err,
                    "Use the desktop for questions, environment.toml for agent settings and 'tho history' to read saved work."
                );
            }

            EXIT_USAGE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version() -> Version {
        Version {
            version: "1.2.3".into(),
            commit: "0123456789abcdef0123".into(),
            date: "2026-12-19".into(),
            rustc: "rustc 1.100.1".into(),
        }
    }

    fn call(args: &[&str]) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let argv = std::iter::once("tho").chain(args.iter().copied());
        let code = run(argv, &version(), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn version_prints_build_metadata() {
        let (code, out, err) = call(&["version"]);
        assert_eq!(code, EXIT_OK);
        assert_eq!(out, "tho 1.2.3 (0123456789ab, 2026-12-19, rustc 1.100.1)\n");
        assert!(err.is_empty());
    }

    #[test]
    fn version_omits_unknown_metadata() {
        let bare = Version {
            version: "1.2.3".into(),
            ..Version::default()
        };
        assert_eq!(bare.render(), "tho 1.2.3");
    }

    #[test]
    fn help_goes_to_stdout_and_succeeds() {
        let (code, out, err) = call(&["--help"]);
        assert_eq!(code, EXIT_OK);
        assert!(out.contains("Usage: tho "), "{out}");
        assert!(err.is_empty());
    }

    #[test]
    fn unknown_flag_is_a_usage_error() {
        let (code, out, err) = call(&["--no-such-flag"]);
        assert_eq!(code, EXIT_USAGE);
        assert!(out.is_empty());
        assert!(err.contains("--no-such-flag"), "{err}");
    }

    #[test]
    fn missing_command_is_a_usage_error() {
        let (code, out, err) = call(&[]);
        assert_eq!(code, EXIT_USAGE);
        assert!(out.is_empty());
        assert!(err.contains("Usage: tho "), "{err}");
    }

    #[test]
    fn each_accounting_id_needs_its_own_acknowledgment() {
        for kind in ["proposal", "review", "round", "prepare"] {
            let id = format!("{kind}-{}", "1234abcd".repeat(4));
            let (code, out, err) = call(&["account", &id]);
            assert_eq!(code, EXIT_USAGE);
            assert!(out.is_empty() && err.contains("--acknowledge-uncertainty"));

            let cli =
                Cli::try_parse_from(["tho", "account", &id, "--acknowledge-uncertainty"]).unwrap();
            assert!(matches!(
                cli.command,
                Command::Account { request, acknowledge_uncertainty: true } if request == id
            ));
        }
    }

    #[test]
    fn offline_commands_inspect_the_sibling_checkout_and_operator_limits() {
        let selection = [
            "--project",
            "examples/research/tho.toml",
            "--environment",
            "examples/operator.toml",
        ];
        let validate = call(&[&["validate"][..], &selection].concat());
        assert_eq!(validate.0, EXIT_OK, "{validate:?}");
        assert!(validate.1.contains("ordered, sorted"));
        assert!(validate.2.is_empty());
        let args = [&["plan", "ordered"][..], &selection].concat();
        let (code, out, err) = call(&args);
        assert_eq!(code, EXIT_OK, "{err}");

        for expected in [
            "dedup / ordered",
            "first occurrences",
            "candidate-time",
            "240 s (campaign.budget_seconds)",
            "270 s (environment.max_elapsed_seconds)",
            "unknown",
            "SHA-256",
        ] {
            assert!(out.contains(expected), "{out}");
        }

        // Select the operator file here too, so this process never depends on
        // the private home of whoever runs the tests.
        let (code, out, err) = call(&[&["plan", "unknown"][..], &selection].concat());
        assert_eq!(code, EXIT_ERROR);
        assert!(out.is_empty() && err.contains("unknown campaign") && err.contains("[campaigns]"));
        for args in [
            &["plan"][..],
            &["init", "--unknown"],
            &["validate", "--project"],
        ] {
            let (code, out, err) = call(args);
            assert_eq!(code, EXIT_USAGE);
            assert!(out.is_empty() && !err.is_empty());
        }
    }

    #[test]
    fn help_separates_planning_consent_from_experiment_consent() {
        for (command, required) in [
            ("plan", &["FILE.toml", "--json"][..]),
            (
                "run",
                &["--request", "--grant-planning", "--detach", "--out"],
            ),
            ("experiment", &["--grant-experiment", "SHA256", "--detach"]),
            ("history", &["attachments", "evidence", "--sha256"]),
        ] {
            let (code, help, err) = call(&[command, "--help"]);
            assert_eq!(code, EXIT_OK);
            assert!(err.is_empty());

            for option in required {
                assert!(help.contains(option), "{command} omits {option}");
            }
        }
    }

    #[test]
    fn run_and_replay_require_explicit_output_and_trust() {
        for (args, expected) in [
            (["run", "submission.json"], "--out"),
            (["replay", "bundle"], "--trust-local"),
        ] {
            let (code, out, err) = call(&args);
            assert_eq!(code, EXIT_USAGE);
            assert!(out.is_empty());
            assert!(err.contains(expected), "{err}");
        }
    }

    #[test]
    fn cancellation_before_spawn_keeps_diagnostics_and_returns_runtime_error() {
        let root = tempfile::tempdir().unwrap();
        let bundle = root.path().join("evidence");
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with_cancel(
            [
                "tho",
                "run",
                "examples/dedup/ordered.json",
                "--out",
                bundle.to_str().unwrap(),
            ],
            &version(),
            &mut out,
            &mut err,
            &AtomicBool::new(true),
        );
        assert_eq!(code, EXIT_ERROR);
        assert!(out.is_empty());
        assert!(String::from_utf8(err).unwrap().contains("cancelled"));
        let (code, out, err) = call(&["replay", "--trust-local", bundle.to_str().unwrap()]);
        assert_eq!(code, EXIT_ERROR);
        assert!(out.is_empty());
        assert!(
            err.contains("UNRESOLVED") && err.contains("cancelled"),
            "{err}"
        );
    }

    #[test]
    fn write_failure_is_a_runtime_error() {
        struct Broken;

        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("closed"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut err = Vec::new();
        let code = run(["tho", "version"], &version(), &mut Broken, &mut err);
        assert_eq!(code, EXIT_ERROR);
        assert!(
            String::from_utf8(err)
                .unwrap()
                .starts_with("tho: cannot write output: closed")
        );
    }
}
