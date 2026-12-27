//! One terminal cell for two samples, with the terminal's own paper in
//! every transparent half. The portable frame and the PNG share a slot.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Art, Color, RESET};

const GRIDS: &str = include_str!("../../../assets/brand/poses.json");

#[derive(Deserialize)]
struct Grids<'a> {
    #[serde(borrow)]
    palette: BTreeMap<char, &'a str>,
    #[serde(rename = "monoInk")]
    ink: &'a str,
    frames: BTreeMap<&'a str, Vec<&'a str>>,
    compact: Vec<&'a str>,
}

impl Grids<'_> {
    fn cell(&self, line: &mut String, top: char, bottom: char, color: Color) -> Option<()> {
        let (glyph, ink, paper) = match (self.sample(top, color), self.sample(bottom, color)) {
            ('.', '.') => {
                line.push(' ');
                return Some(());
            }
            (letter, _) if letter.is_ascii_uppercase() && bottom == 'p' => (letter, 'k', 'p'),
            ('.', lower) => ('▄', lower, '.'),
            (upper, lower) if upper == lower => ('█', upper, lower),
            (upper, lower) => ('▀', upper, lower),
        };

        if color == Color::Rgb {
            line.push_str(&self.style(ink, paper)?);
            line.push(glyph);
            line.push_str(RESET);
        } else if glyph.is_ascii_uppercase() {
            // Keep each receipt letter in one cell even without color.
            line.push_str("\x1b[7m");
            line.push(glyph);
            line.push_str(RESET);
        } else {
            line.push(glyph);
        }

        Some(())
    }

    fn sample(&self, key: char, color: Color) -> char {
        if color == Color::Rgb || key.is_ascii_uppercase() {
            key
        } else if self.ink.contains(key) {
            'k'
        } else {
            '.'
        }
    }

    fn style(&self, ink: char, paper: char) -> Option<String> {
        let mut style = format!("\x1b[38;2;{}", self.rgb(ink)?);

        if paper != '.' {
            style.push_str(&format!(";48;2;{}", self.rgb(paper)?));
        }

        style.push('m');
        Some(style)
    }

    fn rgb(&self, key: char) -> Option<String> {
        let hex = self.palette.get(&key)?.strip_prefix('#')?;
        let value = u32::from_str_radix(hex, 16).ok()?;
        let [_, red, green, blue] = value.to_be_bytes();
        Some(format!("{red};{green};{blue}"))
    }
}

pub(super) fn render(art: Art, id: &str, color: Color) -> Option<Vec<String>> {
    let grids: Grids<'_> = serde_json::from_str(GRIDS).ok()?;

    let samples = match art {
        Art::Full => grids.frames.get(id)?,
        Art::Compact => &grids.compact,
        Art::None => return None,
    };

    if samples.len() != art.rows() * 2
        || !samples
            .iter()
            .all(|row| row.is_ascii() && row.len() == art.cols())
    {
        return None;
    }

    samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let mut line = String::new();

            for (top, bottom) in pair[0].chars().zip(pair[1].chars()) {
                grids.cell(&mut line, top, bottom, color)?;
            }

            Some(line)
        })
        .collect()
}
