//! The suites, the reviewed programs and their declared mappings. None of
//! these tests needs Go.

use std::collections::BTreeSet;

use serde_json::Value;

use super::domain::{By, checked};
use super::*;

fn plan(domain: &Domain) -> Value {
    serde_json::from_str(domain.plan.text).unwrap()
}

#[test]
fn every_suite_and_program_matches_its_pin() {
    for domain in &DOMAINS {
        let suite = domain.suite().unwrap();
        suite.controls().unwrap();
        assert_eq!(suite.plan_sha256(), domain.plan.sha256);
        assert!(domain.programs().unwrap().len() >= 3);
    }

    let source = DOMAINS[0].programs().unwrap()[0].source;
    let drifted = format!("{source}\n");
    assert!(matches!(
        checked(&drifted, &digest(source.as_bytes())),
        Err(Error::Drift)
    ));
}

/// The wrong programs keep every mapping that `prepare` asks of a draft.
/// Reading the mapping therefore cannot tell them from the correct one.
#[test]
fn right_and_wrong_programs_declare_every_plan_reference() {
    for domain in &DOMAINS {
        let comparisons = plan(domain)["comparisons"].as_array().unwrap().len();
        let mut wanted: BTreeSet<_> = (1..=comparisons)
            .flat_map(|i| {
                ["hold_fixed", "measure", "correctness"]
                    .map(|name| format!("plan.comparisons[{i}].{name}"))
            })
            .collect();
        wanted.insert("plan.stop".into());

        for program in domain.programs().unwrap() {
            let entry = program.entry;
            let named: BTreeSet<_> = entry.coverage.iter().map(|c| c.plan.clone()).collect();
            assert_eq!(named, wanted, "{} {}", domain.name, entry.name);
            assert!(!entry.claim.is_empty());

            for coverage in entry.coverage {
                match coverage.by {
                    By::Source { first, last } => {
                        assert!(1 <= first && first <= last);
                        assert!(last <= program.source.lines().count());
                    }
                    By::Owner { duty } => assert!(!duty.is_empty()),
                }
            }
        }
    }
}

#[test]
fn the_comparison_names_no_domain() {
    for source in [
        include_str!("../../src/experiment/controls/mod.rs"),
        include_str!("../../src/experiment/controls/contract.rs"),
        include_str!("../../src/experiment/controls/suite.rs"),
        include_str!("../../src/experiment/controls/compare.rs"),
        include_str!("../../src/experiment/controls/evidence.rs"),
        include_str!("../../src/experiment/controls/report.rs"),
    ] {
        let source = source.to_lowercase();

        for word in [
            "sweep",
            "gdu",
            "polling",
            "reversal",
            "mirror",
            "std::process",
        ] {
            assert!(!source.contains(word), "{word}");
        }
    }
}
