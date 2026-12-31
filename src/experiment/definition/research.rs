//! Private execution authority. The plan names the selector and effective
//! settings. The owner also pins its resolution on the submitting PATH.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::{Environment, Error, Launch, Source, digest};
use crate::experiment::{plan::Plan, process::BUDGET, worker};

pub(in crate::experiment) enum Grant {
    Generate(Launch),
    Research(Box<ResearchGrant>),
}

impl Grant {
    pub fn submitted(source: &Source, path: &OsStr) -> Result<Option<Self>, Error> {
        let Source::Named {
            launch: Some(launch),
            environment,
            approve_plan,
            ..
        } = source
        else {
            return Ok(None);
        };

        let Some(plan_id) = approve_plan else {
            return Ok(Some(Self::Generate(*launch.clone())));
        };

        let file = environment.as_deref().ok_or(Error::EnvironmentRequired)?;
        Ok(Some(Self::Research(ResearchGrant::bind(
            file, launch, path, plan_id,
        )?)))
    }

    pub fn binding(&self) -> Option<&str> {
        match self {
            Self::Research(grant) => Some(&grant.identity),
            Self::Generate(_) => None,
        }
    }
}

#[derive(PartialEq, Eq)]
pub(in crate::experiment) struct ResearchGrant {
    file: PathBuf,
    pub approved: Launch,
    resolved: Option<Launch>,
    identity: String,
    plan_id: String,
    pub checked: bool,
}

impl ResearchGrant {
    pub fn bind(
        file: &Path,
        launch: &Launch,
        path: &OsStr,
        plan_id: &str,
    ) -> Result<Box<Self>, Error> {
        if !file.is_absolute() {
            return Err(changed());
        }

        let (env, _) = Environment::read(file)?;
        let name = env.campaign_worker().ok_or_else(changed)?;
        let profile = env.profile(name).ok_or_else(changed)?;
        let runtime = env.runtime(file)?.ok_or_else(changed)?;
        let ceiling = env.max_elapsed_seconds.unwrap_or(BUDGET.as_secs());

        if runtime.research().is_none() || !launch.matches(&runtime, ceiling) {
            return Err(changed());
        }

        // An unavailable installation can still be recorded as a launch
        // failure. It cannot be replaced by a later hit on PATH.
        let installed = env
            .installation(profile)
            .map_err(|_| changed())?
            .resolve(path);
        let resolved = installed
            .as_ref()
            .map(|(cli, _)| {
                let operator = profile.bind(cli).map_err(|_| changed())?;
                Ok::<_, Error>(launch.at(operator))
            })
            .transpose()?;
        let identity = digest(&serde_json::to_vec(&(
            name,
            launch,
            path.as_bytes(),
            &resolved,
            installed.as_ref().map(|(_, id)| id),
            launch.account()?,
        ))?);
        Ok(Box::new(Self {
            file: file.into(),
            approved: launch.clone(),
            resolved,
            identity,
            plan_id: plan_id.into(),
            checked: runtime.policy().and_then(worker::Policy::check).is_some(),
        }))
    }

    pub fn authorize(&self, plan: Option<&Plan>, binding: Option<&str>) -> Result<(), Error> {
        worker::authorize(plan, Some(&self.approved))?;

        let plan = plan.ok_or_else(changed)?;
        let policy = plan.effective.research().ok_or_else(changed)?;

        if plan.plan_id != self.plan_id
            || policy.requires_binding().then_some(self.identity.as_str()) != binding
        {
            return Err(changed());
        }

        Ok(())
    }

    pub fn current(&self, path: &OsStr) -> bool {
        Self::bind(&self.file, &self.approved, path, &self.plan_id).is_ok_and(|now| *now == *self)
    }

    pub fn program(&self) -> Option<&Launch> {
        self.resolved.as_ref()
    }
}

fn changed() -> Error {
    Error::Invalid("research requires the matching environment, executable and account".into())
}
