//! One leaf per attempt. The build keeps the same mount, counters, streams
//! and watchdog across both tools, including all verification between them.

use std::fs::File;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::experiment::process::isolated::streams::Streams;
use launch::Image;
use timer::{Leaf, Surface, Timer, Watch};

pub(super) struct Lab<'a> {
    pub parent: &'a Path,
    pub owner: &'a UnixStream,
    pub tools: &'a Toolchain,
    pub start: Instant,
    pub cancel: &'a AtomicBool,
}

impl Lab<'_> {
    pub fn attempt(&self, trial: &mut Host<'_>, input: Option<&str>, start: Instant) -> Result<()> {
        let index = trial.guard.rows.len() - 1;
        let policy = &trial.guard.plan.candidate.policy;
        let expected = policy.applied(index);
        let since_us = start.duration_since(self.start).as_micros() as u64;
        let budget = Budget::new(policy, index, since_us);
        let tick = Duration::from_micros(policy.tick_us);
        ensure(
            budget.wall_us >= 1000
                && !self.cancel.load(Ordering::Acquire)
                && timer::connected(self.owner)
                && host::enough(self.parent, policy.headroom),
        )?;
        let mut boundary = Boundary::new(self.parent)?;
        let applied = boundary.apply(&expected).map_err(|_| Error::Held)?;
        let matches = applied == expected;
        let row = trial.row()?;
        row.applied = Some(applied);
        row.since_us = since_us;
        trial.persist()?;
        ensure(matches)?;
        let scratch = boundary.root.join("scratch");
        self.inputs(&scratch, input, &trial.guard.plan.candidate)?;
        let surface = Leaf {
            boundary: &boundary,
            expected: &expected,
        };
        let clock = Timer {
            surface: &surface,
            owner: self.owner,
            cancel: self.cancel,
            start,
            budget,
            tick,
            gate_sends: None,
        };
        let mut streams = Streams::new(&budget.limits);
        let (result, trip) = clock.supervise(|watch| {
            let mut phase = Work {
                boundary: &boundary,
                budget,
                watch,
                streams: &mut streams,
            };
            let result = phase.execute(trial, input, self.tools);

            if result.is_err() {
                watch.halt(Stop::Io);
            }

            // Only the dedicated subreaper can make this observation. Keep
            // the timer through ECHILD, even after losing a child's handle.
            let row = trial.row()?;
            probe::process::reap_all(|pid, exit| row.unexpected_children.push((pid, exit)))?;
            row.no_children = true;
            ensure(row.unexpected_children.is_empty())?;
            result
        });

        if let Some(trip) = trip {
            let row = trial.row()?;
            row.stop = Some(trip.reason);
            row.intervention = trip.reading;
            row.kill_sent = Some(trip.sent);
        }

        let final_reading = surface.sample(start);
        finish(trial, boundary, budget, final_reading, result)
    }

    fn inputs(&self, scratch: &Path, input: Option<&str>, candidate: &Candidate) -> Result<()> {
        if input.is_some() {
            File::create_new(scratch.join("scratch"))?;
        } else {
            ensure(self.tools.intact()?)?;
            let imports = self.tools.imports()?;
            ensure(Product::of_bytes(imports.as_bytes()) == candidate.importcfg)?;
            let source = candidate.policy.fixture().program().1;

            for (name, bytes) in [(toolchain::SOURCE, source), (toolchain::IMPORTS, &imports)] {
                let path = scratch.join(name);
                fs::write(&path, bytes)?;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
                ensure(file_sha256(&path)? == digest(bytes.as_bytes()))?;
            }
        }

        Ok(())
    }
}

struct Work<'a> {
    boundary: &'a Boundary,
    budget: Budget,
    watch: &'a Watch,
    streams: &'a mut Streams,
}

impl Work<'_> {
    fn execute(
        &mut self,
        trial: &mut Host<'_>,
        input: Option<&str>,
        tools: &Toolchain,
    ) -> Result<()> {
        let scratch = self.boundary.root.join("scratch");

        if let Some(bytes) = input {
            let path = self.boundary.root.join("program");
            let sha = trial.copy_program(&path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o500))?;
            let mut image = self.image(&path, &sha)?;
            let (reader, mut writer) = io::pipe()?;
            writer.write_all(bytes.as_bytes())?;
            drop(writer);
            image.command.stdin(reader);
            self.run(trial, "artifact", &sha, image)?;

            if trial.row()?.last_exit() == Some(Exit::Code(0))
                || trial.row()?.stop == Some(Stop::Output)
            {
                let product = Product::of(&scratch.join("scratch"))?;
                ensure(product.sha256 == digest(bytes.as_bytes()))?;
                trial.row()?.step()?.product = Some(product);
            }

            return Ok(());
        }

        let mut compiler = self.tool(tools, toolchain::COMPILE)?;
        compiler.command.args(toolchain::compile_args(&scratch));
        self.run(
            trial,
            toolchain::COMPILE,
            tools.sha256(toolchain::COMPILE),
            compiler,
        )?;

        if trial.row()?.last_exit() != Some(Exit::Code(0)) || trial.row()?.stop.is_some() {
            return Ok(());
        }

        let object = scratch.join(toolchain::OBJECT);
        let compiled = Product::archive(&object)?;
        fs::set_permissions(&object, fs::Permissions::from_mode(0o400))?;
        trial.row()?.step()?.product = Some(compiled);
        trial.persist()?;
        ensure(tools.intact()?)?;
        let mut linker = self.tool(tools, toolchain::LINK)?;
        linker.command.args(toolchain::link_args());
        self.run(
            trial,
            toolchain::LINK,
            tools.sha256(toolchain::LINK),
            linker,
        )?;

        if trial.row()?.last_exit() == Some(Exit::Code(0)) && trial.row()?.stop.is_none() {
            let preserved = Product::archive(&object)?;
            ensure(trial.row()?.steps[0].product.as_ref() == Some(&preserved))?;
            let linked = scratch.join(toolchain::LINKED);
            trial.row()?.step()?.product = Some(Product::executable(&linked)?);
            trial.seal(&linked)?;
        }

        Ok(())
    }

    fn image(&self, path: &Path, sha: &str) -> Result<Image> {
        let procs = fs::OpenOptions::new()
            .write(true)
            .open(self.boundary.leaf.join("cgroup.procs"))?;
        let mut image = Image::open(path, sha, Some(procs))?;
        image
            .command
            .current_dir(self.boundary.root.join("scratch"))
            .envs(ENV);
        Ok(image)
    }

    fn tool(&self, tools: &Toolchain, name: &str) -> Result<Image> {
        self.image(&tools.program(name), tools.sha256(name))
    }

    fn run(&mut self, trial: &mut Host<'_>, name: &str, sha: &str, image: Image) -> Result<()> {
        let before = self.watch.before()?;
        ensure(!trial.row()?.steps.is_empty() || before.fresh())?;

        if name == toolchain::LINK {
            let object =
                Product::archive(&self.boundary.root.join("scratch").join(toolchain::OBJECT))?;
            let step = trial.row()?.step()?;
            ensure(step.product.as_ref() == Some(&object))?;
            let after = report::verify::launch(&self.budget, None, step)?;
            ensure(after.storage() == before.storage())?;
        } else if name == toolchain::COMPILE {
            ensure(before.storage() == trial.guard.plan.candidate.inputs())?;
        } else {
            ensure(before.storage() == (0, 0))?;
        }

        trial.row()?.stage(name, sha, before)?;
        trial.persist()?;
        image.run(trial, self.watch, self.budget, self.streams)?;
        let after = self.watch.drained()?;
        trial.row()?.step()?.after = Some(after);
        trial.persist()
    }
}

fn finish(
    trial: &mut Host<'_>,
    boundary: Boundary,
    budget: Budget,
    reading: io::Result<Reading>,
    result: Result<()>,
) -> Result<()> {
    let fixture = trial.guard.plan.fixture();
    let row = trial.row()?;
    row.final_reading = reading.ok();
    let stamp = row.steps.last().and_then(|s| s.after.as_ref());

    let fault = budget
        .check(stamp, row.final_reading.as_ref(), false, false)
        .err()
        .or_else(|| result.is_err().then_some(Stop::Io));

    // A completed drain can still be followed by a competing failure.
    if let Some(stop) = fault {
        if fixture == Fixture::Output && row.stop == Some(Stop::Output) {
            row.stop = Some(stop);
        } else {
            row.stop.get_or_insert(stop);
        }
    }

    if let Some(step) = row.steps.last_mut()
        && step.executed_sha256.is_some()
        && step.reaped.is_some()
        && step.after.is_none()
    {
        step.after.clone_from(&row.final_reading);
    }

    trial.persist()?;
    let row = trial.row()?;
    let last = row.final_reading.as_ref().ok_or(Error::Held)?;
    ensure(last.usage.empty() && row.no_children)?;
    let interrupted = matches!(
        row.stop,
        Some(Stop::Counters | Stop::Owner | Stop::Persistence)
    ) || (fixture == Fixture::Output
        && row.steps.iter().any(|s| s.started && s.capture.is_none()));
    boundary.remove(|| row.leaf_removed = true)?;
    row.unmounted = true;
    row.tree_removed = true;
    trial.persist()?;

    if interrupted {
        return Err(Error::Held);
    }

    result.or_else(|error| {
        let row = trial.row()?;

        let stopped = matches!(
            row.stop,
            Some(
                Stop::Cpu
                    | Stop::Memory
                    | Stop::Scratch
                    | Stop::Output
                    | Stop::Wall
                    | Stop::Tasks
                    | Stop::Cancelled
            )
        );
        let accounted = row.steps.iter().all(|s| s.started && s.reaped.is_some());

        if row.stopped_before_link() || (stopped && accounted) {
            // A linker that never started still leaves a charged compiler.
            Ok(())
        } else {
            Err(error)
        }
    })
}
