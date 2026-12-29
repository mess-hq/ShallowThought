//! Compact JSON with one final LF. Count the reader's wire fields with the
//! compact serializer, without constructing a check × observation matrix.

use std::collections::BTreeSet;

use super::{Check, Contract, Format, Object, Quantity, Response, Serialize, State, VERSION};

/// Only a validated declaration and the distinct IDs from each input matter.
/// Empty inputs can support only blocked checks. For every other input, each
/// check may cite the entire record, even when that would be a wrong answer.
pub(in super::super) fn compact_v1<'a>(
    contract: &Contract,
    records: impl Iterator<Item = &'a BTreeSet<String>>,
) -> Option<u64> {
    if contract.format != Format::QuantitiesV1 {
        return None;
    }

    let checks = u64::try_from(contract.checks.len()).ok()?;
    let envelope = width(&Response {
        version: VERSION,
        checks: Vec::new(),
    })?;
    // A nonempty declaration needs checks - 1 commas and one final LF.
    let mut empty = envelope.checked_add(checks)?;
    let mut supported = empty;

    for Object(required) in &contract.checks {
        let mut check = Check {
            name: required.name.clone(),
            state: State::Blocked,
            observations: Vec::new(),
            quantities: Vec::new(),
        };
        let blocked = width(&check)?;
        empty = empty.checked_add(blocked)?;

        // "holds" and "fails" have equal width. Keep explicit empty arrays
        // in both alternatives and all 20 bytes of i64::MIN including its sign.
        check.state = State::Holds;
        check.quantities = required
            .quantities
            .iter()
            .map(|Object(q)| {
                Object(Quantity {
                    name: q.name.clone(),
                    unit: q.unit.clone(),
                    value: i64::MIN,
                })
            })
            .collect();
        supported = supported.checked_add(blocked.max(width(&check)?))?;
    }

    let mut largest = None;

    for ids in records {
        let bytes = if ids.is_empty() {
            empty
        } else {
            // The two brackets were counted once in each check above.
            let citations = width(ids)?.checked_sub(2)?;
            supported.checked_add(citations.checked_mul(checks)?)?
        };

        largest = Some(bytes.max(largest.unwrap_or(0)));
    }

    largest
}

// Each temporary holds at most one check or one input's IDs, both bounded
// by the catalog. Escapes and multibyte text count exactly as written.
fn width(value: &impl Serialize) -> Option<u64> {
    u64::try_from(serde_json::to_vec(value).ok()?.len()).ok()
}
