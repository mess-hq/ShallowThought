//! These states are renderer fixtures. Only IDLE is linked into a live prompt.

mod transfers;

use rustix::termios::Winsize;
use unicode_width::UnicodeWidthStr;

use super::*;
use display::Protocol;

const POSES: [Portrait; 5] = [
    IDLE,
    Portrait {
        id: "investigating",
        png: include_bytes!("../../../assets/brand/exports/investigating.png"),
    },
    Portrait {
        id: "reviewing",
        png: include_bytes!("../../../assets/brand/exports/reviewing.png"),
    },
    Portrait {
        id: "concluded",
        png: include_bytes!("../../../assets/brand/exports/concluded.png"),
    },
    Portrait {
        id: "inconclusive",
        png: include_bytes!("../../../assets/brand/exports/inconclusive.png"),
    },
];

fn size(cols: u16, rows: u16) -> Winsize {
    Winsize {
        ws_col: cols,
        ws_row: rows,
        ws_xpixel: cols * 10,
        ws_ypixel: rows * 20,
    }
}

fn screen(cols: u16, rows: u16) -> Display {
    Display {
        size: size(cols, rows),
        color: Color::Rgb,
        blocks: true,
        native: None,
        explicit_cr: false,
        echoes_enter: true,
    }
}

fn text(styled: &str) -> String {
    let styled = styled.replace("\x1b[2J\x1b[H", "");
    let mut parts = styled.split("\x1b[");
    let mut text = parts.next().unwrap().to_owned();

    for part in parts {
        if let Some((rows, rest)) = part.split_once('B')
            && let Ok(rows) = rows.parse::<usize>()
        {
            text.push_str(&"\n".repeat(rows));
            text.push_str(rest);
            continue;
        }

        let (code, rest) = part.split_once('m').unwrap();
        assert!(code.chars().all(|c| c == ';' || c.is_ascii_digit()));
        text.push_str(rest);
    }

    assert!(!text.contains('\x1b'));
    text
}

#[test]
fn decoration_requires_a_known_terminal_and_the_only_override_is_plain() {
    let detect = |term: &str, ui: &str, no_color: &str| {
        Display::detect(size(80, 24), |k| match k {
            "TERM" => Some(term.into()),
            "THO_UI" => Some(ui.into()),
            "NO_COLOR" => Some(no_color.into()),
            "KITTY_WINDOW_ID" => Some("1".into()),
            _ => None,
        })
    };

    for term in ["", "dumb", "unrecognized", "xterm-not-a-terminal"] {
        assert!(detect(term, "rich", "").is_none());
    }

    assert!(detect("xterm-kitty", "plain", "1").is_none());

    for ui in ["", "PLAIN", "rich", "plain "] {
        assert_eq!(
            detect("xterm-kitty", ui, "").unwrap().native,
            Some(Protocol::Kitty)
        );
        let mono = detect("xterm-kitty", ui, "0").unwrap();
        assert_eq!(mono.color, Color::Mono);
        assert_eq!(mono.native, None);
        assert_eq!(detect("xterm-256color", ui, "").unwrap().native, None);
    }
}

#[test]
fn all_five_poses_keep_the_text_coordinates_and_meaning_without_color_or_images() {
    let status = [
        "Ready for a question",
        "Investigation running",
        "Plan under review",
        "Reject the change. Wide scans took longer.",
        "Inconclusive. Only seven pairs finished.",
    ];
    let mut seen = std::collections::BTreeSet::new();

    for (pose, state) in POSES.into_iter().zip(status) {
        let render =
            |display| Welcome::fit(display, Some("Working in sweep"), state, "Next", pose).unwrap();
        let mut display = screen(80, 24);
        let full = render(display);
        let header = text(&full.header);
        assert!(seen.insert(header.clone()));
        let rows: Vec<_> = header.lines().collect();
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[2].chars().skip(24).take(15).collect::<String>(), TITLE);
        assert!(rows[2].ends_with(MESS));
        assert!(rows[3].ends_with(MINISTRY));
        assert!(rows[5].ends_with("Working in sweep"));
        assert!(text(&full.question).contains(state));

        for transport in [Protocol::Iterm, Protocol::Kitty] {
            display.native = Some(transport);
            let native = render(display);
            assert!(native.images.is_some());
            assert_eq!(full.question, native.question);

            let mut expected = beside_art(&header);
            expected[2] = format!("  {TITLE}");
            expected[4] = format!("{}{MESS}", " ".repeat(75 - 22));
            assert_eq!(beside_art(&text(&native.header)), expected);
        }

        display.native = None;
        display.color = Color::Mono;
        let mono = render(display);
        assert!(!mono.header.contains("38;") && !mono.header.contains("48;"));
        assert_eq!(beside_art(&header), beside_art(&text(&mono.header)));
        assert_eq!(text(&full.question), text(&mono.question));
    }
}

fn beside_art(header: &str) -> Vec<String> {
    header
        .lines()
        .map(|line| line.chars().skip(22).collect())
        .collect()
}

#[test]
fn receipt_letters_are_one_cell_each_in_ink_on_paper_or_inverse_video() {
    let pose = POSES[4];
    assert_eq!(pose.id, "inconclusive");

    for color in [Color::Rgb, Color::Mono] {
        let mut display = screen(80, 24);
        display.color = color;
        let view = Welcome::fit(display, None, "Inconclusive.", "Next", pose).unwrap();
        let header = text(&view.header);

        let word = |line: usize, start, count| {
            header
                .lines()
                .nth(line)
                .unwrap()
                .chars()
                .skip(start)
                .take(count)
                .collect::<String>()
        };

        assert_eq!(word(6, 8, 2), "IT");
        assert_eq!(word(7, 6, 7), "DEPENDS");

        let letter = if color == Color::Mono {
            "\x1b[7mD\x1b[0m"
        } else {
            "\x1b[38;2;50;27;21;48;2;255;240;200mD\x1b[0m"
        };

        assert!(view.header.contains(letter));
    }
}

#[test]
fn hide_the_art_before_losing_words_or_actions() {
    let mut display = screen(48, 16);
    let unavailable = "Record unavailable. The evidence is missing.";
    let action = "Select another record.";
    let show = |screen| Welcome::new(Some(screen), None, unavailable, action);
    let compact = show(display);
    assert_eq!(compact.header.lines().count(), 6);
    assert!(compact.header.contains('█'));
    display.blocks = false;
    let small = show(display);
    assert!(!small.header.contains(['▄', '█', '▀']));
    assert!(small.header.contains(TITLE) && small.header.contains(MESS));
    assert_eq!(
        text(&compact.question).trim_end_matches('─'),
        text(&small.question)
    );
    assert!(small.question.contains(unavailable) && small.question.contains(action));

    for (cols, rows) in [(0, 0), (0, 24), (12, 80), (80, 4)] {
        let plain = show(screen(cols, rows));
        assert!(!plain.header.contains('\x1b') && !plain.question.contains('\x1b'));
    }
}

#[test]
fn wrapped_history_uses_the_gap_above_the_prompt_then_scrolls() {
    let greeting = "42.\n\nSorry. Force of habit.\n\nWhat was the question?";
    let id = "draft-0123456789abcdef0123456789abcdef";

    for cols in [35, 48, 80, 246] {
        let page = Welcome::new(Some(screen(cols, 28)), None, greeting, "Next");
        let header = text(&page.header);
        assert_eq!(
            header.lines().find(|l| l.ends_with(MESS)).unwrap().width(),
            usize::from(cols - 1)
        );

        for count in [0, 1, 2, 36] {
            let recent = vec![format!("Recent drafts\n{id}"); count];
            let content = text(&page.prompt(recent));
            let frame = format!("{header}{content}\n› ");
            let required = header.lines().count()
                + count * (id.len().div_ceil(usize::from(cols - 1)) + 2)
                + text(&page.question).lines().count()
                + 1;
            assert_eq!(frame.lines().count(), required.max(28));
            assert_eq!(frame.replace('\n', "").matches(id).count(), count);
            assert!(content.contains(greeting));
        }
    }
}

#[test]
fn escaped_cells_fit_even_when_a_word_is_wider_than_the_pane() {
    let name = "界e\u{301}".repeat(21);
    let place = format!("Working in {name}\t\x1b]52;bad\x07");
    let id = format!("draft-{}", "0".repeat(32));
    let record = format!("Recent drafts\n{id}  \u{009b}2J\t{name}");
    let greeting = "42.\n\nSorry. Force of habit.\n\nWhat was the question?";

    for cols in 23..=100 {
        let display = screen(cols, 30);
        let page = Welcome::new(Some(display), Some(&place), greeting, "Ask a question");
        let header = text(&page.header);
        let body = text(&page.prompt(vec![record.clone()]));
        assert!(!body.contains(['\u{009b}', '\t']));
        assert!(!header.contains(['\x07', '\t']));
        assert!(header.contains(MESS));

        for line in header.lines().chain(body.lines()) {
            assert!(line.width() < usize::from(cols), "{cols}: {line}");
        }

        assert!(body.replace('\n', "").contains(&id));
        assert!(body.contains(greeting));
    }
}
