//! What a host may say beside a producer's v1 record. It never edits that
//! record or mixes a diagnostic into either captured stream.

use serde::{Deserialize, Serialize};

use super::Error;
use crate::experiment::execution::diagnostics::Diagnostics;
use crate::experiment::execution::{Cleanup, Phase, Record, Status};

pub(in crate::experiment) struct Delivery {
    pub bytes: Vec<u8>,
    pub notes: Notes,
}

impl From<Vec<u8>> for Delivery {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            notes: Notes::default(),
        }
    }
}

/// Explanations only. No verdict depends on them, but notes that contradict
/// their record make the evidence inconsistent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::experiment) struct Notes {
    /// The host's own failure around an attempt.
    pub io: Option<IoFailure>,
    /// The account of the runner that wrote the record.
    pub runner: Option<Diagnostics>,
}

impl Notes {
    pub(super) fn check(&self, record: &Record) -> Result<(), Error> {
        if self.io.is_some_and(|failure| !failure.matches(record)) {
            return Err(Error::Inconsistent(
                "I/O diagnostic contradicts execution".into(),
            ));
        }

        if self.runner.as_ref().is_some_and(|r| !r.agree(record)) {
            return Err(Error::Inconsistent(
                "runner diagnostics contradict execution".into(),
            ));
        }

        Ok(())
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
    fn matches(self, record: &Record) -> bool {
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
