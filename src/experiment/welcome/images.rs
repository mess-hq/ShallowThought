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

        let side = Square::fit(display.size, Art::Full.rows())?;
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
        let side = Square::fit(display.size, 2)?;
        let width = side.cols.max(MESS.len());
        let left = display.width().checked_sub(width)?;

        if left < first_free {
            return None;
        }

        // A square normally spans four columns. Center the narrower item
        // to the nearest cell when the terminal reports a different ratio.
        let col = left + (width - side.cols).div_ceil(2);
        self.seal = Some(Transfer::new(display.native?, SEAL, side, col, row)?);
        Some(left + (width - MESS.len()) / 2)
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
        // Specifying both dimensions stretches the PNG at fractional cell
        // ratios. In that case let kitty infer width from the row count.
        let mut first = format!("a=T,t=d,f=100,{keys},C=1,r={},", side.rows);

        if side.exact {
            first.push_str(&format!("c={},", side.cols));
        }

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

struct Square {
    cols: usize,
    rows: usize,
    exact: bool,
}

impl Square {
    fn fit(size: Winsize, rows: usize) -> Option<Self> {
        // iTerm2 can center the image in the kit's conventional 1:2
        // box even if the PTY exposes only rows and columns.
        let (width, height) = match (size.ws_xpixel, size.ws_ypixel) {
            (0, 0) => (1, 2),
            (x, y) if x >= size.ws_col && y >= size.ws_row => (
                u64::from(x) * u64::from(size.ws_row),
                u64::from(y) * u64::from(size.ws_col),
            ),
            _ => return None,
        };

        let pixels = height * rows as u64;
        Some(Self {
            cols: pixels.div_ceil(width) as usize,
            rows,
            exact: pixels.is_multiple_of(width),
        })
    }
}
