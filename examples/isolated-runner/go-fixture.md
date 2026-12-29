# ST.2j.2d.5 · One Linux Go exchange

**DEMONSTRATED for one reviewed fixture on Linux ARM64.** One build
of [trial.go](fixtures/trial.go) supplied the same executable to two
fresh runs. The checker passed both listed controls. The reservation
is spent. The guest is stopped with its disk retained. Any further
observation needs separate authorization.

The later [stdout observation](stdout.md#arm64-stdout-observation)
used a different fixture, a 4,096 B run stdout limit and a separate
reservation. The 256 B per-stream limits below belong to `trial.go`.

## ARM64 Go observation

On 2026-12-28, the observer at [`08ce390`](https://github.com/mess-hq/ShallowThought/commit/08ce390fd6a2f1861aa9b660fe4586077bdf5415)
ran on Debian 13, Linux `6.12.122+deb13-cloud-arm64`. Trusted preparation
(ST.2j.2d.6) built the observer with Rust 1.100.1 and staged Go 1.27.4
with 372 standard library archives. It started no fixture.

The first delegated preflight was **BLOCKED** by a missing user bus.
It spent no reservation and started no workload. After a separately
approved repair and restart, a fresh grant covered one preflight and
one conditional observation. The original candidate, toolchain,
observer, selection and [limits](#what-the-reviewer-selects) matched.
Preflight passed. One compiler, one linker and two fresh instances of
the linked program all exited 0. There was no retry or fallback.

| Phase | CPU (µs) | Wall (µs) | Peak memory (bytes) | Allocated scratch (bytes) |
| --- | ---: | ---: | ---: | ---: |
| Compile and link | 57,082 | 391,182 | 32,468,992 | 2,666,496 |
| `n-is-0` | 1,184 | 52,371 | 2,670,592 | 4,096 |
| `n-is-1` | 1,495 | 70,343 | 4,747,264 | 4,096 |

The compiler used 15,165 µs CPU and the linker added 41,917 µs under
one shared budget. Each run began with empty scratch. The first wrote
7 bytes and the second wrote 8. Each write used the **entire 4 KiB
allocation**. The recorded counters showed no overshoot.

The question was whether `n` is greater than zero. The `positive` check
returned `fails` for zero and `holds` for one, citing only `n` each time.
Both answers matched the frozen controls.

The table excludes toolchain preparation and time outside the three
phases. The guest start request preceded dispatch by 99 s.
Dispatch, console capture and digest pinning together took about 1.725 s.
Active human time for review and authorization was unmeasured.

### Independent verification

The Mac pinned the report digest from the original console before
transfer. A read-only review reconstructed the report byte for byte
from the 14 linked SQLite facts, guard record and exit witness. It
confirmed four processes started, passed their gates and executed the
expected images. All three receipts, 15 resource readings and both
controls agreed with the reconstruction. Two guest replays and the Mac
reader produced identical summaries. The reader rejected a wrong digest
without a verdict.

| Item | SHA-256 |
| --- | --- |
| Final observer report | `bc0c7480ad9e53aad21d70480c12f163dfebbfcddeeed68d0b73d08184dfa82b` |
| Linked executable used twice | `2bcb87092d2223999a5209b65ac93ade2653f7af4bcc554bfc28b0c623e87c44` |

Journal inspection alone returned **HOLD** as designed. It lacks the
observer's witness of guard exit. The final report recorded guard exit
0 and a complete protocol. The observer and console capture also exited
0. Separate checks confirmed that the workload processes were gone and
their cgroups, scratch mounts and temporary trees had been removed.

**Scope.** The raw records remain private. Verification relies on the
trusted guest and observer. The executable was released, so the Mac
review could compare its recorded digests but could not rehash its bytes.
One observation leaves repeatability, enforcement under pressure
and owner loss with Go open. The [v3 owner-loss series](owner-loss.md#arm64-v3-observation)
used Rust. The [macOS exchange](README.md#let-the-checker-judge-it)
used a different runner. Saved and generated evaluators, qualification
and Sweep remain on hold.

## Check without Go

From the repository root, use the pinned Rust toolchain, cached locked
crates and Python 3.11 or later. Only the test harness reaches this code.

```sh
cargo test --offline --locked --lib experiment::process::isolated
cargo test --offline --locked --lib experiment::controls
examples/isolated-runner/exchange.sh check
examples/isolated-runner/go-fixture.sh check
examples/isolated-runner/go-fixture.sh check-output
python3 -IB examples/isolated-runner/test_go_recovery.py
examples/isolated-runner/owner-loss.sh check
for v in v2 v3; do
    recording="examples/isolated-runner/recorded/owner-loss-arm64-$v"
    examples/isolated-runner/owner-loss.sh replay "$recording.json" "$(cat "$recording.sha256")"
done
```

**ST.2j.2h · SIMULATION ONLY.** `check-output` selects a separate
[stdout fixture](stdout.md). It sends two positive answers through
bounded pipes, copies the journal and report, removes the original
directory and verifies the copy. Both retained answers are identical.
The ordinary checker matches the first and marks the second incomplete
after one extra byte. Four simulated starts, three receipts and one
artifact involve zero helper or Go workload starts. The command's
`UNMEASURED` label applies to this simulation. The separately approved
[ARM64 experiment](stdout.md#arm64-stdout-observation) was **DEMONSTRATED**.
The checker returned **INCOMPLETE · 1 matched · 1 incomplete**.

The original `check` command's zero real starts describe the simulation alone.
The Go example's expected and observed **simulated** counts are four
execs, three durable receipts, one reused digest and 2/2 matches. It
starts zero workload helpers. A separate double says `holds` for zero
and cites `n`. The checker rejects that answer, giving 1/2. The other
readers still show the macOS pass and Rust v1 **BLOCKED**, v2 **HOLD**,
v3 **DEMONSTRATED**. The examples discard temporary doubles. The
portable test also starts two fresh readers of a copied record after
removing its original directory. Neither launches a workload.

The Linux-only pipe tests use the Rust test image. Across the original nine scenarios
expect nine SQLite owner helpers, twelve gated child spawns, ten successful
gate sends and nine confirmed harmless execs. One case also uses a
simulated build before the run helper. A separate socket setup check uses an inert file
and starts no child. Two additional gated Rust writers exercise the live
output stop and final drain with two spawns, gate sends and confirmed
execs. They use no SQLite owner helpers. Counters and membership are injected.
No namespaces, mounts, delegated writes, Go or pressure are required for
these tests. CPU stops, Go owner loss and resource pressure are
simulated here. The 100 ms regression charges 70 ms to the compiler.
A linker gets 30 ms and stops at 100 ms cumulative. Charging 100 ms to
the compiler permits zero linker starts. Resetting the counter would
allow another 70 ms at the first crossing.

If the linker cannot start, confirmed cleanup permits one `io_error`
receipt retaining the compiler charge and output. A lost exec witness
after release leaves the attempt unresolved even after cleanup. Neither
path yields an artifact or starts a run.

**Recovering a lost write (ST.2j.2d.5.1).** The PID is saved before
the gate opens. A failed save of the release can leave that same PID
on disk. The observer, inspection and portable reader count confirmed
spawns, releases and execs from the saved guard. Only the verified
journal supplies `Started` groups and receipts. One pipe test counts
the successful send separately and fails the following save. Two cold
reads report **1 confirmed spawn · 0 confirmed releases · compiler
release unknown · 0/4 confirmed exec · 0/3 receipts**. The build still
carries a possible charge. Both runs are unstarted. No retry is authorized.

The offline recovery rehearsal runs the Bash capture and backup steps
below with a local guest and transfer double, real SQLite journals and
fresh Rust readers. It covers a simulated 2/2 checker result with an
unconfirmed guard exit, a verified HOLD, interrupted evidence and a
complete simulated control. It never contacts Lima or runs Go.

## What the reviewer selects

For the original commands only [trial.go](fixtures/trial.go) with SHA-256
`9f3b419baa1ff79f2f1c3caa93e7a93c85c55d2fbd238268513286bdcffec2c5`
is admitted. The [host](../../src/experiment/process/isolated/tests/exchange/recovery/probe/go/drive.rs)
freezes the two [controls](../../src/experiment/process/isolated/tests/exchange/assignment.rs).
The direct compiler and linker share one mount, stream pair, monotonic
clock and leaf. Each run gets a fresh leaf, an executable copy checked
against the original handle and an empty file named `scratch`.

| Attempt | Wall | CPU | Memory | Writable | Each stream | Required result |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Build | 60 s | 30 s | 1 GiB | 32 MiB | 4,096 B | Both exit 0, one sealed artifact |
| n-is-0 | 30 s | 500 ms | 64 MiB | 4 KiB | 256 B | `{"n":0}` → `fails`, 7 B |
| n-is-1 | 30 s | 500 ms | 64 MiB | 4 KiB | 256 B | `{"n": 1}` → `holds`, 8 B |

No final newline on either input or output. Each check is `positive`,
cites only `n` and reports `scratch held 0 bytes` on stderr. The reader
compares the exact response bytes and independently replays the
[checker](../../src/experiment/controls/mod.rs). A checker pass can
coexist with an operational **HOLD**.

Review the [policy](../../src/experiment/process/isolated/tests/exchange/recovery/probe/go/plan.rs)
and the complete tool inventory before selecting anything. The outer
deadline is 180 s. The guard counts handoff time, native cumulative
`usage_usec`, throttling separately, one memory peak and both logical
and allocated scratch including the archive. Each tool's CPU charge
includes any usage posted since the previous exit. The summary shows
that handoff portion separately. Stable readings preserve the source
and import map and add at least one 4 KiB page per nonempty product.
On truncation each stream retains its prefix and reports how many
excess bytes were actually read. One CPU of bandwidth (100,000 µs
per 100,000 µs) and `GOMAXPROCS=1` limit parallelism.
The 32-task cap leaves room for runtime and system threads. The guard
checks one intended process separately. Swap is off. A 5 ms sampler
bounds polling cost but can overshoot. Final counters still have to pass.
32 inodes allow the root, inputs, intermediates and outputs with limited
room for temporary files. Require 4 KiB pages and at least 2 GiB free
memory on the host and every bounded ancestor for the 1 GiB build and
supervision. The [observed exchange](#arm64-go-observation) fit these
limits with no spare scratch page in either run.

The trusted-guest assumption includes the operator, kernel, utility
programs, immutable reviewed checkout, private local files and absence
of competing same-user writers. A digest kept independently detects a
different copy. It cannot authenticate a dishonest observer. The guard
uses private user, mount and network namespaces. The launcher migrates
before its gate, closes extra descriptors on exec, and the guard checks
the stopped image before continuing it. The watchdog can stop through
the open leaf handle while SQLite or output capture is blocked. The
workload receives only the fixed environment, three streams and staged
inputs. No project, host cache, credentials or `go build` enter the
recipe. This is `reviewed_fixture`. Full filesystem, network and process
visibility safeguards for untrusted code remain open. Saved and
generated evaluators, qualification and Sweep remain on hold.

## Later only · trusted preparation

**Do not run this section under the previous authorization.** First
obtain permission to start the retained guest and prepare tools. This
does not grant observation. Use Bash on the Mac in a clean checkout of
the exact reviewed commit. Supply `REV`, a separately obtained official
`go1.27.4.linux-arm64.tar.gz` path in `DIST` and its independently
verified `DIST_SHA`. No download or installation occurs here. Keep paths,
output, binaries and backups private. Never replace an old lab, reservation
or backup. Stop at the first failure. Do not elevate, enable host
controllers, change policy or select another machine.

```bash
set -euo pipefail
umask 077
: "${REV:?}" "${DIST:?}" "${DIST_SHA:?}"
vm=st-owner-arm64
test "$(git rev-parse HEAD)" = "$REV"
test -z "$(git status --porcelain)"
test "$(shasum -a 256 "$DIST" | awk '{print $1}')" = "$DIST_SHA"
mac=$(mktemp -d "$HOME/st-go-evidence.XXXXXXXX")
git bundle create "$mac/source.bundle" HEAD
guest() { limactl shell --workdir=/tmp "$vm" "$@"; }
date -u > "$mac/setup-start"
limactl start --tty=false "$vm"
guest bash -se <<'GUEST'
set -euo pipefail
test "$(id -u)" -ne 0
test "$(uname -m)" = aarch64
test "$(getconf PAGESIZE)" = 4096
test "$(stat -fc %T /sys/fs/cgroup)" = cgroup2fs
test "$(stat -fc %T "$HOME")" = ext2/ext3
findmnt -rn -o FSTYPE,TARGET
if findmnt -rn -t 9p,virtiofs,fuse.sshfs; then exit 1; fi
df -h "$HOME"
test "$(df -Pk "$HOME" | awk 'END {print $4}')" -ge 8388608
awk '/^MemAvailable:/ {ok=($2 >= 2097152)} END {exit !ok}' /proc/meminfo
systemctl --user show -p Version
GUEST
```

Check the mount listing independently for **no Mac directory mounts**.
Require an idle guest, the existing Rust 1.100.1 toolchain and cached
dependencies. The 8 GiB free disk check allows for the fresh checkout,
Rust target, unpacked distribution, archives and evidence. This is
preparation space, separate from the tmpfs quotas.

```bash
lab=$(guest bash -c 'umask 077; mktemp -d "$HOME/st-go.XXXXXXXX"')
printf '%s\n' "$lab" > "$mac/lab"
limactl copy "$mac/source.bundle" "$vm:$lab/source.bundle"
limactl copy "$DIST" "$vm:$lab/go1.27.4.linux-arm64.tar.gz"
guest bash -se -- "$lab" "$REV" "$DIST_SHA" <<'GUEST' | tee "$mac/setup-console"
set -euo pipefail
umask 077
cd "$1"
git init -q source
cd source
git fetch -q ../source.bundle HEAD
test "$(git rev-parse FETCH_HEAD)" = "$2"
git checkout --quiet --detach "$2"
test "$(git rev-parse HEAD)" = "$2"
test -z "$(git status --porcelain)"
unset THO_GIT_COMMIT THO_GIT_DATE
rustc --version | grep '^rustc 1\.100\.1 '
cargo test --offline --locked --lib experiment::process::isolated
cargo test --offline --locked --lib experiment::controls
examples/isolated-runner/go-fixture.sh build
examples/isolated-runner/go-fixture.sh prepare "$1" "$3"
sha256sum target/go-fixture-observer "$1/candidate.json"
GUEST
date -u > "$mac/setup-end"
limactl copy "$vm:$lab/candidate.json" "$mac/candidate.json"
shasum -a 256 "$mac/candidate.json"
python3 -IB -m json.tool "$mac/candidate.json"
```

`prepare` verifies the distribution digest **before extraction** and
uses only that distribution to run offline `go list -export` with a
new cache. It creates read-only `tools` with the two programs, version
and prebuilt standard library. Its candidate includes the distribution,
every file digest, import map size and digest, target, Rust executable, revision, flags, both
environments and ceilings. A digest binds the guest machine ID and
original lab directory without publishing either. Keep that directory
in place. Compare the console, Mac digest, staged hashes, archive
set and recipe against independent review. Set aside preparation time,
including tests and compilation of the standard library. Keep it out
of workload measurements.

## Separate decision · authorize one observation

**Stop for Tim.** The decision is whether to approve one four-start
exchange on this guest with that exact Linux candidate, policy,
executable, revision and a new 64-lowercase-hex observation ID.
If approved, obtain the separately reviewed compact UTF-8
`selection.json` and its independent SHA-256 in `APPROVAL`. Its keys
must be in the following order, with actual reviewed values, no spaces
and no trailing newline. The candidate digest alone is never sufficient.
The approval file is not emitted by preparation.

```json
{"observation":"ID","revision":"REV","executable_sha256":"EXE","candidate_sha256":"CANDIDATE","policy_sha256":"POLICY"}
```

Place that file in the private Mac directory. Verify the binding before
transferring it. The following service setup creates a fresh user
[delegation](https://manpages.debian.org/trixie/systemd/systemd.resource-control.5.en.html#DelegateSubgroup=)
per invocation. The supervisor lives in its own subgroup.
[ExitType=cgroup](https://manpages.debian.org/trixie/systemd/systemd.service.5.en.html#ExitType=)
keeps the unit alive through guard exit. Only the brand-new delegated
unit's own subtree may be initialized. A missing delegated controller
blocks setup. Preflight itself reads capabilities and pins only.
It cannot establish actual namespace entry, mounting, exec tracing,
enforcement or cleanup.

```bash
test "$(shasum -a 256 "$mac/selection.json" | awk '{print $1}')" = "$APPROVAL"
id=$(python3 -IB - "$mac" "$REV" "$DIST_SHA" <<'PY'
import hashlib, json, pathlib, re, sys
root = pathlib.Path(sys.argv[1])
selection = json.loads((root / "selection.json").read_bytes())
raw = (root / "candidate.json").read_bytes()
candidate = json.loads(raw)
assert selection["candidate_sha256"] == hashlib.sha256(raw).hexdigest()
assert selection["revision"] == candidate["build"]["revision"] == sys.argv[2]
assert selection["executable_sha256"] == candidate["build"]["executable_sha256"]
assert candidate["distribution_sha256"] == sys.argv[3]
assert re.fullmatch("[0-9a-f]{64}", selection["observation"])
policy = json.dumps(candidate["policy"], separators=(",", ":")).encode()
assert hashlib.sha256(policy).hexdigest() == selection["policy_sha256"]
print(selection["observation"])
PY
)
limactl copy "$mac/selection.json" "$vm:$lab/selection.json"
unit=st-go-"$id"
delegated() {
    guest bash -se -- "$lab" "$unit-$1" "$1" "$APPROVAL" "$REV" <<'GUEST'
set -euo pipefail
umask 077
cd "$1/source"
test -z "$(git status --porcelain)"
test "$(git rev-parse HEAD)" = "$5"
test "$(sha256sum "$1/selection.json" | awk '{print $1}')" = "$4"
exe=$(python3 -IB -c 'import json,sys; print(json.load(open(sys.argv[1]))["executable_sha256"])' "$1/selection.json")
test "$(sha256sum target/go-fixture-observer | awk '{print $1}')" = "$exe"
systemd-run --user --quiet --wait --pipe --collect --service-type=exec \
    --expand-environment=no --unit="$2" --working-directory="$PWD" \
    -p 'Delegate=cpu memory pids' -p DelegateSubgroup=owner -p ExitType=cgroup \
    -p Restart=no -p UMask=0077 /usr/bin/bash -euc '
        own=$(sed -n "s|^0::||p" /proc/self/cgroup)
        [[ "$own" == */"$1.service"/owner ]]
        parent=/sys/fs/cgroup$(dirname "$own")
        test -z "$(cat "$parent/cgroup.procs")"
        printf "+cpu +memory +pids\n" > "$parent/cgroup.subtree_control"
        cat "$parent/cgroup.subtree_control"
        exec examples/isolated-runner/go-fixture.sh "$2" "$3" "$4"
    ' bash "$2" "$3" "$1" "$4" </dev/null
GUEST
}
```

For `trial.go` run this preflight. The [stdout companion](stdout.md)
uses its own command with the same delegation function.

```bash
delegated preflight | tee "$mac/preflight"
```

Proceed only with successful preflight and the separate grant still in
force. **Invoke the next block once.** No retry, resume, replacement
case or fallback. The observer syncs a create-new spent marker in the
guest home, `result/plan.json` and a journal claim covering all three
IDs before admitting a guard. A disconnect, failure or uncertain effect
ends dispatch authority. Never remove a marker to obtain another attempt.

```bash
set -euo pipefail
umask 077
mkdir "$mac/observation"
printf '%s\n' "$APPROVAL" > "$mac/observation/approval"
date -u > "$mac/observe-start"
status=(0 0)
delegated observe 2>&1 | tee "$mac/observation/console" >/dev/null || status=("${PIPESTATUS[@]}")
printf '%s %s\n' "${status[0]}" "${status[1]}" > "$mac/observation/status"
date -u > "$mac/observe-end"
python3 -IB examples/isolated-runner/go_recovery.py pin "$mac"
```

The wrapper preserves the observer's nonzero exit even if its output
filter also fails. An empty test selection still fails. The status file
retains the delegated observer exit and the console capture exit
separately. A nonzero observer exit can accompany a valid **HOLD**.
The [helper](go_recovery.py) requires a successful capture
and exactly one complete lowercase SHA-256 line. It pins that digest
on the Mac before transfer. The original console stays private.

## Recover from a fresh Bash shell

**Never repeat the observation block.** Return to the reviewed clean
Mac checkout. Set `mac` to the existing private evidence directory.
Use the same guest and lab. If the guest is stopped, keep it stopped
pending a separate decision. First check for writers, even if capture
failed or the terminal closed. These commands grant no authority to
start a workload or change a reservation.

```bash
set -euo pipefail
umask 077
: "${mac:?supply the existing Mac evidence directory}"
vm=st-owner-arm64
lab=$(cat "$mac/lab")
id=$(python3 -IB -c 'import json,sys; print(json.load(open(sys.argv[1]))["observation"])' "$mac/selection.json")
[[ "$id" =~ ^[0-9a-f]{64}$ ]]
unit=st-go-"$id"
guest() { limactl shell --workdir=/tmp "$vm" "$@"; }
guest bash -se -- "$lab" "$unit" <<'GUEST'
set -euo pipefail
systemctl --user list-units --all --no-legend "$2*"
find /sys/fs/cgroup -name "$2*" -print
findmnt -rn -o TARGET,FSTYPE
ps -u "$(id -u)" -o pid,ppid,pgid,comm
find "$1/result" -mindepth 1 -maxdepth 1 -printf '%f\n'
GUEST
```

Wait until the owner, guard and all other writers have stopped. If
uncertain, pause for a human decision. Inspect the original journal
read-only. Keep this output private and separate from the final report.

```bash
inspection=$(mktemp "$mac/inspect.XXXXXXXX")
guest bash -se -- "$lab" <<'GUEST' > "$inspection"
set -euo pipefail
cd "$1/source"
examples/isolated-runner/go-fixture.sh inspect "$1/result"
GUEST
```

Inspection lacks an observer exit witness and always reports **HOLD**.
It can recover a committed checker result even if the acknowledgment
or guard save failed. A damaged journal leaves work beyond its verified
prefix unknown. With a missing capture status, failed console capture,
missing or ambiguous digest, missing report or failed inspection, stop
at the available private evidence. Record which fact is missing.
Never trust a digest computed from a transferred report. Keep the
reservation, originals, partial files, tool tree and disk. No new
dispatch, attempted repair of the journal or removal of a spent marker.

## Verify a backup independently of the outcome

Use the same private `mac` directory. Once writers have stopped, check
independently for surviving units, processes, leaves, mounts, temporary
files and disposable trees. Set `cleanup=confirmed` only after verifying
their absence. Otherwise leave it unconfirmed and request a human
cleanup decision. A valid final report can still be backed up.

```bash
set -euo pipefail
umask 077
: "${mac:?supply the existing Mac evidence directory}"
cleanup=${cleanup:-unconfirmed}
python3 -IB examples/isolated-runner/go_recovery.py backup "$mac" "$cleanup"
```

The helper rechecks the original status, console and pin before any
transfer. If the shell closed after saving status but before pinning,
it can pin the original Mac console here. The guest compares its spent
marker to the plan and the final file to that pin. Two fresh guest
readers replay the final file. The Mac receives their SHA-256 manifest
and copies only the listed evidence and outputs to a new private
`backup-*` directory. No original is overwritten. A rollback journal,
if present, travels with its database. Other unresolved files stay
on the guest.

The Mac checks each hash and the independent digest, original selection,
approval and candidate. The [offline reader](go-fixture.sh) checks the
plan and guard bytes, reconstructs both cold audits from the copied
SQLite evidence and replays the checker. Its output must match both
guest reads byte for byte. A wrong digest must fail without any verdict.
For a successful experiment the original console must match the full
summary and digest. Only the delegated controller list and the preflight
line for the approved policy may precede them. Any extra evidence or
unexpected output keeps the experiment on **HOLD**.
Only a successful verification writes `VERIFIED`. A failed transfer,
invalid file or disagreement leaves **HOLD**. Retain all partial copies
privately and use only read-only inspection. Do not report an unverified
checker result.

A verified backup of **HOLD** remains **HOLD**. Record the observer
status, checker, guard witness, recorded cleanup and independent cleanup
separately. A missing prerequisite with confirmed zero starts is
**BLOCKED**. **DEMONSTRATED** requires the complete reviewed exchange
under the approved limits, four confirmed execs, three receipts, one
artifact, successful guard and observer exits, confirmed cleanup and
identical replays. For `trial.go` both controls must match. For
[`stdout.go`](stdout.md) the first must match and the second must be
incomplete solely because of the observed extra stdout byte. A double
remains simulated.

Only after verified backup and independent cleanup confirmation, set
`backup` to the new `backup-*` name printed above. Check the decision
again before stopping the retained guest. Leave its disk intact.

```bash
set -euo pipefail
: "${mac:?}" "${backup:?supply the verified backup name}"
[[ "$backup" =~ ^backup-[a-zA-Z0-9_-]+$ ]]
test "$cleanup" = confirmed
copy="$mac/$backup"
test "$(shasum -a 256 "$copy/result/go-fixture.json" | awk '{print $1}')" = "$(cat "$mac/observation/trusted")"
grep -q '^Experiment · .* · reviewed_fixture$' "$copy/VERIFIED"
grep -q 'independent cleanup confirmed · unresolved files False$' "$copy/VERIFIED"
limactl stop st-owner-arm64
limactl list st-owner-arm64
```

Record setup and observation durations separately, the operator's active
minutes for pin review, authorization and backup, and every failed or
interrupted attempt. Keep setup costs separate from the measured phases.
