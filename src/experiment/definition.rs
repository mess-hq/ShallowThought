//! Authoring files are read only for inspection and new submissions.
//! A service request carries the client's selection, never the client's cwd.

mod starter;
pub(crate) use starter::init;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf, absolute};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::bundle::{Checks, FILE_LIMIT, Submission, digest, parent, read};
use super::plan::{Effective, Plan, Sources, valid_name};
use super::process::{BUDGET, LIMIT};
use super::{Error, Experiment, Step};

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
    claim: String,
    candidate: String,
    evaluator: String,
    budget_seconds: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evaluator {
    version: u32,
    contract: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Environment {
    version: u32,
    max_elapsed_seconds: Option<u64>,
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
    },
}

impl Source {
    pub(crate) fn select(
        argument: PathBuf,
        project: Option<PathBuf>,
        environment: Option<PathBuf>,
    ) -> Result<Self, Error> {
        let name = argument.to_str().filter(|s| valid_name(s));
        let options = project.is_some() || environment.is_some();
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
            environment: environment.map(absolute).transpose()?,
        })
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

    pub(super) fn resolve(&self) -> Result<(Experiment, Option<Plan>), Error> {
        match self {
            Self::File(path) => Ok((Experiment::load(path, false)?, None)),
            Self::Named {
                project,
                campaign,
                environment,
            } => {
                let (experiment, plan) =
                    ProjectFiles::open(project, environment.as_deref())?.resolve(campaign)?;
                Ok((experiment, Some(plan)))
            }
        }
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
        let (environment_sha256, max_elapsed_seconds) = if let Some(file) = environment {
            let (env, hash) = definition::<Environment>(file)?;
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
            (Some(hash), env.max_elapsed_seconds)
        } else {
            (None, None)
        };
        Ok(Self {
            path,
            project,
            project_sha256,
            source,
            environment_sha256,
            max_elapsed_seconds,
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

    fn checks(&self, name: &str, file: &Path) -> Result<(Checks, String), Error> {
        let (file, evaluator, hash) = self.registered::<Evaluator>("evaluators", name, file)?;
        version(&file, evaluator.version)?;
        let contract = reference(&file, "contract", &evaluator.contract)?;
        let checks = Checks::load(|role, name| {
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

    fn resolve(&self, name: &str) -> Result<(Experiment, Plan), Error> {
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
        if campaign.claim.trim().is_empty() {
            return Err(invalid(&file, "claim", "supply a nonempty claim"));
        }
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
        let (checks, evaluator_sha256) = self.checks(&campaign.evaluator, evaluator)?;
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
            submission: Submission {
                candidate: campaign.candidate,
                claim: campaign.claim,
            },
            steps: Step::ORDER,
            max_elapsed_seconds: sources.ceiling(),
            budget_seconds: sources.budget(),
            output_bytes_per_stream: LIMIT,
        };
        let submission = serde_json::to_vec(&effective.submission)?;
        let experiment = checks
            .with_submission(submission, |name| read(&self.source.join(name), FILE_LIMIT))
            .map_err(|e| {
                invalid(
                    &file,
                    "candidate",
                    format!("select a single file under source. {e}"),
                )
            })?;
        let plan = Plan::new(effective, sources, &experiment.inputs.digests())?;
        Ok((experiment, plan))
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
        let (_, plan) = files.resolve(name)?;
        selected.insert(plan.effective.evaluator);
    }
    for (name, file) in &files.project.evaluators {
        if !selected.contains(name) {
            files.checks(name, file)?;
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
    let (experiment, plan) = files.resolve(name)?;
    let effective = &plan.effective;
    let cases: Vec<_> = experiment
        .contract
        .cases
        .iter()
        .map(|case| case.name.as_str())
        .collect();
    let hashes = experiment.inputs.digests();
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
            workload: &'a serde_json::Value,
            limit_sources: serde_json::Value,
            timing: &'static str,
            execution: serde_json::Value,
            runtime: serde_json::Value,
        }
        return Ok(serde_json::to_string_pretty(&Preview {
            plan: &plan,
            input_sha256: hashes,
            cases,
            workload: &experiment.contract.workload,
            limit_sources: serde_json::json!({
                "max_elapsed_seconds": ceiling, "budget_seconds": budget,
                "output_bytes_per_stream": "built-in per step"
            }),
            timing: "only after both correctness checks pass",
            execution: serde_json::json!({ "trust": "local", "sandbox": false, "memory_limit": false, "network_isolation": false }),
            runtime: serde_json::json!({ "run_id": null, "deadline_unix_ms": null, "tool_version": null, "result": null }),
        })?);
    }
    let steps = effective.steps.map(Step::name).join(" -> ");
    let mut lines = vec![
        format!(
            "Preview      {} / {}",
            effective.project, effective.campaign
        ),
        format!("Plan ID      {}", plan.plan_id),
        format!("Claim        {:?}", experiment.claim),
        format!("Candidate    {:?}", effective.submission.candidate),
        format!("Evaluator    {} (contract v1)", effective.evaluator),
        format!("Steps        {steps}"),
        format!("Cases        {cases:?}"),
        format!(
            "Workload     {} (only after both correctness checks pass)",
            experiment.contract.workload
        ),
        format!(
            "Budget       {} s ({budget}), ceiling {} s ({ceiling})",
            effective.budget_seconds, effective.max_elapsed_seconds
        ),
        format!("Output       {LIMIT} bytes per stream per step (built-in)"),
        "Runtime      run ID, deadline, tool version and result unknown until execution".into(),
        "Execution    trusted local code, no sandbox or memory limit".into(),
        "Inputs (SHA-256)".into(),
    ];
    for (role, hash) in hashes {
        lines.push(format!("  {role:16} {hash}"));
    }
    Ok(lines.join("\n"))
}
