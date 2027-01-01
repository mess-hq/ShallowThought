//! A correction revises the program only. The owner and the historical
//! reader locate the same parent in the already verified journal prefix.

use serde::{Deserialize, Serialize};

use super::{Basis, Error, Record, Request, Review, contract::Reply, invalid, record::damaged};
use crate::experiment::planning::review::contract::prose;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Correction {
    pub number: i64,
    pub submission_sha256: String,
    pub instruction: String,
}

#[derive(Clone, Serialize)]
pub(super) struct Amendment {
    pub correction: Correction,
    pub source: String,
}

impl Review {
    pub fn correction_parent(&self) -> Result<i64, Error> {
        let basis = self.preparation_basis()?;
        Ok(parent(&self.preparations.list, &basis)?.inputs.number)
    }

    pub fn failed_correction_parent(&self) -> Option<i64> {
        let latest = self.preparation(None)?;
        latest.inputs.correction.as_ref()?;

        if latest.held() || (latest.draft.is_some() && latest.counted()) {
            return None;
        }

        self.correction_parent().ok()
    }

    pub(super) fn author_request(&self, change: Option<&str>) -> Result<Request, Error> {
        if change.is_none() {
            self.check_prepare()?;
        }

        let request = Request::admissible(self)?;

        match change {
            Some(text) => request
                .amend(&self.preparations.list, &self.preparation_basis()?, text)?
                .bounded(),
            None => Ok(request),
        }
    }
}

impl Request {
    pub(super) fn amend(self, prior: &[Record], basis: &Basis, text: &str) -> Result<Self, Error> {
        if !prose(text) {
            return Err(invalid("use visible correction text up to 4096 bytes"));
        }

        let record = parent(prior, basis)?;
        let draft = record.draft.as_ref().ok_or_else(damaged)?;

        if self.version != record.version || self.binding() != record.inputs.binding.as_ref() {
            return Err(invalid("the original evaluator interface has changed"));
        }

        let reply = record
            .message()
            .and_then(|r| r.as_ref().ok())
            .and_then(|s| self.validate(s).ok());
        let Some(Reply::Evaluator(program)) = reply else {
            return Err(damaged());
        };

        self.with_amendment(Amendment {
            correction: Correction {
                number: record.inputs.number,
                submission_sha256: draft.submission_sha256.clone(),
                instruction: text.into(),
            },
            source: program.source,
        })
    }
}

fn parent<'a>(prior: &'a [Record], basis: &Basis) -> Result<&'a Record, Error> {
    // A failed replacement has no program to edit. It still supersedes
    // every earlier submission for qualification and experiment admission.
    let record = prior
        .iter()
        .rev()
        .find(|r| r.basis == *basis && r.counted() && r.draft.is_some());
    record.filter(|r| !r.held() && r.delivered() && r.inputs.generated.is_none()).ok_or_else(|| {
        invalid("correction requires a saved evaluator under the current approval. A design change requires withdrawal and a revised plan")
    })
}
