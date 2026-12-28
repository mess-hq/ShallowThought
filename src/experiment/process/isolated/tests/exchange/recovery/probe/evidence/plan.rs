//! Freeze the build, question and all seven distinct identities before
//! dispatch. The observation nonce is fresh even for identical binaries.

use serde::{Deserialize, Serialize};

use super::{Readings, digest};

pub const FIXTURE: &str = include_str!("../fixture.rs");
pub const FIXTURE_SHA: &str = "b588a596e284d419bdfe717f8064dd414863a2fa00654d51c5dd857c76193cfc";
pub const MEMORY: u64 = 64 << 20;
pub const HEADROOM: u64 = 2 * MEMORY;
pub const LOWER: u64 = 32 << 20;
pub const DEMAND: u64 = 48 << 20;
pub const SCRATCH: u64 = 1 << 20;
pub const OUTPUT: u64 = 4096;
pub const CPU_US: u64 = 400_000;
pub const WALL_US: u64 = 2_500_000;
pub const STOP_CPU: u64 = 200_000;
pub const STOP_WALL: u64 = 1_500_000;
pub const CASES: [Case; 7] = [
    Case::Healthy,
    Case::Busy(Side::Before),
    Case::Busy(Side::After),
    Case::Idle(Side::Before),
    Case::Idle(Side::After),
    Case::Memory(Side::Before),
    Case::Memory(Side::After),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Case {
    Healthy,
    Busy(Side),
    Idle(Side),
    Memory(Side),
}

impl Case {
    pub fn started(self) -> bool {
        match self {
            Self::Healthy => true,
            Self::Busy(side) | Self::Idle(side) | Self::Memory(side) => side == Side::After,
        }
    }

    pub fn limit(self) -> u64 {
        match self {
            Self::Memory(_) => LOWER,
            _ => MEMORY,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Linux,
    Synthetic,
}

// The numeric encoding is part of every attempt ID, including v2 recordings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub enum Version {
    V2 = 2,
    V3 = 3,
}

impl TryFrom<u32> for Version {
    type Error = &'static str;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            2 => Ok(Self::V2),
            3 => Ok(Self::V3),
            _ => Err("unknown owner-loss version"),
        }
    }
}

impl From<Version> for u32 {
    fn from(version: Version) -> Self {
        version as Self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub fixture_sha256: String,
    pub memory_bytes: u64,
    pub minimum_headroom_bytes: u64,
    pub memory_case_max: u64,
    pub memory_case_demand: u64,
    pub memory_case_expected: String,
    pub swap_bytes: u64,
    pub tasks: u64,
    pub cpu_max: String,
    pub scratch_bytes: u64,
    pub output_bytes_per_stream: u64,
    pub cpu_us: u64,
    pub wall_us: u64,
    pub stop_cpu_us: u64,
    pub stop_wall_us: u64,
}

impl Policy {
    pub fn reviewed() -> Self {
        Self {
            fixture_sha256: digest(FIXTURE.as_bytes()),
            memory_bytes: MEMORY,
            minimum_headroom_bytes: HEADROOM,
            memory_case_max: LOWER,
            memory_case_demand: DEMAND,
            memory_case_expected: "fresh local max, oom and one oom_kill, SIGKILL without rescue"
                .into(),
            swap_bytes: 0,
            tasks: 4,
            cpu_max: "50000 100000".into(),
            scratch_bytes: SCRATCH,
            output_bytes_per_stream: OUTPUT,
            cpu_us: CPU_US,
            wall_us: WALL_US,
            stop_cpu_us: STOP_CPU,
            stop_wall_us: STOP_WALL,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub revision: String,
    pub rustc: String,
    pub executable_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub version: Version,
    pub origin: Origin,
    pub observation_id: String,
    pub build: Build,
    pub kernel: String,
    pub arch: String,
    pub policy: Policy,
    pub preflight: Readings,
}

impl Plan {
    pub fn tickets(&self) -> [Ticket; 7] {
        let seed = digest(&serde_json::to_vec(self).unwrap());
        CASES.map(|case| Ticket {
            case,
            origin: self.origin,
            attempt_id: digest(&serde_json::to_vec(&(&seed, case)).unwrap()),
        })
    }

    pub fn valid(&self) -> bool {
        let label = |s: &str| {
            (1..=128).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        };

        let hex = |s: &str, n| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit());

        self.policy == Policy::reviewed()
            && self.policy.fixture_sha256 == FIXTURE_SHA
            && label(&self.kernel)
            && label(&self.arch)
            && hex(&self.observation_id, 64)
            && hex(&self.build.executable_sha256, 64)
            && hex(&self.build.revision, 40)
            && self.build.rustc.strip_prefix("rustc ").is_some_and(label)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub case: Case,
    pub origin: Origin,
    pub attempt_id: String,
}
