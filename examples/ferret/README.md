# Rehearse Ferret string quoting

Can Ferret append quoted strings faster without changing a byte or
increasing allocations? Run the same four known answers through an
ordinary Codex workflow and a managed one. This is an **offline** check
of the workflows. See the [control results and noise](RESULTS.md) and
the [frozen ST.2b protocol](PROTOCOL.md) for a separately authorized comparison.

## Walkthrough

Start at the Shallow Thought repository root on a Unix host with the
pinned Rust toolchain, cached Cargo dependencies, Git, Go 1.26+ and
Python 3.11+ with its standard library. Use a fresh output directory
and one slot. Review the [double](double.sh), [controls](fixture.py),
[launcher](../dedup/evaluate.sh) and [evaluator](evaluator.go) first.
These commands run local code with your privileges. There is no hostile
code sandbox, network isolation or memory limit. No login is needed.
The executable selected by the rehearsal can only return a fixture.

```sh
set -eu
cargo build --locked --release
f=examples/ferret
out=$(mktemp -d)
printf 'Evidence in %s\n' "$out"
python3 -B "$f/test_rehearsal.py" -v
```

### Ordinary Codex

```sh
python3 -B "$f/rehearse.py" ordinary "$out/ordinary"
cat "$out/ordinary/baseline/bundle/report.txt"
cat "$out/ordinary/wrong/bundle/report.txt"
cat "$out/ordinary/replacement/bundle/report.txt"
cat "$out/ordinary/mutation/bundle/report.txt"
```

[Direct generation](ordinary.py) starts one executable per control in a
fresh directory with only the schema. No `tho` command, plan or evaluator
is involved in generating or reviewing it. The rehearsal checks the
returned claim and source against the approved fixture. Only then does it
create a supplied-file project and invoke `tho run supplied --foreground`
with the remaining budget. The original claim accompanies the exact UTF-8
source. The supplied record is v2.

### Managed Codex

```sh
python3 -B "$f/rehearse.py" managed "$out/managed"
cat "$out/managed/baseline/bundle/report.txt"
cat "$out/managed/wrong/bundle/report.txt"
cat "$out/managed/replacement/bundle/report.txt"
cat "$out/managed/mutation/bundle/report.txt"
```

[The rehearsal](rehearse.py) checks the preview, detaches from the real
daemon and waits for the writer to exit and the candidate to be saved.
At the review pause it kills its own daemon, removes authoring files and
recovers offline. A missing or incorrect digest must release zero
Go calls. It reads `tho candidate`, verifies the bytes, then resumes with
`--trust-local --candidate-sha256` on the original run. It compares the
run, plan, attempt, candidate and deadline across recovery and verifies a
single launch and publication. The managed record is v4. All controls
start from one assignment with no submitted answer.

### Inspect the evidence

```sh
for control in baseline wrong replacement mutation; do
    a="$out/ordinary/$control"
    b="$out/managed/$control"
    for file in prompt.txt argv.txt response.schema.json; do
        cmp "$f/public/$file" "$a/capture/$file"
        cmp "$a/capture/$file" "$b/capture/$file"
    done
    for file in contract.json baseline evaluator evaluate.sh candidate candidate.stdout; do
        cmp "$a/bundle/$file" "$b/bundle/$file"
    done
    cat "$a/observations.json" "$b/observations.json"
done
cat "$out/managed/baseline/capture/prompt.txt"
```

Each workflow copies each result out, removes its original project
and private state, and runs `tho replay --trust-local` on the copy with
only Go and `mv` on PATH. Every replay must agree in three calls.
`observations.json` records the independent Go log, generation count,
deadline, IDs and elapsed milliseconds. Managed recovery rows give state,
service health and approved SHA-256. The sum of recorded evaluator attempt
times is separated from handoff overhead. Review here is an automated
digest comparison. Active human time is unknown. For raw observations
inspect `bundle/record.json` and the adjacent streams.

| Control in either workflow | Required verdict | Evaluator calls | Timing calls included |
| --- | --- | ---: | ---: |
| Byte-identical [baseline](baseline.go) | Pass 115 cases | 5 | 2 |
| Spell a tab as `\u0009` | Reject on `tab` | 3 | 0 |
| Count a valid U+FFFD as malformed | Reject on `replacement` | 3 | 0 |
| Overwrite the input through `unsafe` | Reject on `ascii` | 3 | 0 |

The second file passes printable ASCII and still outputs valid JSON.
For input `[0, 0, 0, 1, 9]` the builder must contain `[34, 92, 116, 34]`
(`"\t"`). The wrong file appends `[34, 92, 117, 48, 48, 48, 57, 34]`.
A different escape spelling fails even when a JSON parser would decode
the same value.

The third file decodes by hand and ignores the width that Go returns with
`utf8.RuneError`. It handles malformed input correctly but turns one valid
U+FFFD into three. For `[0, 0, 0, 3, 239, 191, 189]` the builder must
contain `[34, 239, 191, 189, 34]`.

The fourth file writes the correct bytes and then clears the string it was
given. The report shows matching output and `input mutated to` with zeros.
This check does not detect other uses of `unsafe`, so review the source.

### Verify against the original package

Set `FERRET_REPO` to an existing local Git repository containing the pin.
Have its Go module dependencies cached. The check uses `git archive` and
`GOPROXY=off`, never checks out a branch or writes to Ferret, and runs
`go test -mod=readonly -count=1 ./pkg/runtime` in a disposable tree.
Use only trusted passing bundles that have replayed. The same command
accepts a different reviewed file with its approved digest.

```sh
git -C "${FERRET_REPO:?set the local Ferret repository}" cat-file -t 57927983c2074eeb133f5be4cee1cac598c99af2
for arm in ordinary managed; do
    python3 -B "$f/check_source.py" "$FERRET_REPO" "$out/$arm/baseline/bundle" \
        --candidate-sha256 ecf7a78029ba29367f7eb973b2fa3108b5455757fb06b168ee8cbb312a919a31 \
        --trust-local
done
```

[The check](check_source.py) verifies the original file and license,
compares the extraction line for line and uses the evaluator's own
observation code as a package test. It requires byte equality with
`baseline.stdout` first in the original package, then with the pinned
definition removed and the reviewed file added as a sibling. Only the
package declaration changes on import.

### Measure baseline noise

This step needs macOS on AC power, because the [protocol](PROTOCOL.md)
requires a known, steady power state. Check it first. The first line should
name `AC Power` and the second should show `powermode` or `lowpowermode`.

```sh
pmset -g batt | head -n 1
pmset -g | grep powermode
```

On any other host or on battery the script stops before taking a sample
and leaves no output directory. That does not count as a calibration.

```sh
python3 -B "$f/measure.py" "$out/ordinary/baseline/bundle" \
    "$out/managed/baseline/bundle" "$out/noise" --trust-local
cat "$out/noise/summary.json"
```

The assessor's one timing pair is descriptive. Replay rechecks
correctness. This separate [Go benchmark](benchmark_test.go) runs the
same predecoded batches on verified frozen files, records all 288 rows
in `samples.csv` and applies the [frozen rules](PROTOCOL.md). It reads the
power state around every pair and lists each change under `power` in
`summary.json`. `hold` gives the reason a series cannot be used. A failed
calibration stops the walkthrough. Later comparisons must supply
`--reviewed SHA_A SHA_B` after both passes, replays and package checks.
No benchmark changes the recorded verdict.

## Why this question is open

[Runtime callers](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/runtime/string_utils.go#L46-L110)
append object keys, strings, formatted durations, base64 binary and
RFC3339Nano dates inside arrays and objects. The
[array](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/runtime/array_test.go#L43-L49)
and [object](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/runtime/object_test.go#L107-L116)
tests check representations. Related
[escaping tests](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/encoding/json/string_test.go#L21-L55)
cover malformed UTF-8. The [streaming work](https://github.com/MontFerret/ferret/pull/1059)
uses [chunked scratch storage](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/encoding/json/encoder.go#L399-L464)
and cancellation. Its [benchmark](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/encoding/json/string_bench_test.go#L13-L45)
measures `EncodeBytes`. A review of that work and the builder's history
found no prior result for repeated appends to `strings.Builder` with
allocation guards. The mix models these calls. It is a proxy without a
production frequency trace or evidence of an end-to-end bottleneck.

## Reconstruct the inputs

- At [57927983c2074eeb133f5be4cee1cac598c99af2](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/runtime/string_utils.go#L10-L44)
  copy lines 10–44, including `jsonHex` and `writeString`, verbatim.
  Prepend the six-line package, attribution and import header in
  [baseline.go](baseline.go). Retain the upstream [Apache-2.0 license](LICENSE).
  The isolated Git commit `4d055c2dce0e5926d98e617f0cc862e2345e1fda`
  contains only that file. See `pin` in [rehearse.py](rehearse.py) for
  the fixed metadata. [frozen.json](frozen.json) pins the upstream file,
  fixture, negative controls, assignment, prompt, arguments, schema,
  effort launcher, contract, evaluator, launcher and benchmark by SHA-256.
- [corpus.py](corpus.py) serializes v1 integer lists losslessly. Each
  frame is a big-endian unsigned 16-bit length followed by raw bytes.
  Frame zero seeds a fresh builder verbatim. Each remaining frame calls
  the real function once. Compare **all** builder bytes. After those calls,
  frame the same strings again and compare them with the input vector.
  Python JSON quoting with literal Unicode gives the expected bytes after
  replacing each malformed byte with one U+FFFD. The 19 fixed cases include
  all 32 control bytes, delimiters, prefixes, empty strings, mixed text,
  invalid UTF-8, a valid U+FFFD and repeated calls. Another 96 use
  deterministic byte slices from SHA-256 of `ferret-v1/0` through
  `ferret-v1/95`.
- A mix runs 43 builders. The five groups have 6, 3, 4, 2 and 1 builders
  each with weights 4, 2, 2, 2 and 1. All timed recipes must pass first.
  Keep the contract, answers, workloads and [scoring rules](PROTOCOL.md)
  out of the CLI workspaces. Only the [public files](public) reach the
  executable as arguments, stdin and schema.

## Handoff after a separate authorization

For an independently generated ordinary answer, review the original
final JSON object, decoded source and SHA-256 before running any `tho`
command. Save the object as `answer.json`. Use the timestamp recorded
at CLI launch and a new directory. This command only submits an existing
answer. It does not run Codex. Before creating a project it applies the
managed limits. It refuses a claim that would overflow the 4 KiB completion,
source with control or invisible characters, a file that does not begin with
`package main` and an answer too large for the 64 KiB stream.

The handoff runs `tho run` and `tho status` with the new directory as
`HOME` and only your tool `PATH` carried over. This keeps personal
`environment.toml` files and `THO_HOME` out of the trial. Evaluation
uses the remaining time from the original launch.

```sh
python3 -B "$f/ordinary.py" answer.json "$out/submitted" \
    --started-unix-ms "${STARTED_MS:?recorded launch time}" \
    --candidate-sha256 "${REVIEWED_SHA:?approved source digest}" --trust-local
target/release/tho replay --trust-local "$out/submitted/result"
```

For managed execution use the [existing approval sequence](../../docs/investigations.md#use-one-codex-worker)
with [propose.toml](propose.toml) and the pinned effort launcher. The
offline scripts never select an installed provider. Keep any provider
selection and login outside the project. Live generation is out of scope
for this rehearsal.
