//! One opening line per session. It is decoration, so it never reaches a
//! brief, a saved definition, a diagnostic or anything a script reads.

use std::hash::{BuildHasher, RandomState};

pub(super) const BANNER: &str = "Shallow Thought\nMinistry of Extremely Serious Science";

const LINES: [&str; 16] = [
    "What shall we overthink today?",
    "What requires further investigation?",
    "What are we pretending to understand today?",
    "Please state the nature of your scientific emergency.",
    "What matter requires the Ministry's attention?",
    "What warrants an inquiry of questionable necessity?",
    "What would you like formally investigated and excessively documented?",
    "Which previously settled matter shall we reopen today?",
    "What seems to be the problem this time?",
    "What worked yesterday?",
    "Which assumption has betrayed you today?",
    "What have you already tried, and why didn't it work?",
    "Which conclusion shall we reach prematurely today?",
    "What would you like a second, shallower opinion on?",
    "What appears to be working despite all reasonable expectations?",
    "Shall we introduce some uncertainty into an otherwise perfectly good day?",
];
const RARE: &str = "42.\n\nSorry. Force of habit.\n\nWhat was the question?";
const RARITY: u64 = 100;

/// An unpredictable number is enough here. Nothing depends on its quality.
pub(super) fn draw() -> u64 {
    RandomState::new().hash_one(BANNER)
}

/// The same draw and previous line always give the same greeting.
pub(super) fn choose(draw: u64, previous: Option<&str>) -> &'static str {
    if draw.is_multiple_of(RARITY) && previous != Some(RARE) {
        return RARE;
    }

    let fresh: Vec<_> = LINES
        .into_iter()
        .filter(|line| Some(*line) != previous)
        .collect();
    fresh[(draw / RARITY) as usize % fresh.len()]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_line_is_reachable_and_the_previous_one_is_avoided() {
        let common = |previous| -> BTreeSet<_> {
            (0..64)
                .map(|n| choose(n * RARITY + 1, previous))
                .collect::<BTreeSet<_>>()
        };

        assert_eq!(common(None), LINES.into());

        for line in LINES {
            let others = common(Some(line));
            assert!(!others.contains(line) && others.len() == LINES.len() - 1);
        }

        assert_eq!(choose(0, None), RARE);
        assert_eq!(choose(RARITY, Some(LINES[0])), RARE);
        assert_ne!(choose(0, Some(RARE)), RARE);
    }
}
