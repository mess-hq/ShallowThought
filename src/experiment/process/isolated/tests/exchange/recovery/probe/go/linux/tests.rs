//! Real gated exec, live SQLite owner and real reaping. No unshare,
//! cgroup writes, external programs or Go. Only counters are synthetic.

mod leaf;
mod persistence;

use super::*;
use crate::experiment::process::isolated::streams::Streams;
use leaf::FakeLeaf;
use std::process::Child;
use std::sync::{Mutex, atomic::AtomicUsize};
use timer::{Timer, Watch};

const OWNER: &str = concat!(module_path!(), "::owner");
const HELPER: &str = concat!(module_path!(), "::stand_in");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    Between,
    BeforeStarted,
    AfterStarted,
    BeforeReceipt,
    Counter,
    Save,
    ReleaseSave,
    SharedCpu,
    Spent,
}

struct Rig {
    owner: Mutex<Child>,
    barrier: Mutex<UnixStream>,
    leaf: FakeLeaf,
    sends: AtomicUsize,
}

impl Rig {
    fn lose(&self) {
        let mut owner = self.owner.lock().unwrap();
        owner.kill().unwrap();
        assert!(!owner.wait().unwrap().success());
    }

    fn checkpoint(&self, wire: &mut UnixStream, fact: Fact, group: &mut usize) -> Result<()> {
        if !matches!(fact, Fact::Started(_)) {
            return commit(wire, fact);
        }

        *group += 1;

        if *group == 2 && self.leaf.cut != Cut::BeforeReceipt {
            // The helper has executed and is blocked alive on its own pipe.
            expect(&mut self.barrier.lock().unwrap(), b'L')?;

            match self.leaf.cut {
                Cut::BeforeStarted => self.lose(),
                Cut::AfterStarted => {
                    commit(wire, fact)?;
                    self.lose();
                    return self.wait_for_intervention();
                }
                Cut::SharedCpu => self.leaf.charge(100_000),
                _ => panic!("unexpected linker"),
            }

            self.wait_for_intervention()?;
        }

        commit(wire, fact)
    }

    // Keep the checkpoint blocked until the live linker loses its end.
    // Neither the draining loop nor the caller's Child fallback can help.
    fn wait_for_intervention(&self) -> Result<()> {
        let mut byte = [0];
        ensure(self.barrier.lock().unwrap().read(&mut byte)? == 0)
    }

    fn series(&self, trial: &mut Host<'_>, socket: &UnixStream, input: Option<&str>) -> Result<()> {
        if self.leaf.cut == Cut::BeforeReceipt && input.is_none() {
            return exercise::attempt(trial, input, exercise::Double::Correct);
        }

        let mut budget = Budget::new(&Policy::fixed(), usize::from(input.is_some()), 0);
        budget.limits.cpu_ms = 100.try_into().unwrap();
        let clock = Timer {
            surface: &self.leaf,
            owner: socket,
            cancel: &AtomicBool::new(false),
            start: Instant::now(),
            budget,
            tick: Duration::from_millis(5),
            gate_sends: Some(&self.sends),
        };
        let mut streams = Streams::new(&budget.limits);
        let (result, trip) = clock.supervise(|watch| {
            if input.is_some() {
                self.helper(trial, watch, budget, &mut streams, "artifact")?;
                self.lose();
                return Ok(());
            }

            self.helper(trial, watch, budget, &mut streams, "compile")?;
            ensure(trial.row()?.last_exit() == Some(Exit::Code(0)))?;

            if self.leaf.cut == Cut::Between {
                self.lose();
            }

            let charge = if self.leaf.cut == Cut::Spent {
                100_000
            } else {
                70_000
            };

            self.leaf.charge(charge);
            self.helper(trial, watch, budget, &mut streams, "link")
        });

        if let Some(trip) = trip {
            let row = trial.row()?;
            row.stop = Some(trip.reason);
            row.kill_sent = Some(trip.sent);
            row.intervention = trip.reading;
        }

        if matches!(self.leaf.cut, Cut::Save | Cut::ReleaseSave) {
            assert!(matches!(trial.persist(), Err(Error::Held)));
        } else {
            trial.persist()?;
        }

        result?;
        Err(Error::Interrupted)
    }

    fn helper(
        &self,
        trial: &mut Host<'_>,
        watch: &Watch,
        budget: Budget,
        streams: &mut Streams,
        program: &str,
    ) -> Result<()> {
        let sha = file_sha256(Path::new("/proc/self/exe"))?;
        let before = watch.before()?;

        if program == "link" {
            trial.row()?.step()?.product = Some(Product::of_bytes(exercise::OBJECT));
        }

        trial.row()?.stage(program, &sha, before)?;
        let mut image = launch::Image::open(Path::new("/proc/self/exe"), &sha, None)?;
        image
            .command
            .current_dir(trial.dir)
            .args(["--exact", test_name(HELPER), "--ignored", "--nocapture"])
            .env("ST_TEST_IMAGE", program);

        if program == "link" {
            let (barrier, child) = UnixStream::pair()?;
            barrier.set_read_timeout(Some(Duration::from_secs(15)))?;
            *self.barrier.lock().unwrap() = barrier;
            image.command.stdin(Stdio::from(OwnedFd::from(child)));
        }

        let result = image.run(trial, watch, budget, streams);
        persistence::verify_child(self.leaf.cut, trial, &result);
        self.leaf.drained();
        result
    }
}

fn exercise_cut(cut: Cut) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let (mut pipe, peer) = UnixStream::pair().unwrap();
    pipe.set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let child = Command::new("/proc/self/exe")
        .args(["--exact", test_name(OWNER), "--ignored", "--nocapture"])
        .current_dir(dir)
        .env_clear()
        .env("ST_TEST_OWNER", "yes")
        .stdin(Stdio::from(OwnedFd::from(peer)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let rig = Rig {
        owner: Mutex::new(child),
        barrier: Mutex::new(UnixStream::pair().unwrap().0),
        leaf: FakeLeaf::new(cut),
        sends: AtomicUsize::new(0),
    };
    expect(&mut pipe, b'G').unwrap();
    let observer = pipe.try_clone().unwrap();
    let plan = exercise::plan(b"barriers");
    let mut group = 0;
    let mut rejected = false;
    let mut checkpoint = |fact| rig.checkpoint(&mut pipe, fact, &mut group);
    let mut persist = |guard: &Guard| persistence::save_prefix(dir, guard, &rig, &mut rejected);
    let mut trial = Host::new(dir, plan, &mut checkpoint, &mut persist).unwrap();
    assert!(
        trial
            .run(|t, input, _| rig.series(t, &observer, input))
            .is_err()
    );

    if rig.owner.lock().unwrap().try_wait().unwrap().is_none() {
        rig.lose();
    }

    if cut != Cut::ReleaseSave {
        verify_cut(dir, cut, &trial.guard, rig.sends.load(Ordering::Acquire));
    }

    drop(trial);
    assert_eq!(rejected, matches!(cut, Cut::Save | Cut::ReleaseSave));

    if cut == Cut::ReleaseSave {
        assert_eq!(rig.sends.load(Ordering::Acquire), 1);
        drop((observer, pipe, rig));
        persistence::verify_reopens(dir);
    }
}

fn verify_cut(dir: &Path, cut: Cut, guard: &Guard, sends: usize) {
    let first = inspect(dir).unwrap();
    assert_eq!(first, inspect(dir).unwrap());
    assert!(first.starts_with("HOLD"));
    let snapshot = Snapshot::inspect(dir).unwrap();
    let check = snapshot.current().unwrap();
    let groups = check.groups.iter().map(Vec::len).collect::<Vec<_>>();

    let expected = match cut {
        Cut::Counter | Cut::Save => vec![0],
        Cut::BeforeReceipt => vec![2, 1],
        Cut::SharedCpu | Cut::AfterStarted => vec![2],
        _ => vec![1],
    };

    assert_eq!(groups, expected, "{cut:?}");
    assert!(check.held() && check.unresolved().is_some());
    assert_eq!(check.records.len(), usize::from(cut == Cut::BeforeReceipt));
    let row = guard.rows.last().unwrap();
    let link = matches!(cut, Cut::SharedCpu | Cut::BeforeStarted | Cut::AfterStarted);
    verify_launches(dir, cut, guard, link, sends);

    if link {
        assert_eq!(row.kill_sent, Some(true));
        assert_eq!(row.steps[1].left.unwrap().cpu_us, 30_000);
        assert_eq!(row.last_exit(), Some(Exit::Signal(9)));
    }

    if matches!(cut, Cut::Between | Cut::BeforeStarted | Cut::AfterStarted) {
        assert_eq!(row.stop, Some(Stop::Owner));
    }

    if matches!(cut, Cut::SharedCpu | Cut::Spent) {
        assert_eq!(row.stop, Some(Stop::Cpu));
        assert_eq!(row.intervention.as_ref().unwrap().usage.cpu_us, 100_000);
    }

    if cut == Cut::BeforeReceipt {
        assert_eq!(row.last_exit(), Some(Exit::Code(0)));
    }
}

fn verify_launches(dir: &Path, cut: Cut, guard: &Guard, link: bool, sends: usize) {
    assert_eq!(dir.join("link.reached").exists(), link);
    assert_eq!(
        dir.join("artifact.reached").exists(),
        cut == Cut::BeforeReceipt
    );
    assert_eq!(
        dir.join("compile.reached").exists(),
        !matches!(cut, Cut::Counter | Cut::Save | Cut::BeforeReceipt)
    );

    let steps = guard.rows.iter().flat_map(|r| &r.steps).collect::<Vec<_>>();
    let before_gate = matches!(cut, Cut::Counter | Cut::Save);

    let scripted = 2 * usize::from(cut == Cut::BeforeReceipt);
    let spawns = scripted + 1 + usize::from(link);

    let releases = spawns - usize::from(before_gate);
    assert_eq!(sends, releases - scripted);
    assert_eq!(steps.iter().filter(|s| s.spawned.is_some()).count(), spawns);
    assert_eq!(
        steps.iter().filter(|s| s.released.is_some()).count(),
        releases
    );
    assert_eq!(
        steps.iter().filter(|s| s.executed_sha256.is_some()).count(),
        releases
    );
}

#[test]
fn a_socket_setup_error_is_recorded_before_the_launcher_can_spawn() -> Result<()> {
    let root = tempfile::tempdir()?;
    let plan = exercise::plan(b"socket setup");
    let mut save_prefix = |guard: &Guard| save(root.path(), PROGRESS, &serde_json::to_vec(guard)?);
    let mut commit = |_| Err(Error::Damaged);
    let mut host = Host::new(root.path(), plan, &mut commit, &mut save_prefix)?;
    let budget = Budget::new(&Policy::fixed(), 0, 0);
    let mut build = Row::default();
    build
        .stage("compile", &digest(b"compile"), Reading::default())?
        .product = Some(Product::of_bytes(exercise::OBJECT));
    let file = root.path().join("inert");
    fs::write(&file, b"inert")?;
    let sha = file_sha256(&file)?;
    let image = launch::Image::open(&file, &sha, None)?;
    let mut before = Reading::default();
    // Force set_read_timeout(Some(Duration::ZERO)) without exhausting any resources.
    before.usage.wall_us = budget.wall_us;
    build.stage("link", &sha, before)?;
    host.guard.rows.push(build);
    host.persist()?;

    let (owner, _peer) = UnixStream::pair()?;
    let clock = Timer {
        surface: &FakeLeaf::new(Cut::Counter),
        owner: &owner,
        cancel: &AtomicBool::new(false),
        start: Instant::now(),
        budget,
        tick: Duration::from_millis(5),
        gate_sends: None,
    };
    let mut streams = Streams::new(&budget.limits);
    let (result, trip) = clock.supervise(|watch| image.run(&mut host, watch, budget, &mut streams));
    assert!(matches!(result, Err(Error::Io(e)) if e.kind() == io::ErrorKind::InvalidInput));
    let link = host.row()?.step()?;
    assert!(link.spawn_failed && link.spawned.is_none() && link.released.is_none());
    assert!(trip.is_none());
    Ok(())
}

#[test]
fn owner_loss_at_each_linker_barrier_and_before_receipt() {
    for cut in [
        Cut::Between,
        Cut::BeforeStarted,
        Cut::AfterStarted,
        Cut::BeforeReceipt,
    ] {
        exercise_cut(cut);
    }
}

#[test]
fn no_release_on_counter_or_capture_failure() {
    for cut in [Cut::Counter, Cut::Save] {
        exercise_cut(cut);
    }
}

#[test]
fn live_linker_receives_only_the_shared_remainder() {
    for cut in [Cut::SharedCpu, Cut::Spent] {
        exercise_cut(cut);
    }
}

#[test]
#[ignore = "SQLite owner in the pipe test only"]
fn owner() -> Result<()> {
    if std::env::var_os("ST_TEST_OWNER").is_none() {
        return Ok(());
    }

    let (writer, id) = claim(Path::new("."), &exercise::plan(b"barriers"))?;
    let mut pipe = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    serve(&mut pipe, writer, id)
}

#[test]
#[ignore = "fixed harmless helper with an optional pipe barrier"]
fn stand_in() -> Result<()> {
    let Ok(name) = std::env::var("ST_TEST_IMAGE") else {
        return Ok(());
    };
    ensure(matches!(name.as_str(), "compile" | "link" | "artifact"))?;
    fs::File::create_new(format!("{name}.reached"))?;

    if name == "link" {
        let mut pipe = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
        pipe.write_all(b"L")?;
        expect(&mut pipe, b'F')?;
    }

    Ok(())
}

fn test_name(name: &str) -> &str {
    name.strip_prefix("shallowthought::").unwrap()
}
