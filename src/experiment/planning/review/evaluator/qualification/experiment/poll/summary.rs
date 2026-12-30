//! The pinned JSON summary for one root, with no exclusions or filtering.
//! Recheck both root and aggregate statistics against the independent walk.

use super::*;
use crate::experiment::evaluate::Object;

const FILES: u64 = 187_245;
const DIRS: u64 = 37_448; // Sweep reports descendants, excluding the root.
// The reference walk checks directory and leaf sizes, including the root.
const LOGICAL: u64 = (DIRS + 1) * 4096 + FILES * 5;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    schema_version: u32,
    kind: String,
    tool: Object<Tool>,
    #[serde(rename = "generated_at")]
    _generated: String,
    scan: Object<Scan>,
    presentation: Object<Presentation>,
    totals: Object<Totals>,
    issues: Object<Issues>,
    roots: [Object<Root>; 1],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tool {
    name: String,
    version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scan {
    #[serde(rename = "started_at")]
    _start: String,
    duration_ms: u64,
    complete: bool,
    interrupted: bool,
    entries: u64,
    cross_devices: bool,
    follow_symlinks: bool,
    workers: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Presentation {
    depth: u32,
    top: u64,
    min_size_bytes: u64,
    sort: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Totals {
    logical_bytes: u64,
    allocated_bytes: u64,
    unique_bytes: u64,
    files: u64,
    dirs: u64,
    symlinks: u64,
    others: u64,
    unreadable: u64,
    not_scanned: u64,
    skipped: u64,
    warnings: u64,
    errors: u64,
    lower_bound: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Issues {
    total: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    requested: String,
    path: String,
    status: String,
    entry: Object<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    path: String,
    kind: String,
    state: String,
    logical_bytes: u64,
    allocated_bytes: u64,
    unique_bytes: u64,
    files: u64,
    dirs: u64,
    complete: bool,
    #[serde(rename = "modified_at")]
    _modified: Option<String>,
    #[serde(rename = "accessed_at")]
    _accessed: Option<String>,
    #[serde(rename = "created_at")]
    _created: Option<String>,
}

pub(super) fn valid(output: &[u8], setup: &Setup, wall_us: u64) -> bool {
    let Ok(Object(report)) = serde_json::from_slice::<Object<Report>>(output) else {
        return false;
    };
    let scan = report.scan.0;
    let t = report.totals.0;
    let [Object(root)] = report.roots;
    let e = root.entry.0;
    report.schema_version == 1
        && report.kind == "scan"
        && report.tool.0.name == "sweep"
        && report.tool.0.version == "0.2.0"
        && scan.complete
        && !scan.interrupted
        && !scan.cross_devices
        && !scan.follow_symlinks
        && scan.duration_ms <= wall_us / 1000
        && scan.entries == FILES + DIRS
        && scan.workers == setup.workers
        && report.presentation.0.depth == 0
        && report.presentation.0.top == 20
        && report.presentation.0.sort == "allocated"
        && report.presentation.0.min_size_bytes == 0
        && report.issues.0.total == 0
        && !t.lower_bound
        && [
            t.symlinks,
            t.others,
            t.unreadable,
            t.not_scanned,
            t.skipped,
            t.warnings,
            t.errors,
        ] == [0; 7]
        && t.files == FILES
        && t.dirs == DIRS
        && t.logical_bytes == LOGICAL
        && t.unique_bytes == setup.expected_bytes
        && t.allocated_bytes == setup.expected_bytes
        && root.status == "scanned"
        && digest(root.path.as_bytes()) == setup.root_sha256
        && root.requested == root.path
        && e.path == root.path
        && e.name == root.path
        && e.kind == "dir"
        && e.state == "scanned"
        && e.complete
        && e.files == FILES
        && e.dirs == DIRS
        && e.logical_bytes == t.logical_bytes
        && e.allocated_bytes == t.allocated_bytes
        && e.unique_bytes == t.unique_bytes
}
