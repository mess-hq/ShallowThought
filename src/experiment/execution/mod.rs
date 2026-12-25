//! What a host writes down about one attempt to build or run a program. The
//! side that launches and the side that judges share this one shape. Trust
//! in a record and every verdict about it are decided elsewhere.

pub(super) mod diagnostics;
mod record;

pub(super) use record::{
    Cleanup, Invalid, Limits, Mode, Observation, Phase, Record, STREAM_CAP, Status, Subject, clean,
    literal, number, valid_attempt, valid_hash,
};
