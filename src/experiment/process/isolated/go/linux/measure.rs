//! A logical build has one clock, leaf, scratch volume and pair of stream
//! allowances. A trial receives just the sealed image and its own stdin.

use super::*;
use boundary::Boundary;
use driver::{Phase, Purpose, Start};
use guard::{Handle, Ledger};
use launch::{Image, Progress};
use timer::{Leaf, Surface, Timer, Watch};

use crate::experiment::{
    private_dir,
    process::isolated::{
        streams::Streams,
        toolchain::{self, Toolchain},
    },
};

pub(super) struct Lab<'a> {
    pub dir: &'a Path,
    pub parent: &'a Path,
    pub owner: &'a UnixStream,
    pub tools: &'a Toolchain,
    pub imports: &'a str,
    pub start: &'a Start,
    pub cancel: &'a AtomicBool,
}

impl Lab<'_> {
    pub fn measure(
        &self,
        log: &mut Ledger<'_>,
        phase: &Phase,
        artifact: &mut Handle,
    ) -> Result<()> {
        let policy = self.start.policy();
        let build = phase.input.is_none();
        let (since, origin, budget) = policy.begin_phase(
            build,
            self.start.window_ms(),
            || self.start.since(),
            Instant::now,
        )?;
        let expected = policy.applied(&budget.limits);
        let mut boundary = Boundary::new(self.parent)?;
        log.current.since_us = since;
        log.current.tree = boundary
            .root
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_owned);
        let path = boundary.root.clone();
        let mut root = view::Root::new(&path);
        let result = (|| {
            let applied = boundary.apply(&expected).map_err(|_| Error::Held)?;
            log.current.applied = Some(applied);
            log.persist()?;
            ensure(log.current.applied.as_ref() == Some(&expected))?;
            root.prepare(build.then_some((self.tools, &phase.payload[..], self.imports)))?;
            let surface = Leaf {
                boundary: &boundary,
                expected: &expected,
                clock: Some((self.start.origin(), since)),
            };
            let timer = Timer {
                surface: &surface,
                owner: self.owner,
                cancel: self.cancel,
                start: origin,
                budget,
                tick: Duration::from_micros(policy.tick_us),
                gate_sends: None,
            };
            let (result, trip) = timer.supervise(|watch| {
                let mut work = Work {
                    lab: self,
                    policy: &policy,
                    boundary: &boundary,
                    watch,
                    budget,
                    streams: Streams::new(&budget.limits),
                };
                let result = work.execute(log, phase, artifact);

                if result.is_err() {
                    watch.halt(Stop::Io);
                }

                log.current.unexpected_children = channel::reap()?;
                log.current.no_children = true;
                ensure(log.current.unexpected_children.is_empty())?;
                result
            });

            if let Some(trip) = trip {
                log.current.watchdog(trip.reason, trip.reading, trip.sent);
            }

            finish(&mut log.current, budget, &surface, origin, result)
        })();

        // Always attempt disposal, including setup failures and a missing
        // owner. Never infer success merely from having sent a kill.
        let saved = log.save();
        root.release()?;
        boundary.remove(|| log.current.leaf_removed = true)?;
        log.current.unmounted = true;
        log.current.tree_removed = true;
        log.save()?;
        saved?;
        result
    }
}

struct Work<'a> {
    lab: &'a Lab<'a>,
    policy: &'a Policy,
    boundary: &'a Boundary,
    watch: &'a Watch,
    budget: Budget,
    streams: Streams,
}

impl Work<'_> {
    fn execute(
        &mut self,
        log: &mut Ledger<'_>,
        phase: &Phase,
        artifact: &mut Handle,
    ) -> Result<()> {
        if let Some(sha) = &phase.artifact {
            let copy = private_dir(self.lab.dir)?;
            let path = artifact.stage(phase, &self.lab.start.claim, copy.path())?;
            let mut image = Image::restricted(&path, sha, self.boundary, "artifact", self.policy)?;
            let (reader, mut writer) = io::pipe()?;
            writer.write_all(phase.payload.as_bytes())?;
            drop(writer);
            image.command.stdin(reader);

            let _witness = if self.lab.start.purpose == Purpose::Observation
                && phase.payload.starts_with("view ")
            {
                Some(super::observe::descriptor(&phase.payload)?)
            } else {
                None
            };

            let result = self.run(log, "artifact", sha, image);
            copy.close()?;
            return result;
        }

        let scratch = self.boundary.root.join("scratch");
        let object = scratch.join(toolchain::OBJECT);
        self.tool(log, toolchain::COMPILE)?;

        if !succeeded(&log.current) {
            return Ok(());
        }

        let archive = Product::archive(&object)?;
        log.current.step()?.product = Some(archive.clone());
        log.persist()?;
        let after = log.current.step()?.after.clone().ok_or(Error::Lost)?;
        self.budget
            .handoff(&after, || self.tool(log, toolchain::LINK))?;

        if succeeded(&log.current) {
            ensure(archive == Product::archive(&object)?)?;
            let linked = scratch.join(toolchain::LINKED);
            let product = Product::executable(&linked)?;
            ensure(self.lab.start.purpose != Purpose::Cumulative)?;
            artifact.seal(phase, self.lab.dir, &linked, &product.sha256)?;
            log.current.step()?.product = Some(product);
        }

        Ok(())
    }

    fn tool(&mut self, log: &mut Ledger<'_>, name: &str) -> Result<()> {
        let tools = self.lab.tools;
        ensure(tools.intact()?)?;
        let sha = tools.sha256(name);
        let image = Image::restricted(&tools.program(name), sha, self.boundary, name, self.policy)?;
        self.run(log, name, sha, image)
    }

    fn run(&mut self, log: &mut Ledger<'_>, name: &str, sha: &str, image: Image) -> Result<()> {
        let before = self.watch.before()?;

        if name == toolchain::LINK {
            let step = log.current.step()?;
            let archive =
                Product::archive(&self.boundary.root.join("scratch").join(toolchain::OBJECT))?;
            let after = step.after.as_ref().ok_or(Error::Lost)?;
            ensure(
                step.product.as_ref() == Some(&archive)
                    && before.storage() == after.storage()
                    && self
                        .budget
                        .check(Some(after), Some(&before), true, false)
                        .is_ok(),
            )?;
        } else {
            ensure(before.fresh() && before.storage() == (0, 0))?;
        }

        log.current.stage(name, sha, before)?;
        log.persist()?;
        image.run(log, self.watch, self.budget, &mut self.streams)?;
        log.current.step()?.after = Some(self.watch.drained()?);
        log.persist()
    }
}

fn succeeded(row: &Row) -> bool {
    row.stop.is_none() && row.last_exit() == Some(Exit::Code(0))
}

fn finish(
    row: &mut Row,
    budget: Budget,
    surface: &Leaf<'_>,
    start: Instant,
    result: Result<()>,
) -> Result<()> {
    let mut final_reading = surface.sample(start)?;
    let wait = Instant::now();

    while !final_reading.usage.empty() && wait.elapsed() < Duration::from_secs(1) {
        surface.terminate();
        std::thread::park_timeout(Duration::from_millis(2));
        final_reading = surface.sample(start)?;
    }

    let after = row.steps.last().and_then(|s| s.after.as_ref());
    let fault = budget
        .check(after, Some(&final_reading), false, false)
        .err();

    if row.stop.is_none() || row.stop == Some(Stop::Output) {
        row.stop = fault
            .or(row.stop)
            .or_else(|| result.is_err().then_some(Stop::Io));
    }

    if let Some(step) = row.steps.last_mut()
        && step.reaped.is_some()
        && step.after.is_none()
    {
        step.after = Some(final_reading.clone());
    }

    let empty = final_reading.usage.empty();
    row.final_reading = Some(final_reading);
    ensure(
        empty
            && row.no_children
            && row.captured(Trace::Bounded)
            && row.unexpected_children.is_empty(),
    )?;

    if matches!(
        row.stop,
        Some(Stop::Cpu | Stop::Memory | Stop::Tasks | Stop::Wall | Stop::Scratch | Stop::Owner)
    ) {
        return Ok(());
    }

    result
}
