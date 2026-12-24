//! The host can explain an I/O failure without editing a producer's v1
//! record or mixing a host diagnostic into either captured stream.

use serde::{Deserialize, Serialize};

use crate::experiment::execution::{Cleanup, Phase, Record, Status};

pub(in crate::experiment) struct Delivery {
    pub bytes: Vec<u8>,
    pub io: Option<IoFailure>,
}

impl From<Vec<u8>> for Delivery {
    fn from(bytes: Vec<u8>) -> Self {
        Self { bytes, io: None }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum IoFailure {
    #[error("prepare build: {0}")]
    PrepareBuild(IoCause),
    #[error("prepare run: {0}")]
    PrepareRun(IoCause),
    #[error("prepare streams: {0}")]
    PrepareStreams(IoCause),
    #[error("launch: {0}")]
    Launch(IoCause),
    #[error("collect output: {0}")]
    Collect(IoCause),
    #[error("read build artifact: {0}")]
    ReadArtifact(IoCause),
    #[error("verify run artifact: {0}")]
    VerifyArtifact(IoCause),
}

impl IoFailure {
    pub(super) fn matches(self, record: &Record) -> bool {
        if record.status != Status::IoError {
            return false;
        }

        match self {
            Self::PrepareBuild(_) => {
                record.phase == Phase::Build && record.cleanup == Cleanup::NotStarted
            }
            Self::PrepareRun(_) | Self::VerifyArtifact(_) => {
                record.phase == Phase::Run && record.cleanup == Cleanup::NotStarted
            }
            Self::PrepareStreams(_) | Self::Launch(_) => record.cleanup == Cleanup::NotStarted,
            Self::Collect(_) => record.cleanup == Cleanup::Confirmed,
            Self::ReadArtifact(_) => {
                record.phase == Phase::Build && record.cleanup == Cleanup::Confirmed
            }
        }
    }
}

// Keep the vocabulary closed on replay too. A raw OS message can include
// a path, and another machine can interpret its error number differently.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum IoCause {
    #[error("not found")]
    NotFound,
    #[error("permission denied")]
    PermissionDenied,
    #[error("storage full")]
    StorageFull,
    #[error("read-only filesystem")]
    ReadOnlyFilesystem,
    #[error("incomplete output at process exit")]
    IncompleteOutput,
    #[error("OS error {0}")]
    Os(i32),
    #[error("other I/O error")]
    Other,
}
