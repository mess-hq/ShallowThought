# Shallow Thought

The second greatest computer of all time.

Shallow Thought will let one engineer ask a bounded engineering question,
leave the investigation running locally and come back to evidence they can
check independently. For example, if a proposed change makes a program faster,
the engineer should be able to repeat the measurement and inspect any failures.

## What works today

The `shallowthought` Rust library and its command-line tool, `tho`, can check
one local optimization and replay the evidence after cleanup. You supply the
implementation. Each run stays in the foreground. After an interruption you
can inspect its committed observations and explicitly resume safe work on
the same host. There is no background service.

## Build and run from source

Install [rustup](https://rustup.rs/) and run these commands from the root of
[mess-hq/ShallowThought](https://github.com/mess-hq/ShallowThought).
Rustup selects the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml).
Install a C compiler too. The `rusqlite` dependency builds bundled SQLite so
Linux and macOS use the same database features without a server, SQLite CLI
or system SQLite development package.

```sh
cargo build --locked --release
cargo test --locked --all-targets
./target/release/tho --help
./target/release/tho version
```

`tho version` prints the package version and, when available, the Git commit,
commit date and compiler version. To supply the commit and date when building
without Git, set `THO_GIT_COMMIT` and `THO_GIT_DATE` at build time.

## Try the deduplication experiment

Use Linux or macOS with `/bin/sh`, `mv` and Go 1.21 or newer on your `PATH`.
For `run` and for resuming unfinished checks, use only absolute directories
in `PATH`. Empty entries and relative paths depend on the step's scratch
directory. Some shells interpret `%` specially. The runner rejects all three
forms before launching a tool.
The [example](examples/dedup) uses only the Go standard library. The ordinary
Rust tests need no Go installation.

**Run only code you trust.** The launcher, evaluator, baseline and candidate
run with your local permissions. `tho` creates private working directories,
allows five minutes for the entire evaluation and captures up to 64 KiB per
output stream per step. It provides no sandbox, network isolation or memory
limit. Review source and diagnostics before sharing a bundle.

From the repository root after the release build, use a new output directory
for each submission. Its parent must exist.

```sh
tho=./target/release/tho
results=$(mktemp -d)
"$tho" run examples/dedup/ordered.json --out "$results/ordered"
"$tho" run examples/dedup/sorted.json --out "$results/sorted"
cat "$results/sorted/report.txt"
```

The [contract](examples/dedup/contract.json) requires first-occurrence order
and an unchanged input. Nil stays nil and an empty non-nil slice stays
non-nil. The evaluator also checks duplicates and already unique values.
The quadratic baseline must meet every explicit expectation before the
candidate runs.

The v1 evaluator returns a JSON array in contract order for each correctness
check. Each row must be an object with exactly one `name`, `actual` and
`after` field. Both samples distinguish `null` from `[]`. Each timing response
must be an object with a single `nanoseconds` field containing a nonnegative
integer. Positional rows and timing arrays leave the result unresolved.

The ordered set implementation passes all six cases. You get one elapsed
time per implementation for 16 calls on the same 4,096 integers with 1,024
distinct values. Timing excludes compilation and has no pass threshold.
The sorted submission claims to preserve order. Its first failure looks like
this.

```text
REJECTED
case      first occurrences
input     [3, 1, 3, 2]
expected  [3, 1, 2]
actual    [1, 2, 3]
timing    skipped
```

To try another implementation, copy the example directory. Put a single
Go file defining `func dedup([]int) []int` in `package main` beside
`ordered.json`. Change only its `candidate` filename and `claim`. The
submission cannot select checks, a workload or a command.

## Inspect and recover an interrupted run

Use the original `--out` path, even if the bundle directory never appeared.
For example, after starting the ordered run above, these commands also work
in a new shell with the same `results` path and build.

```sh
tho=./target/release/tho
"$tho" status "$results/ordered"
"$tho" status "$results/ordered" --json
"$tho" resume --trust-local "$results/ordered"
"$tho" replay --trust-local "$results/ordered"
```

`status` runs no evaluator and leaves the run untouched. It shows the run ID,
original deadline in Unix milliseconds, completed steps, any outstanding
attempt, result, publication state and next action. JSON also includes attempt
IDs and the owner flag. A null result means no final decision yet. Inspect
the code you trust before granting `--trust-local` to `resume` or `replay`.

* **Interrupted between steps.** Resume uses only frozen bytes. After
  `version`, `baseline` and `candidate`, ordered needs just `baseline-time` and
  `candidate-time`. Sorted already has a counterexample and needs no more
  invocations. Keep the same `tho` executable, `PATH` and toolchain. The local
  check fingerprints the executable, shell and the paths and contents of
  executable `go` and `mv` files in search order, including possible fallbacks.
  If a tool changes, restore the original setup before resuming. Keep tools
  stable during execution and maintain any other custom launcher dependencies
  yourself.
* **Active owner or uncertain launch.** Wait for an active owner. If an
  intent remains without a completion after owner death, the evaluator may
  still be running. Even an elapsed deadline or absent PID cannot prove what
  ran. Recovery keeps the attempt blocked. Preserve the state and scratch,
  investigate the process tree and any effects independently, and never
  signal a process based on a recorded PID. Only after accounting for the
  work, use a new destination for a separately authorized experiment.
* **Cancellation or expiry.** The original 300 seconds include downtime.
  Ctrl-C, termination and hangup request cancellation. A recorded stop closes
  admission. Resume can still publish an established result. A missing
  required measurement leaves the evaluation unresolved. A stop before
  launch appears in v1 as a failed step with empty streams and is distinct
  from a completed invocation in local status.
* **Publication trouble.** Resume verifies every file before acknowledging
  a matching rename. Repeating it on a published result runs nothing.
  Preserve a conflicting output and move it aside before resuming an
  unpublished run. Restore a missing acknowledged bundle from a copy.
  If state is damaged or a write fails, keep the whole recovery directory,
  address the storage problem and inspect again. Do not edit the database,
  restore an older execution checkpoint or retry an uncertain attempt.

### Private state and cleanup

For `--out /path/ordered` the private sibling is `/path/.ordered.tho/`.
Keep it in place. Its `run.sqlite3` database holds the frozen inputs, hashes,
build, destination, deadline and up to five attempts. Short SQLite transactions
commit each intent before spawn and its bounded outputs and elapsed time
before another dispatch. An OS lock allows one execution owner. Concurrent
`status` calls share access while loading an idle run. If `resume` reports
that inspection is in progress, run it again after inspection finishes.
Only committed evidence drives assessment. If a crash left a rollback
journal, each inspector lets SQLite recover a private temporary copy
without modifying the originals.

State is retained until you remove it. It can contain code, diagnostics and
scratch caches left by a killed process. After checking a published bundle
and confirming there is no owner or outstanding work, you may delete just
its hidden sibling. This ends status and recovery for that run. Replay needs
only the portable bundle. Use a functioning local filesystem and a reliable
host clock. Power loss, isolation and automatic retries are outside this model.

## Inspect and replay a result

`tho` freezes the files before executing them. It publishes the completed
directory in one rename and refuses to replace an existing result. Start
with `report.txt`, then follow the case name in `candidate.stdout` and
`baseline.stdout` to the inputs and expectations in `contract.json`.
The bundle contains the exact `candidate`, `baseline`, `evaluator`,
`evaluate.sh` and `submission.json` bytes.
If the rendered report would exceed 1 MiB, it shows marked previews of
long fields. Read the full claim in `submission.json` and the full observations
in the raw output files.

The versioned `record.json` lists the build, commands, status, elapsed time,
SHA-256 digests and verdict. Each attempted step has raw `.stdout` and
`.stderr` files, including the tool version in `version.stdout`. The report
is generated from this evidence. `record.sha256` checks the record itself.
These checks can detect damage. They cannot identify who supplied the code.

Copy just the binary and bundles to a fresh directory on the same host.
`--trust-local` explicitly permits execution of the retained code.

```sh
portable=$(mktemp -d)
cp "$tho" "$portable/tho"
cp -R "$results/ordered" "$results/sorted" "$portable/"
(
  cd "$portable" || exit 1
  ./tho replay --trust-local ordered
  ./tho replay --trust-local sorted
)
```

Replay verifies the files and recomputes the original verdict from raw
observations before launching anything. It repeats the correctness checks
from the frozen bytes and compares every case, including the input after
each call. It skips fresh timing and leaves the bundle untouched. Recorded
command strings are never executed.

| Exit | Meaning |
| --- | --- |
| 0 | Help, version, status, a completed pass or rejection, or an agreeing replay. Results go to stdout. |
| 1 | Runtime failure, invalid evidence or replay disagreement. A broken baseline, tool error, timeout or malformed output leaves the comparison unresolved. |
| 2 | Usage error, including no arguments or missing resume or replay consent. |

Diagnostics go to stderr. An unresolved evaluation saves its available
observations and diagnostics. Replay refuses to retry it automatically.

Run `./scripts/check-dedup.sh` after the release build for the explicit Go
check. It swaps candidate bytes under one filename, checks failures, copies
both bundles, deletes the original fixture copy and scratch directories,
then tests replay and refuses damaged evidence.

### Repeat the interruption checks

The ordinary tests use subprocesses and controlled observations without Go.
For the real Go check, build release first. The opt-in test kills a foreground
CLI test process with SIGKILL at a committed checkpoint, removes the fixture
copy, and counts Go calls through a separate logging wrapper. It resumes in
a fresh process, then copies the bundle and release binary away, deletes the
originals and checks independent replay. The synchronization hooks compile
only into library tests.

```sh
cargo test --locked --lib interruptions
cargo build --locked --release
cargo test --locked --release --lib recover_go -- --ignored --nocapture
```

See the [contributor guide](AGENTS.md) for engineering rules and checks, the
[roadmap](ROADMAP.md) for the evidence each milestone requires, and the
[Apache-2.0 license](LICENSE) for terms of use.
