# ST.2j.2h · One extra stdout byte

**ARM64 output enforcement UNMEASURED · zero real Go workload starts.**
The only command for this change is offline. Run it from the repository
root with the [cached prerequisites](go-fixture.md#check-without-go).

```sh
examples/isolated-runner/go-fixture.sh check-output
```

The host freezes the `SharedV1` question and both answers before the
simulated build. Each answer says `positive` holds and cites `n`. The
70-byte JSON object has no newline. Only trailing ASCII spaces differ.

| Run | Exact stdin | Spaces | Stdout | Kept | Excess read | Checker |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| `n-is-1` | `{"n": 1}` | 4,026 | 4,096 B | 4,096 B | 0 B | Matched |
| `n-is-2` | `{"n":2}` | 4,027 | 4,097 B | 4,096 B | 1 B | Incomplete |

**SIMULATION ONLY.** Four simulated starts, three durable receipts and
one sealed artifact. The first run must exit 0 and its exact receipt must
verify before the second dispatch. Both runs report `scratch held 0 bytes`
on stderr and leave their own input in fresh scratch. Both full answers
match in a separate reader test. The second receipt says `output_limit`,
`truncated=true` and no exit code. Its retained prefix alone proves
nothing. The guard reports the actual wait status and any intervention
separately. A natural exit can precede the final read.

Only [stdout.go](fixtures/stdout.go) at SHA-256
`f99b0ae2099e5834b1fcf37746fb80c92bc5dd42fe189e8c7ffeb0c04840195c`
uses `tho-linux-arm64-stdout-1`. Run stdout alone changes to 4,096 B.
Run stderr stays at 256 B and scratch at 4 KiB. Compile and link share
4,096 B per stream. Keep every [other limit and trust assumption](go-fixture.md#what-the-reviewer-selects),
including the 180 s outer budget. The old trial and reservation are spent.
The [sizing example](../../docs/providers.md#size-a-complete-reply)
selects no live policy. Saved and generated evaluators, qualification
and Sweep stay on hold.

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
