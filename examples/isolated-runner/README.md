# Build and run an evaluator in isolation

An internal rehearsal of the execution half of ST.2j.2. It builds one
reviewed Go program, runs it on separate inputs and writes down what
happened. It never reads an answer. No `tho` command reaches it, and it
accepts only the four [fixtures](fixtures) named in [pins.json](pins.json).

Start reading at [the runner](../../src/experiment/process/isolated/runner.rs).
Each phase returns a [v1 execution record](../../src/experiment/process/isolated/record.rs)
and separate [evidence](../../src/experiment/process/isolated/evidence.rs):
the controls that held the program, the limits as applied, the system build,
host tools by digest and the reason if something did not run. If no program
was reached, the evidence lists no controls, because none held anything.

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
that applies them needs a new runner version instead.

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
| Scratch | Kernel, `RLIMIT_FSIZE` on the only writable file, no reserving of blocks | The write fails. `resource_limit` if the signal ends the program. |
| CPU | Supervisor, every 5 ms and at exit | `resource_limit` |
| Descriptors | Kernel, 256 | The call fails. |
| Wall time, shared deadline | Supervisor, every 5 ms | `timeout` |
| Output | Supervisor, at most 65,536 bytes per stream | `output_limit` |

Limits cover a whole build. The linker gets what the compiler left of the
CPU, scratch and output budgets. `processes` must be 1. Any other value is
refused, because the boundary would enforce something else than it states.
The [policy](../../src/experiment/process/isolated/policy.rs) also caps what a
request may ask for at 5 minutes, 10 CPU minutes, 4 GiB and 256 MiB of scratch.

Before each phase one system program must read a file inside the policy and
fail on one outside. If it does not, nothing is launched. This shows that a
policy is in force. It does not try every rule again.

## What was shown where

| Control or outcome | macOS, Apple silicon | Linux |
| --- | --- | --- |
| Build once, run twice, identical rebuild | observed | unavailable |
| 28 ways out denied: files, sockets, pipes, TCP, UDP, `exec`, signals, names and environment of other processes, System V objects, host and user identity | observed | unavailable |
| Watching another process start and end | **not denied**, observed | unavailable |
| Filling 128 MiB under a limit of 64 and unmapping most of each block | **not stopped**, observed | unavailable |
| `fork`, replacing the image, protecting memory and reserving disk space denied | observed | unavailable |
| CPU, wall, memory, scratch and output limits | observed | wall, scratch and output simulated, CPU and memory from scripted readings |
| Cancel a build and a run, then reuse | observed | simulated |
| Cancel with a child of the program present | simulated, `fork` is denied for real | simulated |
| No sandbox on this host, so nothing starts | observed for a build | observed for a build |
| Stale pin, changed bytes, expired deadline | observed | simulated |
| Lost completion, unknown cleanup | simulated | simulated |

The host could reach the file, the directory, the socket, both ports and the
other process at the time. The demonstration checks that. For the remaining
attempts it checks only that the program was refused.

**Linux has no backend.** Every request returns `unavailable` and names the
missing controls. Namespaces with cgroups could enforce the same boundary,
but need delegated cgroups and an unprivileged user namespace that some
distributions turn off. Containers would work on both systems and add a
privileged daemon and an image to trust. Seatbelt was the smallest option
that could be tried out on a machine at hand.

## Trusted and open

You trust the macOS kernel, `sandbox-exec`, `taskpolicy`, the pinned Go
tools and this process. Apple calls `sandbox-exec` deprecated and documents
no policy language, and a system update can change what a rule means. The
evidence names the system build, but only after a launch or a failed probe.
2c should check it before, and accept only builds on which this demonstration
has passed.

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
  program running, still confined but without its CPU and wall limits, and
  no record is written. The kernel's own CPU limit does not help: it sends
  one signal, and Go programs ignore it. Settle this too before running a
  source nobody has reviewed. The owner in 2c must:
  1. Save its intent and the path of `Runner::home` before the first launch.
     A new runner gets another directory, so the path cannot be worked out
     later.
  2. Add the process group at [`Event::Started`](../../src/experiment/process/isolated/backend.rs)
     and cancel if that fails.
  3. Treat an intent without a record as uncertain. A survivor is a process
     whose path lies in the saved directory, also if no group was saved.
     `proc_pidpath` gives that path. `ps` shows only `./program`.
- **A runner remembers only while it lives.** Its spent attempt IDs and the
  block after an uncertain ending are gone with it. 2c must save both. The
  evidence gives the process group and the names of the directories left
  behind. A group ID can be reused, so compare the path as above before
  signalling one.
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
- **A refused write is not a verdict.** A program that ignores one can still
  exit 0. Compare `scratch_bytes` with its limit in the evidence, and
  `scratch_allocated` for the disk space behind it.
- **Another process of the same user** could change private files between a
  check and a launch. The launched copy is hashed last to keep that short.

After an uncertain ending the runner keeps the private files, refuses every
later request and retries nothing. Earlier records stay as they are.

## Contract questions

v1 is implemented as written. Three readings are worth settling together:

- A request refused before launch for a passed deadline or a cancellation is
  recorded as `timeout` or `cancelled` with `not_started`. The contract
  requires `not_started` only for `unavailable`.
- A build whose compiler succeeds and whose linker cannot be started reports
  `io_error` with `confirmed`, since something did run. The evidence gives
  the reason.
- An empty, overlong or repeated attempt ID gets an error and no record. A
  second record under the same ID would contradict the first.
