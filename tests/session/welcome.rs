//! Real executable, simulated terminal capabilities. Keep these usable
//! with cargo test --release --test session welcome as well as debug builds.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use rustix::termios::{
    LocalModes, OptionalActions, OutputModes, Winsize, tcgetattr, tcsetattr, tcsetwinsize,
};

use super::*;

const KITTY: &[(&str, &str)] = &[("TERM", "xterm-kitty"), ("KITTY_WINDOW_ID", "7")];
const ITERM: &[(&str, &str)] = &[
    ("TERM_PROGRAM", "iTerm.app"),
    ("ITERM_SESSION_ID", "fixture"),
];

fn resize(tty: &File, cols: u16, rows: u16) {
    let size = Winsize {
        ws_col: cols,
        ws_row: rows,
        ws_xpixel: cols * 10,
        ws_ypixel: rows * 20,
    };
    tcsetwinsize(tty, size).unwrap();
}

fn start(lab: &Lab, hints: &[(&str, &str)]) -> (Window, File) {
    start_with(lab, hints, |_| {})
}

fn start_with(lab: &Lab, hints: &[(&str, &str)], configure: impl FnOnce(&File)) -> (Window, File) {
    let (master, slave) = console::terminal_pair();
    resize(&slave, 80, 24);
    configure(&slave);
    let child = launch(lab, hints, &slave, &slave);
    (
        Window {
            master,
            child,
            transcript: String::new(),
        },
        slave,
    )
}

fn launch(lab: &Lab, hints: &[(&str, &str)], input: &File, output: &File) -> Child {
    let mut cmd = Command::new(BIN);
    lab.configure(&mut cmd, &lab.path("tools"));
    cmd.env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .envs(hints.iter().copied())
        .stdin(input.try_clone().unwrap())
        .stdout(output.try_clone().unwrap())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn refresh_and_refusal_preserve_the_old_caret_when_enter_is_not_echoed_on_stdout() {
    let lab = Lab::new();

    for (width, translated) in [(35, true), (35, false), (80, true), (80, false)] {
        let (mut reader, output) = console::terminal_pair();
        resize(&output, width, 24);
        let mut modes = tcgetattr(&output).unwrap();
        modes.output_modes.set(OutputModes::ONLCR, translated);
        modes
            .local_modes
            .remove(LocalModes::ECHO | LocalModes::ECHONL);
        let (mut writer, input) = console::terminal_pair();
        let before = tcgetattr(&input).unwrap();
        let mut same = reader.try_clone().unwrap();
        let after_enter = if translated { "\r\n" } else { "\n" };

        for (sender, tty, echo) in [(&mut same, &output, false), (&mut writer, &input, true)] {
            modes.local_modes.set(LocalModes::ECHO, echo);
            tcsetattr(&output, OptionalActions::Now, &modes).unwrap();
            let mut child = launch(&lab, &[], tty, &output);
            let first = console::prompt(&mut reader, "MESS");
            sender.write_all(b"\n").unwrap();
            let refresh = console::prompt(&mut reader, "MESS");
            sender.write_all(b"\xff\n").unwrap();
            let refused = console::prompt(&mut reader, "not valid UTF-8");
            sender.write_all(b"q\n").unwrap();
            console::wait(&mut child);
            assert!(child.wait().unwrap().success());
            assert_eq!(tcgetattr(&input).unwrap().local_modes, before.local_modes);
            assert_eq!(tcgetattr(&output).unwrap().local_modes, modes.local_modes);
            assert_eq!(refresh, format!("{after_enter}{first}"));
            assert!(refused.starts_with("\r\nThat line") || refused.starts_with("\n\rThat line"));
        }
    }

    lab.offline();
}

#[cfg(target_os = "linux")]
#[test]
fn output_that_uppercases_control_sequences_gets_the_plain_transcript() {
    let lab = Lab::new();

    let launch = |ui: &str| {
        let settings = [KITTY, &[("THO_UI", ui)]].concat();
        let (mut window, tty) = start_with(&lab, &settings, |tty| {
            let mut modes = tcgetattr(tty).unwrap();
            modes
                .output_modes
                .insert(OutputModes::OPOST | OutputModes::OLCUC);
            tcsetattr(tty, OptionalActions::Now, &modes).unwrap();
        });
        let before = tcgetattr(&tty).unwrap();
        // This mode also transforms the bytes of the regular Unicode caret.
        let text = console::read_when(&mut window.master, |s| {
            s.contains("TO QUIT.") && s.ends_with(' ')
        });
        window.send(b"q\n");
        assert!(window.exited());
        assert_eq!(tcgetattr(&tty).unwrap().output_modes, before.output_modes);
        assert!(!text.contains('\x1b'));
        assert!(text.starts_with("SHALLOW THOUGHT\r\nMINISTRY"));
        text.split_once("TYPE A QUESTION").unwrap().1.to_owned()
    };

    assert_eq!(launch(""), launch("plain"));
    lab.offline();
}

#[test]
fn suppressed_carriage_returns_make_cursor_positioning_unreliable() {
    let lab = Lab::new();
    let (mut window, _tty) = start_with(&lab, KITTY, |tty| {
        let mut modes = tcgetattr(tty).unwrap();
        modes.output_modes = OutputModes::OPOST | OutputModes::ONOCR | OutputModes::ONLRET;
        tcsetattr(tty, OptionalActions::Now, &modes).unwrap();
    });
    assert!(!window.until(FRONT).contains('\x1b'));
    assert!(!window.enter("", FRONT).contains('\x1b'));
    window.quit();
    lab.offline();
}

#[test]
fn a_refresh_warning_and_refused_line_start_at_column_one_without_onlcr() {
    let lab = Lab::new();
    let (mut window, tty) = start_with(&lab, &[], |tty| {
        resize(tty, 35, 24);
        let mut modes = tcgetattr(tty).unwrap();
        modes.output_modes.remove(OutputModes::ONLCR);
        tcsetattr(tty, OptionalActions::Now, &modes).unwrap();
    });
    window.until("MESS");
    window.send(b"\nqueued\n");
    let refresh = console::prompt(&mut window.master, "ignored.");
    assert!(refresh.contains("\r\x1b[0m"));
    assert!(refresh.ends_with("ignored.\r\n\r\n› "));
    window.send(b"\xff\n");
    let refused = console::prompt(&mut window.master, "not valid UTF-8");
    assert!(refused.contains("\rThat line is not valid UTF-8"));
    assert!(refused.ends_with("\r\n› "));
    assert!(
        !tcgetattr(&tty)
            .unwrap()
            .output_modes
            .contains(OutputModes::ONLCR)
    );
    window.quit();
    assert!(!lab.path(".tho").exists());
    lab.offline();
}

#[test]
fn a_rich_welcome_clears_only_the_visible_pane_and_fills_it_after_resize() {
    let lab = Lab::new();
    let (mut window, tty) = start_with(&lab, ITERM, |tty| resize(tty, 246, 25));
    let first = window.until(FRONT);
    resize(&tty, 152, 41);
    let next = window.enter("", FRONT);

    for (frame, cols, rows) in [(first, 246, 25), (next, 152, 41)] {
        let clear = "\x1b[2J\x1b[H";
        assert_eq!(frame.matches(clear).count(), 1);
        assert!(!frame.contains("\x1b[3J"));
        let (_, page) = frame.split_once(clear).unwrap();
        assert!(page.contains("Shallow Thought"));
        let column = cols - 1 - "MESS".len();
        assert!(page.contains(&format!("\x1b[6A\r\x1b[{column}C\x1b]1337;")));
        assert_eq!(
            page.lines().nth(4).unwrap(),
            format!("{}MESS\x1b[0m", " ".repeat(column))
        );
        assert_eq!(page.matches('─').count(), cols - 1);
        let gap = rows - page.lines().count();
        assert!(page.contains(&format!("\x1b[{gap}B")));
        assert!(page.ends_with("\x1b[0m\n› "));
    }

    let help = window.enter("/help", "Nothing runs.");
    assert!(!help.contains("\x1b[2J"));
    window.quit();
    lab.offline();
}

#[test]
fn bare_tho_chooses_the_strongest_safe_presentation() {
    let lab = Lab::new();

    for (hints, marker) in [
        (KITTY, "\x1b_Ga=T"),
        (ITERM, "\x1b]1337;File=inline=1;"),
        (&[][..], "▀"),
        (&[("THO_UI", "")], "▀"),
        (&[("THO_UI", "rich")], "▀"),
        (&[("NO_COLOR", "1")], "█"),
        (&[("LC_ALL", "C")], "MESS"),
    ] {
        let (mut window, tty) = start(&lab, hints);
        let before = tcgetattr(&tty).unwrap();
        let text = window.until(FRONT);
        assert!(text.contains(marker) && text.contains("MESS"));
        assert!(text.starts_with("\x1b[0m\x1b[2J\x1b[H"));
        assert_eq!(text.matches("Shallow Thought").count(), 1);
        assert!(text.ends_with("\x1b[0m\n› "));
        window.send(b"q\n");
        assert!(window.exited());
        let after = tcgetattr(tty).unwrap();
        assert_eq!(after.input_modes, before.input_modes);
        assert_eq!(after.output_modes, before.output_modes);
        assert_eq!(after.local_modes, before.local_modes);
    }

    assert!(!lab.path(".tho").exists());
    lab.offline();
}

#[test]
fn the_executable_sends_both_complete_pngs_and_respects_the_ttys_line_endings() {
    let lab = Lab::new();
    let idle = include_bytes!("../../assets/brand/exports/idle.png");
    let seal = include_bytes!("../../assets/brand/exports/MESS-sunburst.png");

    for hints in [KITTY, ITERM] {
        let (mut window, tty) = start(&lab, hints);
        let text = window.until(FRONT);
        let mut images = text.split("\x1b7").skip(1);

        for expected in [idle.as_slice(), seal.as_slice()] {
            let transfer = images.next().unwrap().split_once("\x1b8").unwrap().0;
            let bytes = BASE64_STANDARD.decode(payload(transfer)).unwrap();
            assert!(bytes == expected);
        }

        assert!(images.next().is_none());
        let mut modes = tcgetattr(&tty).unwrap();
        modes.output_modes.remove(OutputModes::ONLCR);
        tcsetattr(&tty, OptionalActions::Now, &modes).unwrap();
        window.send(b"\n");
        let refreshed = console::prompt(&mut window.master, FRONT);
        assert!(refreshed.ends_with("\x1b[0m\r\n› "));
        assert_eq!(tcgetattr(&tty).unwrap().output_modes, modes.output_modes);
        window.quit();
    }

    lab.offline();
}

fn payload(transfer: &str) -> String {
    if let Some((_, file)) = transfer.split_once("\x1b]1337;File=inline=1;") {
        return file
            .split_once(':')
            .unwrap()
            .1
            .strip_suffix('\x07')
            .unwrap()
            .to_owned();
    }

    transfer
        .split("\x1b_G")
        .skip(1)
        .map(|chunk| {
            chunk
                .split_once(';')
                .unwrap()
                .1
                .strip_suffix("\x1b\\")
                .unwrap()
        })
        .collect()
}

#[test]
fn inherited_hints_do_not_enable_images_behind_a_multiplexer_or_with_no_color() {
    let lab = Lab::new();

    for hints in [KITTY, ITERM] {
        for (key, value) in [
            ("STY", "session"),
            ("TMUX", "pane"),
            ("KITTY_WINDOW_ID", "invalid"),
            ("SSH_TTY", "remote"),
            ("NO_COLOR", "1"),
            ("THO_UI", "plain"),
            ("TERM", "dumb"),
            ("TERM", "unknown"),
        ] {
            let settings = [hints, &[(key, value)]].concat();
            let (mut window, _tty) = start(&lab, &settings);
            let text = window.until(FRONT);
            assert!(!text.contains("\x1b_G") && !text.contains("\x1b]"));

            assert_fallback(key, &text);
            window.quit();
        }
    }

    lab.offline();
}

fn assert_fallback(key: &str, text: &str) {
    match key {
        "TERM" | "THO_UI" => assert!(!text.contains('\x1b')),
        "NO_COLOR" => {
            assert!(text.contains('█'));
            assert!(!text.contains("38;") && !text.contains("48;"));
        }
        _ => assert!(text.contains('▀')),
    }
}

#[test]
fn resize_waits_for_refresh_and_never_steals_the_question() {
    let lab = Lab::new();
    let (mut window, tty) = start(&lab, KITTY);
    assert!(window.until(FRONT).contains("\x1b_Ga=T"));
    resize(&tty, 48, 20);
    let compact = window.enter("", "MESS");
    assert_eq!(compact.matches("\x1b_Ga=d,d=N,").count(), 2);
    assert!(!compact.contains("\x1b_Ga=T") && compact.contains('█'));
    resize(&tty, 35, 24);
    let text = window.enter("", "MESS");
    assert!(!text.contains(['▀', '▄', '█']));
    resize(&tty, 0, 0);
    assert!(!window.enter("", FRONT).contains('\x1b'));
    resize(&tty, 80, 24);
    assert!(window.enter("", FRONT).contains("\x1b_Ga=T"));
    window.send(" Why 界".as_bytes());
    resize(&tty, 48, 12);
    let saved = window.enter(" now?\ng", MENU);
    assert!(saved.contains("Question  Why 界 now?"));
    assert!(saved.contains("lines after it were ignored"));
    assert_eq!(saved.matches("\x1b_Ga=d,d=N,").count(), 2);
    assert!(!saved.contains("Shallow Thought"));
    window.quit();
    lab.offline();
}
