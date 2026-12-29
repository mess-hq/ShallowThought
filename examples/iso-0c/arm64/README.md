# ISO.0c.3 · Tokimo Bubblewrap on Linux ARM64

**BLOCKED before dispatch · cleanup `NotStarted`.** The first missing control
was independent stdout accounting **before discard**. In one guest setup
double, two successful one-byte writes produced **one** byte at the outer
drain. Both pipes reached EOF. The surviving helper still answered. This
measures the pinned keeper's routing with a double. Tokimo never ran.

| [#102](https://github.com/mess-hq/ShallowThought/issues/102) fixture | Expected | Observed |
| --- | --- | --- |
| Job stdout | `x\nx\n` · 4 bytes | Unobserved |
| Job stderr | `done\n` · 5 bytes | Unobserved |
| Exit | 0, no signal | Unobserved |
| Worker and observer charges through cleanup | One shared budget | Neither account started for a trial. No final usage or outstanding reservation. |

One already running, dedicated Lima guest prepared, **0** VM creates or
starts by this task, **1** setup double, **0** candidate starts, submissions,
job entries, command steps, retries or releases. No grant consumed. One
verified export and **1** guest stop. The disk remains. Base
`b2231ac1aa9184ab305844e7b8cfa7ddf6dc4927` includes #113. Native link inputs
are frozen at `a6986fa3b32645d4248bf6ffbc04039a53f6c3e9`. No trial revision.

## What the observer could see

The [keeper][keeper] opens null for child stdout and inherits stderr. The
double sent a direct marker to each 4,096-byte pipe, then a helper sent
another under that exact routing. Only the test harness had a separate
channel for the helper's write return counts. The outer observer alone
could not distinguish a discarded byte from silence.

| Stream | Direct marker | Helper marker and route | Outer capture through EOF |
| --- | --- | --- | --- |
| stdout | A | C to null, write returned 1 | A · **1 of 2** |
| stderr | B | D inherited, write returned 1 | BD · 2 of 2, mixed |

These are test markers, excluding setup diagnostics. The observer had a
different UID. Access to the live helper's I/O counters and descriptor
inventory returned `EACCES`. Even a process total would not partition the
two streams. The direct child had exited 0. After both EOFs the observer
received the helper's reply, checked it was the sole remaining worker task,
wrote once to the bound `cgroup.kill`, collected the adopted helper's SIGKILL
wait and verified no children, processes or threads remained. That last wait
matters for the same reason as in [#113](../../iso-0b/helpers/README.md).

**Next prerequisite** — demonstrate a bounded independent count at the
original writers, including the null route, inherited diagnostics, boot
shell and job pipes. The pinned [init][init] can end a nonblocking drain
without distinguishing EOF from no data before emitting Exit. The
[client][client] conditionally decodes into vectors and the [subscription][sub]
has no byte limit. A downstream queue or exact job bytes cannot restore
lost evidence. No such upstream control was available to these roles.
[Setup and the opt-in procedure](setup.md) cover the other unresolved
limits. No runtime selection, pressure, owner-loss or timing comparison
follows from this observation.

## Costs and custody

| Scope | CPU | Memory | Other observations |
| --- | ---: | ---: | --- |
| Guest setup window | 194.740 s busy | Whole-guest peak unknown | 824.300 s elapsed, root filesystem used bytes increased by 4,828,438,528 |
| 12 instrumented setup commands | 172.756093 s child CPU | Largest child RSS 766,084 KiB | Command windows overlap |
| Double worker after reap | 94,537 µs from zero | 14,229,504 B peak | 3 tasks peak, 0 final, 970,752 B still charged at last read |
| Setup observer and bootstrap | 174,767 µs at last read | 6,864,896 B peak | 2 tasks peak, observer still alive at read |
| Double parent | 270,206 µs at last read | 21,094,400 B peak | 4 tasks peak, no OOM or task-limit events |

The rows overlap. Guest totals use uptime and busy ticks from user, nice,
system, IRQ and softirq at 100 Hz, spanning provisioning to pre-export.
They include unrelated guest services and exclude Mac costs, prior boot,
export and shutdown. Root growth is a `df` delta. It gives neither a high
water mark nor cumulative writes. Command samples use `CLOCK_BOOTTIME`
and `RUSAGE_CHILDREN`. The control launcher excludes the service it asks
systemd to run. Cgroup reads are sequential and include setup work.
The worker was empty before its first charge. The observer's own last
sample cannot settle its final cost.

The private archive outside the disposable volumes matched its exported
copy by SHA-256. Both loop devices detached and all three setup mounts
were released. Lima reported `proxy not found` during unexpose. Two checks
showed `Stopped`, with the instance's agent and driver PID files and sockets
absent on recheck. The retained 48 GiB disk reported 5,782,679,552 allocated
bytes. This is a host file observation, independent of guest `df`. No VM
deletion or global cleanup.

## Replay a clean copy

From a copy of this directory, use Python 3.11+ and the standard library.
The first command needs only [replay.py](replay.py) and the exact
[record.json](record.json) bytes. The second runs the hermetic tests.

```sh
python3 -IB replay.py < record.json
python3 -IB test_replay.py
```

Replay checks the pinned capture before decoding, compares the writer
reports with the routed bytes, checks identity, delegation, waits and
retirement, recomputes costs and checks for evidence of dispatch. Exit 0
means consistent evidence of refusal, 1 rejects a different record and
2 rejects arguments. It cannot authenticate the original guest. The
tests also replay twice in a fresh directory and check both pipe routes
with local descriptors. Neither command can launch the candidate.

[The failed example](fixtures/failed.json) is **synthetic**. It retains
exit 1 and exact output with `Confirmed` cleanup. [Its checker](synthetic.py)
models only that fixed chronology. Each row holds sequence, relative ms,
reservation alias, event and fields. The model assumes a trusted step
boundary and an aggregate snapshot across both roles.
Tests reseal altered copies to check ordering, per-stream offsets, deadlines,
final charges and one synced release independently of the prefix digest.
A valid first settlement survives an invalid duplicate. These cases receive
zero guest credit and are rejected by the observation replay.

[keeper]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L538-L550
[init]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/9296b42c2fa830a5c3252c4287c9509c70714015/src/bin/tokimo-sandbox-init/server.rs#L412-L483
[client]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/init/client/mod.rs#L794-L820
[sub]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L1134-L1140
