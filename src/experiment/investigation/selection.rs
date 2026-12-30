//! Exact predictions are the entire model. In particular, the selector has
//! no access to the reference, evaluator diagnostics or implementation.

use std::collections::BTreeMap;

pub(in crate::experiment) type Predictions = BTreeMap<String, BTreeMap<String, Vec<u8>>>;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::experiment) struct Decision {
    pub survivors: Vec<String>,
    pub contradicted_by: BTreeMap<String, String>,
    pub largest_groups: BTreeMap<String, usize>,
    pub selected: Option<String>,
}

// An observation is a probe ID and the verified output bytes. Keep the
// first contradiction even if a later observation would contradict it too.
pub(super) fn decide(predictions: &Predictions, observed: &[(&str, &[u8])]) -> Decision {
    let (survivors, contradicted_by) = classify(predictions, observed);

    let largest_groups = match observed {
        [(first, _)] if survivors.len() > 1 => scores(predictions, &survivors, Some(first)),
        _ => BTreeMap::new(),
    };

    decision(survivors, contradicted_by, largest_groups)
}

pub(in crate::experiment) fn classify(
    predictions: &Predictions,
    observed: &[(&str, &[u8])],
) -> (Vec<String>, BTreeMap<String, String>) {
    let mut survivors = Vec::new();
    let mut contradicted_by = BTreeMap::new();

    for (id, row) in predictions {
        if let Some((probe, _)) = observed
            .iter()
            .find(|(probe, actual)| row.get(*probe).map(Vec::as_slice) != Some(*actual))
        {
            contradicted_by.insert(id.clone(), (*probe).to_owned());
        } else {
            survivors.push(id.clone());
        }
    }

    (survivors, contradicted_by)
}

// The proposal follows the first observation. All rows compete on equal
// terms and only contain predictions for inputs still to be checked.
pub(in crate::experiment) fn choose(predictions: &Predictions) -> Decision {
    let survivors: Vec<_> = predictions.keys().cloned().collect();
    let largest_groups = scores(predictions, &survivors, None);
    decision(survivors, BTreeMap::new(), largest_groups)
}

fn decision(
    survivors: Vec<String>,
    contradicted_by: BTreeMap<String, String>,
    largest_groups: BTreeMap<String, usize>,
) -> Decision {
    let selected = largest_groups
        .iter()
        .filter(|&(_, size)| *size < survivors.len())
        .min_by_key(|&(probe, size)| (size, probe))
        .map(|(probe, _)| probe.clone());

    Decision {
        survivors,
        contradicted_by,
        largest_groups,
        selected,
    }
}

fn scores(
    predictions: &Predictions,
    survivors: &[String],
    first: Option<&str>,
) -> BTreeMap<String, usize> {
    let mut groups = BTreeMap::<&str, BTreeMap<&[u8], usize>>::new();

    for id in survivors {
        for (probe, bytes) in predictions[id]
            .iter()
            .filter(|(probe, _)| Some(probe.as_str()) != first)
        {
            *groups.entry(probe).or_default().entry(bytes).or_default() += 1;
        }
    }

    groups
        .into_iter()
        .filter_map(|(id, counts)| Some((id.to_owned(), counts.into_values().max()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix() -> Predictions {
        (0..6)
            .map(|i| {
                let row = [
                    ("first".to_owned(), vec![u8::from(i == 5)]),
                    ("same".to_owned(), vec![42]),
                    ("a".to_owned(), vec![u8::from(i == 0)]),
                    ("b".to_owned(), vec![i % 2]),
                ];
                (format!("h{i}"), BTreeMap::from(row))
            })
            .collect()
    }

    #[test]
    fn minimizes_the_worst_remaining_group_and_never_reuses_a_probe() {
        let predictions = matrix();
        let first = decide(&predictions, &[("first", &[0])]);
        assert_eq!(first.survivors.len(), 5);
        assert_eq!(first.contradicted_by["h5"], "first");
        assert_eq!(first.largest_groups["same"], 5);
        assert_eq!(first.largest_groups["a"], 4);
        assert_eq!(first.largest_groups["b"], 3);
        assert!(!first.largest_groups.contains_key("first"));
        assert_eq!(first.selected.as_deref(), Some("b"));

        let final_result = decide(&predictions, &[("first", &[0]), ("b", &[0])]);
        assert_eq!(final_result.survivors, ["h0", "h2", "h4"]);
        assert_eq!(final_result.contradicted_by["h5"], "first");
        assert_eq!(final_result.contradicted_by["h1"], "b");
        assert_eq!(final_result.selected, None);
    }

    #[test]
    fn only_disagreement_and_stable_ties_change_the_choice() {
        let original = matrix();
        let first: &[(&str, &[u8])] = &[("first", &[0])];
        let mut other = original.clone();

        for row in other.values_mut() {
            row.insert("b".into(), row["a"].clone());
        }

        assert_eq!(decide(&other, first).selected.as_deref(), Some("a"));

        for row in other.values_mut() {
            row.insert("b".into(), vec![0]);
        }

        assert_eq!(decide(&other, first).selected.as_deref(), Some("a"));

        for row in other.values_mut() {
            row.insert("a".into(), vec![0]);
        }

        assert_eq!(decide(&other, first).selected, None);
        assert_eq!(decide(&original, &[("first", &[1])]).survivors, ["h5"]);
        assert!(decide(&original, &[("first", &[2])]).survivors.is_empty());
    }

    #[test]
    fn opaque_renaming_and_reordering_preserve_the_unique_minimum() {
        let mut renamed = BTreeMap::new();

        for (i, (_, row)) in matrix().into_iter().rev().enumerate() {
            let mut probes = BTreeMap::new();

            for (id, key) in [("b", "m"), ("a", "z"), ("same", "x"), ("first", "w")] {
                probes.insert(key.to_owned(), row[id].clone());
            }

            renamed.insert(format!("n{i}"), probes);
        }

        let observed: &[(&str, &[u8])] = &[("w", &[0])];
        let expected = decide(&renamed, observed);
        assert_eq!(expected.selected.as_deref(), Some("m"));

        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| assert_eq!(decide(&renamed, observed), expected));
            }
        });
    }
}
