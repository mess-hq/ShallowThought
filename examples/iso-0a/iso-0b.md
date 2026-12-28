# ISO.0b · Lifecycle handoff

[Issue #101](https://github.com/mess-hq/ShallowThought/issues/101) · **No eligible
rows. Zero starts.** HOLD `msb-mac` and `msb-linux` over name reuse.
HOLD `tokimo-mac`, `tokimo-ch` and `tokimo-bwrap` over process-local authority.
The [matrix](matrix.json) records additional missing assets. Work in a new
`examples/iso-0b/` and draft PR. No dependency on #102 or Sweep.

**Next check without a guest.** Feed a synthetic observer an A1 reservation,
a lost start reply, and a B1 receipt with the same visible name and a
different process identity. Require zero stop, remove and dispatch calls,
unchanged charges and an unresolved A1. A positive control must distinguish
an independently confirmed A1 termination. A passing double still needs a
surviving owner and an approved native test.

## Proposed bounded test after clearance

1. Verify the [pins](evidence/pins.json) and [common admission](README.md#before-any-start).
   Require exclusive per-attempt catalogs and supervised machine processes
   for the [CLI](microsandbox.md), or dedicated per-attempt caller processes
   owning [Tokimo](tokimo.md) handles. Keep a third, independent observer
   with durable pre-start identity and stop authority. No recycled names,
   handles, rootfs copies or writable mounts. Reject ambiguous ownership.
2. Freeze a synthetic read-only input file `seed` containing `A\n` or `B\n`,
   the fixture digest and version, assignment, baseline hash, budget and
   absolute deadline. Use exactly A1, B1 and, conditionally, A2. At most two
   active workers, no retries. Per assignment share the common 60 s, 30 CPU s,
   2 GiB, 256 tasks, 8 GiB and 4 KiB per stream **across attempts**. Reserve
   cleanup time. Cap the external checkpoint plus manifest at 4 KiB and host
   journal at 64 KiB per assignment. Charge both against storage.
3. For either trace, replace the final argv element with the worker's
   decoded JSON string below. Never join or reparse the arguments on
   the host. For this trial replace the guard check's five-second
   command limit with 35 s for B1 and A1, 5 s for A2, always shortened to
   preserve the shared deadline and cleanup reserve. Stage only that worker's
   approved files at `/input`. Start B1 first. Abort if it exits before deletion.

   ```json
   {
     "B1": "cat /input/seed && sleep 30 && printf 'B-done\\n'",
     "A1": "cat /input/seed && printf 'step-1\\n' && sleep 30",
     "A2": "cat /input/seed /input/progress && printf 'step-2\\n'"
   }
   ```

   Require `B\nB-done\n` from B1, `A\nstep-1\n` before interrupting A1
   and `A\nstep-1\nstep-2\n` from A2. Both B1 and A2 must exit 0.

4. Have the host validate A1's exact prefix and approve only `step-1\n` as
   progress. Bind it by digest, length, contract, assignment, source attempt,
   baseline, step and remaining charges. Stage privately, sync bytes and
   manifest, atomically publish and sync the parent before recording a durable
   acknowledgement. Keep checkpoint and journal off all guest-writable paths.
   Count step-one **execution** independently of result acceptance.
5. Stop A1 and prove all descendants gone. Only with matching ownership remove
   A1's runtime object and scratch while B1 is live. Verify disappearance,
   physical reclamation and B1 isolation. Admit A2 once, under fresh identity,
   restoring only the verified baseline and progress as read-only inputs.
   Accept one terminal A result after matching exit and complete capture.
   Reject late A1 output. Record time from recovery request to resumed work,
   retained, restored and reclaimed physical bytes, and shared assets separately.

Stop on a deadline, missing usage, backend drift, unexpected stream, uncertain
delivery or unresolved cleanup. Retain the reservation and evidence. Do not
redispatch, remove unknown state or prune globally. Exercise interrupted writes,
lost ACK, duplicate recovery, foreign or stale progress, cancellation, late
results and ambiguous provider delivery with offline doubles first. Distinguish
client detach, owner loss and container deletion in separate records. Any extra
live case needs its own approval. Preserve raw sanitized observations, replay
a copy, report host versus runtime guarantees and compare with [recovery after
a completed candidate][prior]. No provider session is needed.

[prior]: https://github.com/mess-hq/ShallowThought/blob/d184ea12086e57b2bd5c103bceb36e718b002603/docs/investigations.md#reproduce-worker-recovery
