//! Route question files before campaign lookup. Only explicit grants can
//! cross the owner boundary. A question never needs an output directory.

use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use super::research::{Operation, Request};
use super::{Error, Generation, Selection, Version, parse_digest};
use crate::experiment::{
    definition::{self, Selected, Source},
    questions, service,
    session::history,
};

#[derive(Debug, clap::Args)]
pub(super) struct Plan {
    #[arg(value_name = "CAMPAIGN_OR_QUESTION")]
    campaign: String,
    #[command(flatten)]
    selection: Selection,
    /// Print a JSON preview. Save each question's fresh request ID (research JSON v1).
    #[arg(long)]
    json: bool,
}

impl Plan {
    pub(super) fn research(&self) -> Option<Request> {
        (self.json && question_file(Path::new(&self.campaign)))
            .then(|| Request::new(Operation::Plan, None))
    }

    pub(super) fn preview(self) -> Result<String, Error> {
        let path = Path::new(&self.campaign);

        if question_file(path) {
            if self.selection.project.is_some() || self.selection.environment.is_some() {
                return Err(Error::SubmissionUsage(
                    "questions use the private home. Omit --project and --environment",
                ));
            }

            return Ok(questions::plan(path, self.json)?);
        }

        Ok(definition::preview(
            self.selection.project,
            &Selected::resolve(self.selection.environment)?,
            &self.campaign,
            self.json,
        )?)
    }
}

#[derive(Debug, clap::Args)]
pub(super) struct Run {
    #[arg(value_name = "CAMPAIGN_OR_FILE")]
    submission: PathBuf,
    /// Exact question ID from tho plan FILE.toml.
    #[arg(long, requires = "grant_planning", value_name = "ID", value_parser = proposal_id)]
    request: Option<String>,
    /// Authorize only the reviewed planning calls, never an experiment.
    #[arg(long, requires_all = ["request", "detach"],
        conflicts_with_all = ["project", "environment", "allow_provider", "allow_codex", "approve_plan", "out"])]
    grant_planning: bool,
    #[command(flatten)]
    selection: Selection,
    #[command(flatten)]
    generation: Generation,
    /// Approve all local probes of a bounded investigation by its reviewed plan ID.
    #[arg(long, conflicts_with = "allow_codex", value_name = "ID", value_parser=parse_digest)]
    approve_plan: Option<String>,
    /// New evidence directory. Required for campaigns and JSON.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Submit once and print the accepted run ID without watching.
    #[arg(long)]
    detach: bool,
    /// Wait for the result (the default). Interrupting requests cancellation.
    #[arg(long, conflicts_with_all = ["detach","json"])]
    foreground: bool,
    /// Print the detached acceptance receipt as JSON.
    #[arg(long, requires = "detach")]
    json: bool,
}

impl Run {
    pub(super) fn research(&self) -> Option<Request> {
        (self.json && (question_file(&self.submission) || self.request.is_some()))
            .then(|| Request::new(Operation::Submit, self.request.as_deref()))
    }

    pub(super) fn submit(
        self,
        version: &Version,
        out: &mut impl Write,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        if question_file(&self.submission) {
            let Some(id) = self.request.filter(|_| self.grant_planning && self.detach) else {
                return Err(Error::SubmissionUsage(
                    "use tho run FILE.toml --request ID --grant-planning --detach [--json] without campaign options or --out",
                ));
            };
            let message = questions::submit(&self.submission, &id, self.json, cancel)?;
            return receipt(out, id, &message);
        }

        if self.grant_planning || self.request.is_some() {
            return Err(Error::SubmissionUsage(
                "--request and --grant-planning require a question FILE.toml",
            ));
        }

        let destination = self.out.ok_or(Error::SubmissionUsage(
            "campaigns and JSON submissions require --out",
        ))?;
        let source = Source::select(
            self.submission,
            self.selection.project,
            self.selection.environment,
            self.generation.grant(),
            self.approve_plan,
        )?;

        if self.detach {
            return Ok(service::detach(source, destination, self.json, out)?);
        }

        let result =
            crate::experiment::run_source(source, &destination, &version.render(), cancel)?;
        writeln!(out, "{result}")?;
        Ok(())
    }
}

#[derive(Debug, clap::Args)]
pub(super) struct Experiment {
    #[arg(value_name = "REQUEST_ID", value_parser = proposal_id)]
    request: String,
    /// Explicit consent to one comparison with the reviewed terms digest.
    #[arg(long, value_name = "SHA256", value_parser = parse_digest, requires = "detach")]
    grant_experiment: Option<String>,
    /// Return after durable acceptance without watching.
    #[arg(long, requires = "grant_experiment")]
    detach: bool,
    /// Print the private disclosure or receipt as research JSON v1.
    #[arg(long)]
    json: bool,
}

impl Experiment {
    pub(super) fn research(&self) -> Option<Request> {
        self.json
            .then(|| Request::new(Operation::Experiment, Some(&self.request)))
    }

    pub(super) fn execute(self, out: &mut impl Write, cancel: &AtomicBool) -> Result<(), Error> {
        let message = questions::experiment(
            &self.request,
            self.grant_experiment.as_deref(),
            self.json,
            cancel,
        )?;

        if self.grant_experiment.is_some() {
            return receipt(out, self.request, &message);
        }

        writeln!(out, "{message}")?;
        Ok(())
    }
}

pub(super) fn proposal_id(text: &str) -> Result<String, &'static str> {
    history::id(text)
        .ok()
        .filter(|id| id.starts_with("proposal-"))
        .ok_or("expected a complete proposal- ID from tho plan FILE.toml")
}

// Reserve this suffix before any project discovery. Extensionless paths
// retain Source::select's existing campaign/JSON ambiguity rules.
pub(super) fn question_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
}

fn receipt(out: &mut impl Write, request: String, message: &str) -> Result<(), Error> {
    writeln!(out, "{message}")
        .and_then(|()| out.flush())
        .map_err(|source| Error::ReceiptOutput { request, source })
}
