//! Independent answers use the existing declaration and answer rules.
//! This boundary has no suite, case identity or author expectations.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::{Answers, Check, Contract, Format, Object, Quantity, State};

/// The reviewer schema requires an explicit array even when it is empty.
/// Keep the original evaluator and case encodings unchanged.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Derived {
    name: String,
    state: State,
    observations: Vec<String>,
    quantities: Vec<Object<Quantity>>,
}

/// The declaration and synthetic observation IDs suffice. This interface
/// deliberately has no access to a suite or expected answers.
pub(in crate::experiment) fn admit_answers(
    declaration: &str,
    checks: Vec<Object<Derived>>,
    ids: &BTreeSet<String>,
) -> Result<Answers, String> {
    let checks: Vec<_> = checks
        .into_iter()
        .map(|Object(c)| {
            Object(Check {
                name: c.name,
                state: c.state,
                observations: c.observations,
                quantities: c.quantities,
            })
        })
        .collect();
    Contract::read(declaration, &Format::QuantitiesV1)?.admit(&checks, ids)
}
