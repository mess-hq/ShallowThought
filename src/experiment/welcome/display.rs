//! Passive hints only. Neither dimension changes nor missing graphics
//! support should turn a watch into a foreground run or consume a keystroke.

use std::ffi::{OsStr, OsString};
use std::io::{stdin, stdout};

use rustix::fs::fstat;
use rustix::termios::{LocalModes, OutputModes, Winsize, tcgetattr, tcgetwinsize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Color {
    Mono,
    Indexed,
    Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Protocol {
    Iterm,
    Kitty,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::experiment) struct Display {
    pub(super) size: Winsize,
    pub(super) color: Color,
    pub(super) blocks: bool,
    pub(super) native: Option<Protocol>,
    pub(super) explicit_cr: bool,
    pub(super) echoes_enter: bool,
}

impl Display {
    /// Called only at the question prompt, after interactive dispatch.
    pub(in crate::experiment) fn current() -> Option<Self> {
        let size = tcgetwinsize(stdout()).ok()?;
        let mut display = Self::detect(size, |key| std::env::var_os(key))?;
        let modes = tcgetattr(stdout()).ok()?;
        let output = modes.output_modes;

        display.explicit_cr = !output.contains(OutputModes::OPOST | OutputModes::ONLCR);

        // ONLRET can reset the driver's column on LF without moving the
        // terminal's cursor. ONOCR then swallows the CR we need to send.
        if output.contains(OutputModes::OPOST | OutputModes::OCRNL)
            || (display.explicit_cr
                && output.contains(OutputModes::OPOST | OutputModes::ONLRET | OutputModes::ONOCR))
        {
            return None;
        }

        // Uppercasing the 'm' of a style reset would turn it into a
        // delete-lines command.
        #[cfg(target_os = "linux")]
        if output.contains(OutputModes::OPOST | OutputModes::OLCUC) {
            return None;
        }

        let same = fstat(stdin()).ok()?.st_rdev == fstat(stdout()).ok()?.st_rdev;
        display.echoes_enter = same && echoes_enter(modes.local_modes);

        // An inherited terminal ID can't describe a second output device.
        if !same {
            display.native = None;
        }

        Some(display)
    }

    pub(in crate::experiment) fn detect(
        size: Winsize,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Option<Self> {
        if env("THO_UI").as_deref() == Some(OsStr::new("plain"))
            || size.ws_col == 0
            || size.ws_row == 0
        {
            return None;
        }

        let term = env("TERM")?;
        let term = term.to_str()?;

        if !supported(term) {
            return None;
        }

        let set = |key: &str| env(key).is_some_and(|value| !value.is_empty());
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
            .into_iter()
            .find(|key| set(key))
            .and_then(&env);
        let blocks = locale.is_none_or(|value| {
            let name = value.to_string_lossy().to_ascii_lowercase();
            name.contains("utf-8") || name.contains("utf8")
        });
        let no_color = set("NO_COLOR");

        let native = if blocks && !no_color {
            protocol(term, &env)
        } else {
            None
        };

        let color = if no_color {
            Color::Mono
        } else if native.is_some()
            || term.ends_with("-direct")
            || matches!(
                env("COLORTERM").as_deref().and_then(OsStr::to_str),
                Some("truecolor" | "24bit")
            )
        {
            Color::Rgb
        } else if term.ends_with("256color") {
            Color::Indexed
        } else {
            Color::Mono
        };

        Some(Self {
            size,
            color,
            blocks,
            native,
            explicit_cr: false,
            echoes_enter: true,
        })
    }

    pub(super) fn width(self) -> usize {
        // Stay off the last column even with immediate wrap. Bound padding
        // independently of a potentially very large reported window size.
        usize::from(self.size.ws_col).saturating_sub(1).min(120)
    }

    pub(super) fn lines(self, text: String) -> String {
        if self.explicit_cr {
            // The echoed Enter before a refresh or refused line may
            // itself have left the cursor partway across the row.
            format!("\r{}", text.replace('\n', "\r\n"))
        } else {
            text
        }
    }
}

// A canonical tty can echo just the newline. With external line
// processing the driver forwards the bytes without echoing them.
fn echoes_enter(modes: LocalModes) -> bool {
    if modes.contains(LocalModes::EXTPROC) {
        return false;
    }

    if modes.contains(LocalModes::ICANON) {
        modes.intersects(LocalModes::ECHO | LocalModes::ECHONL)
    } else {
        // ECHOCTL can display the newline as ^J in noncanonical input.
        modes.contains(LocalModes::ECHO) && !modes.contains(LocalModes::ECHOCTL)
    }
}

fn supported(term: &str) -> bool {
    matches!(
        term,
        "xterm"
            | "xterm-color"
            | "xterm-256color"
            | "xterm-direct"
            | "xterm-kitty"
            | "xterm-ghostty"
            | "alacritty"
            | "alacritty-direct"
            | "foot"
            | "foot-direct"
            | "wezterm"
            | "rxvt-unicode"
            | "rxvt-unicode-256color"
            | "st-256color"
            | "linux"
            | "screen"
            | "screen-256color"
            | "screen-256color-bce"
            | "screen.xterm-256color"
            | "screen.xterm-kitty"
            | "tmux"
            | "tmux-256color"
    )
}

// A matching TERM and window identity are both required. An outer
// emulator's hints can survive a remote login or a nested terminal.
fn protocol(term: &str, env: impl Fn(&str) -> Option<OsString>) -> Option<Protocol> {
    let set = |key: &str| env(key).is_some_and(|value| !value.is_empty());

    if [
        "TMUX",
        "TMUX_PANE",
        "STY",
        "ZELLIJ",
        "ZELLIJ_SESSION_NAME",
        "SSH_TTY",
        "SSH_CLIENT",
        "SSH_CONNECTION",
        "MOSH_IP",
        "WEZTERM_PANE",
        "VTE_VERSION",
        "XTERM_VERSION",
        "KONSOLE_VERSION",
        "WT_SESSION",
        "VSCODE_PID",
        "INSIDE_EMACS",
    ]
    .into_iter()
    .any(set)
    {
        return None;
    }

    let program = env("TERM_PROGRAM").unwrap_or_default();

    match term {
        "xterm-256color" | "xterm" | "xterm-direct"
            if program == "iTerm.app" && set("ITERM_SESSION_ID") && !set("KITTY_WINDOW_ID") =>
        {
            Some(Protocol::Iterm)
        }
        "xterm-kitty" if (program.is_empty() || program == "kitty") && !set("ITERM_SESSION_ID") => {
            let id = env("KITTY_WINDOW_ID")?.to_str()?.parse::<u64>().ok()?;
            (id > 0).then_some(Protocol::Kitty)
        }
        _ => None,
    }
}
