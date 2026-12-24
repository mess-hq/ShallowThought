//! A checked CLI that stages a file for its turn, as Codex does. Real child
//! processes run under the shared supervisor in the layout of each owner.

use std::ffi::OsStr;
use std::io::{Seek, Write};

use tempfile::TempDir;

use super::*;
use crate::experiment::process::Capture;

const PROMPT: &str = "one private assignment";

/// Its logs sit beside the program, so none of them can count as an entry in
/// a workspace. `change` names a file to leave there, or removes it entirely.
const PROGRAM: &str = r#"#!/bin/sh
root=${0%/*}
case "$*" in
    *"auth status --json") phase=check ;;
    *) phase=model; [ -f "$root/approved" ] || phase=unapproved ;;
esac
echo "$phase" >> "$root/calls"
pwd -P >> "$root/$phase.dir"
[ "$TMPDIR" -ef . ] && [ "$ACCOUNT" = approved ] || exit 90
for entry in .[!.]* *; do
    [ ! -e "$entry" ] || echo "$entry" >> "$root/$phase.entries"
done
while IFS= read -r line || [ -n "$line" ]; do
    printf '%s\n' "$line" >> "$root/$phase.stdin"
done
if [ "$phase" = check ]; then
    if [ -f "$root/change" ]; then
        read -r name < "$root/change"
        if [ "$name" = removed ]; then /bin/rmdir "$TMPDIR"; else : > "$name"; fi
    fi
    echo '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro"}'
else
    IFS= read -r schema < response.schema.json
    printf '%s\n' "$schema" >> "$root/$phase.schema"
    echo answered
fi
"#;

struct Lab {
    root: TempDir,
    adapter: Double,
}

impl Lab {
    fn new(fault: &'static str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("checked");
        fs::write(&program, PROGRAM).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let mut adapter = Double::new(runtime(Provider::Claude), fault);
        adapter.program = program.to_str().unwrap().into();
        Self { root, adapter }
    }

    /// Forget the previous call. A host may inspect each new program before
    /// its first run, so every test writes only one.
    fn clear(&self) {
        self.adapter.turns.set(0);

        for entry in fs::read_dir(self.root.path()).unwrap() {
            let file = entry.unwrap().path();

            if file != Path::new(&self.adapter.program) {
                fs::remove_file(file).unwrap();
            }
        }
    }

    fn place<'a>(&'a self, login: &'a Login, parent: &'a Path) -> Place<'a> {
        Place {
            login,
            path: self.root.path().as_os_str(),
            parent,
        }
    }

    fn local<'a>(&self, cancel: &'a AtomicBool) -> Local<'a> {
        let deadline = Instant::now() + Duration::from_secs(20);
        Local::in_dir(cancel, deadline, self.root.path(), OsStr::new("")).unwrap()
    }

    /// The check on its own, as `tho preflight` runs it.
    fn manual(&self) -> bool {
        let cancel = AtomicBool::new(false);
        let mut local = self.local(&cancel);
        let login = login();
        let check = Preflight::prepare(&self.adapter, &self.place(&login, local.home()));
        let checking = check.unwrap().unwrap().start(&local).unwrap();
        checking.rejection(&mut local).unwrap().is_none()
    }

    /// One managed call. Returns whether the owner was asked to send, and
    /// what the model process returned.
    fn managed(&self, task: Task<'_>, approve: bool) -> (bool, Result<Capture, Status>) {
        let root = self.root.path();
        let cancel = AtomicBool::new(false);
        let mut local = self.local(&cancel);
        let mut input = tempfile::tempfile_in(root).unwrap();
        write!(input, "{PROMPT}").unwrap();
        input.rewind().unwrap();

        // A candidate runs in the supervisor's home, with its handoff beside
        // it. A reply runs in its own directory below that home.
        let mut parent = match task {
            Task::Candidate => root.to_owned(),
            Task::Reply(_) => local.home().to_owned(),
        };

        let scratch = private_dir(&parent).unwrap();

        let dir = match task {
            Task::Candidate => local.home().to_owned(),
            Task::Reply(_) => scratch.path().to_owned(),
        };

        match self.adapter.fault {
            "missing parent" => parent.push("missing"),
            "inside the model" => parent.clone_from(&dir),
            "below the model" => {
                parent = dir.join("below");
                fs::create_dir(&parent).unwrap();
            }
            _ => {}
        }

        let login = login();
        let place = self.place(&login, &parent);

        let checked = match Invocation::prepare(&self.adapter, &place, &dir, task) {
            Ok(Invocation::Checked(checked)) => checked,
            Ok(Invocation::Direct(_)) => panic!("the check was dropped"),
            Err(error) => return (false, Err(error.into())),
        };

        let withheld = checked.start(&local).unwrap();

        let mut generate = match withheld.settle(&mut local).unwrap() {
            Ok(command) => command,
            Err(status) => return (false, Err(status)),
        };

        if !approve {
            return (true, Err(Status::Cancelled));
        }

        fs::write(root.join("approved"), "").unwrap();
        let running = local.launch_private(&mut generate, scratch, input);
        let capture = local.finish(running.unwrap()).unwrap();
        (true, Ok(capture))
    }

    fn log(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.root.path().join(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The only directory that a phase ran in.
    fn dir(&self, phase: &str) -> PathBuf {
        let dirs = self.log(&format!("{phase}.dir"));
        assert_eq!(dirs.len(), 1, "{dirs:?}");
        dirs[0].clone().into()
    }
}

#[test]
fn a_clean_check_releases_a_turn_that_staged_a_file() {
    let lab = Lab::new("");

    for task in TASKS {
        lab.clear();
        let (asked, reply) = lab.managed(task, true);
        let reply = reply.unwrap();
        assert!(asked);
        assert_eq!(lab.log("calls"), ["check", "model"], "{task:?}");
        assert_eq!(
            (reply.status, reply.stdout),
            (Status::Exit(0), b"answered\n".into())
        );
        assert_eq!(lab.adapter.turns.get(), 1);

        // The check starts with nothing: no files and no prompt.
        assert!(lab.log("check.entries").is_empty(), "{task:?}");
        assert!(lab.log("check.stdin").is_empty(), "{task:?}");

        assert_eq!(lab.log("model.entries"), ["response.schema.json"]);
        assert_eq!(lab.log("model.schema"), [task.schema()]);
        assert_eq!(lab.log("model.stdin"), [PROMPT]);

        // A CLI can look for settings in every directory above its own.
        let (check, model) = (lab.dir("check"), lab.dir("model"));
        assert!(!check.starts_with(&model) && !model.starts_with(&check));
        assert!(!check.exists());
    }
}

#[test]
fn a_manual_check_prepares_no_turn_and_is_never_reused() {
    let lab = Lab::new("");

    for task in TASKS {
        lab.clear();
        assert!(lab.manual());
        assert_eq!(lab.log("calls"), ["check"]);
        assert_eq!(lab.adapter.turns.get(), 0);
        assert!(lab.log("check.entries").is_empty());
        assert!(lab.log("check.stdin").is_empty());

        assert!(lab.managed(task, true).1.is_ok());
        assert_eq!(lab.log("calls"), ["check", "check", "model"], "{task:?}");
    }
}

#[test]
fn a_valid_login_from_a_changed_workspace_releases_nothing() {
    let lab = Lab::new("");

    let change = |name: &str| {
        lab.clear();
        fs::write(lab.root.path().join("change"), format!("{name}\n")).unwrap();
    };

    // Without the directory there is nothing to inspect, which proves nothing.
    for name in [".unexpected", "response.schema.json", "removed"] {
        for task in TASKS {
            change(name);
            let (asked, reply) = lab.managed(task, true);
            assert!(!asked, "{name} {task:?}");
            assert_eq!(reply.unwrap_err(), Status::Exit(0));
            assert_eq!(lab.log("calls"), ["check"], "{name} {task:?}");
        }

        change(name);
        assert!(!lab.manual(), "{name}");
        assert_eq!(lab.log("calls"), ["check"], "{name}");
    }
}

#[test]
fn a_failed_preparation_starts_no_process() {
    for fault in [
        "environment",
        "turn",
        "missing parent",
        "inside the model",
        "below the model",
    ] {
        for task in TASKS {
            let lab = Lab::new(fault);
            let (asked, reply) = lab.managed(task, true);
            assert!(!asked && reply.is_err(), "{fault} {task:?}");
            assert!(lab.log("calls").is_empty(), "{fault} {task:?}");
        }
    }
}

#[test]
fn an_owner_that_denies_release_ends_the_call_after_its_check() {
    let lab = Lab::new("");

    for task in TASKS {
        lab.clear();
        let (asked, reply) = lab.managed(task, false);
        assert!(asked);
        assert_eq!(reply.unwrap_err(), Status::Cancelled);
        assert_eq!(lab.log("calls"), ["check"], "{task:?}");
        assert!(lab.log("check.stdin").is_empty());
    }
}
