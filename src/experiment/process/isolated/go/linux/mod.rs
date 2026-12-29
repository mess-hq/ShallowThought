//! Shared Linux process boundary. Neither proposals nor control answers
//! enter the guard.

pub(in crate::experiment) mod boundary;
mod channel;
mod driver;
mod guard;
pub(in crate::experiment) mod host;
mod install;
pub(in crate::experiment) mod launch;
pub(super) mod observe;
pub(in crate::experiment) mod stage;
pub(in crate::experiment) mod timer;
mod view;
pub(super) use guard::run as guard_entry;
mod measure;

pub(in crate::experiment) use driver::runner;
pub(in crate::experiment) use install::reviewed;

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use super::super::toolchain::file_sha256;
use super::*;
