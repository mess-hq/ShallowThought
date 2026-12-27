//! Proposed answers stop here. Only synthetic inputs and approved public
//! material can cross into a later blind review.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Request, design::Guide, invalid_reply, name, prose};
use crate::experiment::{
    controls::{Answers, Suite},
    escape::diagnostic,
    evaluate::Object,
    execution::literal,
    planning::{
        hash,
        review::evaluator::contract::{Refusal, references},
    },
    reviewed_controls::Public,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Submission {
    #[serde(deserialize_with = "literal")]
    kind: Kind,
    suite: String,
}

impl Submission {
    pub fn check(self, request: &Request) -> Result<Proposed, Refusal> {
        let Kind::Controls = self.kind;
        let files = request
            .files()
            .ok_or_else(|| invalid_reply("missing generated contract"))?;
        let guide: Guide = serde_json::from_str(&files.guide)
            .map_err(|_| invalid_reply("invalid generated guide"))?;
        let plan = serde_json::to_string(&request.authoring()?.plan)
            .map_err(|_| invalid_reply("invalid approved material"))?;

        // Suite reads the original JSON before any conversion to Value can
        // collapse a repeated key. Never put this temporary suite in Evidence.
        let suite = Suite::new(&plan, &files.declaration, &files.guide, &self.suite)
            .map_err(|_| invalid_reply("invalid proposed cases"))?;
        let checked = suite.controls().map_err(|problem| {
            // The suite diagnostic can name a case or repeat a quote.
            // Only the explicit private detail view renders this reason.
            invalid_reply(&diagnostic(&problem.to_string(), 512))
        })?;

        if !(3..=16).contains(&checked.len()) {
            return Err(invalid_reply("expected 3–16 proposed cases"));
        }

        let approved = references(&request.authoring()?.plan);
        let written: Cases = serde_json::from_str(&self.suite)
            .map_err(|_| invalid_reply("invalid proposed observations"))?;
        let mut rows = Vec::new();

        for case in written.cases {
            case.check(&approved)?;
            guide.interface.record(&case.input)?;
            let key =
                serde_json::to_vec(&case.input).map_err(|_| invalid_reply("invalid record"))?;
            rows.push((key, case.id, case.input));
        }

        // Neither labels nor the proposed answers choose the order. Equal
        // records are indistinguishable to a reviewer and keep private IDs.
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let mut mapping = BTreeMap::new();
        let mut observations = BTreeMap::new();

        for (n, (_, id, input)) in rows.into_iter().enumerate() {
            let handle = format!("record-{:02}", n + 1);
            mapping.insert(handle.clone(), id);
            observations.insert(handle, input);
        }

        let blind = Blind {
            version: 1,
            requirements: approved
                .into_iter()
                .map(|(path, text)| (path, text.to_owned()))
                .collect(),
            public_contract: files.clone(),
            records: observations,
        };
        let blind_sha256 = hash(&blind).map_err(|_| invalid_reply("invalid blind input"))?;
        Ok(Proposed {
            suite: self.suite,
            answers: checked.into_answers(),
            blind,
            private: Mapping {
                mapping,
                blind_sha256,
            },
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Controls,
}

// The full case and answer shape has already passed Suite. This projection
// reads only the additional fields needed to check a generated dictionary.
#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    reason: String,
    exercises: Vec<Object<Quote>>,
    input: Value,
}

impl Case {
    fn check(&self, approved: &[(String, &str)]) -> Result<(), Refusal> {
        if !name(&self.id)
            || !prose(&self.reason)
            || self.exercises.iter().any(|Object(q)| {
                !approved
                    .iter()
                    .any(|(path, text)| path == &q.plan && *text == q.quote)
            })
        {
            return Err(invalid_reply(
                "invalid case ID, reason or exact approved reference",
            ));
        }

        Ok(())
    }
}

#[derive(Deserialize)]
struct Quote {
    plan: String,
    quote: String,
}

pub(in super::super) struct Proposed {
    pub suite: String,
    pub answers: BTreeMap<String, Answers>,
    pub blind: Blind,
    pub private: Mapping,
}

/// This allowlist is the complete data input for a reviewer. No
/// submission, suite hash, case metadata or agent identity belongs here.
#[derive(Clone, Serialize)]
pub(in super::super) struct Blind {
    version: u32,
    pub requirements: BTreeMap<String, String>,
    pub public_contract: Public<String>,
    pub records: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Mapping {
    pub mapping: BTreeMap<String, String>,
    pub blind_sha256: String,
}
