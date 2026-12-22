//! Score one authorized block. The evaluator knows no forecasts or other blocks.

use serde::{Deserialize, Serialize};

use super::Cap;

pub(super) const LAUNCHES: usize = 26;
pub(super) const HEADER: &str = "origin,block,probe,seq,phase,pair,position,role,build,fixture,exit,complete,diagnostics,unique_bytes,wall_us,user_us,system_us,voluntary_switches,peak_rss_bytes";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Block {
    pub id: String,
    pub rows: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub(super) enum Measurement {
    Invalid(&'static str),
    Valid(Box<Scores>),
}

impl Measurement {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid",
            Self::Valid(scores) => scores.category,
        }
    }
}

#[derive(Debug, Serialize, PartialEq)]
pub(super) struct Scores {
    pub category: &'static str,
    pub counts: [usize; 3],
    pub all: Summary,
    pub stock_first: Summary,
    pub variant_first: Summary,
}

#[derive(Debug, Serialize, PartialEq)]
pub(super) struct Summary {
    pub saved_us: [Fraction; 3],
    pub wall_ratio: [Fraction; 3],
    pub label: &'static str,
}

// Launch counters fit u32. Cross products compare individual ratios exactly.
// The mean of the two middle ratios needs up to 65 bits before reduction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fraction(i128, i128);

impl Fraction {
    pub fn display_value(self) -> f64 {
        self.0 as f64 / self.1 as f64
    }

    fn mean(self, other: Self) -> Self {
        Self(self.0 * other.1 + other.0 * self.1, 2 * self.1 * other.1)
    }
}

impl std::fmt::Display for Fraction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (mut a, mut b) = (self.0.abs(), self.1);

        while b != 0 {
            (a, b) = (b, a % b);
        }

        write!(f, "{}", self.0 / a)?;

        if self.1 != a {
            write!(f, "/{}", self.1 / a)?;
        }

        Ok(())
    }
}

impl Serialize for Fraction {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

struct Launch {
    stock: bool,
    cpu: i128,
    wall: i128,
}

struct Pair {
    stock_first: bool,
    saved: Fraction,
    ratio: Fraction,
}

pub(super) fn evaluate(cap: Cap, block: &Block, schedule: &str) -> Measurement {
    if block.rows.len() != LAUNCHES || block.id.is_empty() {
        return Measurement::Invalid("incomplete or extra launch");
    }

    // The caller pins the complete schedule, including the two warm-ups.
    let launches: Result<Vec<_>, _> = schedule
        .lines()
        .skip(1)
        .zip(&block.rows)
        .map(|(slot, line)| launch(cap, &block.id, slot, line))
        .collect();

    let launches = match launches {
        Ok(rows) if rows.len() == LAUNCHES => rows,
        Ok(_) => return Measurement::Invalid("incomplete schedule"),
        Err(why) => return Measurement::Invalid(why),
    };

    let mut pairs = Vec::new();

    for pair in launches[2..].as_chunks::<2>().0 {
        let (stock, variant) = if pair[0].stock {
            (&pair[0], &pair[1])
        } else {
            (&pair[1], &pair[0])
        };

        pairs.push(Pair {
            stock_first: pair[0].stock,
            saved: Fraction(stock.cpu - variant.cpu, 1),
            ratio: Fraction(variant.wall, stock.wall),
        });
    }

    Measurement::Valid(Box::new(score(&pairs)))
}

fn launch(cap: Cap, id: &str, slot: &str, line: &str) -> Result<Launch, &'static str> {
    // The kit uses a fixed, unquoted CSV dialect with no embedded delimiters.
    let fields: Vec<_> = line.split(',').collect();

    if fields.len() != 19
        || fields[..3] != ["synthetic", id, cap.id()]
        || !fields[3..8].iter().copied().eq(slot.split(','))
    {
        return Err("wrong origin, block, probe or scheduled position");
    }

    let stock = fields[7] == "stock";

    let build = match (stock, cap) {
        (true, _) => "fake-stock-50",
        (false, Cap::Ten) => "fake-cap-10",
        (false, Cap::TwentyFive) => "fake-cap-25",
    };

    if fields[8..10] != [build, "fake-tree-a"] {
        return Err("wrong build or fixture");
    }

    if fields[10] != "0" {
        return Err("process failed");
    }

    if fields[11..14] != ["1", "0", "920346624"] {
        return Err("incomplete report, diagnostics or wrong allocated total");
    }

    let counter = |s: &str| {
        s.parse::<u32>()
            .map(i128::from)
            .map_err(|_| "invalid counter")
    };

    let wall = counter(fields[14])?;
    let cpu = counter(fields[15])? + counter(fields[16])?;
    counter(fields[17])?;
    counter(fields[18])?;

    if wall == 0 {
        return Err("nonpositive wall time");
    }

    Ok(Launch { stock, cpu, wall })
}

fn score(pairs: &[Pair]) -> Scores {
    let mut counts = [0; 3];

    for pair in pairs {
        let index = match category(pair.saved, pair.ratio) {
            "P" => 0,
            "L" => 1,
            _ => 2,
        };

        counts[index] += 1;
    }

    let all = summarize(pairs.iter());
    let stock_first = summarize(pairs.iter().filter(|p| p.stock_first));
    let variant_first = summarize(pairs.iter().filter(|p| !p.stock_first));
    let category = ["P", "L", "B"]
        .into_iter()
        .zip(counts)
        .find(|&(label, count)| {
            count >= 10 && stock_first.label == label && variant_first.label == label
        })
        .map_or("inconclusive", |(label, _)| label);

    Scores {
        category,
        counts,
        all,
        stock_first,
        variant_first,
    }
}

fn summarize<'a>(pairs: impl Iterator<Item = &'a Pair>) -> Summary {
    let (saved, ratios) = pairs.map(|p| (p.saved, p.ratio)).unzip();
    let saved_us = range(saved);
    let wall_ratio = range(ratios);
    let label = category(saved_us[1], wall_ratio[1]);

    Summary {
        saved_us,
        wall_ratio,
        label,
    }
}

fn range(mut values: Vec<Fraction>) -> [Fraction; 3] {
    // Only the 12 scheduled pairs or a six-pair order can reach this point.
    values.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
    let mid = values.len() / 2;
    [
        values[0],
        values[mid - 1].mean(values[mid]),
        values[values.len() - 1],
    ]
}

fn category(saved: Fraction, ratio: Fraction) -> &'static str {
    if saved.0 < 20_000 * saved.1 {
        "B"
    } else if 20 * ratio.0 > 21 * ratio.1 {
        "L"
    } else {
        "P"
    }
}
