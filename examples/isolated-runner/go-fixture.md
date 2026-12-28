# ST.2j.2d.5 · One Linux Go exchange

**Linux Go unmeasured · zero real Go workload starts.** The [v3
observation](owner-loss.md#arm64-v3-observation) covered a Rust fixture.
The [macOS exchange](README.md#let-the-checker-judge-it) used different
tools and controls. Neither authorizes a Linux build. The retained
`st-owner-arm64` guest stays stopped pending a separate decision.

## Check without Go

From the repository root, use the pinned Rust toolchain, cached locked
crates and Python 3.11 or later. Only the test harness reaches this code.

```sh
cargo test --offline --locked --lib experiment::process::isolated
cargo test --offline --locked --lib experiment::controls
examples/isolated-runner/exchange.sh check
examples/isolated-runner/go-fixture.sh check
examples/isolated-runner/owner-loss.sh check
for v in v2 v3; do
    recording="examples/isolated-runner/recorded/owner-loss-arm64-$v"
    examples/isolated-runner/owner-loss.sh replay "$recording.json" "$(cat "$recording.sha256")"
done
```

The Go example's expected and observed **simulated** counts are four
execs, three durable receipts, one reused digest and 2/2 matches. It
starts zero workload helpers. A separate double says `holds` for zero
and cites `n`. The checker rejects that answer, giving 1/2. The other
readers still show the macOS pass and Rust v1 **BLOCKED**, v2 **HOLD**,
v3 **DEMONSTRATED**. The examples discard temporary doubles. The
portable test also starts two fresh readers of a copied record after
removing its original directory. Neither launches a workload.

The Linux-only pipe tests use the Rust test image. Across eight scenarios
expect eight SQLite owner helpers and eleven gated child spawns, nine of
which reach a harmless stand-in. One case also uses a simulated build
before the run helper. A separate socket setup check uses an inert file
and starts no child. Counters and membership are injected.
No namespaces, mounts, delegated writes, Go or pressure are required for
these tests. CPU stops, Go owner loss and resource enforcement for Go
remain simulated. The 100 ms regression charges 70 ms to the compiler.
A linker gets 30 ms and stops at 100 ms cumulative. Charging 100 ms to
the compiler permits zero linker starts. Resetting the counter would
allow another 70 ms at the first crossing.

If the linker cannot start, confirmed cleanup permits one `io_error`
receipt retaining the compiler charge and output. A lost exec witness
after release leaves the attempt unresolved even after cleanup. Neither
path yields an artifact or starts a run.

## What the reviewer selects

Only [trial.go](fixtures/trial.go) with SHA-256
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
supervision. These are proposed limits. Fit remains unmeasured.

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
delegated preflight | tee "$mac/preflight"
```

Proceed only with successful preflight and the separate grant still in
force. **Invoke the next block once.** No retry, resume, replacement
case or fallback. The observer syncs a create-new spent marker in the
guest home, `result/plan.json` and a journal claim covering all three
IDs before admitting a guard. A disconnect, failure or uncertain effect
ends dispatch authority. Never remove a marker to obtain another attempt.

```bash
date -u > "$mac/observe-start"
rc=0
delegated observe | tee "$mac/console" || rc=$?
date -u > "$mac/observe-end"
awk '$1=="go-fixture.json" && $3=="SHA-256" {print $4}' "$mac/console" > "$mac/trusted"
test "$rc" -eq 0
test "$(wc -l < "$mac/trusted")" -eq 1
trusted=$(cat "$mac/trusted")
[[ "$trusted" =~ ^[0-9a-f]{64}$ ]]
```

## Preserve and independently verify

Keep the console digest on the Mac **before transfer**. If interrupted,
do not run `observe` again. Check the service and remaining processes
read-only. Once the owner and guard have exited, use only the
`inspect` command below from the guest repository root. Preserve all
files, including partial writes, the sole journal, prior tool tree and
the spent marker. No digest from a copied file can replace the console
witness. A missing exit or missing receipt stays **HOLD**. Inspection
can recover a committed checker verdict even when the corresponding
guard save or acknowledgment failed. A damaged journal leaves work
beyond its verified prefix unknown. An unresolved
service, leaf, mount or private file requires a human cleanup decision.

```bash
guest bash -se -- "$lab" "$unit" <<'GUEST'
set -euo pipefail
cd "$1/source"
systemctl --user list-units --all --no-legend "$2*"
find /sys/fs/cgroup -name "$2*" -print
findmnt -rn -o TARGET,FSTYPE
ps -u "$(id -u)" -o pid,ppid,pgid,comm
find "$1/result" -mindepth 1 -maxdepth 1 -printf '%f\n'
examples/isolated-runner/go-fixture.sh inspect "$1/result"
GUEST
```

`inspect` deliberately shows **HOLD** even for the last complete guard
file. It has no observer exit witness. For the successful path independently
confirm no unit, children, leaves, mounts, temporary files or disposable
trees remain. The guest should retain the original lab, reservation,
preparation, selection, journal and evidence. Reopen the final file in
two fresh processes and compare. Copy only the private evidence set and
its manifest. Keep source, tool binaries and caches on the retained disk.

```bash
guest bash -se -- "$lab" "$trusted" "$id" <<'GUEST'
set -euo pipefail
umask 077
cd "$1/source"
file="$1/result/go-fixture.json"
test "$(sha256sum "$file" | awk '{print $1}')" = "$2"
for n in 1 2; do
    examples/isolated-runner/go-fixture.sh replay "$file" "$2" > "$1/read-$n"
done
cmp "$1/read-1" "$1/read-2"
grep '^DEMONSTRATED .*reviewed_fixture' "$1/read-1"
cd "$1"
cmp "$HOME/.st-go-spent-$3" result/plan.json
test -z "$(find result -mindepth 1 -type d -print -quit)"
sha256sum candidate.json selection.json result/{plan.json,go-guard.json,go-fixture.json,guard-admitted,rehearsal.sqlite3} read-1 read-2 > SHA256SUMS
sha256sum -c SHA256SUMS
tar -cf evidence.tar SHA256SUMS candidate.json selection.json result/plan.json \
    result/go-guard.json result/go-fixture.json result/guard-admitted \
    result/rehearsal.sqlite3 read-1 read-2
GUEST
limactl copy "$vm:$lab/evidence.tar" "$mac/evidence.tar"
mkdir "$mac/verified"
tar -xf "$mac/evidence.tar" -C "$mac/verified"
(cd "$mac/verified" && shasum -a 256 -c SHA256SUMS)
cmp "$mac/candidate.json" "$mac/verified/candidate.json"
cmp "$mac/selection.json" "$mac/verified/selection.json"
file="$mac/verified/result/go-fixture.json"
test "$(shasum -a 256 "$file" | awk '{print $1}')" = "$trusted"
python3 -IB - "$mac/verified" "$APPROVAL" "$id" <<'PY'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
load = lambda name: json.loads((root / name).read_bytes())
plan = load("result/plan.json")
guard = load("result/go-guard.json")
report = load("result/go-fixture.json")
assert plan["candidate"] == load("candidate.json")
assert plan["selection"] == load("selection.json")
assert plan["approved_sha256"] == sys.argv[2]
assert plan["selection"]["observation"] == sys.argv[3]
assert plan == guard["plan"] and guard == report["guard"]
assert report["cold"][0] == report["cold"][1]
assert report["witness"] == {"status": {"Code": 0}, "protocol_complete": True}
assert guard["cleaned"]
PY
examples/isolated-runner/go-fixture.sh replay "$file" "$trusted" > "$mac/mac-read"
cmp "$mac/mac-read" "$mac/verified/read-1"
cmp "$mac/mac-read" "$mac/verified/read-2"
if examples/isolated-runner/go-fixture.sh replay "$file" "$(printf '%064d' 0)" \
    > "$mac/wrong" 2>&1; then exit 1; fi
if grep -Eq 'DEMONSTRATED|Checker ·' "$mac/wrong"; then exit 1; fi
```

Only after independent cleanup confirmation, matching replays, the
negative test and verified backup, stop the retained guest without
deleting its disk.

```bash
limactl stop "$vm"
limactl list "$vm"
```

A missing prerequisite with confirmed zero starts is **BLOCKED**.
Failure, missing evidence, an unconfirmed guard exit or disagreement is
**HOLD**. **DEMONSTRATED** requires the complete fixed exchange on this
guest, both controls matched, four accounted starts under the approved
limits, successful guard exit, confirmed cleanup and identical replays.
Record setup and observation durations separately, the operator's active
minutes for pin review, authorization and backup, and every failed or
interrupted attempt. Actual Go costs and operator effort are unmeasured.
