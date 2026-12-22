//! Authoring files are read only for inspection and new submissions.
//! A service request carries the client's selection, never the client's cwd.

mod pinned;
mod starter;
pub(crate) use starter::init;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf, absolute};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::bundle::{Checks, FILE_LIMIT, Material, Submission, digest, parent, read};
use super::plan::{Effective, Plan, Sources, valid_name};
use super::process::{BUDGET, LIMIT, search_path};
use super::worker::{self, Assignment, EVENT_LIMIT, Launch, Operator, Provider, Runtime};
use super::{Error, Experiment, Step, investigation};

const DEFINITION_LIMIT: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    version: u32,
    name: String,
    source: PathBuf,
    campaigns: BTreeMap<String, PathBuf>,
    evaluators: BTreeMap<String, PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Campaign {
    version: u32,
    claim: Option<String>,
    candidate: Option<String>,
    assignment: Option<Task>,
    investigation: Option<investigation::Definition>,
    evaluator: String,
    budget_seconds: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    question: String,
    requirements: Option<String>,
    revision: String,
    output: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evaluator {
    version: u32,
    contract: PathBuf,
}

#[derive(Deserialize)]
struct Environment {
    version: u32,
    max_elapsed_seconds: Option<u64>,
    worker: Option<String>,
    #[serde(flatten, deserialize_with = "provider_table")]
    provider: Option<Operator>,
}

// Flattening Option<Operator> directly would treat a malformed provider
// table as absent, which could silently admit a scripted worker instead.
fn provider_table<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Operator>, D::Error> {
    use serde::de::Error as _;
    let fields = toml::Table::deserialize(de)?;
    let Some(key) = fields.keys().next() else {
        return Ok(None);
    };

    if fields.len() != 1 {
        return Err(D::Error::custom("expected at most one provider table"));
    }

    let label = if valid_name(key) {
        key.as_str()
    } else {
        "provider"
    }
    .to_owned();
    toml::Value::Table(fields)
        .try_into()
        .map(Some)
        .map_err(|_| D::Error::custom(format!("unknown field or invalid settings for {label}")))
}

impl Environment {
    fn read(file: &Path) -> Result<(Self, String), Error> {
        let (env, hash) = definition::<Self>(file)?;
        version(file, env.version)?;

        if env
            .max_elapsed_seconds
            .is_some_and(|s| !(1..=BUDGET.as_secs()).contains(&s))
        {
            return Err(invalid(
                file,
                "max_elapsed_seconds",
                format!("use 1–{} seconds", BUDGET.as_secs()),
            ));
        }

        Ok((env, hash))
    }

    fn runtime(&self, file: &Path) -> Result<Option<Runtime>, Error> {
        let mismatch = || {
            invalid(
                file,
                "worker",
                "select one worker and its matching settings table",
            )
        };
        match (self.worker.as_deref(), &self.provider) {
            (None, None) => Ok(None),
            (Some("scripted-ordered"), None) => Ok(Some(Runtime::ScriptedOrdered {})),
            (Some("scripted-sorted"), None) => Ok(Some(Runtime::ScriptedSorted {})),
            (Some(name), Some(config)) => {
                let runtime = config
                    .runtime()
                    .map_err(|reason| invalid(file, "worker", reason))?;

                if runtime.name() != name {
                    return Err(mismatch());
                }

                Ok(Some(runtime))
            }
            _ => Err(mismatch()),
        }
    }
}

// Only explicit preflight or generation requests capture the caller's CLI
// location and login directory. Neither belongs in a plan or journal.
pub(crate) fn launch(file: &Path, grant: Provider) -> Result<Box<Launch>, Error> {
    let (env, _) = Environment::read(file)?;
    let selected = env.runtime(file)?;
    let mismatch = || {
        invalid(
            file,
            "worker",
            format!(
                "{} requires a matching {} environment",
                grant.info().grant,
                grant.info().label
            ),
        )
    };

    if selected
        .as_ref()
        .and_then(Runtime::live)
        .is_none_or(|live| live.provider != grant)
    {
        return Err(mismatch());
    }

    let config = env.provider.ok_or_else(mismatch)?;
    Ok(Box::new(Launch::new(
        grant,
        config,
        env.max_elapsed_seconds,
    )?))
}

fn invalid(path: &Path, field: &str, reason: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("{}: {field}: {reason}", path.display()))
}

fn definition<T: DeserializeOwned>(path: &Path) -> Result<(T, String), Error> {
    let bytes = read(path, DEFINITION_LIMIT).map_err(|e| {
        Error::Invalid(format!("{e}. Supply a regular TOML file of at most 64 KiB"))
    })?;
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid(path, "TOML", "use UTF-8"))?;
    let value = toml::from_str(text).map_err(|mut e| {
        // Don't echo the whole source line (including private comments) in
        // diagnostics. Keep the location and the parser's field names.
        let line = e
            .span()
            // The parser reports errors about the whole document, such as a
            // missing field, at 0..0. A line there would name an unrelated key.
            .filter(|span| !(span.is_empty() && span.start == 0))
            .map(|span| {
                let n = bytes
                    .iter()
                    .take(span.start)
                    .filter(|&&b| b == b'\n')
                    .count()
                    + 1;
                let key = text
                    .lines()
                    .nth(n - 1)
                    .and_then(|line| line.split_once('='))
                    .map(|(key, _)| key.trim())
                    .filter(|key| valid_name(key));
                match key {
                    Some(key) => format!(" at line {n} ({key})"),
                    None => format!(" at line {n}"),
                }
            })
            .unwrap_or_default();
        e.set_input(None);
        invalid(
            path,
            &format!("fix the v1 TOML definition{line}"),
            e.to_string().trim(),
        )
    })?;
    Ok((value, digest(&bytes)))
}

fn version(path: &Path, number: u32) -> Result<(), Error> {
    if number != 1 {
        return Err(invalid(path, "version", "use version = 1"));
    }

    Ok(())
}

fn reference(owner: &Path, field: &str, path: &Path) -> Result<PathBuf, Error> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err(invalid(owner, field, "use a nonempty relative path"));
    }

    Ok(parent(owner).join(path))
}

fn discover() -> Result<Option<PathBuf>, Error> {
    for dir in std::env::current_dir()?.ancestors() {
        let file = dir.join("tho.toml");
        match file.symlink_metadata() {
            Ok(_) => return Ok(Some(file)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(invalid(&file, "cannot inspect project", e)),
        }
    }

    Ok(None)
}

fn project_path(project: Option<PathBuf>) -> Result<PathBuf, Error> {
    match project {
        Some(path) => Ok(absolute(path)?),
        None => discover()?.ok_or_else(|| {
            Error::Invalid("no tho.toml found. Use tho init or select --project FILE".into())
        }),
    }
}

// Keep the original JSON path on the wire. A named request cannot be
// mistaken for an old submission by an owner which only understands paths.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Source {
    File(PathBuf),
    Named {
        project: PathBuf,
        campaign: String,
        environment: Option<PathBuf>,
        launch: Option<Box<Launch>>,
        approve_plan: Option<String>,
    },
}

impl Source {
    pub(crate) fn select(
        argument: PathBuf,
        project: Option<PathBuf>,
        environment: Option<PathBuf>,
        grant: Option<Provider>,
        approve_plan: Option<String>,
    ) -> Result<Self, Error> {
        let name = argument.to_str().filter(|s| valid_name(s));
        let options = project.is_some() || environment.is_some() || approve_plan.is_some();

        let file = || {
            if options {
                return Err(Error::CampaignOptionsOnFile);
            }

            Ok(Self::File(absolute(&argument)?))
        };
        let Some(campaign) = name else {
            return file();
        };
        // An extensionless file can be an existing JSON submission. Never
        // silently execute a different input when both interpretations work.
        let project = match project {
            None if possible_file(&argument)? => {
                let Some(path) = discover()? else {
                    return file();
                };

                if !registers(&path, campaign)? {
                    return file();
                }

                // Operator limits apply only to campaigns, so the file
                // reading would be a usage error rather than an alternative.
                if environment.is_none() {
                    return Err(Error::AmbiguousSubmission {
                        campaign: campaign.to_owned(),
                        project: path,
                    });
                }

                path
            }
            project => project_path(project)?,
        };
        Ok(Self::Named {
            project,
            campaign: campaign.to_owned(),
            approve_plan,
            launch: grant
                .map(|provider| {
                    let file = environment.as_deref().ok_or_else(|| {
                        Error::Invalid("generation requires --environment".into())
                    })?;
                    launch(file, provider)
                })
                .transpose()?,
            environment: environment.map(absolute).transpose()?,
        })
    }

    pub(super) fn launch(&self) -> Option<&Launch> {
        match self {
            Self::Named { launch, .. } => launch.as_deref(),
            Self::File(_) => None,
        }
    }

    pub(super) fn is_absolute(&self) -> bool {
        match self {
            Self::File(path) => path.is_absolute(),
            Self::Named {
                project,
                environment,
                ..
            } => project.is_absolute() && environment.as_ref().is_none_or(|p| p.is_absolute()),
        }
    }

    pub(super) fn resolve(&self, path: &OsStr) -> Result<(Material, Option<Plan>), Error> {
        match self {
            Self::File(path) => Ok((Material::Ready(Experiment::load(path, false)?), None)),
            Self::Named {
                project,
                campaign,
                environment,
                launch,
                approve_plan,
            } => {
                let (experiment, plan) =
                    ProjectFiles::open(project, environment.as_deref())?.resolve(campaign, path)?;
                check_approval(&plan, approve_plan.as_deref())?;

                if approve_plan.is_some() && launch.is_some() && plan.effective.research().is_none()
                {
                    return Err(Error::ResearchApproval);
                }

                worker::authorize(Some(&plan), launch.as_deref())?;
                Ok((experiment, Some(plan)))
            }
        }
    }
}

fn check_approval(plan: &Plan, approved: Option<&str>) -> Result<(), Error> {
    match (&plan.effective.investigation, approved) {
        (None, None) => Ok(()),
        (None, Some(_)) => Err(Error::UnexpectedPlanApproval),
        (Some(_), Some(id)) if id == plan.plan_id => Ok(()),
        (Some(_), _) => Err(Error::PlanApproval),
    }
}

// A project that cannot be read cannot rule out the campaign reading. Fail
// closed, but name both ways to make the choice explicit.
fn registers(project: &Path, campaign: &str) -> Result<bool, Error> {
    let (definition, _) = definition::<Project>(project).map_err(|e| {
        Error::Invalid(format!(
            "cannot tell whether {campaign} is a file or a campaign ({e}). Use ./{campaign} for the file, or fix the project or select --project FILE for the campaign"
        ))
    })?;
    Ok(definition.campaigns.contains_key(campaign))
}

fn possible_file(argument: &Path) -> Result<bool, Error> {
    match argument.symlink_metadata() {
        Ok(meta) => Ok(!meta.is_dir()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(invalid(
            argument,
            "cannot distinguish file from campaign. Use --project FILE or a literal path",
            e,
        )),
    }
}

struct ProjectFiles<'a> {
    path: &'a Path,
    project: Project,
    project_sha256: String,
    source: PathBuf,
    environment_sha256: Option<String>,
    max_elapsed_seconds: Option<u64>,
    worker: Option<Runtime>,
}

impl<'a> ProjectFiles<'a> {
    fn open(path: &'a Path, environment: Option<&Path>) -> Result<Self, Error> {
        let (project, project_sha256) = definition::<Project>(path)?;
        version(path, project.version)?;
        let names = "use 1–64 lowercase letters, digits, '_' or '-', starting with a letter";

        if !valid_name(&project.name) {
            return Err(invalid(path, "name", names));
        }

        for (field, entries) in [
            ("campaigns", &project.campaigns),
            ("evaluators", &project.evaluators),
        ] {
            if entries.is_empty() {
                return Err(invalid(path, field, "register at least one definition"));
            }

            for (name, file) in entries {
                let key = format!("{field}.{name}");

                if !valid_name(name) {
                    return Err(invalid(path, &key, names));
                }

                reference(path, &key, file)?;
            }
        }

        let source = reference(path, "source", &project.source)?;

        if !source.is_dir() {
            return Err(invalid(
                path,
                "source",
                format!("select an existing source directory ({})", source.display()),
            ));
        }

        let (environment_sha256, max_elapsed_seconds, worker) = if let Some(file) = environment {
            let (env, hash) = Environment::read(file)?;
            (Some(hash), env.max_elapsed_seconds, env.runtime(file)?)
        } else {
            (None, None, None)
        };
        Ok(Self {
            path,
            project,
            project_sha256,
            source,
            environment_sha256,
            max_elapsed_seconds,
            worker,
        })
    }

    fn registered<T: DeserializeOwned>(
        &self,
        table: &str,
        name: &str,
        file: &Path,
    ) -> Result<(PathBuf, T, String), Error> {
        let file = parent(self.path).join(file);
        let (definition, hash) =
            definition(&file).map_err(|e| invalid(self.path, &format!("{table}.{name}"), e))?;
        Ok((file, definition, hash))
    }

    fn checks(
        &self,
        name: &str,
        file: &Path,
        revision: Option<&str>,
        search: &OsStr,
    ) -> Result<(Checks, String), Error> {
        let (file, evaluator, hash) = self.registered::<Evaluator>("evaluators", name, file)?;
        version(&file, evaluator.version)?;
        let contract = reference(&file, "contract", &evaluator.contract)?;
        let checks = Checks::load(|role, name| {
            if role == "baseline"
                && let Some(revision) = revision
            {
                return pinned::baseline(&self.source, revision, name, search);
            }

            let path = if role == "contract.json" {
                contract.clone()
            } else {
                parent(&contract).join(name)
            };
            read(&path, FILE_LIMIT).map_err(|e| invalid(&contract, role, e))
        })
        .map_err(|e| {
            invalid(
                &file,
                "contract",
                format!("check {} and its v1 inputs. {e}", contract.display()),
            )
        })?;
        Ok((checks, hash))
    }

    fn resolve(&self, name: &str, search: &OsStr) -> Result<(Material, Plan), Error> {
        let campaign = self.project.campaigns.get(name).ok_or_else(|| {
            invalid(
                self.path,
                "campaigns",
                format!(
                    "unknown campaign {name:?}. Choose a registered name or add it to [campaigns]"
                ),
            )
        })?;
        let (file, campaign, campaign_sha256) =
            self.registered::<Campaign>("campaigns", name, campaign)?;
        version(&file, campaign.version)?;

        if campaign.investigation.is_some() && campaign.assignment.is_some() {
            return Err(invalid(
                &file,
                "investigation",
                "requires a supplied candidate and claim",
            ));
        }

        let (submission, assignment) = match (
            campaign.candidate,
            campaign.claim,
            campaign.assignment,
        ) {
            (Some(candidate), Some(claim), None) => {
                if claim.trim().is_empty() {
                    return Err(invalid(&file, "claim", "supply a nonempty claim"));
                }

                (Some(Submission { candidate, claim }), None)
            }
            (None, None, Some(task)) => {
                let runtime = self.worker.as_ref().ok_or_else(|| {
                    invalid(
                        &file,
                        "assignment",
                        "enable a scripted worker or a CLI provider explicitly with --environment FILE",
                    )
                })?;
                let assignment = Assignment {
                    question: task.question,
                    requirements: task.requirements,
                    revision: task.revision,
                    output: task.output,
                    runtime: runtime.clone(),
                    max_attempts: runtime.attempts(),
                    max_source_bytes: LIMIT,
                    max_candidate_bytes: FILE_LIMIT,
                    max_event_bytes: EVENT_LIMIT,
                };

                if !assignment.valid() {
                    return Err(invalid(
                        &file,
                        "assignment",
                        "supply a question of 1–4096 bytes, full lowercase Git commit ID and output = \"candidate.go\". Optional requirements need a CLI worker and 1–4096 visible UTF-8 bytes",
                    ));
                }

                (None, Some(assignment))
            }
            _ => {
                return Err(invalid(
                    &file,
                    "campaign",
                    "choose either candidate and claim together or an assignment",
                ));
            }
        };
        let evaluator = self
            .project
            .evaluators
            .get(&campaign.evaluator)
            .ok_or_else(|| {
                invalid(
                    &file,
                    "evaluator",
                    format!(
                        "register {:?} in [evaluators] of {}",
                        campaign.evaluator,
                        self.path.display()
                    ),
                )
            })?;
        let revision = assignment.as_ref().map(|a| a.revision.as_str());
        let (checks, evaluator_sha256) =
            self.checks(&campaign.evaluator, evaluator, revision, search)?;

        let investigation = campaign
            .investigation
            .map(|spec| spec.resolve(self.worker.as_ref(), &checks.spec))
            .transpose()
            .map_err(|e| invalid(&file, "investigation", e))?;

        if assignment
            .as_ref()
            .is_some_and(|a| a.runtime.live().is_some())
            && std::str::from_utf8(&checks.baseline).is_err()
        {
            return Err(invalid(
                &file,
                "assignment",
                "a CLI worker requires a UTF-8 baseline",
            ));
        }

        let sources = Sources {
            project_sha256: self.project_sha256.clone(),
            campaign_sha256,
            evaluator_sha256,
            environment_sha256: self.environment_sha256.clone(),
            environment_max_elapsed_seconds: self.max_elapsed_seconds,
            campaign_budget_seconds: campaign.budget_seconds,
        };

        if !(1..=sources.ceiling()).contains(&sources.budget()) {
            return Err(invalid(
                &file,
                "budget_seconds",
                format!("request 1–{} seconds or omit the field", sources.ceiling()),
            ));
        }

        let effective = Effective {
            version: 1,
            project: self.project.name.clone(),
            campaign: name.to_owned(),
            evaluator: campaign.evaluator,
            submission,
            assignment,
            steps: investigation::steps(investigation.as_ref()),
            investigation,
            max_elapsed_seconds: sources.ceiling(),
            budget_seconds: sources.budget(),
            output_bytes_per_stream: LIMIT,
        };
        let material = if let Some(submission) = &effective.submission {
            Material::Ready(
                checks
                    .with_submission(serde_json::to_vec(submission)?, |name| {
                        read(&self.source.join(name), FILE_LIMIT)
                    })
                    .map_err(|e| {
                        invalid(
                            &file,
                            "candidate",
                            format!("select a single file under source. {e}"),
                        )
                    })?,
            )
        } else {
            Material::Awaiting(checks)
        };
        let plan = Plan::new(effective, sources, &material.digests())?;
        Ok((material, plan))
    }
}

pub(crate) fn validate(
    project: Option<PathBuf>,
    environment: Option<PathBuf>,
) -> Result<String, Error> {
    let path = project_path(project)?;
    let files = ProjectFiles::open(&path, environment.as_deref())?;
    let mut selected = BTreeSet::new();

    for name in files.project.campaigns.keys() {
        let (_, plan) = files.resolve(name, &search_path())?;
        selected.insert(plan.effective.evaluator);
    }

    for (name, file) in &files.project.evaluators {
        if !selected.contains(name) {
            files.checks(name, file, None, &search_path())?;
        }
    }

    Ok(format!(
        "Valid project {} — campaigns: {}",
        files.project.name,
        files
            .project
            .campaigns
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

pub(crate) fn preview(
    project: Option<PathBuf>,
    environment: Option<PathBuf>,
    name: &str,
    json: bool,
) -> Result<String, Error> {
    let path = project_path(project)?;
    let files = ProjectFiles::open(&path, environment.as_deref())?;
    let (material, plan) = files.resolve(name, &search_path())?;
    let effective = &plan.effective;
    let contract = material.contract();
    let cases: Vec<_> = contract
        .cases
        .iter()
        .map(|case| case.name.as_str())
        .collect();
    let hashes = material.digests();
    let inquiry = effective.investigation.as_ref();

    let ceiling = if plan.sources.environment_max_elapsed_seconds.is_some() {
        "environment.max_elapsed_seconds"
    } else {
        "built-in ceiling"
    };
    let budget = if plan.sources.campaign_budget_seconds.is_some() {
        "campaign.budget_seconds"
    } else {
        "effective ceiling"
    };

    if json {
        // Serialize the typed plan directly. Converting it to a JSON value
        // first would reorder the fields used to independently check its ID.
        #[derive(Serialize)]
        struct Preview<'a> {
            #[serde(flatten)]
            plan: &'a Plan,
            input_sha256: BTreeMap<String, String>,
            cases: Vec<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            probes: Option<&'a [super::evaluate::Case]>,
            workload: &'a serde_json::Value,
            limit_sources: serde_json::Value,
            timing: &'static str,
            execution: serde_json::Value,
            runtime: serde_json::Value,
            #[serde(skip_serializing_if = "Option::is_none")]
            authorization: Option<serde_json::Value>,
            #[serde(skip_serializing_if = "Option::is_none")]
            candidate: Option<&'static str>,
        }
        return Ok(serde_json::to_string_pretty(&Preview {
            plan: &plan,
            input_sha256: hashes,
            cases,
            probes: inquiry.map(|_| contract.cases.as_slice()),
            workload: &contract.workload,
            limit_sources: serde_json::json!({
                "max_elapsed_seconds": ceiling, "budget_seconds": budget,
                "output_bytes_per_stream": "built-in per step"
            }),
            timing: if inquiry.is_some() { "never" } else { "only after both correctness checks pass" },
            execution: serde_json::json!({ "trust": "local", "sandbox": false, "memory_limit": false, "network_isolation": false }),
            runtime: serde_json::json!({ "run_id": null, "deadline_unix_ms": null, "tool_version": null, "result": null }),
            authorization: effective.assignment.as_ref().and_then(|a| a.runtime.live()).map(|live| serde_json::json!({
                "generation": format!("requires {} and an {}", live.provider.info().grant, live.provider.info().login),
                "sends": ["question", "public Go requirements", "pinned baseline", "response schema"],
                "controls": live.provider.info().controls,
                "deadline": "starts at acceptance and includes generation, review and evaluation",
                "evaluation": "requires review and resume --trust-local --candidate-sha256 SHA",
                "login_checked": false, "observed_model": null,
                "provider_retries": "internal transport retries possible"
            })).or_else(|| inquiry.and_then(|s| s.research.as_ref())
                .map(|r| r.authorization(&plan.plan_id)))
            .or_else(|| inquiry.map(|_| serde_json::json!({
                "evaluation": format!("--approve-plan {}", plan.plan_id),
                "max_experiments": 2,
                "follow_up": "optional, only if verified evidence leaves distinguishable hypotheses"
            }))),
            candidate: effective.assignment.as_ref().map(|_| "pending"),
        })?);
    }

    let steps = if inquiry.is_some_and(investigation::Spec::challenges) {
        "version -> incident pair -> on mismatch propose and test -> challenge a sole survivor and test -> if contradicted reopen and test once".into()
    } else if inquiry.is_some_and(|s| s.research.is_some()) {
        "version -> baseline -> candidate -> on mismatch, one research turn -> optional follow-up baseline and candidate".into()
    } else if inquiry.is_some() {
        "version -> baseline -> candidate -> optional follow-up baseline and candidate".into()
    } else {
        effective
            .steps
            .iter()
            .copied()
            .map(Step::name)
            .collect::<Vec<_>>()
            .join(" -> ")
    };

    let mut lines = vec![
        format!(
            "Preview      {} / {}",
            effective.project, effective.campaign
        ),
        format!("Plan ID      {}", plan.plan_id),
    ];

    if let Some(task) = &effective.assignment {
        lines.push(format!("Question     {:?}", task.question));

        if let Some(requirements) = &task.requirements {
            lines.push(format!("Requirements {requirements:?}"));
        }

        lines.extend([
            format!("Source       {} at {}", contract.baseline, task.revision),
            match task.runtime.live() {
                Some(live) => format!("Worker       {} {} (operator declared), model {}, {}, one attempt\nSends        question, public Go requirements, pinned baseline and response schema\nGeneration   requires {} and an {} (unchecked), internal transport retries possible\nEvaluation   review frozen source, then resume --trust-local --candidate-sha256 SHA\nDeadline     includes generation, review and evaluation",
                    live.provider.info().name, live.cli_version, live.model, live.provider.info().controls, live.provider.info().grant, live.provider.info().login),
                None => format!("Worker       {} (scripted fixture, at most {} attempts)", task.runtime.name(), task.max_attempts),
            },
            format!(
                "Worker limits  {} source bytes, {} terminal event bytes",
                task.max_source_bytes, task.max_event_bytes
            ),
            format!(
                "Candidate    pending, only {} (up to {} bytes)",
                task.output, task.max_candidate_bytes
            ),
        ]);
    } else if let Some(proposal) = &effective.submission {
        lines.push(format!("Claim        {:?}", proposal.claim));
        lines.push(format!("Candidate    {:?}", proposal.candidate));
    }

    if let Some(spec) = inquiry {
        lines.extend(spec.preview(contract, &plan.plan_id));
    }

    lines.extend([
        format!("Evaluator    {} (contract v1)", effective.evaluator),
        format!("Steps        {steps}"),
        format!("Cases        {cases:?}"),
        if inquiry.is_some() {
            "Timing       disabled".into()
        } else {
            format!(
                "Workload     {} (only after both correctness checks pass)",
                contract.workload
            )
        },
        format!(
            "Budget       {} s ({budget}), ceiling {} s ({ceiling})",
            effective.budget_seconds, effective.max_elapsed_seconds
        ),
        format!("Output       {LIMIT} bytes per stream per step (built-in)"),
        "Runtime      run ID, deadline, tool version and result unknown until execution".into(),
        "Execution    trusted local code, no sandbox or memory limit".into(),
        "Inputs (SHA-256)".into(),
    ]);

    for (role, hash) in hashes {
        lines.push(format!("  {role:16} {hash}"));
    }

    Ok(lines.join("\n"))
}
