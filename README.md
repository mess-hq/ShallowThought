# Shallow Thought

The second greatest computer of all time.

Shallow Thought will let one engineer ask a bounded engineering question,
leave the investigation running locally and come back to evidence they can
check independently. For example, if a proposed change makes a program faster,
the engineer should be able to repeat the measurement and inspect any failures.

## What works today

The `shallowthought` Rust library and its command-line tool, `tho`, can check
one local optimization and replay the evidence after cleanup. You supply the
implementation. Run it in the foreground or submit it to a local daemon,
close the terminal and return from a fresh shell. Both modes use the same
frozen inputs, recovery journal, checks and portable v1 bundle.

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

## Leave a run going across terminals

Use the release build and trusted Go fixture described above. Open each
terminal at the repository root. Only the first shell needs to know the
output path. The default service directory is private to your user.

**Terminal A** starts the service and submits one experiment. Close the
terminal while the evaluator is running.

```sh
./target/release/tho daemon start
results=$(mktemp -d "$HOME/tho-demo.XXXXXX")
./target/release/tho run examples/dedup/ordered.json --out "$results/ordered" --detach
```

A successful submission prints a run ID. Add `--json` for an acceptance
receipt with the original deadline. The verdict comes later. The daemon
uses its own build and the tool search path it inherited at startup.
The client resolves relative submission and output paths in its own
working directory.

**Terminal B** finds the run without any saved shell variables. At the
prompt, paste the `run_id` shown by `list`, including the `run-` prefix.

```sh
./target/release/tho list --json
printf 'Run ID? '
read -r id
./target/release/tho attach "$id"
./target/release/tho status "$id" --json
```

`tho list` shows the 25 most recent submissions, newest first. When older
runs exist, it prints the command for the next page. Choose a page size
from 1 to 100 with `--limit`. For example, `tho list --limit 10 --before "$id"`
shows up to ten runs submitted before that ID. New submissions between
requests leave the boundary in place. Each page shows current run state.

`tho list --json` returns one page as an array. To walk the full history,
pass the last entry's `run_id` as `--before` on the next request and stop
at `[]`. Unavailable runs retain their IDs and diagnostics. If the daemon
no longer knows a boundary ID, start again from the newest page. The
daemon checks only the requested page for listing. Startup and admission
still account for the full history, including runs outside that page.

`attach` reads a fresh snapshot about twice a second. Press **q then Enter**
or **Ctrl-C** to leave. A hangup or closed output pipe also disconnects just
that observer. The client leaves terminal modes unchanged. Multiple clients
can watch, and the run can finish with none connected. A disconnected view
is stale. Reattach to check again. A settled run prints its snapshot and
returns immediately.

Look for `state`, `outstanding`, `completed`, `latest` and `next_action`.
The clock shows time since submission and time left in the original
300 seconds. It freezes when evidence is prepared for publication.
When `publication` is `published`, open `report.txt` under `destination`.
`status` with a destination path still works without the daemon. For a
literal directory name shaped like a managed ID, prefix it with `./`.

### Control the run

Use the ID in the second shell. Each command is a separate choice.

| Command | Effect |
| --- | --- |
| `./target/release/tho pause "$id"` | Record the pause immediately. A running attempt settles under `pause_pending`. A paused run keeps the only slot. A decisive result can still publish. |
| `./target/release/tho resume --trust-local "$id"` | Check the original build, tool identities and deadline before starting any missing step. Resume only work that has never started. |
| `./target/release/tho cancel "$id"` | Permanently close admission and ask the owner to terminate the active group. Check `cleanup` for confirmation. Committed observations and established results survive. |
| `./target/release/tho daemon stop` | Stop the service when idle, including while paused. During execution, wait for completion or explicitly pause or cancel first. |

The deadline includes pause, time without observers and service downtime.
Expiry with missing work leaves the result unresolved. The service refuses
another submission while the slot is held. There is no queue or automatic
retry. Foreground `resume` by path cannot override managed controls.

### Service lifecycle and recovery

`daemon start` explicitly starts a separate session with no terminal streams.
Readiness requires a reply from that service. Inspection never starts it.
Use the same account and environment on one trusted host. By default
`~/.tho/` contains `daemon.sock` and `runs.sqlite3`. For an isolated environment,
set `THO_HOME` to the same absolute private directory in each shell. Its
parent must exist. Use mode 0700 and a short path that fits a Unix socket
name. Managed paths must be UTF-8.

The index reserves an ID and canonical destination. The daemon freezes
the run in its private sibling and confirms the mapping before dispatch
or acknowledgement. If the journal cannot reopen after installation,
restore access and inspect the run by ID. The daemon must verify and
confirm the mapping before a control or trusted resume can take effect,
even in the same session. On restart it drops a reservation that never froze
and recovers a matching frozen run. Progress and evidence live in the run
journal. After a lost reply, use `list` before taking action. Repeating
the same submission with the same six inputs and destination returns the
original ID and deadline. Different inputs at that destination conflict.

After service death, run `daemon start` and `list --json`. Restart can
finish publication from recorded evidence. An interrupted run between
steps needs explicit trusted resume. A recorded pause or cancellation
survives. Missing or mismatched state needs investigation. Preserve both
the index and the original run directory.

**If cleanup is unconfirmed**, an evaluator may have outlived the daemon.
Keep the slot blocked and preserve the scratch files. Account for the
process tree and any effects independently. Neither lock release, a PID,
nor deadline expiry establishes that it stopped. Never signal a remembered
PID. There is no force release. Only after accounting for all work and
preserving the evidence should you retire that environment and authorize
a new experiment in a fresh one.

For normal cleanup, check every mapped run and copy any bundles you want
to keep. Once all work is accounted for, stop the daemon and retire the
service directory and its mapped private siblings together. Removing
individual mapped journals leaves the service unable to account for those
runs. Portable replay needs none of this private state.

## Inspect and recover an interrupted foreground run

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

Foreground state is retained until you remove it. It can contain code, diagnostics and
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
| 0 | Help, version, inspection, accepted service operations, a completed pass or rejection, or an agreeing replay. Results go to stdout. |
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

### Repeat the service checks

The ordinary suite uses isolated service directories, real pseudo-terminals,
controlled shell builtins and independent invocation logs. It covers lost
clients and replies, races, durable controls, daemon death during execution
and the gap between bundle rename and acknowledgement. The existing
`rustix` dependency supplies polling and the test-only pseudo-terminal APIs.

```sh
cargo test --locked --test managed -- --nocapture
cargo test --locked --lib interruptions::daemon -- --nocapture
```

The following opt-in checks wait out the full five-minute clock and run
the real Go fixture, respectively. The Go wrapper counts calls separately
from the journal. Ordered needs five, sorted needs three. The test stops
the daemon and removes the source and private state before replaying each
copied bundle with a copied release binary.

```sh
cargo test --locked --test managed paused_wall_clock_expiry -- --ignored --nocapture
cargo test --locked --release --test managed managed_go -- --ignored --nocapture
```

See the [contributor guide](AGENTS.md) for engineering rules and checks, the
[roadmap](ROADMAP.md) for the evidence each milestone requires, and the
[Apache-2.0 license](LICENSE) for terms of use.
