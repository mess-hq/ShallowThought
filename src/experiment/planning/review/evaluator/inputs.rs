//! The exact inputs to one grant. The owner derives these independently
//! before taking the slot. Omitting the binding preserves v1 serialization.

use serde::{Deserialize, Serialize};

use super::{Basis, Error, Request, contract::SCHEMA};
use crate::experiment::{
    definition::agents::Need,
    planning::{Grant, Settings, digest, hash, hex},
    reviewed_controls::Identity,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inputs {
    pub id: String,
    pub number: i64,
    pub stdin_sha256: String,
    pub schema_sha256: String,
    pub settings: Settings,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "binding"
    )]
    pub binding: Option<Identity>,
}

impl Inputs {
    pub fn new(
        basis: &Basis,
        number: i64,
        request: &Request,
        settings: Settings,
    ) -> Result<Self, Error> {
        let mut inputs = Self {
            id: String::new(),
            number,
            stdin_sha256: hash(request)?,
            schema_sha256: digest(SCHEMA.as_bytes()),
            settings,
            binding: request.binding().cloned(),
        };
        inputs.id = inputs.identity(basis)?;
        Ok(inputs)
    }

    pub fn consistent(&self, version: u32, basis: &Basis) -> Result<bool, Error> {
        let supported = match (version, &self.binding) {
            // Original v1 IDs were random, including on plans now reviewed.
            (1, None) => self
                .id
                .strip_prefix("prepare-")
                .is_some_and(|id| hex(id, 32)),
            (2, Some(binding)) => {
                binding.original().is_some() && self.id == self.identity(basis)?
            }
            _ => false,
        };

        Ok(supported
            && self.number >= 1
            && self.settings.consistent(Need::Planner, false)
            && self.schema_sha256 == digest(SCHEMA.as_bytes()))
    }

    pub fn grant_name(&self) -> &'static str {
        if self.binding.is_some() {
            "evaluator-author-v2"
        } else {
            "evaluator-author-v1"
        }
    }

    pub fn grant(&self, basis: &Basis) -> Result<Grant, Error> {
        Ok(Grant {
            name: self.grant_name().into(),
            inputs_sha256: hash(&(basis, self))?,
        })
    }

    // The owner can derive this ID too. Two simultaneous confirmations
    // for the same terms and number compete for one preparation.
    fn identity(&self, basis: &Basis) -> Result<String, Error> {
        let key = hash(&(
            basis,
            self.number,
            &self.stdin_sha256,
            &self.schema_sha256,
            &self.settings,
            &self.binding,
        ))?;
        Ok(format!("prepare-{key:.32}"))
    }
}

// A v1 record never had this field, even as null. If present it must
// contain the complete v2 identity.
fn binding<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Identity>, D::Error> {
    Identity::deserialize(input).map(Some)
}
