# Decide whether a shorter Sweep poll deserves confirmation

**No measurements are included.** The [archive](../README.md) motivates
the question. This procedure uses a fresh stock scan for every pair.
It addresses [Sweep #92](https://github.com/ziflex/sweep/issues/92) on
one warm Linux ARM64 tree. Before committing a budget, check that the
question is still open at the reviewed revision. Keep active operator
minutes, interventions and reasons for stopping with the private record.

The [plan](../../evaluator-controls/poll/plan.json), [public contract](../../evaluator-controls/poll/public/contract.md)
and [program](../../evaluator-controls/poll/evaluator.go) are reviewable
without a guest. Planning uses scripted replies. The service owns the
collector, scoring, guard and journal. No live model call is needed.

## Check the path offline

From the Shallow Thought root, use Python 3.11+ and the pinned Rust
toolchain. The ordinary tests use supplied observations and scripted
replies. They launch neither a scanner nor a Go program.

```sh
cargo test --locked --offline --lib sweep_92
cargo test --locked --offline --lib '::poll::'
cargo build --locked --offline --release
python3 -B examples/planning/test_poll.py target/release/tho
```

The [independent controls](../../evaluator-controls/poll/withheld/cases.json)
exercise both caps, threshold equality and one-unit misses, negative
savings, priority of the CPU floor, warm-ups, system CPU, pair order,
ratios, vote splits, missing rows, a zero denominator and failures.
A [separate reader](../../planning/poll_verify.py) uses rational arithmetic.
The release has the public interface and pins. The author sees neither
the assigned cases nor the expected answers. Synthetic checks say nothing
about real speed or the behavior of an unexecuted draft.

## Prepare trusted inputs without starting Sweep

Review [build.py](build.py) and [prepare.py](prepare.py). Supply absolute
paths. On the Mac, `SWEEP` is a local checkout at
`3f4740abca420f8d84268cccf4087c33c7a10287`. `KIT` is a new path in
private storage outside either repository. The command exports that
commit, checks the Git tree and locked archives and never edits the
checkout.

```sh
umask 077
python3 -IB examples/sweep-92/poll/build.py pack "$SWEEP" "$KIT"
```

On the authorized retained guest use the same scripts, a verified copy
of the kit and a new operator-owned `INPUTS` directory with mode 0700 on
native ext4. Use a private path with no symlink components. Keep the
scripts outside the kit and compare their hashes before use. From the
reviewed Shallow Thought root run these commands as the ordinary operator.

```sh
umask 077
poll=examples/sweep-92/poll
unshare --user --map-current-user --net python3 -IB "$poll/build.py" build "$KIT" "$INPUTS/build"
python3 -EBs "$poll/prepare.py" create "$INPUTS"
python3 -EBs "$poll/prepare.py" verify "$INPUTS"
```

Retain the kit, build logs, compiler identity and output hashes. All builds
use the same source tree `6e515165b00ae9e68a191a9f4b6aef7f2a153ba8`,
Rust 1.100.1, offline locked release recipe and ARM64 target. Only
`POLL_LIMIT` in `src/scanner/coordinator.rs` changes, from 50 to 10 or
25 µs. Both filesystem safeguards stay in the code. Review the exact
three executable digests and `ready/builds.json` independently. Never
launch an image even for a smoke test during preparation.

The fixture has eight branches, five levels below the root and five
ordinary five-byte files per directory. The walk checks 187,245 files,
37,449 directories including the root and a single device. Permissions
are 0400 and 0500 respectively. Include the root in the sum of
`st_blocks * 512`. Retain the walk digest and allocation separately.
If the kit already exists, verify and reuse it. Preserve partial
directories on failure.

For a separate Rust check, set `ST_POLL_INPUTS` to the absolute `ready`
directory and supply the independently held `ST_POLL_BUILDS_SHA256`
(digest of `builds.json`), `ST_POLL_TREE_SHA256` and `ST_POLL_BYTES`.
This opt-in reader checks the actual private images, manifest and tree
without creating an executable snapshot or starting a workload. Require
exactly one passing test on Linux ARM64.

```sh
cargo test --offline --locked --lib retained_poll_inputs_match_the_independent_walk -- --ignored
```

## Bind one executable and evaluator

1. Follow the [installation runbook](../../isolated-runner/qualification.md)
   for the exact reviewed `tho`. Reuse verified prerequisites where their
   pins still match. A previous report belongs to its executable and
   installation. Stop before preflight for approval of the new selection.
   A failed preflight spends it. Never repeat an observation.
2. After independent acceptance and permission to install that exact
   report, use the runbook's **shorter-poll** seed and cancelled preview.
   Start with just the boundary in the new home. Preserve prior homes,
   including any unadopted profiling drafts. There is one authoritative
   journal for this installation. Record its proposal ID and the exact
   source, submission, assignment and report digests.
3. Use `tho history "$proposal" checks` and `tho history "$proposal" source`
   to inspect the saved assignment. The authorized cancelled preview uses
   `tho history "$proposal" qualification` on the selected installation.
   It discards the terms. There is no CLI action to grant
   `isolated-sweep-poll-qualification-v1`. Keep qualification on hold.
   The limits remain one build and up to 17 fresh synthetic trials with
   at most 19 tool starts in 720 seconds including confirmation. No
   project work, retries or network. Preserve every result. Check receipts,
   charges, cleanup, guard exit and cold replay. Only a complete 17/17
   match can reach human review.
4. Human acceptance of the tested bytes is separate. A correction needs
   a new assignment, qualification and review. A user-stack evaluator
   cannot qualify this measurement plan. Approval of an evaluator starts
   zero scans.

With permission to bind the reviewed installation, stop the service and
check the unlocked home, disk, host and idle guest. Set `THO_HOME` to
the authoritative private home. Supply its independently reviewed
selection SHA-256 as `APPROVAL`. Stage once on the same filesystem.

```sh
python3 -EBs "$poll/prepare.py" stage "$INPUTS" \
  --selection "$THO_HOME/go-boundary-v1/candidate.json" --sha256 "$APPROVAL"
```

The move preserves the same tree and images at `poll-v1`. Keep
`collection.json` and the emitted setup private. Check the full setup
against the previously held pins and the released preview. A failed
identity, review or budget check means hold. A copied home has no
execution authority.

## Decide on the experiment separately

This build cannot start a new supervised comparison. Keep the experiment
on hold. A future grant for one `sweep-poll-blocks-v1` comparison requires
inspection of the exact source, limits, plan, setup, selection, submission,
qualification and human review. The saved terms enforce the limits below.

* The 300-second clock starts at preview and includes confirmation.
  The owner reserves at least 168 seconds before block one and 108 before
  block two. Accounting, tree verification and supervision spend wall
  time too. Cleanup can outlast the deadline. No retries or substitutions.
* At most 52 sequential trusted native launches, 3 seconds each, 64 KiB
  per stream, at most 8,192 B for an accepted summary. The scanner has
  local operator permissions with no project CPU or memory containment.
  The owner uses private executable snapshots, an empty environment and
  fixed arguments `scan TREE --json --no-progress --depth 0 --workers 4`.
  No proposal supplies a path or command. Keep unrelated work off the
  guest. A warm tree describes the access sequence. Cache residency may vary.
* The owner checks the tree before dispatch and after each block. It
  checks root identity before every scan. Require exit zero, empty stderr,
  one complete summary, correct root, scope, counts, logical, allocated
  and unique totals, and no skipped entries or issues. Save raw streams,
  wall from process launch through observed exit, and per-child `wait4`
  user and system CPU, peak RSS and context switches. Preserve failures.
* One isolated evaluator build and at most two fresh evaluations add at
  most four tool starts under the [guard limits](../../isolated-runner/qualification.md#what-the-selection-covers).
  The build starts only after a complete first block. The second trial
  uses the same sealed artifact. Each evaluation gets just one checked
  block, including its warm-ups. No forecasts, project access or network.

## Interpret and replay

The three frozen predictions for 10 and 25 µs are P/P, L/P and B/B.
Minimizing the largest group selects 10 µs first (one versus two).
Break ties by cap ID. In each block check stock and cap warm-ups, then
exclude them. Use 12 fresh pairs with stock first on odd pairs and the
cap first on even pairs. Subtract cap process CPU from stock process
CPU, adding user and system time for each. Compare cap wall to stock
wall within each pair.

| Category | Pair rule |
| --- | --- |
| B | Saving below 20,000 µs, whatever the wall time |
| L | Saving at least 20,000 µs and wall ratio above 21/20 |
| P | Saving at least 20,000 µs and wall ratio at most 21/20 |

Require 10 of 12 pairs and both order medians in the same category.
For each order, average the middle two savings and the middle two
ratios separately. The owner checks the evaluator's citations, pair
counts and answer independently. A P earns independent confirmation.
Only a decisive L or B permits the other cap, even with no surviving
forecast. Two misses keep stock for now. Hold on inconclusive, invalid,
late or disputed evidence, cancellation, insufficient budget or unknown
cleanup. No automatic adoption. Generality and the remaining Sweep versus
gdu gap stay open.

Use [the history views and evidence digest check](../../../docs/questions.md#supervise-one-comparison)
to inspect the result and verify a cold copy against the separately
retained experiment digest. Reject a wrong digest. Preserve the journal,
build products and access restrictions, check for residual processes and
scratch, and record active operator minutes separately from process times.
A client disconnect leaves the service in charge. A missing receipt
or unconfirmed disposal keeps the execution slot held.

After the released reader verifies a settled comparison, cross-check
the arithmetic independently on that same closed copy. Provide the
experiment record digest, separate from the grant or qualification pin.

```sh
python3 -IB examples/planning/poll_verify.py "$COPY/drafts.sqlite3" "$EXPERIMENT_SHA256"
```

This reader rebuilds both evaluator inputs from raw child counters,
checks the recorded answers and the shared artifact and prints exact
medians for all pairs, stock-first and cap-first pairs respectively.
Require mode `isolated` for real evidence. A hold or partial record
stays with the primary reader. The test-only journal reports
`simulated` and the released CLI refuses its synthetic approval.
