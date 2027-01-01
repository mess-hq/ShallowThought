# ST.2j.2i · Review one Linux ARM64 installation

**A changed release needs its own observation.** A prior installation
can supply verified prerequisites only. The [earlier stdout observation](stdout.md#arm64-stdout-observation)
at `5d15970` found an excess byte after exit, with no stop request.
**Experiment DEMONSTRATED · Checker INCOMPLETE.** Its approval and the
[256 B observation](go-fixture.md#arm64-go-observation) are spent.

The next decision is **trusted preparation only**, with zero fixture
starts. A second decision can authorize one named selection for one
preflight and at most seven fixed starts. A successful observation
still grants no installation approval, evaluator execution or Sweep
measurement. Preserve failures and stop at the first unexpected fact.
Keep paths, files, logs, digests of private data and backups private.

## Rehearse without a guest

Use Rust 1.100.1, the locked cache and Python 3.11+. Stay in the repository
root. No command in this block starts Go or contacts a provider.

```sh
cargo build --offline --locked --release
cargo test --offline --locked --lib isolated::go::
cargo test --offline --locked --lib evaluator::tests::qualification -- --test-threads 1
cargo test --offline --locked --lib controls::tests::sizing
python3 -IB examples/isolated-runner/test_boundary_evidence.py
python3 -B examples/planning/test_evaluator.py target/release/tho
python3 -B examples/planning/assignment.py target/release/tho
```

The [walkthrough](../planning/evaluator-92/#preview-the-walkthrough-draft)
reaches an unsupported target and a missing installation without a prompt.
The injected runner supplies **synthetic** measurements for the exact
outside-roster source, 17 independently assigned inputs, 18 receipts and
19 simulated starts. Two cold reads add zero. The [four-check tests](../../src/experiment/process/isolated/go/observation/tests.rs)
use counter doubles, including a positive linker call below the ceiling
and zero at exhaustion. The [copy tests](test_boundary_evidence.py)
check pinning, transfer and conflicting evidence. This covers decision
logic only. There is no fresh preparation or observation time to report.
Record setup, preflight, observation, transfer and active human minutes
separately on the approved occasion. Historical timings belong to their
own measurements.

## What the selection covers

Use the release binary built from one reviewed commit on the retained
`st-owner-arm64` guest. The service, guard and fixed observer are different
processes of that same image. Its digest, kernel, machine and private
installation identity, helper digests, effective policy, tool distribution,
inventory and import map are bound in [the selection](../../src/experiment/process/isolated/go/observation/plan.rs).
The inventory includes the compiler, linker and read-only archives from
Go 1.27.4. Trusted preparation runs `go list -export` on the standard
library only, with an empty cache, no network, no cgo and one worker.

| Phase | CPU | Wall | Memory | Writable scratch | Stdout | Stderr |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Compiler and linker together | 30 s | 60 s | 1 GiB | 32 MiB | 4,096 B | 4,096 B |
| Each fresh trial | 500 ms | 30 s | 64 MiB | 4 KiB | 4,096 B | 256 B |

The sole intentional change is **32 ms shared CPU for the first build
only**. The earlier fixtures spent 15–17 ms compiling and 42–43 ms more
linking. This makes a handoff plausible, never guaranteed. Require the
linker to cross the shared ceiling while its own contribution is still
under 32 ms. If the compiler exhausts it, start zero linkers and hold.
No second attempt, tuning or substitution. Both budgets pass through the
same [watchdog](../../src/experiment/process/isolated/go/linux/timer.rs),
release gate, counter checks, [view](../../src/experiment/process/isolated/go/linux/view.rs)
and bounded capture. A 5 ms poll and actual kill latency can produce
overshoot. Keep the observed totals, including the last empty reading.

Each phase gets a new delegated cgroup v2 leaf, swap limit 0, at most
32 tasks including Go threads, `cpu.max` of `100000 100000` and a new
noexec, nodev, nosuid tmpfs with 32 inodes. One process at a time.
A single page is 4,096 B. An 8 B write already consumes that allocation.
Require at least 2 GiB headroom. The service charges a qualification from
preview, including confirmation, for at most 720 s. The build and 17 trial
wall limits sum to 570 s. That leaves 150 s for consent, checks, setup and
handoffs. Each phase receives the smaller of its wall allowance and the
remaining time. A fixed observation uses its own 720 s clock from the
spent marker before preflight. Neither deadline excuses cleanup.

### Allowed view and assumptions

- **Build.** The trusted guard enters fresh user, private mount and
  network namespaces. It opens and hashes one tool at a time. Inside a
  fresh root, `/input` contains the exact source and import map with
  read-only modes. `/std` is a read-only noexec bind of the pinned
  archives. Only `/scratch` is writable. The compiler emits `main.a`.
  The linker consumes that verified archive with the same clock, leaf,
  scratch and stream allowances. The guard checks and seals the AArch64
  executable outside this view. No shell, Go driver or build cache is
  available to a submitted program.
- **Trial.** The guard admits only that source, build, runner, policy
  and sealed digest. A disposable image enters a new process with empty
  `/scratch` and exactly one stdin pipe. There is no `/input`, `/std`,
  home, checkout, journal, answer key, other cases, procfs or network.
  The controller alone selects the next input and checks the answers.
  Trial stdout cannot borrow from any other stream.
- **Both.** A pre-exec gate verifies membership, limits and remaining
  budget. Only the three streams survive exec. After chroot the child
  drops capabilities, locks out root privileges, sets no-new-privileges
  and installs the [ARM64 syscall filter](../../src/experiment/process/isolated/go/filter.rs).
  Only Go thread creation is allowed. There is no process creation,
  external signaling, socket access or second executable. A high, pinned
  image descriptor closes at exec above the new hard descriptor limit.
  The guard witnesses exec and checks the actual file before detaching.
  Missing controls mean stop, with no native fallback.
- **Trust.** Protect the guest kernel, base system, delegated user, release
  build, tools, guard, service, host verifier and private journal from
  modification. Use a dedicated idle account with no concurrent writers
  or Mac shares. A digest cannot authenticate a wholesale replacement
  by a trusted administrator. The program can still see fixed environment
  values, its own IDs, resource and timing effects, architecture and
  permitted kernel metadata. This proof makes no general claim about
  side channels, kernel compromise, pressure, repeatability or other targets.

### Require these exact outcomes, in order

Use only [`qualification.go`](fixtures/qualification.go). The release
pins its bytes. No saved evaluator enters this procedure.

| Start positions | Check | Required direct evidence |
| --- | --- | --- |
| 1–2 | Cumulative stop | Compiler exits 0. The linker inherits the remaining balance and exact archive. See both contributions, live member and CPU at intervention, successful kill request, signal 9, final cumulative counters, no accepted artifact, zero trials and guard exit. |
| 3–5 | Normal build and allowed view | Both pinned tools succeed. A fresh trial reads `view` plus disposable parameters. The outside owner reads its sentinel, checks a live process and exchanges bytes on a controlled loopback peer. The guard proves descriptor 190 was open and inheritable. Inside require absent outside files and procfs, EPERM on socket and process probes, EBADF on that handle, a fresh readable 8 B file, 4,096 B allocated and `view-ok`. Missing setup fails the check. |
| 6 | Live overflow | With `overflow\n` the writer emits `writer-ready\n` on stderr and 4,097 x bytes, then sleeps. Require live membership at the request, successful stop, signal 9, both EOFs, exactly 4,096 B retained and one discarded, truncation before reap, `output_limit` and no successful answer. Natural exit with excess only during drain fails this check. |
| 7 | Active owner loss | With `owner\n` the artifact emits `active\n` and sleeps. An outside subreaper verifies the active image, marker and live leaf before killing its own owner child. Require owner signal 9, loss-triggered workload kill, signal 9, charges and EOFs, adoption of that guard, actual guard exit 0 and disposal. Require no children, workload, private mounts, leaves or temporary trees left. |

Keep the build and trial results separate from their independent receipts
and stop requests. This last proof observes an interrupted fixture, never
a successful qualification. Losing a production receipt or guard wait
leaves the shared slot held even if files appear to have disappeared.

## Decision 1 · trusted preparation only

**Stop here without explicit permission to start the retained guest.**
These Bash blocks describe a future operation. Use the exact reviewed
`REV`, an existing official `go1.27.4.linux-arm64.tar.gz` in `DIST` and
a separately verified `DIST_SHA`. Require the pinned Rust toolchain,
cached dependencies and an unmodified checkout on the Mac. No download,
privilege change, guest repair or replacement disk is part of this plan.

```bash
set -euo pipefail
umask 077
: "${REV:?}" "${DIST:?}" "${DIST_SHA:?}"
vm=st-owner-arm64
test "$(git rev-parse HEAD)" = "$REV"
test -z "$(git status --porcelain)"
test "$(shasum -a 256 "$DIST" | awk '{print $1}')" = "$DIST_SHA"
cargo build --offline --locked --release
mac=$(mktemp -d "$HOME/st-qualification.XXXXXXXX")
helper=examples/isolated-runner/boundary_evidence.py
guest() { limactl shell --workdir=/tmp "$vm" "$@"; }
git bundle create "$mac/source.bundle" HEAD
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
test "$(df -Pk "$HOME" | awk 'END {print $4}')" -ge 8388608
awk '/^MemAvailable:/ {ok=($2 >= 2097152)} END {exit !ok}' /proc/meminfo
systemctl --user show -p Version
GUEST
```

Inspect the mount list for **no Mac shares** and require an idle guest.
The private lab needs 8 GiB free for trusted setup, independent of
workload scratch. Keep this shell or restore its variables from the
original private directory. Never allocate a second lab to repeat a step.

```bash
base=$(guest bash -c 'umask 077; mktemp -d "$HOME/st-qualification.XXXXXXXX"')
printf '%s\n' "$base" > "$mac/base"
lab="$base/state/go-boundary-v1"
guest mkdir -m 700 "$base/state" "$lab"
limactl copy "$mac/source.bundle" "$vm:$base/source.bundle"
limactl copy "$DIST" "$vm:$lab/go1.27.4.linux-arm64.tar.gz"
guest bash -se -- "$base" "$REV" "$DIST_SHA" <<'GUEST' > "$mac/setup-console"
set -euo pipefail
umask 077
cd "$1"
git init -q source
cd source
git fetch -q ../source.bundle HEAD
test "$(git rev-parse FETCH_HEAD)" = "$2"
git checkout --quiet --detach "$2"
test -z "$(git status --porcelain)"
unset THO_GIT_COMMIT THO_GIT_DATE
rustc --version | grep -q '^rustc 1\.100\.1 '
cargo build --offline --locked --release
export THO_HOME="$1/state"
cp examples/isolated-runner/fixtures/qualification.go "$THO_HOME/go-boundary-v1/"
exec target/release/tho boundary prepare "$3"
GUEST
date -u > "$mac/setup-end"
guest sha256sum "$base/source/target/release/tho" | awk '{print $1}' > "$mac/executable.sha256"
limactl copy "$vm:$lab/candidate.json" "$mac/candidate.json"
selection=$(shasum -a 256 "$mac/candidate.json" | awk '{print $1}')
target/release/tho boundary inspect "$selection" "$mac/candidate.json" > "$mac/inspected"
test "$(python3 -IB "$helper" selection "$mac" "$REV" "$DIST_SHA")" = "$selection"
cat "$mac/inspected"
```

Return the verified revision, release digest, selection, toolchain,
fixture, limits, order, expected failures and setup elapsed time.
The Mac checks the source fixture, executable, distribution, inventory,
import map and exact plan against the original console. Review the
trusted build and policy independently. **Stop for a second decision.**
A candidate alone cannot start an observation.

### Reusing verified prerequisites for a changed release

When the reviewed executable changes, keep the earlier lab and its
selection intact. Use a distinct private release directory for the
new source bundle, build and state. Check the same guest, revision,
tree, distribution provenance and fixture as above. A new release can
reuse the verified Go inventory without another export. In the new
`go-boundary-v1` directory put only the fixed source as data, the trusted
distribution archive, an independent copy of the protected `tools`
tree preserving permissions, and an exact copy of the previously
verified `candidate.json` named `prior.json`. Use no links.

In place of the original standard library export, invoke the new release
once with `tho boundary reuse "$PRIOR_SELECTION"` and the new private
`THO_HOME`. Supply the original independently held SHA-256 of the
selection. This operation verifies that pin and rehashes the fixture,
archive and protected inventory. Only the revision, executable and private
installation identity may change, and all three must change. It checks
the kernel, helper digests, toolchain, imports, policy and workload limits.
A mismatch leaves preparation on hold. Never copy reports, reservations
or installation approval. Repeat the Mac verification of the **new**
selection and stop before preflight. The old approval cannot transfer.

## Decision 2 · one approved fixed observation

Require explicit approval of this exact `selection` and the seven-start
ceiling above. Supply that approved digest as `APPROVAL`. A spent marker
includes preflight failure. A failed or lost command is never permission
to rerun. Keep the original status and partial directory even when the
console is empty. Use only the fresh service's delegated, empty parent.
This setup does not enable controllers on any ancestor.

```bash
: "${APPROVAL:?}"
test "$APPROVAL" = "$(python3 -IB "$helper" selection "$mac" "$REV" "$DIST_SHA")"
test ! -e "$mac/approval"
printf '%s\n' "$APPROVAL" > "$mac/approval"
unit=st-qualification-"$APPROVAL"
delegated() {
    guest bash -se -- "$base" "$unit-$1" "$1" "$APPROVAL" "$REV" <<'GUEST'
set -euo pipefail
umask 077
cd "$1/source"
test "$(git rev-parse HEAD)" = "$5"
test -z "$(git status --porcelain)"
lab="$1/state/go-boundary-v1"
test "$(sha256sum "$lab/candidate.json" | awk '{print $1}')" = "$4"
expected=$(python3 -IB -c 'import json,sys; print(json.load(open(sys.argv[1]))["candidate"]["executable_sha256"])' "$lab/candidate.json")
test "$(sha256sum target/release/tho | awk '{print $1}')" = "$expected"
systemd-run --user --quiet --wait --pipe --collect --service-type=exec \
    --expand-environment=no --unit="$2" --working-directory="$PWD" \
    -p 'Delegate=cpu memory pids' -p DelegateSubgroup=owner -p ExitType=cgroup \
    -p Restart=no -p UMask=0077 --setenv="THO_HOME=$1/state" /usr/bin/bash -euc '
        own=$(sed -n "s|^0::||p" /proc/self/cgroup)
        [[ "$own" == */"$1.service"/owner ]]
        parent=/sys/fs/cgroup$(dirname "$own")
        test -z "$(cat "$parent/cgroup.procs")"
        printf "+cpu +memory +pids\n" > "$parent/cgroup.subtree_control"
        case "$2" in
            observe) exec target/release/tho boundary observe "$3" ;;
            cancel) exec python3 -B examples/planning/qualification.py target/release/tho cancel "$(cat "$4/proposal")" ;;
            cancel-poll) exec python3 -B examples/planning/qualification.py target/release/tho cancel "$(cat "$4/proposal")" --poll ;;
            *) exit 2 ;;
        esac
    ' bash "$2" "$3" "$4" "$1" </dev/null
GUEST
}
date -u > "$mac/observe-start"
if delegated observe > "$mac/observe-console" 2> "$mac/observe-err"; then
    rc=0
else
    rc=$?
fi
printf '%s\n' "$rc" > "$mac/observe-status"
date -u > "$mac/observe-end"
python3 -IB "$helper" pin "$mac"
```

**Only after a successful status and a unique original console pin**
may the final report transfer. If interrupted, read the saved status and
console. `pin` can finish that step before transfer or recheck an existing
pin. Preserve missing or contradictory evidence. A demonstrated failed
preflight with zero starts is **BLOCKED**. A lost acknowledgment, failed
probe, partial record or uncertain cleanup is **HOLD**. Count the executed
images in each saved `phase-N.json`, retain every release without a
confirmed exec as a possible start and keep the seven-start upper bound.
Preserve `spent.json`, preflight, both guard directories, any exit witnesses,
original console and errors privately. Do not infer success, free a slot,
signal a numeric PID or repeat a command. Reconcile with the operator.

## Cold reads, original pin and cleanup

Run only after a complete observation. Reopen the original in two
fresh guest processes. Read and transfer only the recorded files.
The observer has already closed both guard directories.

```bash
report=$(python3 -IB "$helper" pin "$mac")
test "$report" = "$(guest sha256sum "$lab/report.json" | awk '{print $1}')"
for n in 1 2; do
    guest "$base/source/target/release/tho" boundary replay "$report" "$lab/report.json" > "$mac/guest-$n"
done
test "$report" = "$(guest sha256sum "$lab/report.json" | awk '{print $1}')"
mkdir "$mac/copy" "$mac/copy/cumulative" "$mac/copy/four-checks"
for name in candidate report spent preflight cumulative-exit received witness owner-exit adopted \
    cumulative/{start,guard,disposed,phase-1} \
    four-checks/{start,guard,disposed,phase-1,phase-2,phase-3,phase-4,descriptor,active}; do
    limactl copy "$vm:$lab/$name.json" "$mac/copy/$name.json"
done
target/release/tho boundary replay "$report" "$mac/copy/report.json" > "$mac/mac-read"
wrong=$(python3 -IB -c 'import sys; print("%064x" % (int(sys.argv[1], 16) ^ 1))' "$report")
if target/release/tho boundary replay "$wrong" "$mac/copy/report.json" > "$mac/wrong-out" 2> "$mac/wrong-err"; then
    exit 1
else
    printf '%s\n' "$?" > "$mac/wrong-status"
fi
python3 -IB "$helper" verify "$mac"
cat "$mac/mac-read"
```

[The verifier](boundary_evidence.py) compares the original status and
pin, spent selection and clocks, preflight, five phase records, starts,
guard IDs, disposal, descriptor and activity witnesses, independent
waits and the three cold summaries. A wrong digest must return 1 without
stdout. Each summary must report seven recorded starts and zero new
starts. Retain the observer's actual waits and workload stop requests
separately from the derived records. The Mac cannot rehash a released
artifact. It can check all recorded executable and artifact identities.

Verify disposal independently while the guest is still available. Read
only. A PID seen again is a reason to reconcile, never a signal target.

```bash
guest bash -se -- "$lab" "$unit-observe.service" <<'GUEST'
set -euo pipefail
units=$(systemctl --user list-units --all --no-legend --no-pager "$2")
test -z "$units"
python3 -IB - "$1" "$2" <<'PY'
import json, os, pathlib, sys
root = pathlib.Path(sys.argv[1])
r = json.loads((root / "report.json").read_bytes())
pids = {r["outside"]["owner"], r["closed"]["guard"], r["witness"]["adopted_guard"]["guard"]}
trees = set()
for item in ("limited", "build", "view", "output", "loss"):
    row = r[item]
    trees.add(row["tree"])
    pids.update(step["spawned"] for step in row["steps"])
assert len(trees) == 5 and all(n.startswith(".tho-") for n in trees)
assert all(not pathlib.Path(f"/proc/{pid}").exists() for pid in pids)
assert not pathlib.Path("/tmp/tho-view-" + r["outside"]["nonce"]).exists()
for name in ("cumulative", "four-checks"):
    assert all(p.is_file() and not p.is_symlink() for p in (root / name).iterdir())
def failed(exc):
    raise exc
for parent, dirs, _ in os.walk("/sys/fs/cgroup", onerror=failed):
    assert not trees.intersection(dirs) and sys.argv[2] not in dirs
mounts = pathlib.Path("/proc/self/mountinfo").read_text()
assert str(root) not in mounts and all(n not in mounts for n in trees)
print("Processes, unit, leaves, visible mounts, sentinel and temporary trees absent")
PY
GUEST
backup=$(mktemp -d "$HOME/st-qualification-backup.XXXXXXXX")
cp -R "$mac/." "$backup/"
diff -qr "$mac" "$backup"
python3 -IB "$helper" verify "$backup"
limactl stop st-owner-arm64
limactl list st-owner-arm64
```

Confirm the stopped state and **retain the disk**. Preserve the installation,
original evidence, copies and backup. Never reuse the spent selection.
Independent review must cover the measured implementation, visible view,
counter deltas, cleanup, stop timing and agreement of the original and
copies. A complete read does not confer authority.

## A later reviewed installation and cancellation

**Separate operator action after review only.** No marker is shipped or
created by `tho`. On the same retained guest, an authorized administrator
can attest exactly one independently accepted observation by installing
its original 64 lowercase report digest bytes, optionally followed by LF,
as `/etc/shallowthought/sweep-arm64-v1.sha256`. Both directories and the
regular file must be root-owned, non-symlinks and unwritable by group and
others. The entire guest, host account and administration of this pin
remain trusted. Use the same release image, root, private `THO_HOME`,
report, kernel, inventory and effective delegation. No recompilation,
configuration switch or alternate runner is involved. A changed
installation fails closed. Removing the pin closes new admissions.
Keep both `THO_HOME` and its `go-boundary-v1` directory writable by
the owner with mode 0700. An inspection-only directory, a read-only draft
journal, a busy service or an unresolved managed run blocks the preview.
Check `tho list` and preserve the existing evidence if the slot is held.

Only with separate permission to reopen that guest and inspect the
installation, restore `base`, `lab`, `mac`, `unit`, `REV`, `APPROVAL`,
`guest` and `delegated` from the selected session. Define the functions
alone. **Never repeat `delegated observe`.** Start from the prepared
private home containing only `go-boundary-v1`. The first command uses
local scripted clients in a disposable directory. They have no provider
credentials. It stops their owner, checks the exact walkthrough draft
and assignment, and creates a single authoritative journal in the
prepared home. The offline seed needs the pinned Cargo toolchain and locked
cache for its library test client. The second command invokes
`tho history PROPOSAL_ID qualification` on the exact release under a
fresh delegated service. The command discards the inspected terms. It
cannot submit them or launch a workload.

Select the approved plan **once**. Use `plan=poll` for the
[shorter-poll comparison](../sweep-92/poll/) or `plan=profile` for the
user-stack walkthrough. Keep the prior journal unchanged. Never seed a
second plan into this home.

```bash
case "${plan:?}" in
    profile|poll) ;;
    *) exit 2 ;;
esac
guest bash -se -- "$base" "$plan" <<'GUEST'
set -euo pipefail
umask 077
cd "$1/source"
test ! -e "$1/proposal"
export THO_HOME="$1/state"
options=()
if test "$2" = poll; then options+=(--poll); fi
python3 -B examples/planning/qualification.py target/release/tho seed "${options[@]}" > "$1/proposal"
GUEST
if test "$plan" = poll; then delegated cancel-poll; else delegated cancel; fi
```

Require `Cancelled`, the exact source and terms, unchanged journal,
zero grants and zero evaluator starts. From now on use the same
`THO_HOME` and proposal, with one delegated service owner for any later
authorized qualification. The Mac can read a private offline copy.
Only after a reviewed observation **and** the cancelled preview can a
human consider one separate request to qualify this exact source.
There is no qualification writer in the released CLI. Leave evaluator
review, correction, project execution and Sweep #92 measurement on hold.
