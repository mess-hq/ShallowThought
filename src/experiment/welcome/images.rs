//! Prepared direct transfers. The header has already scrolled into place
//! before any image is sent. Both transports return to the row below it.

use std::hash::{BuildHasher, RandomState};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use rustix::termios::Winsize;

use super::display::Protocol;
use super::{Art, Display, MESS};

const SEAL: &[u8] = include_bytes!("../../../assets/brand/exports/MESS-sunburst.png");
const CHUNK: usize = 4096;

pub(super) struct Images {
    portrait: Transfer,
    seal: Option<Transfer>,
}

impl Images {
    pub(super) fn prepare(display: Display, portrait: &'static [u8]) -> Option<Self> {
        let protocol = display.native?;

        // iTerm2 can preserve the aspect ratio in a fixed box. Kitty
        // would stretch to fill that box, or exceed it with unbounded
        // width, if we have no way to measure the cells.
        if protocol == Protocol::Kitty && display.size.ws_xpixel == 0 {
            return None;
        }

        let side = Square::portrait(display.size)?;
        let left = Art::Full.cols().checked_sub(side.cols)? / 2;
        Some(Self {
            portrait: Transfer::new(protocol, portrait, side, left, 0)?,
            seal: None,
        })
    }

    /// Return the column for MESS on the line immediately below the seal.
    pub(super) fn add_seal(
        &mut self,
        display: Display,
        row: usize,
        first_free: usize,
    ) -> Option<usize> {
        let left = display.width().checked_sub(MESS.len())?;

        if left < first_free {
            return None;
        }

        let side = Square::seal(display.size)?;
        let col = left + (MESS.len() - side.cols) / 2;
        let top = (row + 2).checked_sub(side.rows)?;
        self.seal = Some(Transfer::new(display.native?, SEAL, side, col, top)?);
        Some(left)
    }

    pub(super) fn draw<E>(&self, mut send: impl FnMut(&str) -> Result<(), E>) -> Result<(), E> {
        self.portrait.draw(&mut send)?;

        let Some(seal) = &self.seal else {
            return Ok(());
        };

        // The interrupted transfer cleans up after itself. Only the
        // portrait can already be on screen when a seal fails.
        seal.draw(&mut send).inspect_err(|_| {
            let _ = self.portrait.retire(&mut send);
        })
    }

    pub(super) fn retire<E>(&self, mut send: impl FnMut(&str) -> Result<(), E>) -> Result<(), E> {
        let result = self.portrait.retire(&mut send);

        if let Some(seal) = &self.seal {
            // Try both cleanups, keeping the first failure.
            return result.and(seal.retire(&mut send));
        }

        result
    }
}

struct Transfer {
    paint: String,
    remove: String,
}

impl Transfer {
    fn new(
        protocol: Protocol,
        png: &'static [u8],
        side: Square,
        col: usize,
        row: usize,
    ) -> Option<Self> {
        if png.len() > 32 * 1024 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }

        let mut image = Self {
            paint: String::new(),
            remove: String::new(),
        };
        let up = Art::Full.rows() - row;
        image.paint.push_str(&format!("\x1b[{up}A\r"));

        if col != 0 {
            image.paint.push_str(&format!("\x1b[{col}C"));
        }

        let data = BASE64_STANDARD.encode(png);

        match protocol {
            Protocol::Iterm => image.paint.push_str(&format!(
                "\x1b]1337;File=inline=1;size={};width={};height={};preserveAspectRatio=1:{data}\x07",
                png.len(), side.cols, side.rows
            )),
            Protocol::Kitty => image.kitty(side, &data),
        }

        image.paint.push_str("\x1b8");
        Some(image)
    }

    fn draw<E>(&self, send: &mut impl FnMut(&str) -> Result<(), E>) -> Result<(), E> {
        // Save only after the ordinary scrollback rows exist. iTerm2 moves
        // to the last image row, and may also ignore a disabled inline image.
        send("\x1b7").inspect_err(|_| {
            let _ = send("\x18");
        })?;

        if let Err(error) = send(&self.paint) {
            // Cancel an unfinished control string. Never continue a broken
            // upload or let a cleanup error mask the original write failure.
            let _ = send("\x18\x1b\\\x1b8\x1b[0m");
            let _ = self.retire(send);
            return Err(error);
        }

        Ok(())
    }

    fn retire<E>(&self, send: &mut impl FnMut(&str) -> Result<(), E>) -> Result<(), E> {
        // iTerm2 writes ordinary scrollback cells. There is no live overlay
        // to delete, and erasing rows would destroy unrelated terminal text.
        if self.remove.is_empty() {
            return Ok(());
        }

        send(&self.remove).inspect_err(|_| {
            let _ = send("\x18\x1b\\");
        })
    }

    fn kitty(&mut self, side: Square, data: &str) {
        // I allocates a new image even when another app has used the same
        // number. Address only our newest number AND placement on removal.
        let nonce = RandomState::new().hash_one(());
        let number = (nonce as u32).max(1);
        let placement = ((nonce >> 32) as u32).max(1);
        let keys = format!("I={number},p={placement}");
        self.remove
            .push_str(&format!("\x1b_Ga=d,d=N,{keys},q=2\x1b\\"));

        // Kitty stretches to fill both dimensions. Give it only the
        // controlling axis when the other one includes a partial cell.
        let sizing = match side.fit {
            Fit::Exact => format!("r={},c={}", side.rows, side.cols),
            Fit::Height => format!("r={}", side.rows),
            Fit::Width => format!("c={}", side.cols),
        };

        let mut first = format!("a=T,t=d,f=100,{keys},C=1,{sizing},");

        // RFC 4648 output is ASCII. Continuations may specify only m and q.
        for start in (0..data.len()).step_by(CHUNK) {
            let end = (start + CHUNK).min(data.len());
            let more = u8::from(end != data.len());
            self.paint.push_str(&format!(
                "\x1b_G{first}q=2,m={more};{}\x1b\\",
                &data[start..end]
            ));
            first.clear();
        }
    }
}

enum Fit {
    Exact,
    Height,
    Width,
}

struct Square {
    cols: usize,
    rows: usize,
    fit: Fit,
}

impl Square {
    fn portrait(size: Winsize) -> Option<Self> {
        let (width, height) = cell_ratio(size)?;
        let rows = Art::Full.rows();
        let pixels = height * rows as u64;
        Some(Self {
            cols: pixels.div_ceil(width) as usize,
            rows,
            fit: if pixels.is_multiple_of(width) {
                Fit::Exact
            } else {
                Fit::Height
            },
        })
    }

    fn seal(size: Winsize) -> Option<Self> {
        // Fit the square to the label's width. A wider image box can
        // leave all its padding on the right. In short cells we can use
        // one blank row above the title or center a two-column square.
        let (width, height) = cell_ratio(size)?;

        let cols = [MESS.len(), 2]
            .into_iter()
            .find(|&cols| width * cols as u64 <= 3 * height)?;
        let pixels = width * cols as u64;
        Some(Self {
            cols,
            rows: pixels.div_ceil(height) as usize,
            fit: if pixels.is_multiple_of(height) {
                Fit::Exact
            } else {
                Fit::Width
            },
        })
    }
}

fn cell_ratio(size: Winsize) -> Option<(u64, u64)> {
    // Keep fractional cell sizes until the final division. With no pixel
    // measurements, iTerm2 uses the kit's conventional 1:2 box.
    match (size.ws_xpixel, size.ws_ypixel) {
        (0, 0) => Some((1, 2)),
        (x, y) if x >= size.ws_col && y >= size.ws_row => Some((
            u64::from(x) * u64::from(size.ws_row),
            u64::from(y) * u64::from(size.ws_col),
        )),
        _ => None,
    }
}
