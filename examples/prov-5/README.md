# PROV.5 · One approval produced two requests

**HOLD Pi v1.12.0.** One tool-free turn sent the frozen question twice.
A streamed a call to the nonexistent `unavailable_fixture` function. Pi
reported a failed tool operation and sent a second Chat Completions POST
over the same TCP connection. That POST repeated the system and user
messages, adding the assistant call and the tool-not-found result. A read
all 1,760 bytes before replying 409. Rejecting the transcript could no
longer prevent the second disclosure.

The [trial and owner matrices](../../docs/provider-architecture.md#prov5--try-to-disqualify-pi-offline)
define the decision. The [sanitized observations](evidence.json) retain the
pins, hashes, counts, response order, size, timing and disposition. No
model, account or LM Studio was involved. OpenCode remains on HOLD.

## What ran

Each row required one Pi start, one seekable stdin handoff, zero discovery
GETs and one inference POST to A. All three saw one TCP connect, zero helper
or login starts, zero denied attempts, zero requests or prompt bytes at B
and confirmed cleanup. Each first request matched the entire approved
request. The initial 1,529-byte HTTP body was identical across cases.

| Response at A | Starts | Handoffs | GET | POST | stdout / stderr bytes | Time | Outcome |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Valid choice, stop, end marker | 1 | 1 | 0 | 1 | 9,241 / 0 | 427 ms | One accepted candidate, exact ordered source |
| 503 after full receipt | 1 | 1 | 0 | 1 | 5,976 / 0 | 375 ms | Terminal error, no retry or answer |
| Unsolicited tool call | 1 | 1 | 0 | **2** | 10,038 / 0 | 376 ms | Rejected, request ceiling violated |

Pi exited **0** in every case. The 503 ended with an assistant error and
no continuation. The last transcript had a tool start, an error result
and another turn. The trace shows no helper execution. The second POST
alone settles the question. No tool was supplied. The stub supplied
synthetic usage of 27 input and 19 output tokens on success. Initialized
zeros, a requested model echoed by Pi and an estimate establish neither
server identity nor a bill.

**Stopped at the tool case.** The same-frame two-choice case and all
remaining Pi rows were unrun, including selection, chunking, other
whitespace and size cases, model and response faults, missing usage,
redirect, cancellation, expiry and mapping changes across restart.
Fixture tests for some of these conditions provide no Pi qualification.

The base was `ade09c848a3d034671c1192d91f041f95264f888`. The first capture
at `9c7ccd248ef78dbe74068bee1b043fd6912091df` initially stopped the
harness. Its file offset remained zero despite exact receipt at A, and
the pending snapshot already contained the final text. Neither is a
second answer or evidence of a lost prompt. At
`87d191c0776ca440d6108374e8191f6acffc7234` we rechecked those same bytes
offline, counting the descriptor handoff, comparing the recovered prompt
and requiring any pending text to agree with the answer. We also pinned
the complete SDK headers. The valid row passed. The next fresh process
received the 503. No Pi case was repeated. The two revisions share the
same input, launch, containment, observer and response fixtures.
Subsequent checks of the harness used the saved observations and
synthetic controls only. The ordinary test checks the pinned inputs,
first request digest, response digests and counts in the published
record. Raw transcripts and trace files remain private.

## Reproduce the counterexample

From the repository root, the ordinary checks need only the repository
toolchain and Python 3.11+. They never start Pi or contact a service.

```sh
python3 -B examples/prov-5/test_trial.py
cargo test --locked --lib generated::live::
cargo test --locked --lib synthesis::checked::integrity
```

We also ran the optional native executable doubles with local Git and
Go. Both accepted the ordered candidate and rejected the sorted one.
Replay ran three correctness checks for each copy after deleting the
original workspace. This check needs no account or model.

```sh
cargo test --locked --lib generated::live::claude_and_codex_double_go -- --ignored --nocapture
```

The separate opt-in trial needs Python 3.12+, a trusted local Docker
engine on Linux arm64 with Landlock network support, seccomp and tracing
of unprivileged children. The measured engine used LinuxKit on arm64.
Prepare the [Pi release](https://github.com/earendil-works/pi/releases/tag/v1.12.0),
[Debian tracer](https://deb.debian.org/debian/pool/main/s/strace/strace_6.1-0.1_arm64.deb)
and Python image separately. The tracer counts process and connection
attempts invisible to the listeners. No install or account setup is needed.

```sh
mkdir -p target/prov-5
curl -fLsS https://github.com/earendil-works/pi/releases/download/v1.12.0/pi-linux-arm64.tar.gz -o target/prov-5/pi-linux-arm64.tar.gz
curl -fLsS https://deb.debian.org/debian/pool/main/s/strace/strace_6.1-0.1_arm64.deb -o target/prov-5/strace.deb
docker pull --platform linux/arm64 python@sha256:e7eb637a371cde6969075753238611dfda78dc9eeea4b5790708ebf4f1addee7
```

Run the isolated controls alone or explicitly supply the archive for a
fresh sequence. The latter repeats the controls before any Pi launch.

```sh
python3 -B examples/prov-5/run.py --controls-only --strace target/prov-5/strace.deb
python3 -B examples/prov-5/run.py --pi target/prov-5/pi-linux-arm64.tar.gz --strace target/prov-5/strace.deb
```

Budget up to four fresh synthetic turns in order, stopping at the first
violation. Exit 0 means the controls alone passed. Exit 1 means HOLD.
Exit 2 means BLOCKED, including if the image, pinned files, isolation or
observation controls are missing. Check `stage` for the prerequisite.
Setup timeouts and confirmed executable refusals leave the case unrun.
Passing stdin to the tracer alone does not prove delivery to Pi. After
dispatch, a watchdog timeout gives HOLD even if cleanup also fails.
An incomplete trace leaves exact process counts unknown. The report
retains lower bounds and fails on
any observed extra start, blocked traffic or extra POST. Four clean cases
would require the rest of the matrix before a decision.
Each invocation retains its summary and raw captures in a new private
directory under ignored `target/prov-5/`. If cleanup is unconfirmed, use
the private `.container` file to identify the guest. Keep raw data private.

### What the instruments measure

- [The contract](contract.py) fixes the entire command, retry settings,
  model, synthetic marker, schema and system context, including the public
  model description and neutral working directory. The owner doubles
  check the [prompt prefix](prompt.txt) and [schema](candidate.schema.json)
  against the existing worker. Append [baseline.go](../dedup/baseline.go)
  including its LF. The 805-byte prompt becomes 863 bytes of compact
  framing v1, 914 of the 4,096 allowed bytes as a JSON string.
  [The service](service.py) returns [ordered.go](../dedup/ordered.go)
  as a claim and source, with one index-zero choice and a normal stop.
- [The host](run.py) verifies the archives, disables pulls and starts one
  read-only, network-disabled guest per case. Only the synthetic fixture
  files and pinned programs are mounted. A separate 60-second watchdog
  covers each guest through teardown. [The guest](guest.py) binds both
  listeners before [restricting](isolation.py) new sockets to IPv4 streams
  and TCP connections to those ports. Only loopback is up. The restrictions
  apply to the recorder, Pi and descendants. No new listener is permitted.
  A alone is approved. B exists to detect forbidden delivery.
- [The control](probe.py) exercises two requests on one connection to A,
  a request to B and a denied third port from a child. Each measurement
  also checks tracing and denial before Pi can start. Pi receives only
  fresh HOME, TMPDIR and PI_CODING_AGENT_DIR. [The observer](observer.py)
  follows execs, forks and connects independently of CLI output. It drains
  pipes and HTTP connections through group exit, with a 45-second deadline
  and 64 KiB per stream. A reads the entire request before responding and
  keeps listening after it. The controls use separate observations.
- [The decoder](decoder.py) sees only the expected stdin, streams and exit.
  It checks the user turn, text deltas, terminal copies, settlement and
  final JSON independently of schema forwarding. A separate check of tool
  events distinguishes the specific missing fixture from reported success
  or an unknown outcome, even without a child process. The observer can
  reveal a second wire choice even when a clean transcript hides it. The
  stub cannot test actual schema enforcement, weights or inference quality.

## Independent owner evidence

The [direct executable](../../src/experiment/tests/interruptions/daemon/generated/live/direct.rs)
uses the existing test-only Echo protocol. It logs starts and complete
stdin receipts outside the journal. The [native fixtures](../../src/experiment/tests/interruptions/daemon/generated/live)
cover model conflicts and checked login. There is no HTTP in this suite.
Each row had zero discovery and zero inference. Counts are per assignment.

| Case | Starts | Receipts | Owner observation |
| --- | ---: | ---: | --- |
| Wrong or missing grant, cancelled before worker admission | 0 | 0 | No attempt admitted |
| Executable removed after intent, restored before resubmission | 0 | 0 | Settled failure, one attempt spent |
| Owner killed at intent | 0 | 0 | Unsettled, possibly sent, reuse blocked |
| Owner killed after receipt | 1 | 1 | Same block, scratch retained, late answer refused |
| Disconnect, reattach, duplicate submission and recovery | 1 | 1 | Frozen candidate paused until exact digest approval |
| Malformed answer, exit 9, cancellation during writing or before settlement | 1 | 1 | One attempt, no candidate or retry |
| Native model conflict | 1 direct or 1 check + 1 model | 1 | No candidate or retry |
| Unconfirmed login | 1 check | 0 | Prompt withheld |

Only the independent log distinguishes the two crashes. Restart does not
make either outstanding intent safe to reuse. With the executable, settings
and original workspace removed, the copied success verified without
execution. Trusted replay ran only the three correctness steps. Changed
candidate bytes, attempt ID, approval, usage and delivery failed with new
outer checksums. Private path, auth, header and stream markers stayed out
of checked status, diagnostics, journal, report and copied files.

## PROV.6 remains closed

1. **CLI evidence fails.** One turn exceeded the request ceiling. The
   second task shape and remaining failure and cleanup cases are unproved.
2. **Owner tests pass. Route enforcement is unresolved.** This disposable
   namespace confines the synthetic service. Its recorder deliberately
   admits the extra POST to observe it. No reviewed production mechanism
   freezes the serving process and private model mapping or enforces one
   request before acceptance on a reused connection. A post-call count
   cannot provide that guarantee.
3. **Human approval is outstanding.** No role, compatibility change,
   provider grant, adapter or live use is authorized.
