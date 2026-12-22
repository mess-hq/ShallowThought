# Does the quoting error extend to a related character?

Start with the same five [predictions](quoting.toml), three [allowed
inputs](contract.json), empty builder and one call in every run. Change
only the supplied implementation. These are known development controls.
The [115-case comparison](../ferret/README.md) is separate. No cases,
samples or approvals carry over.

## Read two actual reports

- [Long tab](reports/tab.txt). The reference writes `\t`. The candidate
  writes `\u0009`. Two explanations still fit. Both predict the same euro
  bytes, while line feed separates them. The candidate writes `\n`, ruling
  out long spelling for every short escape. The tab mismatch still rejects it.
- [Repeated U+FFFD](reports/replacement.txt). One valid replacement character
  becomes three. Both remaining explanations predict the same line feed.
  They disagree on the euro sign. The candidate keeps one literal euro sign,
  ruling out a replacement for each non-ASCII byte. The first rejection stands.

Both reports came from [`8332fd74f678`](https://github.com/mess-hq/ShallowThought/commit/8332fd74f678b7517ed9504d8f82d1cef1261aa5)
on macOS arm64 with Go 1.27.4. The raw first input is `09 EF BF BD`.
The evaluator prefixes it with `00 00` for the empty builder and `00 04`
for the call length. Compare the result bytes including both quote marks.
The [selection rule](../../docs/investigations.md#choose-one-follow-up)
knows only IDs, predictions and verified output bytes.

## Reproduce offline

From the repository root use the pinned Rust toolchain, cached dependencies,
Go 1.26+, Python 3.11+ and a Unix shell. Review the [controls](../ferret/fixture.py),
[preparation](prepare.py), [launcher](../dedup/evaluate.sh) and
[evaluator](../ferret/evaluator.go). Execution uses your permissions without
a sandbox, network isolation or memory limit. No login is needed.

```sh
set -eu
cargo build --locked --release
out=$(mktemp -d)
python3 -B examples/follow-up/demo.py "$out/results"
cat "$out/results/wrong/bundle/report.txt"
cat "$out/results/replacement/bundle/report.txt"
target/release/tho verify "$out/results/wrong/bundle" --json
```

The [driver](demo.py) checks each preview against the reviewed fixture
and submits `tho run quoting --approve-plan ID --out ../bundle --detach --json`.
The client exits. The driver waits for publication before inspecting status.
Its expected choices are assertions checked after execution. Only the
owner selects a probe. No timing or provider steps run.

| Control | Second input (raw hex) | Final observation | Go calls |
| --- | --- | --- | ---: |
| `wrong` | `0A` | `tab-only` survives | 5 |
| `replacement` | `E2 82 AC` | `replacement-only` survives | 5 |
| `both-long` | `0A` | Same first bytes as `wrong`, then `\u000a`. Only `all-short-escapes-long` survives. | 5 |
| `baseline` | None | Only `reference` survives the first check | 3 |
| `mutation` | None | Correct output but altered input. Rejected before selection. | 3 |

In each control directory compare `plan.json` and `receipt.json` with the
bundle. The [Go wrapper](log_go.py) independently records the input and
implementation digest from each scratch directory in `run.jsonl`. Five
calls mean one version and two baseline/candidate pairs. Three mean one
version and one pair. Compare the same candidate digest in both pairs.

The driver copies each bundle away, removes the project and private state,
and runs `tho verify` with zero Go calls. Only `tho replay --trust-local`
executes saved code. Check `replay.txt` and `replay.jsonl` for agreement
and another 21 calls across the five copies.

If the driver stops early, keep the directory it reports. Set `THO_HOME`
to its `.tho` directory and inspect `tho list` even if no receipt arrived.
The owner may still be running. The control directory holds the plan and
any returned receipt. Follow the [recovery and cleanup instructions](../../README.md#troubleshooting-managed-experiments)
before retrying. Run `python3 -B examples/follow-up/test_demo.py` to check
these failure paths without Go or a daemon.

## Lose the owner after selection

```sh
cargo test --locked --release --lib follow_up_go -- --ignored --nocapture
```

This separate test uses a test-only checkpoint in the production owner.
It kills the process after three calls, before a follow-up intent, and
deletes the project. Offline status preserves the choice. A fresh
`tho resume --trust-local RUN_ID` continues with two calls under the
original deadline for each rejection. A copied release binary checks
each bundle and then repeats five calls. The surviving hypothesis is
consistent with the observed bytes. Other inputs and root cause remain open.
