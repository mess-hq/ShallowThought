# Two explanations for Sweep's CPU gap

Two agents answer one frozen question without seeing each other. One
suspects polling. The other suspects tree construction. Both explain why
the archived measurements cannot decide. **Hold tuning.**

The [archived Sweep #92 evidence](../README.md) shows paired median
process CPU differences of +102.30 ms on `tree` and −31.55 ms on `wide`
(Sweep minus gdu). The 10 and 25 µs cap comparisons are synthetic. Every
reply below is scripted and adds no measurement.

## Short terminal transcript

These excerpts follow the release binary in a disposable home, after a
plan and its methodology review have settled. The driver enters a fresh
code and omits it here, along with identifiers and plan details.

```text
› perspectives
› What could explain the CPU gap on tree, and what would disprove it?
Research pool · research · up to 2 at once
[1] codex-sol     Codex · gpt-6.2-sol · cost low
    Routine exploration and quick checks.
[2] codex-astra   Codex · gpt-6.3-astra · reasoning effort high · cost high
    Reason through concurrency and scheduling.
[3] claude-fable  Claude Code · claude-fable-5 · cost high
    Look for competing explanations and hidden assumptions.
› codex-astra claude-fable
  [ ] codex-sol     Codex · gpt-6.2-sol · cost low
  [x] codex-astra   Codex · gpt-6.3-astra · reasoning effort high · cost high
  [x] claude-fable  Claude Code · claude-fable-5 · cost high
2 independent responses requested · up to 2 model calls
2 high-cost calls · up to 2 at once · 300 seconds shared
Billed amount unknown. A rating is not a spending limit.
```

Both processes announce themselves before either may answer. The screen
shows no answer until the round settles. It keeps the order asked, even
when Fable finishes first.

```text
› l
Plan v1 · Methodology reviewed · Ready for your decision
Decision · Hold tuning. Decide whether a poll change warrants investigation.
codex-astra · Coordinator polling may dominate. The loop polls for up to 50 µs while listings are pending.
  Would weaken it · One matched tree profile with few coordinator samples during idle waits.
claude-fable · Tree construction may dominate. Sweep builds a browsable tree while gdu keeps totals.
  Would weaken it · One matched tree profile with little time in allocation and build frames.
2 of 2 replies · cause unresolved · plan v1 unchanged
› perspectives 1
Agents answered separately. Agreement is not an independent measurement. Use change to request a correction in your own words.
Potentially billed 2 · stopped before sending 0 · not started 0 · billed amount unknown
```

## Compare the answers

| | codex-astra | claude-fable |
| --- | --- | --- |
| Explanation | Coordinator polling | Tree construction |
| Source | 50 µs poll in the `coordinator.rs` snapshot | Issue #92 on the browsable tree |
| Prediction | Coordinator samples during idle waits hold most of the extra user CPU | Allocation and build frames hold most of it |
| Weakened by | One matched tree profile with few such samples | One matched tree profile with little time in those frames |

One matched user-space profile on `tree` bears on both predictions. The
plan already proposes it. Neither reply changes the plan, its assessment
or its approval, and no agent summarizes the disagreement.

## Check the evidence offline

Use the pinned Rust toolchain and Python 3.11+ on Linux or macOS. Start
in the repository root with dependencies cached and new output directories.

```sh
cargo build --locked --release --offline
python3 -B examples/planning/perspectives.py target/release/tho target/perspectives-92
python3 -B examples/planning/perspectives.py target/release/tho target/perspectives-92-reversed --first claude-fable-5
diff target/perspectives-92/comparison.json target/perspectives-92-reversed/comparison.json
(cd target/perspectives-92 && shasum -a 256 -c SHA256SUMS)
python3 -B examples/planning/test_perspectives.py target/release/tho
```

| Operation | Processes | Calls |
| --- | --- | ---: |
| Plan | Selection, proposal, methodology review | 3 |
| Choose agents, inspect the material | Local | 0 |
| Perspectives | One per selected agent, at the same time | 2 |
| Compare, reopen without providers or settings | Local replay | 0 |

`request.json` holds the one payload both agents read. `round.json` lists
each requested and observed model, frozen rating, status, elapsed time and
usage. `comparison.json` holds the structured replies in the order asked.
`terminal.txt` contains the full redacted session. The [example settings](agents.toml)
name illustrative models and ratings.

The [acceptance suite](../test_perspectives.py) also queues a third agent
under the original deadline, omits and changes ratings, tries stale codes,
fails one agent, cancels with an agent queued, detaches and loses the owner
after intent. No live provider, benchmark or evaluator ran. Live answer
quality, real cost and the actual source of Sweep's CPU usage remain unknown.
