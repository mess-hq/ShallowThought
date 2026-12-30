//! The public interfaces keyed by compact approved plan content. Keep each
//! published pair immutable. A replacement goes first for new preparations,
//! while an older identity must still resolve to its own two files.

pub(super) mod catalog;

use serde::{Deserialize, Serialize};

use super::{bundle::digest, controls::Format};

pub(super) const SWEEP: Reviewed = Reviewed {
    name: "Sweep #92",
    plan_sha256: "01843b8801a111b09e11a05f9acc1301bafa96b18dc8a1c8ca4594e7e57a4eef",
    count: 17,
    challenge: "Duplicate scans can invalidate a pair even when the last scan succeeded.",
    collector: "The collector must establish matched sampling conditions. Keep tuning on hold.",
    contract_sha256: "95eaab5b68b256b59ba42a7b986fe395895f174f2c523ff49468ddc76ce791ef",
    guide_sha256: "2e2fbc7f6cc69d71c5653ba4496c2290918e0664062d42fb458539ca7977afb5",
    public: Public {
        declaration: include_str!("../../examples/evaluator-controls/sweep/public/contract.json"),
        guide: include_str!("../../examples/evaluator-controls/sweep/public/contract.md"),
        format: Format::QuantitiesV1,
    },
    #[cfg(test)]
    suite_sha256: "0838e899f27f57f4cbb07d16b8999e85a63f63a928ab588a014add1bb17a3e86",
};

pub(super) const REVERSAL: Reviewed = Reviewed {
    name: "List reversal",
    plan_sha256: "078e70f1854bef7577d12d18a36c1083077ebe2cfa8fd3194e19f780544ce903",
    count: 5,
    challenge: "Matching endpoints can hide a mistake in the middle of a reversal.",
    collector: "The collector must record both lists from the same reversal.",
    contract_sha256: "ccea1ba1343d295978e309093e6f4e238b468c0838d04afef3f3a22c54bbf1b0",
    guide_sha256: "5d21676f0594ce9c27911b2dcbc88df86ed4e75970791b90a52b12d024fc2d65",
    public: Public {
        declaration: include_str!(
            "../../examples/evaluator-controls/reversal/public/contract.json"
        ),
        guide: include_str!("../../examples/evaluator-controls/reversal/public/contract.md"),
        format: Format::QuantitiesV1,
    },
    #[cfg(test)]
    suite_sha256: "88ac65dfa2e2f9737fbd27eb4fb4a91e84e61cfdc1ae8682c0f9a9b99853db29",
};

pub(super) const POLL: Reviewed = Reviewed {
    name: "Sweep #92 shorter polls",
    plan_sha256: "f9571a85c6bf6478d3b0240ea0d8c63e8a57dbbd12891344bafca110ef84d4e1",
    count: 17,
    challenge: "Zero failures in the measured pairs cannot excuse an invalid warm-up.",
    collector: "The owner must bind all three builds and independently verify the warm fixture.",
    contract_sha256: "31af1f711c2d6dd6fb2fa07c7024a68f73ace04088598477fa349fcf38fe388a",
    guide_sha256: "34481c184bdc0a0882e04f04ca5904832be157af61fc8b31571846f183dd280f",
    public: Public {
        declaration: include_str!("../../examples/evaluator-controls/poll/public/contract.json"),
        guide: include_str!("../../examples/evaluator-controls/poll/public/contract.md"),
        format: Format::QuantitiesV1,
    },
    #[cfg(test)]
    suite_sha256: "ff8ad2e3dccefe2f5fa70847a9332d3e52d8c86ebe34d2b3737900210c6d61de",
};

/// The approval stores the operator's preference verbatim. A paired
/// experiment also needs review when that preference was left unset.
pub(super) fn requires_review(requested: bool, plan: Option<&str>) -> bool {
    requested || plan == Some(POLL.plan_sha256)
}

// Keep v1 resolvable for recorded decisions if the active registry changes.
const V1: &[Reviewed] = &[SWEEP, REVERSAL];
const V2: &[Reviewed] = &[POLL];
const REVIEWED: &[Reviewed] = &[POLL, SWEEP, REVERSAL];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Reviewed {
    pub name: &'static str,
    pub plan_sha256: &'static str,
    pub count: usize,
    pub challenge: &'static str,
    pub collector: &'static str,
    pub contract_sha256: &'static str,
    pub guide_sha256: &'static str,
    pub public: Public,
    #[cfg(test)]
    pub suite_sha256: &'static str,
}

impl Reviewed {
    /// A recognized plan with unusable material must never silently become
    /// a generic request. Check the original bytes before parsing anything.
    pub fn verified(&self) -> Result<Identity, &'static str> {
        let files = &self.public;

        if files.declaration.trim().is_empty()
            || digest(files.declaration.as_bytes()) != self.contract_sha256
        {
            return Err("the reviewed public declaration is missing or its SHA-256 differs");
        }

        if files.guide.trim().is_empty() || digest(files.guide.as_bytes()) != self.guide_sha256 {
            return Err("the reviewed public guide is missing or its SHA-256 differs");
        }

        if files.format != Format::QuantitiesV1 {
            return Err("unsupported public evaluator output format");
        }

        let (version, checks) =
            super::controls::declaration_summary(files.declaration, &files.format)
                .map_err(|_| "invalid or unsupported public evaluator contract")?;
        Ok(Identity {
            name: self.name.into(),
            version,
            checks,
            plan_content_sha256: self.plan_sha256.into(),
            contract_sha256: self.contract_sha256.into(),
            guide_sha256: self.guide_sha256.into(),
            format: files.format.clone(),
        })
    }
}

/// The whole addition to the author's stdin. In particular, the controls
/// description, case count and host-side identities are not serialized.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Public<T = &'static str> {
    pub declaration: T,
    pub guide: T,
    pub format: Format,
}

/// Saved under the grant. Only a verified identity can name an interface
/// in history, even if the current plan lookup has since changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub name: String,
    pub version: u32,
    pub checks: usize,
    pub plan_content_sha256: String,
    pub contract_sha256: String,
    pub guide_sha256: String,
    pub format: Format,
}

impl Identity {
    pub fn catalog_version(&self) -> u32 {
        if self.plan_content_sha256 == POLL.plan_sha256 {
            2
        } else {
            1
        }
    }

    pub fn executable(&self) -> bool {
        [SWEEP, POLL]
            .iter()
            .any(|entry| entry.verified().as_ref() == Ok(self))
    }

    pub fn original(&self) -> Option<&'static Public> {
        self.resolve(REVIEWED)
    }

    fn resolve<'a>(&self, definitions: &'a [Reviewed]) -> Option<&'a Public> {
        definitions.iter().find_map(|reviewed| {
            (reviewed.plan_sha256 == self.plan_content_sha256
                && reviewed.verified().as_ref() == Ok(self))
            .then_some(&reviewed.public)
        })
    }
}

pub(super) fn matching(plan_sha256: &str) -> Option<&'static Reviewed> {
    REVIEWED
        .iter()
        .find(|controls| controls.plan_sha256 == plan_sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_finds_the_original_behind_a_new_guide_for_the_same_plan() {
        let original = REVERSAL.verified().unwrap();
        let mut updated = REVERSAL;
        // Same plan, name, version, declaration and format. The replacement
        // pins the same guide without its final newline.
        updated.public.guide = updated.public.guide.trim_end();
        updated.guide_sha256 = "b1613235339228caaf3275f1d06658df9622e41a365cba62a3c8e1d101e4ce25";
        let current = updated.verified().unwrap();
        assert_ne!(current, original);
        let definitions = [updated, REVERSAL];
        assert_eq!(current.resolve(&definitions), Some(&definitions[0].public));
        assert_eq!(original.resolve(&definitions), Some(&REVERSAL.public));
        assert_eq!(original.resolve(&definitions[..1]), None);
    }
}
