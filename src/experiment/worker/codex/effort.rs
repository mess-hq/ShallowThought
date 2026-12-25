//! Reasoning effort as Codex takes it, through a configuration override.

use serde::{Deserialize, Serialize};

use crate::experiment::worker::provider::Setting;

pub(in crate::experiment::worker) const SETTING: Setting = Setting {
    key: "reasoning_effort",
    letter: "r",
    label: "Reasoning effort",
    phrase: "reasoning effort",
    // Published v4 and v7 to v9 reports never named it.
    reported: false,
    choices: |_| Effort::ALL.map(Effort::name).to_vec(),
    get: |options| options.reasoning_effort.map(Effort::name),
    set: |options, name| options.reasoning_effort = name.and_then(Effort::named),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::experiment) enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.name() == name)
    }
}
