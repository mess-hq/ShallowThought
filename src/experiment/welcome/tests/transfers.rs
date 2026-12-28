use std::io::{self, Write};

use base64::prelude::{BASE64_STANDARD, Engine as _};

use super::*;
use crate::experiment::bundle::digest;

const SEAL: &[u8] = include_bytes!("../../../../assets/brand/exports/MESS-sunburst.png");

struct Partial {
    left: usize,
    bytes: Vec<u8>,
    failed: bool,
}

impl Write for Partial {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.left == 0 && !self.failed {
            self.failed = true;
            return Err(io::Error::other("interrupted transfer"));
        }

        let n = if self.failed {
            buf.len()
        } else {
            self.left.min(buf.len()).min(71)
        };

        self.left = self.left.saturating_sub(n);
        self.bytes.extend_from_slice(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.failed {
            return Err(io::Error::other("cleanup failed"));
        }

        Ok(())
    }
}

fn writing(out: &mut impl Write) -> impl FnMut(&str) -> io::Result<()> {
    |text| {
        out.write_all(text.as_bytes())?;
        out.flush()
    }
}

fn page(protocol: Protocol, pose: Portrait) -> Welcome {
    let mut display = screen(80, 24);
    display.native = Some(protocol);
    Welcome::fit(
        display,
        Some("Working in sweep"),
        "Question?",
        "Type a question",
        pose,
    )
    .unwrap()
}

#[test]
fn embedded_sources_match_the_product_manifest() {
    let manifest = include_str!("../../../../assets/brand/manifest.tsv");

    let verify = |path: &str, bytes: &[u8]| {
        let entry = manifest
            .lines()
            .find(|s| s.split('\t').next() == Some(path))
            .unwrap();
        let fields: Vec<_> = entry.split('\t').collect();
        assert_eq!(fields[2], bytes.len().to_string());
        assert_eq!(fields[3], digest(bytes));
    };

    verify(
        "poses.json",
        include_bytes!("../../../../assets/brand/poses.json"),
    );
    verify("exports/MESS-sunburst.png", SEAL);

    for pose in POSES {
        verify(&format!("exports/{}.png", pose.id), pose.png);
    }
}

#[test]
fn every_iterm_transfer_is_inline_complete_and_uses_the_reserved_cells() {
    for pose in POSES {
        let view = page(Protocol::Iterm, pose);
        let mut bytes = Vec::new();
        view.draw(writing(&mut bytes)).unwrap();
        let expected = [(pose.png, 8, 3, 16, 8), (SEAL, 6, 75, 4, 2)];
        let mut wire = String::new();

        for (png, up, left, width, height) in expected {
            wire.push_str(&format!(
                "\x1b7\x1b[{up}A\r\x1b[{left}C\x1b]1337;File=inline=1;size={};width={width};height={height};preserveAspectRatio=1:{}\x07\x1b8",
                png.len(), BASE64_STANDARD.encode(png)
            ));
        }

        view.retire(writing(&mut bytes)).unwrap();
        assert_eq!(bytes, wire.as_bytes());
    }
}

#[test]
fn every_kitty_chunk_is_quiet_and_only_owned_placements_are_retired() {
    for pose in POSES {
        let view = page(Protocol::Kitty, pose);
        let mut bytes = Vec::new();
        view.draw(writing(&mut bytes)).unwrap();
        let wire = String::from_utf8(bytes).unwrap();
        assert!(wire.contains("\x1b7\x1b[6A\r\x1b[75C\x1b_G"));
        let mut transfers = wire.split_terminator("\x1b8");
        let mut cleanup = String::new();

        for (png, cols, rows) in [(pose.png, 16, 8), (SEAL, 4, 2)] {
            check_chunks(transfers.next().unwrap(), png, cols, rows, &mut cleanup);
        }

        assert!(transfers.next().is_none());
        let mut retired = Vec::new();
        view.retire(writing(&mut retired)).unwrap();
        assert_eq!(retired, cleanup.as_bytes());
    }
}

fn check_chunks(transfer: &str, png: &[u8], cols: usize, rows: usize, cleanup: &mut String) {
    let mut chunks = transfer.split("\x1b_G").skip(1).peekable();
    let mut encoded = String::new();

    while let Some(part) = chunks.next() {
        let (header, payload) = part
            .strip_suffix("\x1b\\")
            .unwrap()
            .split_once(';')
            .unwrap();
        let more = u8::from(chunks.peek().is_some());
        let suffix = format!("q=2,m={more}");

        if encoded.is_empty() {
            let keys = header
                .strip_prefix("a=T,t=d,f=100,")
                .unwrap()
                .strip_suffix(&format!(",C=1,r={rows},c={cols},{suffix}"))
                .unwrap();
            let (number, placement) = keys.strip_prefix("I=").unwrap().split_once(",p=").unwrap();
            assert_ne!(number.parse::<u32>().unwrap(), 0);
            assert_ne!(placement.parse::<u32>().unwrap(), 0);
            cleanup.push_str(&format!("\x1b_Ga=d,d=N,{keys},q=2\x1b\\"));
        } else {
            assert_eq!(header, suffix);
        }

        assert!((1..=4096).contains(&payload.len()) && payload.len().is_multiple_of(4));

        if more == 1 {
            assert_eq!(payload.len(), 4096);
            assert!(!payload.contains('='));
        }

        encoded.push_str(payload);
    }

    assert_eq!(BASE64_STANDARD.decode(encoded).unwrap(), png);
}

#[test]
fn the_seal_and_label_share_a_center_across_cell_shapes() {
    // Two rows of 14 × 34 cells used to produce a five-column box.
    // Check the rendered square, including which axis controls its size.
    for (cw, ch, cols, rows) in [
        (14, 34, 4, 2),
        (10, 25, 4, 2),
        (10, 26, 4, 2),
        (10, 20, 4, 2),
        (10, 19, 4, 3),
        (10, 10, 2, 2),
    ] {
        for protocol in [Protocol::Iterm, Protocol::Kitty] {
            let mut display = screen(80, 24);
            display.native = Some(protocol);
            display.size.ws_xpixel = 80 * cw;
            display.size.ws_ypixel = 24 * ch;
            let view = Welcome::new(Some(display), Some("Working in sweep"), "Question?", "Next");
            let mut wire = Vec::new();
            view.draw(writing(&mut wire)).unwrap();
            let wire = String::from_utf8(wire).unwrap();
            let seal = wire.split("\x1b7").nth(2).unwrap();
            let up = 4 + rows;
            let movement = seal.strip_prefix(&format!("\x1b[{up}A\r\x1b[")).unwrap();
            let left = movement.split_once('C').unwrap().0.parse::<u16>().unwrap();

            let sizing = match protocol {
                Protocol::Iterm => format!(";width={cols};height={rows};preserveAspectRatio=1:"),
                Protocol::Kitty if cols * cw == rows * ch => format!(",C=1,r={rows},c={cols},q=2,"),
                Protocol::Kitty => format!(",C=1,c={cols},q=2,"),
            };

            assert!(seal.contains(&sizing), "{protocol:?} {cw} × {ch}");
            assert!(cols * cw <= rows * ch);

            let header = text(&view.header);
            let label = header.lines().nth(4).unwrap();
            assert_eq!(label, format!("{}MESS", " ".repeat(75)));
            assert_eq!(header.matches(MESS).count(), 1);
            let label_left = label.find(MESS).unwrap() as u16;
            assert_eq!(
                (2 * left + cols) * cw,
                (2 * label_left + MESS.len() as u16) * cw
            );
        }
    }
}

#[test]
fn crowded_headers_keep_the_portrait_and_inline_label_without_covering_text() {
    let long = "界".repeat(125);

    for (cols, height, workspace) in [
        (66, 20, "Working in sweep"),
        (80, 20, long.as_str()),
        (80, 6, "Working in sweep"),
    ] {
        let mut display = screen(cols, 24);
        display.size.ws_ypixel = 24 * height;
        display.native = Some(Protocol::Kitty);
        let view = Welcome::new(Some(display), Some(workspace), "Question?", "Next");
        let mut wire = Vec::new();
        view.draw(writing(&mut wire)).unwrap();
        view.retire(writing(&mut wire)).unwrap();
        let wire = String::from_utf8(wire).unwrap();
        assert_eq!(wire.matches("a=T,").count(), 1);
        assert_eq!(wire.matches("a=d,").count(), 1);
        let header = text(&view.header);
        let title = header.lines().find(|s| s.contains(TITLE)).unwrap();
        assert!(title.ends_with(MESS));
        assert!(header.contains(MINISTRY));
        assert!(
            header
                .split_whitespace()
                .collect::<String>()
                .contains(&workspace.replace(' ', ""))
        );
    }
}

#[test]
fn unsafe_geometry_and_invalid_inputs_fall_back_before_emission() {
    let mut display = screen(80, 24);
    display.native = Some(Protocol::Kitty);

    let test = |screen, png: &'static [u8]| {
        let pose = Portrait { png, ..IDLE };
        let view = Welcome::fit(screen, None, "Question?", "Action", pose).unwrap();
        assert!(view.images.is_none() && view.header.contains('█'));
    };

    test(display, b"not a PNG");
    test(display, &[0; 32 * 1024 + 1]);
    display.size.ws_ypixel = 0;
    display.size.ws_xpixel = 0;
    test(display, IDLE.png);
    display.size.ws_xpixel = 800;
    test(display, IDLE.png);
    display.size.ws_ypixel = 24 * 32;
    test(display, IDLE.png);

    // 10 by 19 px cells. A 16 by 8 kitty rectangle would stretch the art.
    display.size.ws_ypixel = 24 * 19;
    let view = Welcome::new(Some(display), None, "Question?", "Action");
    let mut wire = Vec::new();
    view.draw(writing(&mut wire)).unwrap();
    let wire = String::from_utf8(wire).unwrap();
    assert!(wire.contains(",r=8,q=2,") && wire.contains(",c=4,q=2,"));
}

#[test]
fn a_partial_upload_cancels_the_control_and_never_retries_or_loses_the_error() {
    for protocol in [Protocol::Iterm, Protocol::Kitty] {
        let view = page(protocol, IDLE);
        check_interruptions(&view);
    }
}

fn check_interruptions(view: &Welcome) {
    let mut complete = Vec::new();
    view.draw(writing(&mut complete)).unwrap();

    let first = complete.windows(2).position(|s| s == b"\x1b8").unwrap() + 2;
    let mut deletes = Vec::new();
    view.retire(|s| {
        deletes.push(s.to_owned());
        Ok::<(), io::Error>(())
    })
    .unwrap();

    for split in [0, 1, 127, 4630, first, first + 1, 7000, complete.len() - 1] {
        let mut out = Partial {
            left: split,
            bytes: vec![],
            failed: false,
        };
        let error = view.draw(writing(&mut out)).unwrap_err();
        assert_eq!(error.to_string(), "interrupted transfer");
        let mut expected = complete[..split].to_vec();
        let saving = split < 2 || (first..first + 2).contains(&split);
        expected.extend_from_slice(if saving {
            b"\x18"
        } else {
            b"\x18\x1b\\\x1b8\x1b[0m"
        });
        // The failing transfer aborts before prior placements retire.
        let attempted = usize::from(split >= 2) + usize::from(split >= first + 2);

        for delete in deletes.iter().take(attempted).rev() {
            expected.extend_from_slice(delete.as_bytes());
            expected.extend_from_slice(b"\x18\x1b\\");
        }

        assert_eq!(out.bytes, expected);
    }
}
