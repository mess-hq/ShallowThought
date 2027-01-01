# Let the director change course

Why did the cache miss a recently used plan? Start with the same failing
[incident](contract.json) and three plausible rules. Two of them survive
the first follow-up. The director can now spend an existing prediction,
ask a fresh worker for one rival or stop with uncertainty intact. The owner
checks what is allowed and chooses the input. The [protocol](../../docs/investigations.md#let-a-director-change-course)
explains what each process sees.

## Approve one run and detach

From the repository root on Linux or macOS, use Python 3.11+, Go 1.21+
and the pinned Rust toolchain. Review the trusted local [evaluator](evaluator.go),
[driver](../dedup/evaluate.sh), [candidate builder](lab.py) and
[executable double](double.py). Go runs with your permissions, without
a sandbox or memory limit. The function below uses a disposable home
and a restricted PATH. It can run only the double as its provider.
No credentials or network service are needed.

```sh
cargo build --locked --release
binary="$PWD/target/release/tho"
work=$(mktemp -d /tmp/tho-cache.XXXXXXXX)
python3 -B examples/cache-challenge/lab.py oldest "$work/lab" --adaptive
lab=$(cd "$work/lab" && pwd -P)
cache_tho() (
    cd "$lab/project" || exit 1
    env -i HOME="$lab" PATH="$lab/tools:$lab/tools/local" "$binary" "$@"
)
cache_tho validate
cache_tho plan cache
```

Read the inputs, disclosure, role limits and plan ID. The campaign allows
one slot, four distinct probes including the incident, two worker attempts
including the proposal and two director attempts. One 300-second deadline
includes downtime. The Codex double runs a fresh process per turn with no
login check. Synthesis is off. To approve this disposable plan, use the ID
you reviewed. Keep the receipt and the value of `lab` to reconnect.

```sh
cache_tho run cache --approve-plan PLAN_ID --allow-provider codex \
    --out ../bundle --detach --json > "$work/receipt.json"
cat "$work/receipt.json"
```

The owner can finish with no client. Use the receipt's run ID with the
same function. After publication, the bundle alone is sufficient.

```sh
cache_tho status RUN_ID
cache_tho status RUN_ID --json
cache_tho daemon stop
"$binary" verify "$lab/bundle"
"$binary" verify "$lab/bundle" --details
```

## Read the decisions

Each digit below is a numeric byte. A 1 is a hit and a 0 is a miss.

1. The owner checked `incident`. The last lookup missed (`000100`)
   instead of hitting (`000101`). The candidate is rejected.
2. The worker predicted every unused trace under `oldest`, `full-only`
   and `newest`. The best worst case leaves two rows. Among tied probes
   the owner chose `r2` by lowest ID. The match `000011` ruled out
   `newest`. Both skip-refresh rules still fit.
3. The director proposed testing existing predictions because they
   disagreed on an unused trace. **Only `r6` separates these two rules.**
   The owner committed that selection without another worker. The last
   lookup missed (`001000`), contradicting the prediction that refresh
   fails only at capacity.
4. A new director saw the checked prefix and one remaining rule. It
   requested a rival. A new worker proposed FIFO. The owner compared it
   against frozen `oldest`. Both `r4` and `r7` separate the rows.
   The lower ID won. A hit at the end of `r4` (`0001001`) matched the
   reference and ruled out FIFO.
5. All four probes were spent. `oldest` fits three **later** predictions.
   FIFO was tested only at `r4`. The rejection stands. The cause and
   `r1`, `r3`, `r5` and `r7` remain open.

Follow the reply IDs from `turns` to `finding.decisions`. A director
requesting a rival has no selection. The rival worker shares the same
checked parent, links to that director's response and spends its own
attempt. `--details` shows which citations, rows, scores and witnesses
support the summary. `--verbose` shows the saved audit report.

## Reproduce the comparison

The following opt-in command approves **only** disposable doubles and
trusted local checks. Supply a new destination. Allow several minutes for
fresh Go caches and separate replay. No real provider runs.

```sh
cargo build --locked --release
out=$(mktemp -d)
python3 -B examples/cache-challenge/adaptive.py "$out/study"
cat "$out/study/comparison.md"
case_dir="$out/study/adaptive-v1/oldest"
cat "$case_dir/status.txt"
target/release/tho verify "$case_dir/bundle"
target/release/tho verify "$case_dir/bundle" --details
target/release/tho verify "$case_dir/bundle" --json
```

The [driver](adaptive.py) freezes [the fixed plan](fixed.py) **before**
any observation. Each arm gets the same contract, implementation,
reference, evaluator, Go version and ceilings. The original policy uses
its existing ambiguous control with synthesis off. The two managed arms
start with the same worker predictions. The double simulates rules on
the public bytes. No candidate name, implementation or withheld output
goes in the request. The fixed arm is a fixture-only script running the
trusted Go checks directly. It gets **all five** rules and their predictions
up front, 125 numeric output bytes including 95 across the follow-ups.
Its three follow-up signatures uniquely distinguish all five rules.

| Candidate | `challenge-v1` after `r2` | Adaptive `r6` | Rival | Final adaptive check | Adaptive and fixed survivor |
| --- | --- | --- | --- | --- | --- |
| Skip refresh on oldest | full-only, oldest | 001000 | fifo | r4 → 0001001 | oldest |
| FIFO | full-only, oldest | 001000 | fifo | r4 → 0001000 | fifo |
| Skip on oldest only at capacity | full-only, oldest | 001001 | key-one | r3 → 000100 | full-only |
| Skip refresh for key 1 | full-only, oldest | 001001 | key-one | r3 → 000101 | key-one |
| Evict newest | newest, challenger abstains | stopped | none | r2 → 000010 | newest |

The two members of each pair agree through the last selection, including
the worker predictions and all prior observations. Changing the last byte
of `r2` to 0 instead leaves only `newest`. The director cites both checks
and stops even though it could request a rival.

| Arm or control | Checked probes | Go | Directors | Workers | Failures | Interventions | Repeats | Verify launches | Replay Go |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Challenge, first four candidates | incident, r2 | 5 | 0 | 1 | 0 | 0 | 0 | 0 | 5 |
| Challenge, newest | incident, r2 | 5 | 0 | 2 | 0 | 0 | 0 | 0 | 5 |
| Adaptive, first four | incident, r2, r6, r4 or r3 | 9 | 2 | 2 | 0 | 0 | 0 | 0 | 9 |
| Adaptive, newest or deliberate stop | incident, r2 | 5 | 1 | 1 | 0 | 0 | 0 | 0 | 5 |
| Fixed, all five | incident, r3, r4, r6 | 9 | 0 | 0 | 0 | 0 | 0 | — | — |
| Adaptive, renamed or prose | incident, r2, r6, r3a or r4 | 9 | 2 | 2 | 0 | 0 | 0 | 0 | 9 |
| Adaptive, recovery | incident, r2, r6, r4 | 9 | 2 | 2 | 0 | 3 | 0 | 0 | 9 |
| Adaptive, declined rival | incident, r2, r6 | 7 | 2 | 2 | 0 | 0 | 0 | 0 | 7 |
| Adaptive, rival quota | incident, r2, r6 | 7 | 2 | 2 | 1 | 0 | 0 | 0 | 7 |

Counts are **per run**. Go includes one version check. `comparison.json`
and `comparison.md` give individual elapsed times. Managed elapsed time
includes owner downtime. Fixed elapsed time covers the fixture's schedule.
Setup and replay are separate. These are single observations with fresh
caches. `fixed-plan.json` records the cost of generating the table in
nanoseconds. Writing the rules, active human time, token usage and billing
are unmeasured. The same scripted rule library helps both workers and the
fixed arm. No live reasoning quality or human time savings follow.

**Prefer fixed when the five rules are known.** It ties the four long
paths on outcome and Go calls, saving all four provider turns. Adaptive
saves four Go calls on newest, where challenge also stops after five Go
calls and two provider turns. Compared with the ambiguous challenge,
adaptive earns its extra checks when the question needs a distinction
and the missing rival must be supplied later. Keep it opt-in.

## Inspect recovery and negative controls

- `controls/halt` substitutes a cited stop with both claims intact.
  `controls/renamed` puts renamed `r7` last as `r3a`. It now wins the
  tie against `r4`. `controls/prose` changes only the prose. The owner
  keeps the choices and witnesses.
- `controls/recover` requests a pause while the first director is in
  flight. After the reply commits, `committed.json` shows `r6` pending.
  The driver stops the daemon. `offline.json` reads the same prefix
  without a launch. `resume --trust-local` checks `r6` once and pauses
  before another director (`checked.json`). `resume --trust-local
  --allow-provider codex` renews authority. The new owner reconstructs
  the handoff. One pause and two resumes count as three scripted
  interventions. The stop retires the original daemon. The deadline,
  earlier attempts and spending stay fixed.
- `controls/decline` and `controls/quota` retain the rejection and
  `oldest`. A failed rival consumes the second worker attempt and leaves
  research incomplete. No retry or substitution follows.
- After confirming publication and stopping the owner, the driver copies
  each managed bundle and removes only its temporary lab. It verifies
  each view twice in a new home without operator settings or a provider.
  Compare `run.jsonl` and `replay.jsonl`. Trusted replay executes the
  saved Go checks, never a director or worker. The fixed arm retains
  `checks.json` and `run.jsonl` instead of a managed bundle.
- The [independent audit](adaptive_audit.py) checks process IDs, schema
  digests, requests, costs, citations, pair order, projections, scores
  and first contradictions. `adaptive-v1/oldest/refused.json` records
  verification and replay refusals on 16 edited copies after resealing
  checksums. Verification establishes internal consistency. Authorship remains unverified.

Run `cargo test --locked --lib adaptive` for hermetic crash points,
unknown delivery, cancellation, late and duplicate replies, both native
protocol doubles and a decision change at the **identical** saved parent.
The end-to-end comparisons exclude only the per-run clock and its public
parent digest when comparing otherwise identical public handoffs.
