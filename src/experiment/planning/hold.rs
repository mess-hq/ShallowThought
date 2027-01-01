//! Name what holds the one execution slot, for every kind of call.

pub(super) const REVIEW: &str = "review";
pub(super) const ROUND: &str = "perspectives";
pub(super) const PREPARATION: &str = "evaluator";

/// Only these four kinds use the planning owner's accounting operation.
pub(in crate::experiment) fn request_id(text: &str) -> bool {
    matches!(
        text.split_once('-'),
        Some(("proposal" | "review" | "round" | "prepare", key)) if super::hex(key, 32)
    )
}

/// Every ID names its kind of call. Only one can hold the slot.
pub(in crate::experiment) fn kind(id: &str) -> &'static str {
    match id.split_once('-') {
        Some(("review", _)) => REVIEW,
        Some(("round", _)) => ROUND,
        Some(("prepare", _)) => PREPARATION,
        Some(("qualification", _)) => "qualification",
        Some(("experiment", _)) => "experiment",
        _ => "planning",
    }
}

pub(in crate::experiment) fn experiment_busy(draft: &str, cancellable: bool) -> String {
    let next = if cancellable {
        " Cancellation can still be requested through a compatible client."
    } else {
        ""
    };

    format!(
        "An experiment for {draft} holds the execution slot. Find the proposal ID with tho history {draft}, then inspect the experiment evidence with tho history PROPOSAL_ID evidence.{next}"
    )
}

/// Why the owner cannot hand out the execution slot. A person resolves it
/// from the named draft, so every refusal says which one.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Hold {
    Unsettled {
        draft: String,
        proposal: String,
    },
    Unreadable {
        draft: Option<String>,
        reason: String,
    },
}

impl std::fmt::Display for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsettled { draft, proposal } => {
                let kind = kind(proposal);

                write!(
                    f,
                    "an unsettled {kind} call for {draft} holds the execution slot. Inspect tho history {draft} for request {proposal}. Check every outstanding process, possible disclosure and charges before accounting"
                )
            }
            Self::Unreadable { draft, reason } => {
                let subject = draft
                    .as_ref()
                    .map_or(String::new(), |d| format!(" for {d}"));
                write!(
                    f,
                    "cannot check planning history{subject} ({reason}). The execution slot stays blocked"
                )
            }
        }
    }
}
