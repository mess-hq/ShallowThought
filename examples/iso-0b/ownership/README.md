# ISO.0b.2 · Who can still stop A1?

**Yes, a dedicated caller is worth testing with a real runtime after separate
approval and admission.** When the requester died before its launch reply,
the surviving caller delivered exactly one stop to A1. Losing the caller
destroyed that route. The same name, session and numeric PID led to B1 in
both runs. B1 received no action. **All five native paths stay on HOLD**
with zero candidate, guest or live workload starts.

The base was `b1af4ab9bce4f8632047383412e549151af0f46e`, the planning revision.
[ISO.0b.1](../README.md#what-survives) and the
[phase contract](../../../src/experiment/execution/record.rs) were unchanged
since [#106](https://github.com/mess-hq/ShallowThought/pull/106). That
[double](../doubles.py) supplied both identity and receipt. Here the ability
to stop lives in a separate process. One pipe experiment tests that distinction.

## Reproduce in a copy

Copy just this directory to a private location on macOS or Linux. From the
copy run the focused suite with Python 3.11+ and its standard library.

```sh
python3 -B test_ownership.py
```

For replay alone copy only [replay.py](replay.py) and [evidence/](evidence/)
and run the following command. It creates no children and needs no checkout.

```sh
python3 -IB replay.py
```

## What the parent saw

Each cell gives **expected / observed** counts. The single original dispatch
preceded recovery. The endpoint wait includes the observed exit code.

| After R1 loss | Stop requests | A1 applications | A1 waits | B1 checks | B1 actions | Modeled removals | Modeled releases | Outstanding reservations |
| --- | ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| [C1 survives](evidence/held.jsonl) | 1 / 1 | 1 / 1 | 1 / 1 (0) | 2 / 2 | 0 / 0 | 1 / 1 | 1 / 1 | 0 / 0 |
| [C1 lost](evidence/lost.jsonl) | 0 / 0 | 0 / 0 | 1 / 1 (42) | 2 / 2 | 0 / 0 | 0 / 0 | 0 / 0 | 1 / 1 |

Both had zero B1 stop or removal requests, A2 dispatches, retries and provider
calls. Each used five short-lived children. Each child was reaped. Fixture
disposal after the frozen status had no effect on the decision.

1. The [parent](study.py) synced A1's full reservation and launch intent in
   a private directory. R1 requested launch. The parent kept the reply pipe
   open while A1 reported entry directly. After syncing that effect the parent
   triggered R1's abrupt exit (71), waited for R1 and verified the reply pipe
   had no reader. A1 still answered a probe.
2. The modeled catalog rebound `worker-A1`, `session-A1` and PID 41 to B1.
   The [endpoints](peers.py) reported their own identities, random markers
   and action histories on separate pipes. The parent compared those markers
   and retained only aliases. Both journals match through the first B1 check.
3. A cold R2 opened the journal with only a service connection. A fresh
   challenge had to pass through C1 to A1 and back with the original generation.
   Only C1 held the control writer. Under the fixture's A1-only retirement grant,
   R2 locked the journal, rechecked the evidence and synced stop intent before
   issuing the request. C1 checked the intent. The parent recorded C1's receipt,
   A1's own report and a direct child wait separately.
4. Losing C1 (72) closed the control pipe. A1 reported EOF and exited 42.
   R2 could obtain no fresh proof. The parent retained `hold-A1` and 24 modeled
   workspace bytes for reconciliation. The second B1 probe matched the first.

**Strongest counterexample.** C1 can die even after a valid challenge and
receipt of the stop request. A1 saw zero stops and exited 42. Dropping the
reply *after* application instead gave one stop and exit 0. Both stayed
`Unknown`. Neither a saved proof nor a second reader retried the stop.

## Where the evidence ends

[Settlement](settlement.py) follows the [receipt order](../receipts.py).
Only a proven pre-effect refusal permits `NotStarted`. Intent and silence
retain the charge. After a cooperative stop the observer needs a matching
wait and empty group including helpers, then owned storage with no mounts
before requesting removal. A matching removal, final usage and complete
streams permit one release. The `model` events for these facts are synthetic.
A gap survives a later identical success. Missing streams or usage permit
proven storage removal while the reservation remains held. `Confirmed`
applies only to this double. No continuation is authorized.

The [assignment limits](../fixture.json) stay frozen, including the 60 s
deadline, 10 s cleanup reserve and 30 CPU seconds. Both cases charged 7 + 2
modeled CPU seconds including cleanup. Peak memory and tasks were modeled
at 512 MiB and 6. No checkpoint was created. The journals used 1,483 and
1,057 bytes of the 64 KiB allowance against 8 GiB. Native cost, physical
reclamation, isolation and cleanup remain unmeasured.

The [tests](test_ownership.py) also close the client connection with R1 alive,
force both recovery lock orders and interrupt a copy with no remaining observer.
Status reopens twice before teardown. Replay checks copies twice after source
disposal, pins the reservation and derives the legal sequence and disposition
independently. It rejects altered, missing, repeated and reordered observations.
The stop flag records prior authorization. Only the original observer with
its open reservation and direct A1 wait can request modeled cleanup after launch.
This assumes a trusted parent and private journal. Replay checks consistency
and cannot authenticate the host.

### Interruption before and after release

At `921b3bb`, interrupted replay rejected all seven journal prefixes that
included a release. The tests now reopen **all 336 prefixes** twice and
interrupt the live fixture at each of those seven boundaries. No reopen
changes the journal or issues a request.

| Last durable evidence | Prefixes | A1 state | Reservation | B1 actions observed |
| --- | ---: | --- | --- | --- |
| Before release, including a release request with no receipt | 329 | Unknown | Held | Known only with both checks |
| Released after preflight refusal | 1 | NotStarted | Released | No B1 observation |
| Released before the final B1 check | 3 | Confirmed | Released | Unknown |
| Released and final B1 check recorded | 3 | Confirmed | Released | Zero |

`state` describes A1 cleanup only. For a journal prefix, pass
`interrupted=True` to both `status` and `replay`. Both report
`observation_complete=false`, retain the recorded charges and release, and
direct the reader to reconcile. Neither grants cleanup authority. Without
both B1 checks, `decoy_actions` is `null`. Ordinary replay still requires
the complete export including the status and fixture waits.

On macOS with Python 3.15.3 the 16 schedules used 70 children, none forcibly
stopped. The refusal and silence controls use only synthetic records.
Two cold-reader controls and an interrupted run added six children. The
seven post-release cuts added 34. The deliberately stalled peer alone
required forced teardown. All 111 were reaped.
The real per-trial deadline is 12 seconds including four for cleanup. Children
have their own alarm. Only direct child handles may be killed on timeout.

## Smallest remaining proof for [#101](https://github.com/mess-hq/ShallowThought/issues/101)

| Native path | Lifecycle / starts | Independent proof still missing |
| --- | --- | --- |
| msb-mac · HVF | HOLD / 0 | Bind a private catalog to the original machine and verify VM exit. |
| msb-linux · KVM | HOLD / 0 | Bind the catalog and machine to a supervised group and prove it empties. |
| tokimo-mac · VZ | HOLD / 0 | Keep the caller and verify VM exit and mount release from outside. |
| tokimo-ch · Cloud Hypervisor | HOLD / 0 | Track CH, virtiofsd and sockets even on partial launch. |
| tokimo-bwrap · Bubblewrap | HOLD / 0 | Prove keeper exit, empty namespaces and released FUSE mounts after caller loss. |

The [pinned Tokimo caller](../../iso-0a/tokimo.md#common-admission-and-evidence)
owns a process-local binding that stop can discard even on error. For
[Bubblewrap](../../iso-0c/lifecycle.md#tokimo-bwrap), an outside observer would
need custody before launch of the caller and keeper, monitor, namespace PID 1,
descendants and helper threads. If the caller dies, independently stop the
bound group if necessary, reap it, verify empty membership and match the
original mount and FUSE connection inventory to verified release before
disposal. Parent-death behavior alone cannot do this.
[Microsandbox](../../iso-0a/microsandbox.md#what-the-replies-mean) looks up
names again. Require exclusive catalog custody through stop and removal,
matching sandbox and run IDs and an independently held original machine
birth identity. Refuse any rebind.

A first check requires [separate approval and admission](../../iso-0a/README.md#before-any-start)
for **one disposable attempt, no sibling and no retry**, with outside
accounting through teardown. The [Linux preflight](../../iso-0c/preflight/result.json)
remains BLOCKED with zero inspections. The [ARM64 guard](../../isolated-runner/owner-loss.md#arm64-v3-observation)
covered a different fixture. Neither ordinary CI nor this study qualifies a
native path. The [two-worker trial](../../iso-0a/iso-0b.md) needs its own later decision.
