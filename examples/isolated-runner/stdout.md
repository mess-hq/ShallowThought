# ST.2j.2h · One extra stdout byte

## ARM64 stdout observation

**Experiment DEMONSTRATED** for one reviewed Linux ARM64 fixture
(ST.2j.2h.1). Both saved answers were identical. On replay, the receipts
showed which answer had been cut short.

**Checker INCOMPLETE · 1 matched · 1 incomplete.** The guard counted
one excess stdout byte on the second run. The receipt recorded truncation
even though the retained 4,096 bytes formed a matching answer.

On 2026-12-29 the test-only observer at
[`5d15970`](https://github.com/mess-hq/ShallowThought/commit/5d15970e85260b75fb2c5cb920332c97b3cb0cb8)
ran on Linux `6.12.122+deb13-cloud-arm64`. Trusted preparation built the
observer with Rust 1.100.1 and staged Go 1.27.4 with 372 standard library
archives. Preparation had its own approval and started no fixture.
The Mac independently reconstructed the candidate. A second approval
covered one preflight and one conditional observation for that exact
selection and budget.

Preflight passed. One compiler and one linker built a single
2,556,028-byte executable. Two fresh runs used that same sealed artifact.
The host froze the `SharedV1` question and both expected answers before
the build. Each reply said `positive` holds and cited `n`. Only the number
of trailing ASCII spaces after the 70-byte JSON object differed.

| Run | Exact stdin | Spaces | Stdout | Kept | Excess read | Checker |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| `n-is-1` | `{"n": 1}` | 4,026 | 4,096 B | 4,096 B | 0 B | Matched |
| `n-is-2` | `{"n":2}` | 4,027 | 4,097 B | 4,096 B | 1 B | Incomplete |

The host verified the first run's clean receipt before dispatching the
second. Both runs exited 0. Both streams reached EOF on each run. The
guard read the excess byte during the final drain after the second
process exited. It recorded no stop request or competing failure. The
second receipt says `output_limit`, `truncated=true` and **no exit code**.
The wait status describes the process. The receipt describes the capture.

### Resource use

| Phase | CPU (µs) | Wall (µs) | Peak memory (bytes) | Allocated scratch (bytes) |
| --- | ---: | ---: | ---: | ---: |
| Compile and link | 59,734 | 417,251 | 32,514,048 | 2,658,304 |
| `n-is-1` | 1,792 | 53,158 | 4,747,264 | 4,096 |
| `n-is-2` | 1,324 | 66,584 | 2,650,112 | 4,096 |

Compilation used 16,863 µs CPU and linking added 42,871 µs under the
shared build budget. Neither tool wrote to stdout or stderr. Each run
wrote `scratch held 0 bytes` to stderr and left its exact input in fresh
scratch. The 8 B and 7 B writes each used the **full 4 KiB allocation**.
The counters showed no CPU, wall, memory or scratch overshoot.

Preparation took 279.942 s from the guest start request. Preflight took
0.494 s. Dispatch through console capture and digest pinning took 1.942 s
within the 180 s outer budget. Active human time was unmeasured.

### Independent verification

The Mac pinned the report digest from the original console before
transfer. Independent review checked the spent marker and all 15 resource
readings. It rebuilt the report byte for byte from 14 linked SQLite
facts, the guard record and the exit witness. The journal confirmed four
starts and three durable receipts. Journal inspection alone returned
**HOLD** because it lacks the observer's witness of guard exit. The final
report confirmed guard exit 0 and a complete protocol. The observer and
console capture also exited 0.

Two cold guest replays and one Mac replay agreed byte for byte. The
reader rejected a wrong digest without a verdict. Independent checks
confirmed that the workload processes, units, cgroups, scratch mounts
and temporary trees were gone. After backup verification the guest was
stopped with its disk retained. The reservation is spent. There was no
retry or fallback.

| Item | SHA-256 |
| --- | --- |
| Final observer report | `cc423554c893e00fdf2f2b055f627b130c9f2259797c985807036cc9a73339cc` |
| Retained stdout on both runs | `94556898c972f8c70d667a466880ed25ba0a0158bd27fcb29813ecc0d239919e` |
| Linked executable used twice | `e74fc582249b4d7047dda331bfc5fe08637f5af010ac862d5a82cae7c894af0b` |

Raw evidence stays private. Verification relies on the trusted guest
and observer. The Mac compared recorded executable digests because the
guard had released the artifact. This observation covers excess detected
on final drain. Stopping a live writer, repeatability, enforcement under
pressure and owner loss with Go remain open.

## Offline check

**ST.2j.2h · SIMULATION ONLY.** From the repository root with the
[cached prerequisites](go-fixture.md#check-without-go), this command
uses bounded pipes and reopens a copy of the evidence.

```sh
examples/isolated-runner/go-fixture.sh check-output
```

Four simulated starts produce three receipts, one artifact and the same
checker judgments as above. The command reports `UNMEASURED` and zero
real Go starts because it only simulates the exchange. A separate reader
test matches both full answers when no bytes are lost.

## Scope of the runbook

Only [stdout.go](fixtures/stdout.go) at SHA-256
`f99b0ae2099e5834b1fcf37746fb80c92bc5dd42fe189e8c7ffeb0c04840195c`
uses `tho-linux-arm64-stdout-1`. Relative to the separate
[`trial.go` observation](go-fixture.md#arm64-go-observation), only the
run stdout allowance rose from 256 to 4,096 B. Run stderr stayed at 256 B
and scratch at 4 KiB. Compile and link shared 4,096 B per stream. All
[other limits and trust assumptions](go-fixture.md#what-the-reviewer-selects)
still apply. Both reservations are spent. Any new preparation and
observation need separate approvals.

The [sizing example](../../docs/providers.md#size-a-complete-reply)
and this fixture select no live qualification policy. Saved and generated
evaluator execution, qualification and Sweep stay on hold.

## Trusted preparation only

**Stop for approval before starting the retained guest.** Use the
reviewed revision, a new private lab and a new Mac evidence directory.
Never change old labs, spent markers or backups. Preserve failures and
stop at the first discrepancy. Use Bash and the **first block only** of
[Mac preparation](go-fixture.md#later-only--trusted-preparation) for
`REV`, `DIST`, `DIST_SHA`, `mac`, `guest` and `vm=st-owner-arm64`.
Verify the retained instance against the operator's private inventory,
the mount listing, idle state, user bus, disk and memory headroom.
Then run this block. Only a new delegated unit may initialize its own
subtree. The observer checks the delegation and ancestor headroom
before staging the offline toolchain.

```bash
set -euo pipefail
umask 077
test "$vm" = st-owner-arm64
fixture=f99b0ae2099e5834b1fcf37746fb80c92bc5dd42fe189e8c7ffeb0c04840195c
test "$(shasum -a 256 examples/isolated-runner/fixtures/stdout.go | awk '{print $1}')" = "$fixture"
lab=$(guest bash -c 'umask 077; mktemp -d "$HOME/st-stdout.XXXXXXXX"')
printf '%s\n' "$lab" > "$mac/lab"
limactl copy "$mac/source.bundle" "$vm:$lab/source.bundle"
limactl copy "$DIST" "$vm:$lab/go1.27.4.linux-arm64.tar.gz"
guest bash -se -- "$lab" "$REV" "$DIST_SHA" "$fixture" <<'GUEST' | tee "$mac/setup-console"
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
printf '%s  examples/isolated-runner/fixtures/stdout.go\n' "$4" | sha256sum -c -
unset THO_GIT_COMMIT THO_GIT_DATE
rustc --version | grep '^rustc 1\.100\.1 '
examples/isolated-runner/go-fixture.sh check-output
examples/isolated-runner/go-fixture.sh build
systemd-run --user --quiet --wait --pipe --collect --service-type=exec \
    --expand-environment=no --working-directory="$PWD" \
    -p 'Delegate=cpu memory pids' -p DelegateSubgroup=owner -p ExitType=cgroup \
    -p Restart=no -p UMask=0077 /usr/bin/bash -euc '
        own=$(sed -n "s|^0::||p" /proc/self/cgroup)
        [[ "$own" == */*.service/owner ]]
        parent=/sys/fs/cgroup$(dirname "$own")
        test -z "$(cat "$parent/cgroup.procs")"
        printf "+cpu +memory +pids\n" > "$parent/cgroup.subtree_control"
        exec examples/isolated-runner/go-fixture.sh prepare-output "$1" "$2"
    ' bash "$1" "$3" </dev/null
sha256sum target/go-fixture-observer "$1/candidate.json"
GUEST
date -u > "$mac/setup-end"
limactl copy "$vm:$lab/candidate.json" "$mac/candidate.json"
shasum -a 256 "$mac/candidate.json"
python3 -IB -m json.tool "$mac/candidate.json"
```

**Stop with zero fixture starts.** Independently compare the console
digests, guest and lab binding, revision, observer, distribution, every
tool and archive, fingerprint, import map, recipe, policy and ordered
inputs. Keep setup cost separate. The candidate grants no observation.

## One separately authorized observation

**Stop for a fresh decision.** Maximum one compiler, one linker and
two fresh runs. Use the exact [selection format and first Bash block](go-fixture.md#separate-decision--authorize-one-observation)
through the definition of `delegated` with a fresh observation ID and
independent `APPROVAL`. Use the commands below for this fixture.
Preflight reads only. Verify the selected policy digest and all checks
before proceeding. A missing prerequisite with confirmed zero starts
is **BLOCKED**.

```bash
set -euo pipefail
delegated preflight-output | tee "$mac/preflight"
```

**Only with the grant still in force, invoke once.** The observer spends
the ID and reserves all three attempts before dispatch. The expected
second stop ends the experiment normally. No retry, fallback, replacement
grant or automatic resume. An interruption permits evidence recovery only.

```bash
set -euo pipefail
umask 077
mkdir "$mac/observation"
printf '%s\n' "$APPROVAL" > "$mac/observation/approval"
date -u > "$mac/observe-start"
status=(0 0)
delegated observe-output 2>&1 | tee "$mac/observation/console" >/dev/null || status=("${PIPESTATUS[@]}")
printf '%s %s\n' "${status[0]}" "${status[1]}" > "$mac/observation/status"
date -u > "$mac/observe-end"
python3 -IB examples/isolated-runner/go_recovery.py pin "$mac"
```

## Verify independently

Pin the original console digest on the Mac **before transfer**.
Use the [read-only recovery commands](go-fixture.md#recover-from-a-fresh-bash-shell)
and [backup and shutdown commands](go-fixture.md#verify-a-backup-independently-of-the-outcome).
Confirm the writers have stopped, inspect the journal, check
cleanup independently and run the backup helper. It checks the spent
marker, selection, copied SQLite facts and two cold guest reads against
one Mac read byte for byte. Keep raw evidence private.

Reserve **DEMONSTRATED** for these exact two outcomes on the selected
guest with verified charges, guard and observer exits, successful
capture, cleanup and identical replays. The checker must still say
**INCOMPLETE**. Record **HOLD** and the first missing fact on any failure
or uncertainty. A verified backup of HOLD stays HOLD. Preserve partial
copies and the reservation. Stop the guest only after verified backup
and confirmed cleanup, retaining its disk.
