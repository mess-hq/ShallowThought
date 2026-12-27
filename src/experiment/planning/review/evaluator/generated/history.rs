//! Recover the active design and each counted result from the verified
//! prefix. A retry appends an attempt. It never edits the successful one.

use serde::{Deserialize, Serialize};

use super::{
    super::{
        Basis, Error, Record, Request,
        contract::{Assignment, Validation},
        invalid,
        record::damaged,
    },
    Product, Stage,
    cases::Mapping,
    validation::Admission,
};
use crate::experiment::{
    controls::Format,
    planning::{digest, hash, review::attempt::Attempt},
    reviewed_controls::Public,
};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Products {
    pub settings_changed: bool,
    pub receipts: [Option<String>; 2],
    pub contract: Option<Frozen>,
    pub proposed: Option<Mapping>,
    pub second: Option<Attempt<Validation>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Admission>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Frozen {
    pub binding: Binding,
    pub files: Public<String>,
}

impl Frozen {
    pub fn derive(record: &Record, request: &Request) -> Result<Option<Self>, Error> {
        if request.role != Assignment::ContractDesigner {
            return Ok(None);
        }

        let Some(Ok(text)) = record.message() else {
            return Ok(None);
        };
        let Ok(Product::Contract(files)) = Product::read(request, text) else {
            return Ok(None);
        };
        let binding = Binding {
            origin: Origin::Generated,
            version: 1,
            designer: record.inputs.id.clone(),
            submission_sha256: record.submission_digest()?,
            plan_content_sha256: hash(&request.authoring().map_err(|_| damaged())?.plan)?,
            declaration_sha256: digest(files.declaration.as_bytes()),
            guide_sha256: digest(files.guide.as_bytes()),
            format: files.format.clone(),
        };
        Ok(Some(Self { binding, files }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Binding {
    origin: Origin,
    version: u32,
    designer: String,
    pub submission_sha256: String,
    plan_content_sha256: String,
    pub declaration_sha256: String,
    pub guide_sha256: String,
    format: Format,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Origin {
    Generated,
}

#[derive(Default)]
pub(in super::super) struct History<'a> {
    pub design: Option<&'a Record>,
    pub evaluator: Option<&'a Record>,
    pub controls: Option<&'a Record>,
    pub validation: Option<&'a Record>,
    pub attempted: bool,
}

impl<'a> History<'a> {
    pub fn of(list: &'a [Record], basis: &Basis) -> Self {
        let mut history = Self::default();

        for record in list.iter().filter(|r| r.basis == *basis) {
            let stage = record.inputs.stage();

            if stage == Some(Stage::Design) {
                history = Self {
                    design: Some(record),
                    ..Self::default()
                };
                continue;
            }

            if stage == Some(Stage::Validate) {
                history.validation = Some(record);
                continue;
            }

            history.attempted |= stage.is_some();

            if record.counted() && record.draft.is_some() {
                history.evaluator = Some(record);
            }

            if record.proposed().is_some() && record.control_attempt().is_some_and(|a| !a.late) {
                history.controls = Some(record);
            }
        }

        history
    }

    pub fn contract(&self) -> Option<&'a Frozen> {
        let record = self.design.filter(|r| r.counted())?;
        record.products.as_ref()?.contract.as_ref()
    }

    /// Even when both authors failed, a recovery code buys only one call.
    pub fn next(&self, redesign: bool) -> Result<Option<Stage>, Error> {
        if redesign {
            if self.design.is_none() || self.evaluator.is_some() || self.controls.is_some() {
                return Err(invalid(
                    "redesign needs a previous proposal and no counted author work",
                ));
            }

            return Ok(Some(Stage::Design));
        }

        if self.contract().is_none() {
            return Ok(self.evaluator.is_none().then_some(Stage::Design));
        }

        Ok(match (self.evaluator, self.controls) {
            (Some(r), None) if r.version == 3 => Some(Stage::Controls),
            (Some(_), _) => None,
            (None, _) if self.attempted => Some(Stage::Evaluator),
            (None, _) => Some(Stage::Both),
        })
    }

    pub fn request(&self, original: Request, stage: Stage) -> Result<Request, Error> {
        if stage == Stage::Design {
            return original.generated(None).bounded();
        }

        let files = self.contract().ok_or_else(damaged)?.files.clone();
        let request = original.generated(Some(files));

        if stage == Stage::Controls {
            request.controls()
        } else {
            request.bounded()
        }
    }
}

impl Record {
    pub(in super::super) fn control_attempt(&self) -> Option<&Attempt<Validation>> {
        match self.inputs.stage()? {
            Stage::Both => self.products.as_ref()?.second.as_ref(),
            Stage::Controls => self.attempt.as_ref(),
            _ => None,
        }
    }

    pub(in super::super) fn proposed(&self) -> Option<&Mapping> {
        self.products.as_ref()?.proposed.as_ref()
    }

    pub(in super::super) fn proposed_mapping(&self, request: &Request) -> Option<Mapping> {
        let text = self
            .control_attempt()?
            .completion
            .as_ref()?
            .message
            .as_ref()
            .ok()?;
        match Product::read(request, text).ok()? {
            Product::Controls(proposal) => Some(proposal.private),
            _ => None,
        }
    }

    pub(in super::super) fn generated_artifacts(&mut self, request: &Request) -> Result<(), Error> {
        match request.role {
            Assignment::ContractDesigner => {
                let frozen = Frozen::derive(self, request)?;
                self.products.as_mut().ok_or_else(damaged)?.contract = frozen;
            }
            Assignment::ControlAuthor => {
                let proposed = self.proposed_mapping(request);
                self.products.as_mut().ok_or_else(damaged)?.proposed = proposed;
            }
            Assignment::ControlReviewer => {
                let blind = request.blind().ok_or_else(damaged)?;
                let review = self
                    .message()
                    .and_then(|m| m.as_ref().ok())
                    .map(|text| Admission::read(blind, text));
                self.products.as_mut().ok_or_else(damaged)?.review = review;
            }
            Assignment::Evaluator => {}
        }

        Ok(())
    }
}
