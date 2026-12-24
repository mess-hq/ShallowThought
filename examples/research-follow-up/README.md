# Ask what a mismatch rules out

The [campaign](quoting.toml) asks whether a quoting error extends to a
related character. It provides a trusted implementation, reference checks,
public rules, allowed inputs and a five-minute budget. It contains no
hypotheses. The [offline executable](double.py) proposes predictions from
the first observed bytes and the public rules. The owner chooses the test.

## Run the controls

From the repository root, use the pinned Rust toolchain, Python 3.11+ and
local Go. Review the [development controls](../follow-up/README.md) first.
These run local code without a sandbox. The driver sets a private PATH
with the double as `research-double`. No provider, account or purchase is
needed. Use a new output directory.

```sh
cargo build --locked --release
out=$(mktemp -d)
python3 -B examples/research-follow-up/run.py "$out/controls"
target/release/tho verify "$out/controls/wrong/bundle"
target/release/tho verify "$out/controls/abstain/bundle"
```

For each control the submitting `tho run --detach --json` exits. The driver
waits for publication without a client. Inspect `plan.json` and `receipt.json`,
then compare `run.jsonl` with `bundle/report.txt`. The Go wrapper logs the
projected input and actual implementation digest. The double appends its
own launch, saves its exact `stdin.json` and records the process ID,
arguments, directory contents and schema digest in `worker.json`.
The driver removes the project, worker and private run state before
verifying the copy and replaying it with the saved proposal. See
`replay.jsonl` and `replay.txt`.

### Compare the single-turn protocols

```sh
cargo build --locked --release
out=$(mktemp -d)
python3 -B examples/research-follow-up/run.py "$out/quoting" --providers
```

The driver selects either [Codex](operator.toml) or [Claude Code](claude.toml)
in the disposable operator settings. The [Claude double](claude.py)
checks a prompt-free login, then wraps the same proposal in a structured
result. Compare `codex/run.jsonl` and `claude/run.jsonl` under the output.
Each executes one model double, five local checks and five replay checks.
Only Claude has a login invocation. Both choose `line-feed` and retain
`only-0009`. The four offline views require no child launches. See also
the [challenge and brief comparison](../cache-challenge/README.md#compare-both-providers).

### Submit one case yourself

To try just the long-tab control, prepare a separate lab in the repository
root's shell. Keep the printed directory name for the next terminal.

```sh
work=$(mktemp -d)
python3 -B examples/research-follow-up/lab.py wrong "$work/lab"
printf '%s\n' "$work"
export THO_HOME="$work/lab/.tho"
target/release/tho plan quoting --project "$work/lab/project/tho.toml"
```

The lab has its own private home. `THO_HOME` selects the double from
`environment.toml` there in place of your normal defaults and keeps this run
out of your history. The preview shows `home` and that path.

Review the inputs and replace `ID` with the printed plan ID. The restricted
PATH below selects the disposable double and the logging Go wrapper.
The two flags approve local checks and that worker separately.

```sh
HOME="$work" PATH="$work/lab/tools:$work/lab/tools/local" \
  target/release/tho run quoting --project "$work/lab/project/tho.toml" \
  --approve-plan ID --allow-provider codex --out "$work/bundle" --detach --json
```

After the receipt you can close the terminal. From the repository root
in a new shell, set `work` to the saved directory and select the same lab.
Substitute the returned run ID and wait for `finished` before stopping the
lab owner.

```sh
export THO_HOME="$work/lab/.tho"
target/release/tho status RUN_ID
target/release/tho daemon stop
target/release/tho verify "$work/bundle"
```

## Read the result

With an empty builder and `09 EF BF BD`, the first check in `wrong`
finds a long spelling of tab. The double proposes a character-specific
change and a change to every short control escape. Both predict the same
euro output. Line feed leaves at most one of the two explanations. The
new observation is `"\n"`, so the class-wide claim fails. The tab-only
claim still fits these inputs. The first mismatch still rejects the code.

| Control | Follow-up | What the evidence supports | Go / worker / verify / replay calls |
| --- | --- | --- | --- |
| `wrong` | Line feed | Short spelling rules out the class-wide change | 5 / 1 / 0 / 5 |
| `both-long` | Line feed | Same first evidence and proposal. Long spelling rules out a tab-only change | 5 / 1 / 0 / 5 |
| `replacement` | Euro | One literal euro rules out one replacement per non-ASCII byte | 5 / 1 / 0 / 5 |
| `opaque` | `z7` | Reordered and renamed inputs still select line feed | 5 / 1 / 0 / 5 |
| `carriage` | `z7` | Changing the input produces `"\r"` and `"\u000d"` predictions | 5 / 1 / 0 / 5 |
| `baseline` | None | The first input matches | 3 / 0 / 0 / 3 |
| `mutation` | None | Changed input rejects the implementation | 3 / 0 / 0 / 3 |
| `abstain` | None | Only euro remains. It cannot distinguish the two proposed changes | 3 / 1 / 0 / 3 |

The last control records a reasoned abstention. The rejection is complete
and replayable. No prediction has been tested and the cause remains open.

## Interrupt the owner

```sh
cargo test --locked --release --lib research_go_owner_loss -- --ignored --nocapture
cargo test --locked --lib investigation::research
python3 -B examples/research-follow-up/test_double.py
```

The first command uses a test-only checkpoint and real Go. It kills the
owner after the reply and selection commit, removes the worker and project,
and starts a fresh process. Each recovered run adds two Go calls and no
worker call. The second command also interrupts outstanding intents and
checks refusal to redispatch. If the driver stops early, preserve the
directory it prints and inspect `tho list` with the indicated `THO_HOME`
before retrying.

See [the approval and recovery contract](../../docs/investigations.md#ask-for-explanations)
for a named project. The [operator file](operator.toml) here selects only
the offline double. Each lab installs it as `environment.toml` in its private
home, so no command needs `--environment`. The driver also passes the same file
explicitly once and requires an identical plan. These known controls are excluded from future comparisons.
Whether a live model can propose a useful distinction remains untested.
