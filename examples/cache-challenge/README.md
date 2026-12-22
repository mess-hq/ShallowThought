# Try to disprove the survivor

Why did the last lookup miss a recently used plan? The [campaign](cache.toml)
approves eight traces and a five-minute budget. Each trace starts with an
empty three-entry cache. Each digit represents one numeric byte. Hits
return 1 and misses return 0. The reference refreshes every hit. The
planted implementation skips the refresh when the key is in the oldest
slot, even before the cache fills.

## Run offline

From the repository root, use the pinned Rust toolchain, Python 3.11+
and Go 1.21+ on Linux or macOS. Review the [local execution limits](../follow-up/README.md).
The evaluator runs with your permissions. A restricted PATH selects the
[executable double](double.py) through the read-only Codex adapter.
No account, network service or model is needed. Each lab keeps its operator
settings in its own [private home](../../docs/investigations.md#operator-settings),
so no command needs `--environment` and your defaults are never read.

```sh
cargo build --locked --release
out=$(mktemp -d)
python3 -B examples/cache-challenge/run.py "$out/cache"
cat "$out/cache/planted/plan.txt"
cat "$out/cache/planted/bundle/report.txt"
target/release/tho verify "$out/cache/planted/bundle" --json
```

The driver previews and approves only these disposable fixtures, submits
with `--detach` and waits for publication after the client exits. It
checks the exact stdin, directory contents, arguments, process IDs and
schema digests for each fresh worker. Inspect `propose.stdin`,
`challenge.stdin` and `reopen.stdin` beside the copied bundle. Compare
`run.jsonl` with the decisions in `bundle/record.json`. The wrapper logs
each Go call, including the projected input and implementation digest
for each check. Each worker simulates its own rules on the supplied
bytes. Only the owner chooses a probe.

| Candidate | Probes after incident | Consistent | Workers | Go calls | Verify launches | Go replay |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Planted | r5, r4, r6 | oldest | 3 | 9 | 0 | 9 |
| FIFO | r5, r4 | fifo | 2 | 7 | 0 | 7 |
| Full only | r5, r4, r6 | full-only | 3 | 9 | 0 | 9 |
| Planted, reordered menu and r7 renamed a7 | r5, a7, r6 | oldest | 3 | 9 | 0 | 9 |

## Read the planted result

1. **Incident** returns `000100` against LRU's `000101`. The implementation
   is **REJECTED**. No later match can erase that observation.
2. **Propose** selects `r5`, the only three-way split. The result
   `00000100` agrees with FIFO. Skipping refresh for key 1 predicted
   `00000101`. Evicting the newest resident predicted `00001011`.
3. **Challenge** freezes FIFO and adds the oldest-slot rule. Both
   `r4` and `r7` split the pair. The lower ID wins. The last lookup of
   key 2 hits on `r4`. Its `0001001` matches LRU and contradicts FIFO's
   `0001000`. The FIFO control instead keeps the incumbent and stops.
4. **Reopen** compares the surviving rule with skipping that refresh
   only at capacity. Only `r6` separates them. Lookup three hits the
   oldest key before capacity. The final miss produces `001000` against
   the full-only prediction `001001`. The full-only control returns
   `001001`. The policy stops after this test.

The oldest-slot rule remains consistent with the planted observations.
The cause is open. Traces `r1`, `r2`, `r3` and `r7` remain unchecked.

## Check recovery and the copy

```sh
cargo test --locked --release --lib cache_go_owner_loss -- --ignored --nocapture
target/release/tho replay --trust-local "$out/cache/planted/bundle"
```

The separate recovery test kills the owner after it commits the `r6`
choice. It removes the project and worker, checks offline status and
resumes with local trust under the original deadline. Exactly the last
two Go checks remain. See [the policy](../../docs/investigations.md#challenge-the-survivor)
for earlier interruptions and the two grants needed at an unstarted turn.

The driver removes each original project, worker and run state before
verifying the copy. Verification launches nothing. Trusted replay executes
only the recorded local checks. Inspect `replay.jsonl` and `replay.txt`
separately from the original counts.

## Open question

Can a fresh worker invent a useful rival? The double supplies every
alternative. A small **separate, unrun proposal** would give one approved
read-only, ephemeral Codex process the public challenge handoff after
`r5` and the response schema. Withhold later observations and the double.
Check its citations and predictions offline. If its disagreement selects
a recorded probe, compare against the withheld observation. Otherwise
report the prediction as untested.

Budget one attempt, 60 seconds, 128 KiB stdin, 32 KiB final answer and
64 KiB per stream. Use only separately approved subscription quota with
zero incremental spend, no fallback, application retry, new Go checks
or comparison. Internal retries and billed cost may be unknown. The
timeout cannot enforce a billing cap.
