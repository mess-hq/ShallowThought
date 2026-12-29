# Build and run an evaluator in isolation

For ST.2j.2i use the [four-check procedure](qualification.md). It binds a
release image and the proposed Linux policy. Trusted preparation, fixed
observation, installation review and evaluator consent are separate decisions.
The recorded results below retain their own policies and spent approvals.

## Earlier fixture rehearsals

An internal rehearsal of the execution half of ST.2j.2. It builds one
reviewed Go program, runs it on separate inputs and writes down what
happened. It never reads an answer. The [checker](../evaluator-controls/README.md)
does. The [macOS exchange](#let-the-checker-judge-it) and the first
[Linux ARM64 Go observation](go-fixture.md#arm64-go-observation) both
used `trial.go`. The ordinary runner accepts only the four fixtures named
in [pins.json](pins.json). A separate test-only Linux observer also admits
[`stdout.go`](stdout.md#arm64-stdout-observation). No `tho` command
reaches these experiments.

Start reading at [the runner](../../src/experiment/process/isolated/runner.rs).
Each phase returns a [v1 execution record](../../src/experiment/execution/record.rs)
and separate [diagnostics](../../src/experiment/execution/diagnostics.rs):
the controls that held the program, the limits as applied, the system build,
host tools by digest and the reason if something did not run. If no program
was reached, the diagnostics list no controls, because none held anything.

## Reproduce it

The ordinary tests need neither Go nor a sandbox. They drive the same runner
with shell scripts that nothing confines, so their records say `simulated`.

```sh
cargo test --locked --lib experiment::process::isolated
```

The demonstration needs macOS on Apple silicon and Go 1.27.4 from Homebrew.
It takes about 30 seconds on a quiet machine, works offline in a temporary
directory and prints one JSON line per attempt. Run it from an ordinary
terminal, because Seatbelt refuses to nest inside another sandbox.

```sh
cargo test --locked --lib demonstration -- --ignored --nocapture --test-threads=1
```

The demonstration first lets the installed `go` command compile the standard
library. That step is trusted and **not confined**. The runner accepts its
result only if every byte matches the pinned toolchain. Whoever calls the
runner in 2c has to supply that directory: `VERSION` with the release and
platform, the `compile` and `link` tools and `std/<import path>.a` for each
package. [The demonstration](../../src/experiment/process/isolated/tests/demonstration/stage.rs)
shows how to make it.

Another Go build, even of the same release, has another fingerprint and is
refused. Accepting one is a reviewed change to `pins.json`. So is any change
to a fixture, a policy file, a limit or a build flag. A change in the code
that applies them needs a new runner version instead. `tho-isolated-2` is the
first that stops a program over its scratch limit. `tho-isolated-1` only
measured the file afterwards.

## One build and two fresh runs on Linux ARM64

**DEMONSTRATED for `trial.go` on one guest.** The independently verified
[Linux ARM64 observation](go-fixture.md#arm64-go-observation) recorded
one compiler, one linker, two fresh runs of one artifact and three
receipts. Both controls matched. Each run used its full 4 KiB scratch
allocation. The private evidence stays offline and the guest stays
stopped. A new observation requires separate authorization.

**Experiment DEMONSTRATED** for the separate [`stdout.go` observation](stdout.md#arm64-stdout-observation).
**Checker INCOMPLETE · 1 matched · 1 incomplete.** Both runs exited 0.
The observer retained identical 4,096 B replies and detected one extra
byte on the second run during the final drain.

The [deterministic `trial.go` example](go-fixture.sh) needs neither Go nor a guest.

```sh
examples/isolated-runner/go-fixture.sh check
```

The **simulated** build shares one CPU counter, clock, scratch mount
and stream budget across compiler and linker. Four simulated starts
produce three receipts, one artifact and two matches. The negative
control gives a well-formed wrong answer for zero and scores 1/2.
The zero real starts reported by `check` refer to this simulation.
See the [Mac and Lima runbook](go-fixture.md) for the approved limits,
read-only preflight, interruption recovery and independent replay.

## Let the checker judge it

Two controls were fixed before anything was built. Zero is not positive and
one is. [exchange.sh](exchange.sh) shows what came of it.

```sh
examples/isolated-runner/exchange.sh check
```

This replays the [recorded exchange](recorded/exchange.json) on any host. It
starts no runner and needs no Go. An excerpt:

```text
exchange · trial.go
PASSED THE LISTED CONTROLS · 2/2
Controls        2 planned · 2 matched · 0 wrong · 0 unreadable · 0 unfinished
Build           exchange-build · exit 0 · cleanup confirmed
Cases met       n-is-0, n-is-1
Evidence        isolated · as the runner reported it beside each record
Applied         as requested, to every program that was reached
```

To observe it yourself, meet the requirements of the demonstration above and
name a directory that does not exist yet. It builds [trial.go](fixtures/trial.go)
once, runs a fresh instance for each input and accepts no other program.

```sh
work=$(mktemp -d)
examples/isolated-runner/exchange.sh observe "$work/result"
```

The trusted preparation above comes first and is **not confined**. After it,
the reviewed program is neither built nor run unless the system build is
`25G342`, where the demonstration passed. Such a refusal is printed with its
reason and saved as evidence. A host without Go or without any backend gets
the reason alone. Both end with status 1, because **the real exchange is
then unverified on that host**. There is no fallback to a simulation.

If cleanup is uncertain, the private files stay in place and the screen says
where. The same holds for files that could not be removed. The decision and
its digest are still printed, and the status is 1. The diagnostics never hold
that path. After an uncertain cleanup they name the last two directories. The
record keeps output as it arrived, and a program can print its own directory.

The exchange is saved as `exchange.json` and read back once. If either fails,
the decision and its digest are printed too, with `Evidence could not be
saved` in place of the replay command, and the status is 1. What was observed
stays true, but nobody can check it again.

Seatbelt refuses to nest, so this shows a real refusal on the same Mac:

```sh
sandbox-exec -p '(version 1)(allow default)' \
  examples/isolated-runner/exchange.sh observe "$work/refused"
```

Keep the printed digest apart from the file. A copy and that digest are
enough to reach the same decision elsewhere.

```sh
examples/isolated-runner/exchange.sh replay FILE TRUSTED-SHA256
```

The [host in the test](../../src/experiment/process/isolated/tests/exchange.rs)
assigns every attempt ID, passes on the frozen input bytes and hands the
record to the checker as the runner encoded it. The diagnostics are saved
beside the record and name its SHA-256. They have to agree with it on the exit
code or signal of the last program and on the CPU time and peak memory of the
phase. The output has to fit the limits as applied, and so do the wall and CPU
time, memory and scratch of a program that ended by itself. Otherwise there is
no decision, on arrival or on replay. The checker repeats what they say about
the boundary and cannot confirm it. If an attempt lacks them, or they name no
system or control for a program that ran, the screen claims no boundary for
any.

The recording stands for the boundary as reviewed today. A test compares it
with [pins.json](pins.json), so a reviewed change there needs a new one. The old
file still replays with its own digest, as the
[one from `tho-isolated-1`](../../src/experiment/process/isolated/tests/exchange/saved/isolated-1.json)
does in a test.

The wrong answer, the interruptions and the invalid output come from
[shell doubles](../../src/experiment/process/isolated/tests/exchange/decisions.rs)
that nothing confines. Their records say `simulated`.

| Program and event | Decision | Evidence |
| --- | --- | --- |
| `trial.go`, both answers right | Passed, 2/2 | observed on macOS, recorded, replayed on Linux and macOS |
| Treats zero as positive | Failed on `{"n":0}`, expected `fails`, observed `holds` | simulated |
| Convincing answer, then exit 3 or a timeout | Incomplete, answer kept and not judged | simulated |
| Clean exit with the byte 255 | Failed for invalid output, byte kept | simulated |
| Compiler fails | Incomplete, no trial | simulated |
| No boundary on this host | Incomplete with the reason, no trial | observed inside another sandbox, and with no backend on both platforms |
| Second trial's cleanup unknown | Failed if the first was wrong, otherwise incomplete. The third never starts. | simulated |

## The boundary

Each launch is one process that becomes three programs in turn:

```text
sandbox-exec (policy)  →  taskpolicy (memory limit)  →  ./program
```

The kernel applies a [deny-by-default policy](../../src/experiment/process/isolated/seatbelt/run.sb).
On its own, that default does not cover system calls, kernel routines or
questions about other processes. The policy denies those too and lists what
the launchers, the system libraries and the Go runtime need.

A program sees its own directory, which holds a fresh copy of itself and one
empty scratch file. It gets its input on stdin and no arguments or other
descriptors. A build also reads the source and the
[precompiled standard library](../../src/experiment/process/isolated/seatbelt/build.sb).

The environment holds one fixed variable, `MallocProbGuard=0`. macOS picks a
few processes at random for an extra memory check, and that check needs a
call the policy denies. Without the variable, 20 of 14,000 launches crashed.
With it, none of 14,000 did.

A program that calls `signal.Notify` crashes, because Go needs a pipe there.

The Go compiler and linker run directly, one after the other. The `go`
command would have to start them as children, and macOS has no hard limit
for a group of processes. With one process per launch, denying `fork` is the
process limit and a per-process memory limit covers the whole phase.

Replacing a process image drops its memory limit. The policy therefore lets
only `taskpolicy` start the program. The demonstration tries both ways around
this and then exceeds the limit anyway.

The kernel counts only memory a program has mapped and may access. The
policy denies the calls that hide memory in one step: protecting it, offering
it back, wrapping it in an entry or remapping it. Two ways stay open, so this
limit catches a program that uses too much, **not one that hides it**. See
[below](#trusted-and-open).

| Limit | Held by | When exceeded |
| --- | --- | --- |
| Files, network, processes, exec, signals, system calls, names, arguments and environment of others | Kernel, Seatbelt | The operation fails. The program may go on. |
| Memory the program maps | Kernel, whole MiB, rounded down | `resource_limit` |
| Scratch | Kernel, `RLIMIT_FSIZE` on the only writable file, no reserving of blocks. Supervisor, every 5 ms and at exit | The write fails. `resource_limit` if the signal ends the program or if appending [got past the kernel](#trusted-and-open). |
| CPU | Supervisor, every 5 ms and at exit | `resource_limit` |
| Descriptors | Kernel, 256 | The call fails. |
| Wall time, shared deadline | Supervisor, every 5 ms | `timeout` |
| Output | Supervisor, at most 65,536 bytes per stream | `output_limit` |

Limits cover a whole build. The linker gets what the compiler left of the
CPU, scratch and output budgets. `processes` must be 1. Any other value is
refused, because the boundary would enforce something else than it states.
An attempt whose CPU time, memory or scratch cannot be measured is an
`io_error`.
The [policy](../../src/experiment/process/isolated/policy.rs) also caps what a
request may ask for at 5 minutes, 10 CPU minutes, 4 GiB and 256 MiB of scratch.

Before each phase one system program must read a file inside the policy and
fail on one outside. If it does not, nothing is launched. This shows that a
policy is in force. It does not try every rule again.

## What was shown where

This table covers the ordinary runner and its doubles. The Linux ARM64
observations of [`trial.go`](go-fixture.md#arm64-go-observation) and
[`stdout.go`](stdout.md#arm64-stdout-observation) used the separate
test-only observer.

| Control or outcome | macOS, Apple silicon | Linux |
| --- | --- | --- |
| Build once, run twice, identical rebuild | observed | unavailable |
| 28 ways out denied: files, sockets, pipes, TCP, UDP, `exec`, signals, names and environment of other processes, System V objects, host and user identity | observed | unavailable |
| Watching another process start and end | **not denied**, observed | unavailable |
| Filling 128 MiB under a limit of 64 and unmapping most of each block | **not stopped**, observed | unavailable |
| `fork`, replacing the image, protecting memory and reserving disk space denied | observed | unavailable |
| CPU, wall, memory, scratch and output limits | observed | wall, scratch and output simulated, CPU and memory from scripted readings |
| Appending past the kernel's scratch limit | observed | the kernel stops it, simulated |
| Cancel a build and a run, then reuse | observed | simulated |
| Cancel with a child of the program present | simulated, `fork` is denied for real | simulated |
| No sandbox on this host, so nothing starts | observed for a build | observed for a build |
| Stale pin, changed bytes, expired deadline | observed | simulated |
| The checker passes two trials of one build | observed | simulated, and the recording replays |
| Lost completion, unknown cleanup | simulated | simulated |

The host could reach the file, the directory, the socket, both ports and the
other process at the time. The demonstration checks that. For the remaining
attempts it checks only that the program was refused.

**The ordinary runner has no Linux backend.** On Linux it returns
`unavailable` and names the missing controls. Namespaces with cgroups
could enforce the same boundary, but need delegated cgroups and an
unprivileged user namespace that some
distributions turn off. Containers would work on both systems and add a
privileged daemon and an image to trust. Seatbelt was the smallest option
that could be tried out on a machine at hand.

## After the owner dies

**Recovery.** The [test owner](../../src/experiment/process/isolated/tests/exchange/recovery.rs)
uses a private SQLite journal outside the runner tree. The observer reads
at a build pause and disconnects. Other readers get `Held` while the owner
works, so they cannot block its commits. Two fresh processes replay the
same 2/2 from one bundle. In a second test, kill the owner with
`SIGKILL` after the second trial has been reaped, before its receipt is
durable. The owner really dies. The workloads are fixed shell doubles.

```sh
cargo test --locked --lib experiment::process::isolated::tests::exchange::recovery -- --nocapture
```

```text
x-build · completed · record verified
x-trial-1 · completed · record verified
x-trial-2 · launch recorded · no completion record
x-trial-3 · never started
Cleanup unconfirmed · new work blocked · simulated
4 starts before reopen · 4 after both reopens · late receipt refused
```

The compiler and linker account for two starts. The journal keeps the
assignment, owner, deadline, private home, dispatches, groups and exact
records with their digests and diagnostics. Committed claims live in the
primary file. After an interrupted write, inspection recovers a copy.
Damaged history leaves later launches unknown and any slot hint unverified.
An intent alone can mean a process survived between spawn and the group
checkpoint. Reopening signals nothing, deletes nothing and cannot restore
an artifact handle.
A missing receipt leaves the verdict open. A recorded `uncertain` can
still leave a complete bundle showing an earlier mismatch.

The owner lock must be free and the history intact. Independent confirmation
that all processes and private files are gone (simulated here) can clear
the cleanup hold for that exact history. Even unused reservations stay
spent. A new assignment needs fresh IDs and its own budget. The journal
assumes a trusted local directory.

**Containment.** [Earlier observations](#what-was-shown-where) leave saved
draft execution **on hold**. This recovery rehearsal measures no isolation.
The table covers the runner and its doubles. The separate Linux probe
uses a fixed Rust workload.

| Resource | macOS after owner loss | Linux |
| --- | --- | --- |
| Memory | The kernel mapping limit remains. Partial unmaps and queued messages can escape accounting. | No backend. Scripted readings only. |
| Scratch | The kernel file limit remains. Appends can bypass it and the supervisor's 5 ms checks stop. | The kernel stopped appends in a double. No confined bound demonstrated. |
| CPU and wall time | Both depend on the supervisor. Neither deadline is enforced after death. | Scripted CPU and simulated timeout only. |
| Cleanup | Seatbelt remains, but nobody guarantees group termination, reaping or file removal. Group numbers can be reused. | Simulated cleanup only. |

The [Linux owner-loss probe](owner-loss.md) stopped before launch on a
read-only x86_64 host. In [ARM64 v2](owner-loss.md#arm64-observation)
the healthy control passed. The busy child survived owner death before
`Started` and the guard stopped it. Both journal reopens showed intent
alone and refused new work. The two CPU readings around owner death
were equal, so the series stopped at **HOLD** with five cases unmeasured.
[Replay v2 offline](owner-loss.md#replay-the-arm64-result-offline).

The [fresh ARM64 v3 observation](owner-loss.md#arm64-v3-observation)
accounted for all seven fixed Rust workloads. The busy child again had
equal adjacent readings, then crossed the CPU threshold while live.
[Replay v3 offline](owner-loss.md#replay-v3-offline). This result applies
only to the tested guest and fixture.

Each enabled platform still needs a reviewed boundary, including process
visibility, and proof of those bounds through owner loss. A [separate transactional grant](../../docs/providers.md#review-a-frozen-proposal)
must bind the current decision, preparation, submission, manifest, runner
and budget before any saved draft can run.

## Trusted and open

You trust the macOS kernel, `sandbox-exec`, `taskpolicy`, the pinned Go
tools and this process. Apple calls `sandbox-exec` deprecated and documents
no policy language, and a system update can change what a rule means. The
diagnostics name the system build, but only after a launch or a failed probe.
The exchange checks it before and accepts only the one on which this
demonstration has passed. The runner itself does not, so another caller has to.

- **The memory limit can be evaded.** Both ways need only calls that every
  program on macOS needs, so the policy cannot deny them. The memory is
  released when the program ends, and the record shows a small peak.
  - The kernel keeps all pages of a block that is unmapped in part and counts
    what is left of it. Ordinary Go code held 512 MiB that way under a limit
    of 64. The host's memory statistics showed that, not the demonstration,
    which only shows that the limit does not stop such a program. Denying
    `munmap` would not help, because mapping over a block does the same.
  - Memory inside messages a program sends to itself is not counted. A C
    program held 256 MiB. Event queues store a little per entry too.

  There may be more ways. A hard bound needs another mechanism, such as a
  virtual machine. **Decide that before running a source nobody has
  reviewed.**
- **The host process must survive.** If it is killed, macOS keeps the
  program running, still confined but without its CPU and wall limits. Nobody
  measures its scratch either, so it can fill the disk by appending. No record
  is written. The kernel's own CPU limit does not help: it sends one signal,
  and Go programs ignore it. Settle this too before running a source nobody
  has reviewed. The [recovery test](#after-the-owner-dies) saves intent
  before dispatch and the group at [`Event::Started`](../../src/experiment/process/isolated/backend.rs).
  A saved path or group alone cannot establish who owns a survivor.
- **The host has two duties of its own.** The [host in the test](../../src/experiment/process/isolated/tests/exchange.rs)
  checks every assigned ID with `Runner::unused` before the first launch. It
  also dispatches nothing more once a program could not be disposed of,
  because the runner does not learn of that.
- **A runner remembers only while it lives.** Its spent attempt IDs and the
  block after an uncertain ending are gone with it. Only the test owner
  above has a durable record of both.
- **Other processes can be watched.** Go timers need event queues, and those
  also report which process IDs exist and when they fork, start a program,
  end and with what status. Names, arguments and environments stay hidden.
- **Some facts leak in.** A program can tell whether a path exists and
  whether it is a directory or executable. It can learn the size of either,
  and so about how many entries a directory has. It can list the names in `/`
  and learn its own directory path and process ID, the user ID, the processor
  model and count, the memory size and the system build. The author contract
  forbids clocks and randomness. Nothing here enforces that, so a program can
  still use both.
- **Two small traces outside.** A program can ask to be told when a directory
  or an executable elsewhere changes, but read neither. One that crashes may leave a report
  in the user's `~/Library/Logs/DiagnosticReports`, written by macOS.
- **CPU can overshoot** by about 5 ms on each processor. Threads are not
  counted, only processes.
- **Scratch can overshoot.** macOS compares its limit with the offset of a
  descriptor, and appending writes elsewhere. A program gets past it by opening
  the file again or seeking back before each write. The supervisor stops it at
  the next check and the record says `resource_limit`, whatever the program
  would have exited with. Until then the disk takes what it writes, and a write
  that has begun still finishes. Checked at this rate outside the runner, C
  programs on one Mac left up to 6 MB under a limit of 4 KiB. Under the ceiling
  of 256 MiB one thread left 560 to 805 MB, and 16 threads on a busy machine
  1.9 GB. None of this is a worst case. Cleanup removes the file.

  A program that shortens the file again between two checks is not noticed. If
  it does so after a check and before it is dead, the recorded size can be
  within the limit although the record says `resource_limit`. A hard bound
  needs a volume of fixed size or a virtual machine. **Decide that before
  running a source nobody has reviewed.**
- **A refused write is not a verdict.** A program that ignores one can still
  exit 0. `scratch_allocated` in the diagnostics gives the disk space behind
  its file.
- **Another process of the same user** could change private files between a
  check and a launch. The launched copy is hashed last to keep that short.

After an uncertain ending the runner keeps the private files, refuses every
later request and retries nothing. Earlier records stay as they are.

## Contract readings

v1 is implemented as written, once, for the runner and the checker. Three
readings are settled and [tested on both sides](../../src/experiment/process/isolated/tests/exchange/readings.rs):

- A request refused before launch for a passed deadline or a cancellation is
  recorded as `timeout` or `cancelled` with `not_started`. The contract
  requires `not_started` only for `unavailable`.
- A build whose compiler succeeds and whose linker cannot be started reports
  `io_error` with `confirmed`, since something did run. The diagnostics give
  the reason.
- An empty, overlong or repeated attempt ID gets an error and no record. A
  second record under the same ID would contradict the first. The host checks
  every ID before the first launch, so one bad ID means that nothing runs.

An exit code or signal that the record cannot state, such as a negative one,
is an `io_error` with a reason and never another number.
