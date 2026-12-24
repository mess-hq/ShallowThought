//! Effort as Claude Code publishes it for each model. The CLI quietly
//! lowers a level that a model lacks, so refuse the pair before it runs.

use serde::{Deserialize, Deserializer, Serialize};

use crate::experiment::worker::provider::Setting;

pub(in crate::experiment::worker) const SETTING: Setting = Setting {
    key: "effort",
    letter: "e",
    label: "Effort",
    phrase: "requested effort",
    reported: true,
    choices: |model| levels(model).iter().map(|level| level.name()).collect(),
    get: |options| options.effort.map(Effort::name),
    set: |options, name| options.effort = name.and_then(Effort::named),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub(in crate::experiment) enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    const ALL: [Self; 5] = [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.name() == name)
    }
}

/// Its name is the one spelling. A derived reader also takes a table.
impl TryFrom<String> for Effort {
    type Error = &'static str;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        // An error can reach a report, so leave the private input out.
        Self::named(&name).ok_or("expected low, medium, high, xhigh or max")
    }
}

/// Exact IDs only. Another version can support other levels, so it takes
/// none until its own row is confirmed. It still runs without the option.
/// Saved evidence is checked against these rows too. Add to them, but never
/// remove a model or level. Refuse a retired one for new launches instead.
pub(super) fn levels(model: &str) -> &'static [Effort] {
    match model {
        "claude-sonnet-4-6" | "claude-opus-4-6" => {
            &[Effort::Low, Effort::Medium, Effort::High, Effort::Max]
        }
        "claude-fable-5" => &Effort::ALL,
        _ => &[],
    }
}

/// Evidence has one spelling for no option, which is no key. Refuse a null.
pub(super) fn present<'de, D>(input: D) -> Result<Option<Effort>, D::Error>
where
    D: Deserializer<'de>,
{
    Effort::deserialize(input).map(Some)
}
