//! Research sessions with the real binary on real pseudo-terminals. Every
//! home is disposable and every tool a session could start is a logging trap.

#[path = "support/console.rs"]
mod console;
#[path = "session/welcome.rs"]
mod welcome;

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

use rustix::process::{Pid, Signal, kill_process};

const BIN: &str = env!("CARGO_BIN_EXE_tho");
const SWEEP: &str = "Investigate https://github.com/ziflex/sweep/issues/92";
const CONTEXT: &str = "Preserve filesystem checks. Focus on Linux summary scans.";
const FERRET: &str = "How can I improve memory consumption in Ferret scripts?";
// Anything a session might be tempted to look up on PATH.
const TOOLS: [&str; 8] = [
    "claude", "codex", "curl", "gh", "git", "go", "mv", "python3",
];
const FRONT: &str = "to quit.";
const MENU: &str = "No research has started.";
const SHARE: &str = "reusable copy";
const PROJECT: &str = " to confirm, or press Enter to cancel.";
const PERSONAL: &str = "[y/N]";

/// One terminal window running `tho`.
struct Window {
    master: File,
    child: Child,
    transcript: String,
}

impl Window {
    fn until(&mut self, marker: &str) -> String {
        let text = console::prompt(&mut self.master, marker).replace("\r\n", "\n");
        self.transcript.push_str(&text);
        text
    }

    fn message(&mut self, marker: &str) {
        let text = console::read_until(&mut self.master, marker);
        self.transcript.push_str(&text.replace("\r\n", "\n"));
    }

    fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).unwrap();
    }

    /// Types a line and waits for what the session says next.
    fn enter(&mut self, line: &str, marker: &str) -> String {
        self.send(format!("{line}\n").as_bytes());
        self.until(marker)
    }

    fn last_reply(&mut self, line: &str, marker: &str) {
        self.send(format!("{line}\n").as_bytes());
        self.message(marker);
        assert!(self.exited());
    }

    fn exited(&mut self) -> bool {
        console::wait(&mut self.child);
        self.child.wait().unwrap().success()
    }

    fn quit(mut self) -> String {
        self.send(b"q\n");
        assert!(self.exited());
        self.transcript
    }

    /// Accepts the private default and closes.
    fn finish(mut self) -> String {
        self.enter("", SHARE);
        self.last_reply("", "enter that ID");
        self.transcript
    }
}

struct Lab {
    _temp: tempfile::TempDir,
    root: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let root = temp.path().canonicalize().unwrap();

        for dir in ["sweep", "tools"] {
            fs::create_dir(root.join(dir)).unwrap();
        }

        for tool in TOOLS {
            let file = root.join("tools").join(tool);
            let log = root.join("calls");
            fs::write(
                &file,
                format!("#!/bin/sh\necho {tool} >> '{}'\n", log.display()),
            )
            .unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        }

        Self { _temp: temp, root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn configure(&self, cmd: &mut Command, search: &Path) {
        cmd.current_dir(self.path("sweep"))
            .env_clear()
            .env("HOME", &self.root)
            .env("PATH", search);
    }

    fn open(&self, args: &[&str]) -> Window {
        self.open_with(args, |cmd| self.configure(cmd, &self.path("tools")))
    }

    fn open_with(&self, args: &[&str], configure: impl FnOnce(&mut Command)) -> Window {
        let (master, child) = console::session(Path::new(BIN), args, configure);
        Window {
            master,
            child,
            transcript: String::new(),
        }
    }

    /// Opens the front prompt and waits until it accepts input.
    fn front(&self) -> Window {
        let mut window = self.open(&[]);
        window.until(FRONT);
        window
    }

    fn reopen(&self, id: &str) -> Window {
        let mut window = self.front();
        window.enter(id, MENU);
        window
    }

    fn script(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(BIN);
        self.configure(&mut cmd, &self.path("tools"));
        cmd.args(args).stdin(Stdio::null()).output().unwrap()
    }

    /// Drafting leaves its database behind and no trace of an experiment.
    fn offline(&self) {
        assert!(!self.path("calls").exists());

        for state in ["runs.sqlite3", "daemon.sock", "daemon.identity"] {
            assert!(!self.path(".tho").join(state).exists(), "{state}");
        }

        let list = self.script(&["list", "--json"]);
        assert_eq!(String::from_utf8(list.stdout).unwrap(), "[]\n");
    }

    fn names(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<_> = self
            .path(dir)
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn id(text: &str) -> String {
    let start = text.rfind("draft-").expect("a draft ID");
    let id: String = text[start..].chars().take(38).collect();
    assert!(id[6..].bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
    id
}

// The preview itself can contain arbitrary prompt-like text.
fn project_code(text: &str) -> &str {
    let prompt = text.strip_suffix("\n› ").unwrap();
    let (_, tail) = prompt.rsplit_once("\nType ").unwrap();
    let code = tail.strip_suffix(PROJECT).unwrap();
    assert!(!code.is_empty() && code.bytes().all(|b| b.is_ascii_digit()));
    code
}

#[test]
fn a_question_survives_the_terminal_that_asked_it() {
    let lab = Lab::new();
    let empty = |cmd: &mut Command| lab.configure(cmd, Path::new(""));
    let mut first = lab.open_with(&[], empty);
    let front = first.until(FRONT);
    assert!(front.contains("Working in sweep") && !front.contains("Recent"));
    assert!(!lab.path(".tho").exists());
    let id = id(&first.enter(SWEEP, MENU));
    first.enter("c", "own words");
    first.enter(CONTEXT, MENU);
    first.enter("r", "Nothing has been approved.");
    println!("{}", first.finish());

    let mut second = lab.open_with(&[], empty);
    assert!(second.until(FRONT).contains(&format!("{id}  Investigate")));
    let draft = second.enter(&id, "[W]");
    let shown = format!(
        "Draft reopened · {id}\nQuestion  {SWEEP}\nContext   {CONTEXT}\nReview    Requested before experiments. Nothing has been approved.\n\nNo research has started."
    );
    assert!(draft.contains(&shown), "{draft}");
    println!("{}", second.finish());
    assert_eq!(lab.names(".tho"), ["drafts.sqlite3"]);
    assert!(lab.names("sweep").is_empty());
    lab.offline();
}

#[test]
fn prompt_argument_and_file_ask_the_same_question() {
    let lab = Lab::new();
    let research = lab.path("sweep/research");

    let share = |mut window: Window, name: &str| {
        window.enter("", SHARE);
        window.enter("p", "Name the project copy");
        let preview = window.enter(name, PROJECT);
        assert!(preview.contains(&format!("{}/{name}.toml", research.display())));
        window.last_reply(project_code(&preview), "enter that ID");
        fs::read_to_string(research.join(format!("{name}.toml"))).unwrap()
    };

    let mut typed = lab.front();
    typed.enter(FERRET, MENU);
    let mut direct = lab.open(&[FERRET]);
    let greeted = direct.until(MENU);
    assert!(greeted.contains(&format!("› {FERRET}\n")) && greeted.contains("saved locally"));
    let typed = share(typed, "typed");
    assert_eq!(typed, share(direct, "direct"));
    let mut opened = lab.front();
    opened.enter("/open", "Enter alone goes back");
    opened.enter("2", MENU);
    assert_eq!(typed, share(opened, "opened"));
    let mut by_path = lab.front();
    by_path.enter("/open research/typed.toml", MENU);
    by_path.quit();
    assert_eq!(
        typed,
        format!(
            "version = 1\nkind = \"question\"\nquestion = \"{FERRET}\"\nreview_required = false\n"
        )
    );
    assert_eq!(lab.names("sweep"), ["research"]);
    lab.offline();
}

#[test]
fn copies_are_optional_confirmed_and_never_replace_anything() {
    let lab = Lab::new();
    let mut window = lab.front();
    let draft = id(&window.enter(SWEEP, MENU));
    window.enter("", SHARE);
    window.enter("p", "Name the project copy");
    // A paste that answers its own confirmation is cut at the first line.
    // The file is shown before the answer is dropped.
    window.send(b"linux\ny\n");
    let asked = window.until(PROJECT);
    let (preview, after) = asked
        .rsplit_once("What arrived before this question was ignored.")
        .unwrap();
    assert!(
        preview.contains("linux.toml will contain") && after.contains(PROJECT),
        "{asked}"
    );
    window.enter("y", "No copy was made");
    assert!(lab.names("sweep").is_empty());
    window.enter("p", "Name the project copy");
    let retry = window.enter("linux", PROJECT);
    assert_ne!(project_code(&retry), project_code(&asked));
    window.enter(project_code(&asked), "No copy was made");
    assert!(lab.names("sweep").is_empty());
    window.enter("p", "Name the project copy");
    let final_preview = window.enter("linux", PROJECT);
    window.last_reply(project_code(&final_preview), "/open linux in tho");
    let file = lab.path("sweep/research/linux.toml");
    let saved = fs::read(&file).unwrap();

    let mut window = lab.front();
    let copy = id(&window.enter("/open linux", MENU));
    assert_ne!(copy, draft);
    window.enter("e", "new question");
    window.enter(FERRET, MENU);
    window.enter("", SHARE);
    window.enter("p", "Name the project copy");
    window.enter("linux", "already exists");
    window.enter("", "No copy was made");
    window.enter("m", "Name the personal copy");
    window.send(b"linux\ny\n");
    let preview = window.until(PERSONAL);
    assert!(preview.contains("before this question was ignored"));
    assert!(!lab.path(".tho/investigations").exists());
    window.last_reply("yes", "enter that ID");
    assert_eq!(fs::read(&file).unwrap(), saved);
    assert_eq!(lab.names("sweep/research"), ["linux.toml"]);
    let personal = lab.path(".tho/investigations/linux.toml");
    assert!(fs::read_to_string(personal).unwrap().contains(FERRET));
    let original = lab.reopen(&draft).finish();
    assert!(original.contains(SWEEP));

    let mut both = lab.front();
    let choices = both.enter("/open linux", "Type a number.");
    assert!(choices.contains("1  linux  (project)") && choices.contains("2  linux  (personal)"));
    let selected = both.enter("2", MENU);
    assert!(selected.contains(FERRET) && selected.contains("investigations/linux.toml"));
    both.quit();

    // Another home shares the project copy and none of the private history.
    fs::create_dir(lab.path("isolated")).unwrap();
    let mut other = lab.open_with(&[], |cmd| {
        lab.configure(cmd, &lab.path("tools"));
        cmd.env("THO_HOME", lab.path("isolated/home"));
    });
    assert!(!other.until(FRONT).contains("draft-"));
    let missing = other.enter(&draft, "no draft");
    assert!(missing.contains(&draft));
    let list = other.enter("/open", "goes back");
    assert!(list.contains("(project)") && !list.contains("(personal)"));
    other.quit();
    assert!(!lab.path("isolated/home").exists());
    lab.offline();
}

#[test]
fn every_way_of_losing_a_terminal_keeps_the_last_saved_revision() {
    let lab = Lab::new();
    let mut window = lab.front();
    let id = id(&window.enter(SWEEP, MENU));
    window.quit();
    let partial = b"unfinished replacement";

    for (n, way) in ["interrupt", "eof", "hangup", "kill"]
        .into_iter()
        .enumerate()
    {
        let mut window = lab.reopen(&id);
        window.enter("c", "own words");
        let kept = format!("Kept before {way}.");
        window.enter(&kept, MENU);
        window.enter("e", "new question");
        window.send(partial);

        match way {
            "interrupt" => window.send(b"\x03"),
            "eof" => window.send(b"\x04"),
            "hangup" => {
                let (spare, _) = console::terminal_pair();
                drop(std::mem::replace(&mut window.master, spare));
            }
            _ => kill_process(Pid::from_child(&window.child), Signal::KILL).unwrap(),
        }

        if n < 2 {
            window.message("Draft kept private");
        }

        assert_eq!(window.exited(), way != "kill", "{way}");
        let kept_text = lab.reopen(&id).quit();
        assert!(kept_text.contains(SWEEP) && kept_text.contains(&kept));
        assert!(!kept_text.contains("unfinished"));
    }

    // The same endings before anything was saved leave no home at all.
    let fresh = Lab::new();

    for end in [&b"\x03"[..], b"\x04"] {
        let mut window = fresh.front();
        window.send(partial);
        window.send(end);
        assert!(window.exited());
        assert!(!fresh.path(".tho").exists());
    }
}

#[test]
fn an_unfinished_edit_cannot_consume_a_later_quit() {
    let lab = Lab::new();
    let mut window = lab.front();
    let id = id(&window.enter(SWEEP, MENU));
    window.enter("e", "new question");
    window.send(b"unfinished\x04q\n");
    assert!(window.exited());
    let saved = lab.reopen(&id).quit();
    assert!(saved.contains(SWEEP) && !saved.contains("unfinished"));
    lab.offline();
}

#[cfg(target_os = "linux")]
#[test]
fn long_terminal_lines_need_enter_even_at_a_read_boundary() {
    let lab = Lab::new();

    for size in [1024, 2048] {
        let line = "x".repeat(size);
        let mut window = lab.front();
        let saved = window.enter(&line, MENU);
        assert!(saved.contains(&format!("Question  {line}\n")));
        window.enter("e", "new question");
        window.send(format!("{}\x04", "y".repeat(size)).as_bytes());
        assert!(window.exited());
        assert!(lab.reopen(&id(&saved)).quit().contains(&line));
    }

    lab.offline();
}

#[test]
fn two_terminals_cannot_overwrite_each_other() {
    let lab = Lab::new();
    let mut first = lab.front();
    let id = id(&first.enter(SWEEP, MENU));
    let mut second = lab.reopen(&id);
    second.enter("c", "own words");
    second.enter(CONTEXT, MENU);
    first.enter("e", "new question");
    let refused = first.enter(FERRET, "[L] Load newer version");
    assert!(refused.contains("Not saved.") && refused.contains("newer version is intact"));
    let loaded = first.enter("l", MENU);
    assert!(loaded.contains(SWEEP) && loaded.contains(CONTEXT));
    first.enter("r", "Nothing has been approved.");
    first.quit();
    second.quit();
    let kept = lab.reopen(&id).quit();
    assert!(kept.contains(SWEEP) && kept.contains(CONTEXT) && kept.contains("Requested before"));
}

#[test]
fn exporting_requires_the_revision_in_the_preview() {
    let lab = Lab::new();
    let mut first = lab.front();
    let id = id(&first.enter(SWEEP, MENU));
    let mut second = lab.reopen(&id);
    second.enter("e", "new question");
    second.enter(FERRET, MENU);
    let conflict = first.enter("", "[L] Load newer version");
    assert!(conflict.contains("No copy was made") && !conflict.contains(SHARE));
    assert!(first.enter("l", MENU).contains(FERRET));
    first.enter("", SHARE);
    first.enter("p", "Name the project copy");
    let old = first.enter("trial", PROJECT);
    assert!(old.contains("review_required = false"));

    // The preview must not hold a lock while another terminal saves.
    second.enter("r", "Nothing has been approved.");
    second.quit();
    first.enter(project_code(&old), "[L] Load newer version");
    assert!(!lab.path("sweep/research").exists());
    first.enter("l", "Nothing has been approved.");
    first.enter("", SHARE);
    first.enter("p", "Name the project copy");
    let current = first.enter("trial", PROJECT);
    assert_ne!(project_code(&old), project_code(&current));
    assert!(current.contains("review_required = true"));
    first.last_reply(project_code(&current), "enter that ID");
    let saved = fs::read_to_string(lab.path("sweep/research/trial.toml")).unwrap();
    assert!(saved.contains(FERRET) && saved.contains("review_required = true"));
    assert!(!saved.contains(SWEEP));
    lab.offline();
}

#[test]
fn pasting_at_a_choice_or_blank_reply_keeps_the_saved_draft() {
    let lab = Lab::new();
    let mut window = lab.front();
    let id = id(&window.enter(SWEEP, MENU));
    window.send(b"e\nsecond line\n");
    let edit = window.until("new question");
    assert!(edit.contains("lines after it were ignored"), "{edit}");
    window.enter("", MENU);
    window.enter("c", "own words");
    window.send(b"\ne\nsecond line\n");
    let menu = window.until(MENU);
    assert!(menu.contains("lines after it were ignored"), "{menu}");
    window.quit();
    let kept = lab.reopen(&id).quit();
    assert!(kept.contains(SWEEP) && !kept.contains("second line"));
    lab.offline();
}

#[test]
fn typed_lines_arrive_whole_or_not_at_all() {
    let lab = Lab::new();
    let mut window = lab.open(&[]);
    let front = window.until(FRONT);
    let greeting = front
        .split("Working in sweep\n\n")
        .nth(1)
        .and_then(|text| text.split("\n\nType a question").next())
        .unwrap()
        .to_owned();
    // The rare greeting has several lines. The last one ends any of them.
    let question = greeting.lines().last().unwrap();

    // Problems and a redraw all come back to the same question.
    for (line, reason) in [
        ("draft-123", "not a complete ID"),
        ("left\u{1b}[D arrow", "control character"),
        ("/unknown", "Unknown command"),
        ("", "Working in sweep"),
    ] {
        let text = window.enter(line, question);
        assert!(text.contains(reason) && text.contains(&greeting), "{text}");
    }

    // This length fills the terminal's own buffer, so its end may be gone.
    let edge = if cfg!(target_os = "macos") {
        1023
    } else {
        4095
    };

    window.enter(&"x".repeat(edge), "may be incomplete");
    assert!(!lab.path(".tho").exists());
    let long = format!("{} 界 end?", "why ".repeat(100));
    assert!(long.len() > 128);
    let bytes = format!("{long}\n").into_bytes();
    let split = long.find('界').unwrap() + 1;
    window.send(&bytes[..split]);
    std::thread::sleep(std::time::Duration::from_millis(100));
    window.send(&bytes[split..]);
    let saved = window.until("[R]");
    assert!(saved.contains(&format!("Question  {long}\n")), "{saved}");
    // Lines after the first cannot act on the menu that follows them.
    window.enter("e", "new question");
    window.send(format!("{SWEEP}\nq\n\np\n").as_bytes());
    assert!(window.until(MENU).contains("lines after it were ignored"));
    let id = id(&window.transcript);
    assert!(window.finish().contains(SWEEP));
    assert!(lab.reopen(&id).quit().contains(SWEEP));
}

#[test]
fn redirected_streams_never_open_a_session() {
    let lab = Lab::new();

    for (input, output) in [(true, false), (false, true), (false, false)] {
        for (args, ui) in [
            (&[][..], None),
            (&[FERRET], None),
            (&["--review"], None),
            (&[], Some("plain")),
            (&[FERRET], Some("plain")),
            (&["--review"], Some("plain")),
            (&["unknown"], None),
            (&["--unknown flag"], None),
        ] {
            let (master, tty) = console::terminal_pair();
            welcome::resize(&tty, 80, 24);
            let mut cmd = Command::new(BIN);
            lab.configure(&mut cmd, &lab.path("tools"));

            if let Some(value) = ui {
                cmd.env("THO_UI", value);
            }

            cmd.env("TERM", "xterm-256color")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            if input {
                cmd.stdin(tty.try_clone().unwrap());
            }

            if output {
                cmd.stdout(tty.try_clone().unwrap());
            }

            let mut child = cmd.spawn().unwrap();
            console::wait(&mut child);
            let result = child.wait_with_output().unwrap();
            welcome::assert_quiet(&master);
            assert_eq!(result.status.code(), Some(2), "{args:?} {result:?}");
            assert!(result.stdout.is_empty());
            let usage = String::from_utf8(result.stderr).unwrap();
            assert!(!usage.contains('\x1b'));
            assert!(usage.contains("Usage: tho"), "{usage}");
        }
    }

    // A terminal does not turn a mistyped command into a question.
    for args in [
        &["unknown"][..],
        &["--unknown flag"],
        &["plan", FERRET, "x"],
    ] {
        let mut window = lab.open(args);
        window.message("error:");
        assert!(!window.exited());
    }

    let mut help = lab.open(&["--help"]);
    help.message("draft an investigation");
    assert!(help.exited());
    assert!(!lab.path(".tho").exists());
    lab.offline();
}
