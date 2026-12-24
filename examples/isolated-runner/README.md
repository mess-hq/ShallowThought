# Build and run an evaluator in isolation

An internal rehearsal of the execution half of ST.2j.2. It builds one
reviewed Go program, runs it on separate inputs and writes down what
happened. It never reads an answer. No `tho` command reaches it, and it
accepts only the four [fixtures](fixtures) named in [pins.json](pins.json).

Start reading at [the runner](../../src/experiment/process/isolated/runner.rs).
Each phase returns a [v1 execution record](../../src/experiment/process/isolated/record.rs)
and separate [evidence](../../src/experiment/process/isolated/evidence.rs):
controls in force, limits as applied, host tools by digest and the reason
for a refusal.

## Reproduce it

The ordinary tests need neither Go nor a sandbox. They drive the same runner
with shell scripts that nothing confines, so their records say `simulated`.

```sh
cargo test --locked --lib experiment::process::isolated
```

The demonstration needs macOS on Apple silicon and Go 1.27.4 from Homebrew.
It takes about 30 seconds, works offline in a temporary directory and prints
one JSON line per attempt. Run it from an ordinary terminal, because
Seatbelt refuses to nest inside another sandbox.

```sh
cargo test --locked --lib demonstration -- --ignored --nocapture --test-threads=1
```

Another Go build, even of the same release, has another fingerprint and is
refused. Accepting one is a reviewed change to `pins.json`. So is any change
to a fixture, a policy file or a build flag.

## The boundary

Each launch is one process that becomes three programs in turn:

```text
sandbox-exec (policy)  →  taskpolicy (memory limit)  →  ./program
```

The kernel applies a [deny-by-default policy](../../src/experiment/process/isolated/seatbelt/run.sb).
A program sees its own directory, which holds a fresh copy of itself and one
empty scratch file. It gets its input on stdin and no environment, arguments
or other descriptors. A build also reads the source and the
[precompiled standard library](../../src/experiment/process/isolated/seatbelt/build.sb).

The Go compiler and linker run directly, one after the other. The `go`
command would have to start them as children, and macOS has no hard limit
for a group of processes. With one process per launch, denying `fork` is the
process limit and a per-process memory limit covers the whole phase.

Replacing a process image drops its memory limit. The policy therefore lets
only `taskpolicy` start the program. The demonstration tries both ways around
this and then exceeds the limit anyway.

| Limit | Held by | When exceeded |
| --- | --- | --- |
| Files, network, processes, exec, signals | Kernel, Seatbelt | The operation fails. The program may go on. |
| Memory | Kernel, whole MiB, rounded down | `resource_limit` |
| Scratch | Kernel, `RLIMIT_FSIZE` on the only writable file | The write fails. `resource_limit` if the signal ends the program. |
| CPU | Supervisor, every 5 ms and at exit | `resource_limit` |
| Wall time, shared deadline | Supervisor, every 5 ms | `timeout` |
| Output | Supervisor, at most 65,536 bytes per stream | `output_limit` |

Limits cover a whole build. The linker gets what the compiler left of the
CPU, scratch and output budgets. `processes` must be 1. Any other value is
refused, because the boundary would enforce something else than it states.
The [policy](../../src/experiment/process/isolated/policy.rs) also caps what a
request may ask for at 5 minutes, 10 CPU minutes, 4 GiB and 256 MiB of scratch.

Before each phase one system program must read a file inside the policy and
fail on one outside. If it does not, nothing is launched.

## What was shown where

| Control or outcome | macOS, Apple silicon | Linux |
| --- | --- | --- |
| Build once, run twice, identical rebuild | observed | unavailable |
| Host files, sockets, TCP, UDP, signals, `fork`, `exec` denied | observed | unavailable |
| CPU, wall, memory, scratch and output limits | observed | wall, scratch and output simulated, CPU and memory from scripted readings |
| Cancel a build and a run, then reuse | observed | simulated |
| Cancel with a child of the program present | simulated, `fork` is denied for real | simulated |
| No sandbox on this host, so nothing starts | observed | observed |
| Stale pin, changed bytes, expired deadline | observed | simulated |
| Lost completion, unknown cleanup | simulated | simulated |

**Linux has no backend.** Both phases return `unavailable` and name the
missing controls. Namespaces with cgroups could enforce the same boundary,
but need delegated cgroups and an unprivileged user namespace that some
distributions turn off. Containers would work on both systems and add a
privileged daemon and an image to trust. Seatbelt was the smallest option
that could be shown complete on a machine at hand.

## Trusted and open

You trust the macOS kernel, `sandbox-exec`, `taskpolicy`, the pinned Go
tools and this process. Apple calls `sandbox-exec` deprecated and documents
no policy language, so the check before each phase matters.

- **The host process must survive.** If it is killed, macOS keeps the
  program running, still confined but without its CPU and wall limits, and
  no record is written. The owner in 2c must save its intent first and treat
  an intent without a record as uncertain.
- **Some facts leak in.** A program can tell whether a path exists, list the
  names in `/` and read its own directory path, user ID, parent process ID
  and processor count. The author contract forbids clocks and randomness.
  Nothing here enforces that, so a program can still use both.
- **CPU can overshoot** by about 5 ms on each processor. Threads are not
  counted, only processes.
- **A refused write is not a verdict.** A program that ignores one can still
  exit 0. Compare `scratch_bytes` with its limit in the evidence.
- **Another process of the same user** could change private files between a
  check and a launch. The launched copy is hashed last to keep that short.

After an uncertain ending the runner keeps the private files, refuses every
later request and retries nothing. Earlier records stay as they are.

## Contract questions

v1 is implemented as written. Two readings are worth settling together:

- A request refused before launch for a passed deadline or a cancellation is
  recorded as `timeout` or `cancelled` with `not_started`. The contract
  requires `not_started` only for `unavailable`.
- A build whose compiler succeeds and whose linker cannot be started reports
  `io_error` with `confirmed`, since something did run.
