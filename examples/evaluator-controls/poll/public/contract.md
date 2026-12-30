# Sweep #92 · shorter listing polls

Classify one complete block on the warm Linux ARM64 tree. Read one JSON
object on stdin and return one JSON object on stdout. Use only the
supplied observations. The program receives neither forecasts nor any
other block.

## Input

`version` is 1. `cap` is 10 or 25 µs. `expected` is the positive
allocated byte count established by a separate fixture walk.
`observations` is an ordered array with these fields in each row.

| Key | Meaning |
| --- | --- |
| `id` | Decimal position as a string, from `"1"` through `"26"` |
| `poll` | Ceiling in µs, 50 for stock or the selected cap |
| `valid` | The collector and owner verified a clean scan and complete summary with no diagnostics |
| `bytes` | The reported unique allocation in bytes |
| `user`, `system` | Process CPU in µs as separate nonnegative 32-bit integers |
| `wall` | Positive elapsed µs, at most 10,000,000 |

Validate all 26 rows. The first two are stock then variant warm-ups.
The remaining 12 pairs start with stock on odd pairs and the variant
on even pairs. Exclude only the warm-ups from the arithmetic. Require
valid rows in the exact order with every total equal to `expected`.
A missing time, failed check or invalid block blocks every check.
Never infer success from absent data.

## Exact comparisons

In each pair subtract variant process CPU from stock process CPU. Process
CPU is user plus system. Divide variant wall by stock wall. Classify as
B when savings are below 20,000 µs, L when savings reach that threshold
but the ratio exceeds 21/20, and P otherwise. Use exact integer comparisons.

For each order separately, take the median of six savings and the median
of six individual wall ratios. Each median is the mean of its two middle
values. Apply the same classification to the two medians. A decisive
category needs at least ten of twelve pairs and both orders in agreement.
All other valid blocks are inconclusive.

## Output

Return version 1 and a `checks` array as declared in [contract.json](contract.json).
Name each check exactly once. Each check reports `name`, `state` and
`observations`, citing every supplied ID once, including both warm-ups.

For a valid block, `block` holds and reports the three pair counts as
`quantities` with `name`, integer `value` and unit `pairs`. Exactly one of
`pass` (P), `latency_miss` (L), `insufficient` (B) and `inconclusive` holds.
The other three report `fails`. For an unusable block return `blocked` for
all five checks and omit quantities. Write nothing else. The owner alone
selects the next block and decides whether to stop. A pass merits
independent confirmation. This comparison leaves the wider CPU gap open.
