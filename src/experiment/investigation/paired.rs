//! The rehearsal and the supervised owner score the same two alternating orders.
//! Only validated, complete warm-ups and trial pairs can reach this calculation.

use serde::Serialize;

pub(in crate::experiment) const MIN_SAVED_US: i128 = 20_000;
pub(in crate::experiment) const MAX_WALL_RATIO: (i128, i128) = (21, 20);
pub(in crate::experiment) const MIN_AGREEMENT: usize = 10;

#[derive(Debug, Serialize, PartialEq)]
pub(in crate::experiment) struct Scores {
    pub category: &'static str,
    pub counts: [usize; 3],
    pub all: Summary,
    pub stock_first: Summary,
    pub variant_first: Summary,
}

#[derive(Debug, Serialize, PartialEq)]
pub(in crate::experiment) struct Summary {
    pub saved_us: [Fraction; 3],
    pub wall_ratio: [Fraction; 3],
    pub label: &'static str,
}

// Launch counters fit u32. Cross products compare individual ratios exactly.
// The mean of the two middle ratios needs up to 65 bits before reduction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::experiment) struct Fraction(i128, i128);

impl Fraction {
    #[cfg(test)]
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

struct Pair {
    stock_first: bool,
    saved: Fraction,
    ratio: Fraction,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::experiment) struct Scan {
    pub stock: bool,
    pub cpu: i64,
    pub wall: u32,
}

pub(in crate::experiment) fn block(scans: &[Scan]) -> Option<Scores> {
    if scans.len() != 26 || scans.iter().any(|s| s.wall == 0 || s.cpu < 0) {
        return None;
    }

    let mut pairs = Vec::with_capacity(12);

    for (i, rows) in scans.as_chunks::<2>().0.iter().enumerate() {
        let stock_first = i == 0 || i % 2 == 1;

        if rows[0].stock != stock_first || rows[1].stock == stock_first {
            return None;
        }

        if i == 0 {
            continue;
        }

        let [a, b] = if stock_first {
            *rows
        } else {
            [rows[1], rows[0]]
        };

        pairs.push(Pair {
            stock_first,
            saved: Fraction(i128::from(a.cpu) - i128::from(b.cpu), 1),
            ratio: Fraction(i128::from(b.wall), i128::from(a.wall)),
        });
    }

    Some(score(&pairs))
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
            count >= MIN_AGREEMENT && stock_first.label == label && variant_first.label == label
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
    if saved.0 < MIN_SAVED_US * saved.1 {
        "B"
    } else if MAX_WALL_RATIO.1 * ratio.0 > MAX_WALL_RATIO.0 * ratio.1 {
        "L"
    } else {
        "P"
    }
}
