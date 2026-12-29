//! One host walk for the deterministic double and the opt-in guard. The
//! checker requests one attempt at a time. Only this walk holds the handle.

use super::*;
use crate::experiment::process::isolated::artifact::Origin;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Guard {
    pub plan: Plan,
    pub manifest: String,
    pub rows: Vec<Row>,
    pub bundle: Option<String>,
    pub disposal: Option<Disposal>,
    pub cleaned: bool,
}

impl Guard {
    pub fn new(plan: Plan) -> Result<Self> {
        Ok(Self {
            manifest: plan.manifest()?,
            plan,
            rows: vec![],
            bundle: None,
            disposal: None,
            cleaned: false,
        })
    }

    pub fn artifact(&self) -> Option<String> {
        let build = self.rows.first()?;

        if !build.complete() || build.steps.len() != 2 {
            return None;
        }

        Some(build.steps.last()?.product.as_ref()?.sha256.clone())
    }
}

pub(super) struct Host<'a> {
    pub dir: &'a Path,
    pub guard: Guard,
    pub checkpoint: &'a mut (dyn FnMut(Fact) -> Result<()> + Send),
    pub save: &'a mut (dyn FnMut(&Guard) -> Result<()> + Send),
    failed: bool,
    owner: Arc<()>,
    artifact: Option<Artifact>,
}

impl<'a> Host<'a> {
    pub fn new(
        dir: &'a Path,
        plan: Plan,
        checkpoint: &'a mut (dyn FnMut(Fact) -> Result<()> + Send),
        save: &'a mut (dyn FnMut(&Guard) -> Result<()> + Send),
    ) -> Result<Self> {
        Ok(Self {
            dir,
            guard: Guard::new(plan)?,
            checkpoint,
            save,
            failed: false,
            owner: Arc::new(()),
            artifact: None,
        })
    }

    pub fn run(
        &mut self,
        measure: impl FnMut(&mut Self, Option<&str>, Instant) -> Result<()>,
    ) -> Result<()> {
        let result = self.walk(measure);

        // An owner lost before a receipt cannot acknowledge disposal.
        // Preserve that distinction in the guard prefix. Never discard
        // private state if the earlier capture or reaping is uncertain.
        if result.is_err()
            && self.artifact.is_some()
            && !self.failed
            && self
                .guard
                .rows
                .iter()
                .all(|row| row.disposed() && row.captured(self.guard.plan.fixture()))
        {
            self.persist()?;
            self.guard.disposal = Some(self.release());
            self.persist()?;
        }

        result
    }

    fn walk(
        &mut self,
        mut measure: impl FnMut(&mut Self, Option<&str>, Instant) -> Result<()>,
    ) -> Result<()> {
        self.persist()?;
        let evidence = Evidence::from_frozen(&self.guard.manifest)?;
        let (bytes, _) = evidence.submit(&mut Ledger::default(), |request, input| {
            self.admit(request, input)?;
            let start = Instant::now();
            (self.checkpoint)(Fact::Dispatch(request.attempt.into()))?;
            self.guard.rows.push(Row {
                attempt: request.attempt.into(),
                input_sha256: request.input_sha256.map(str::to_owned),
                ..Row::default()
            });
            self.persist()?;
            measure(self, input, start)?;
            self.receive()
        })?;

        let raw = String::from_utf8(bytes).map_err(|_| Error::Damaged)?;
        (self.checkpoint)(Fact::Bundle(raw.clone()))?;
        self.guard.bundle = Some(raw);
        self.persist()?;
        self.dispose()
    }

    pub fn persist(&mut self) -> Result<()> {
        if self.failed {
            return Err(Error::Held);
        }

        self.failed = true;
        (self.save)(&self.guard)?;
        self.failed = false;
        Ok(())
    }

    pub fn row(&mut self) -> Result<&mut Row> {
        self.guard.rows.last_mut().ok_or(Error::Damaged)
    }

    /// Only setup and spawn errors establish that the image did not run.
    /// Once there is a child, a failed release or witness is a separate result.
    pub fn spawn<T>(&mut self, start: impl FnOnce(&mut Self) -> io::Result<T>) -> Result<T> {
        match start(self) {
            Ok(child) => Ok(child),
            Err(error) => {
                self.row()?.step()?.spawn_failed = true;
                Err(error.into())
            }
        }
    }

    pub fn started(&mut self) -> Result<()> {
        let pid = self.row()?.step()?.spawned.ok_or(Error::Damaged)?;
        (self.checkpoint)(Fact::Started(pid))?;
        self.row()?.step()?.started = true;
        self.persist()
    }

    pub fn seal(&mut self, linked: &Path) -> Result<()> {
        let pins = self.pins();
        let origin = self.origin(&pins)?;
        let mut artifact = Artifact::seal(linked, self.dir, &origin)?;
        artifact.retain_on_drop();
        ensure(
            self.row()?
                .step()?
                .product
                .as_ref()
                .is_some_and(|p| p.sha256 == artifact.sha256()),
        )?;
        self.artifact = Some(artifact);
        Ok(())
    }

    /// A disposable executable, separate from the noexec working mount.
    pub fn copy_program(&self, path: &Path) -> Result<String> {
        let artifact = self.artifact.as_ref().ok_or(Error::Lost)?;
        let wanted = self.guard.artifact().ok_or(Error::Damaged)?;
        self.check_handle(&wanted)?;
        fs::copy(artifact.path(), path)?;
        ensure(file_sha256(path)? == wanted)?;
        Ok(wanted)
    }

    pub(super) fn admit(&self, request: Request<'_>, input: Option<&str>) -> Result<()> {
        let index = self.guard.rows.len();
        let plan = &self.guard.plan;
        let controls = plan.fixture().controls();
        let expected = index
            .checked_sub(1)
            .and_then(|i| controls.get(i))
            .map(|c| c.1);
        ensure(
            index <= 2
                && self.guard.manifest == plan.manifest()?
                && Evidence::from_frozen(&self.guard.manifest)?
                    .attempts()
                    .nth(index)
                    == Some(request.attempt)
                && input == expected
                && input.map(|s| digest(s.as_bytes())).as_deref() == request.input_sha256
                && request.source_sha256 == plan.candidate.policy.fixture_sha256
                && self
                    .guard
                    .rows
                    .iter()
                    .all(|r| r.complete() && r.receipt.is_some()),
        )?;

        if index == 0 {
            ensure(request.artifact.is_none() && self.artifact.is_none())
        } else {
            let artifact = request.artifact.ok_or(Error::Lost)?;
            self.check_handle(artifact)?;

            // The ordinary checker can continue after a mismatch. This
            // observation has no authority to spend that next start.
            if plan.fixture() == Fixture::Output {
                report::verify::receipts(&self.guard, artifact)?;
            }

            Ok(())
        }
    }

    fn check_handle(&self, wanted: &str) -> Result<()> {
        let artifact = self.artifact.as_ref().ok_or(Error::Lost)?;
        ensure(
            artifact.admit(&self.origin(&self.pins())?, wanted).is_ok()
                && file_sha256(&artifact.path())? == wanted,
        )
    }

    fn pins(&self) -> Pins {
        let pins = self.guard.plan.pins();
        Pins {
            runner: pins.runner,
            policy: pins.policy,
            toolchain: pins.toolchain,
        }
    }

    fn origin<'b>(&'b self, pins: &'b Pins) -> Result<Origin<'b>> {
        Ok(Origin {
            build: &self.guard.rows.first().ok_or(Error::Damaged)?.attempt,
            source_sha256: &self.guard.plan.candidate.policy.fixture_sha256,
            pins,
            owner: &self.owner,
        })
    }

    fn receive(&mut self) -> Result<Delivery> {
        let index = self.guard.rows.len() - 1;
        let row = &self.guard.rows[index];
        ensure(row.disposed() && row.captured(self.guard.plan.fixture()))?;
        let artifact = self.guard.artifact();

        if index == 0
            && artifact.is_none()
            && let Some(failed) = self.artifact.take()
        {
            // A final overage invalidates even an already sealed candidate.
            failed.dispose()?;
        }

        if let Some(sha) = &artifact {
            self.check_handle(sha)?;

            if row.complete() {
                report::verify::attempt(&self.guard.plan, index, row, sha)?;
            }
        }

        let delivery = row.delivery(&self.guard.plan, index, artifact)?;
        let receipt = Receipt::copy(&delivery)?;
        (self.checkpoint)(Fact::Received(Box::new(receipt.clone())))?;
        self.row()?.receipt = Some(receipt);
        self.persist()?;
        Ok(delivery)
    }

    fn release(&mut self) -> Disposal {
        let Some(artifact) = self.artifact.take() else {
            return Disposal::NoArtifact;
        };
        let path = artifact.path();

        if artifact.dispose().is_ok() && matches!(path.try_exists(), Ok(false)) {
            Disposal::Released
        } else {
            Disposal::Failed
        }
    }

    fn dispose(&mut self) -> Result<()> {
        let disposal = self.release();
        self.guard.disposal = Some(disposal);
        self.persist()?;
        (self.checkpoint)(Fact::Disposal(disposal))?;
        let cleaned = disposal != Disposal::Failed && self.guard.rows.iter().all(Row::disposed);
        (self.checkpoint)(Fact::Cleaned(cleaned))?;
        self.guard.cleaned = cleaned;
        self.persist()?;
        ensure(cleaned)
    }
}

pub(super) fn claim(dir: &Path, plan: &Plan) -> Result<(Writer, i64)> {
    let manifest = plan.manifest()?;
    journal::create(dir)?;
    let mut writer = Writer::open(dir)?;
    let owner = writer.claim(manifest, hash(plan)?.into_bytes(), plan.deadline_ms)?;
    fs::File::open(dir)?.sync_all()?;
    Ok((writer, owner))
}

pub(super) fn save(dir: &Path, name: &str, content: &[u8]) -> Result<()> {
    let tmp = dir.join(format!("{name}.new"));
    let mut file = fs::File::create_new(&tmp)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(tmp, dir.join(name))?;
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}

#[test]
fn a_different_input_build_or_owner_cannot_use_the_handle() {
    let root = tempfile::tempdir().unwrap();
    let plan = exercise::plan(b"owner");
    let guard = observed_build(root.path(), &plan);
    let mut commit = |_| Ok(());
    let mut save = |_: &Guard| Ok(());
    let mut host = Host::new(root.path(), plan, &mut commit, &mut save).unwrap();
    host.guard.rows.push(guard);
    let sha = host.guard.artifact().unwrap();
    let input = CONTROLS[0].1;
    let input_sha = digest(input.as_bytes());
    let attempt = Evidence::from_frozen(&host.guard.manifest)
        .unwrap()
        .attempts()
        .nth(1)
        .unwrap()
        .to_owned();
    let request = Request {
        attempt: &attempt,
        source_sha256: SOURCE_SHA,
        artifact: Some(&sha),
        input_sha256: Some(&input_sha),
    };
    let linked = root.path().join("linked");
    fs::write(&linked, exercise::LINKED).unwrap();
    host.seal(&linked).unwrap();
    host.admit(request, Some(input)).unwrap();
    assert!(host.admit(request, Some(CONTROLS[1].1)).is_err());
    assert!(
        host.admit(
            Request {
                attempt: "different",
                ..request
            },
            Some(input)
        )
        .is_err()
    );
    host.guard.rows[0].attempt.push('x');
    assert!(host.admit(request, Some(input)).is_err());
    host.guard.rows[0].attempt.pop();
    host.owner = Arc::new(());
    assert!(host.admit(request, Some(input)).is_err());
    assert!(!root.path().join("program").exists());
}

fn observed_build(dir: &Path, plan: &Plan) -> Row {
    let mut commit = |_| Ok(());
    let mut save = |_: &Guard| Ok(());
    let mut host = Host::new(dir, plan.clone(), &mut commit, &mut save).unwrap();
    host.run(|trial, input, _| exercise::attempt(trial, input, exercise::Double::Correct))
        .unwrap();
    host.guard.rows.remove(0)
}
