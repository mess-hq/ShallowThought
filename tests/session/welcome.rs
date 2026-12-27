//! Set the size before spawning so selection sees the intended terminal.
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::termios::{LocalModes, Winsize, tcgetattr, tcsetwinsize};

use super::*;

pub(super) fn resize(tty: &File, columns: u16, rows: u16) {
    let size = Winsize {
        ws_col: columns,
        ws_row: rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(tty, size).unwrap();
}

// Keep the slave open while inspecting the master so a hangup cannot
// masquerade as readable output.
pub(super) fn assert_quiet(master: &File) {
    let mut fds = [PollFd::new(master, PollFlags::IN)];
    assert_eq!(poll(&mut fds, Some(&Timespec::default())).unwrap(), 0);
}

fn open(lab: &Lab, term: &str, ui: Option<&str>, mono: Option<&str>) -> (Window, File, LocalModes) {
    let (master, tty) = console::terminal_pair();
    resize(&tty, 80, 24);
    let modes = tcgetattr(&tty).unwrap().local_modes;
    let mut cmd = Command::new(BIN);
    lab.configure(&mut cmd, &lab.path("tools"));
    cmd.env("TERM", term).env("THO_HOME", lab.path(".tho"));

    if let Some(value) = ui {
        cmd.env("THO_UI", value);
    }

    if let Some(value) = mono {
        cmd.env("NO_COLOR", value);
    }

    let child = cmd
        .stdin(tty.try_clone().unwrap())
        .stdout(tty.try_clone().unwrap())
        .spawn()
        .unwrap();
    let window = Window {
        master,
        child,
        transcript: String::new(),
    };
    (window, tty, modes)
}

#[test]
fn only_plain_overrides_automatic_selection() {
    let lab = Lab::new();
    let term = "xterm-256color";

    for (terminal, ui, mono, rich, color) in [
        (term, None, None, true, true),
        (term, Some(""), Some(""), true, true),
        (term, Some("other"), None, true, true),
        (term, None, Some("0"), true, false),
        (term, Some("plain"), None, false, false),
        (term, Some("plain"), Some("1"), false, false),
        ("xterm", None, None, true, false),
        ("dumb", None, None, false, false),
        ("xterm-unknown", Some("rich"), None, false, false),
    ] {
        let (mut window, tty, modes) = open(&lab, terminal, ui, mono);
        let text = window.until("Working in sweep");
        assert_eq!(text.contains("/help  Commands"), rich, "{text}");
        assert_eq!(text.contains('─'), rich);
        assert_eq!(text.contains('\x1b'), color);
        assert_eq!(
            text.contains("\x1b[1;38;5;208mShallow Thought\x1b[0m"),
            color
        );
        assert!(text.ends_with("\n› "));
        assert_eq!(tcgetattr(&tty).unwrap().local_modes, modes);
        // Keep the master open until the final attribute check.
        window.send(b"q\n");
        assert!(window.exited());
        assert_eq!(tcgetattr(&tty).unwrap().local_modes, modes);
        assert!(!lab.path(".tho").exists());
    }

    lab.offline();
}

#[test]
fn resizing_at_the_prompt_keeps_typed_text_and_drops_early_replies() {
    let lab = Lab::new();
    let (mut window, tty, _) = open(&lab, "xterm-256color", None, None);
    window.until("/help  Commands");

    for (columns, rows) in [(48, 12), (0, 0)] {
        resize(&tty, columns, rows);
        let plain = window.enter("", FRONT);
        assert!(!plain.contains(['\x1b', '─']));
    }

    resize(&tty, 80, 24);
    window.enter("", "/help  Commands");
    window.send(b" /open ");
    window.message("/open ");
    resize(&tty, 48, 12);
    window.send("界 café?\ng\nq\nunfinished".as_bytes());
    let saved = window.until(MENU);
    assert!(saved.contains("lines after it were ignored"), "{saved}");
    assert!(saved.contains("Question  /open 界 café?\n"));
    assert!(!saved.contains("Shallow Thought"));
    window.quit();
    assert!(
        lab.reopen(&id(&saved))
            .quit()
            .contains("Question  /open 界 café?\n")
    );
    lab.offline();
}
