//! Effort as Claude Code publishes it for each model. The CLI quietly
//! lowers a level that a model lacks, so refuse the pair before it runs.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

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
#[serde(rename_all = "lowercase")]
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

/// Evidence has one spelling for each level, its name, and one for none,
/// which is no key. Refuse a null and the object form that serde also takes.
pub(super) fn present<'de, D>(input: D) -> Result<Option<Effort>, D::Error>
where
    D: Deserializer<'de>,
{
    let level = Effort::named(&String::deserialize(input)?);
    level
        .map(Some)
        .ok_or_else(|| D::Error::custom("unsupported effort"))
}
