# Sweep #92 · evaluator contract v1

This is everything an evaluator's author may see beyond the approved plan.
The test records and their expected answers are kept elsewhere.

## Input

One JSON object on stdin holds every scan that was collected.

```json
{"version": 1, "observations": [
  {"id": "o1", "workload": "tree", "round": 1, "tool": "sweep", "exit": 0, "allocated_bytes": 4096,
   "identity_check": true, "automount_check": true, "user_us": 30, "system_us": 20, "wall_us": 40,
   "stacks": "user", "samples": {"polling": 2, "construction": 1, "mixed": 0, "other": 5}}
]}
```

| Field | Unit | Meaning |
| --- | --- | --- |
| `id` | | Names one observation. IDs carry no meaning and follow no order. |
| `workload` | | `tree` or `wide`. |
| `round` | | Pair number. A Sweep scan and a gdu scan of one round belong together. |
| `tool` | | `sweep` or `gdu`. |
| `exit` | status | Exit status of the scan. |
| `allocated_bytes` | bytes | Total that the tool reported. |
| `identity_check`, `automount_check` | | Whether that filesystem check stayed on. Sweep scans only. |
| `user_us`, `system_us`, `wall_us` | µs | Process CPU by mode and elapsed time. |
| `stacks` | | Which stacks the sampler collected, `user` or `kernel`. |
| `samples` | samples | Count per label. gdu scans use only `other`. |

An absent field was not recorded. Read nothing into it.

**Labels.** `polling` and `construction` hold samples that belong to exactly
one of the two. `mixed` holds samples that could belong to either. `other`
holds the rest. A zero was measured. An absent label was not classified, which
leaves the scan itself fully recorded.

This labelling is an assumption of these synthetic records. No profiler has
been shown to produce it.

## Output

Write one JSON object to stdout and exit with status 0. Print nothing else
on stdout. Report each check in [contract.json](contract.json) exactly once,
in any order.

```json
{"version": 1, "checks": [{"name": "tree_totals_equal", "state": "holds", "observations": ["o1", "o2"]}]}
```

| State | Meaning |
| --- | --- |
| `holds` | Usable observations show that the requirement is met. |
| `fails` | Usable observations show that it is not met. |
| `blocked` | The evidence is missing, failed, ambiguous or unusable, or a check it depends on does not hold. |

**Citations.** `observations` lists the ID of every observation in the
check's scope, whatever the state, each once and in any order. The scope of
a `tree_` or `wide_` check is that workload. The scope of any other check is
the whole record.

**Quantities.** A check that holds or fails reports every quantity that
contract.json names for it, as an integer in the stated unit. A blocked
check reports none.

```json
{"name": "user_cpu_difference", "value": -10, "unit": "us"}
```

## Checks

Each row exists once for `tree_` and once for `wide_`.

| Check | Requirement | Depends on |
| --- | --- | --- |
| `pair_complete` | The workload has the matched pair that the plan allows, and both scans are successful and fully recorded. | |
| `totals_equal` | Both tools allocated the same bytes. | `pair_complete` |
| `safeguards_kept` | Sweep kept its identity and automount checks. | `pair_complete` |
| `user_space_only` | Only user-space stacks were sampled. | `pair_complete` |
| `times_paired` | The CPU and wall times can be compared. | All four above |
| `frames_distinguishable` | Sweep's samples tell polling from construction. | The first four |

`times_paired` reports Sweep minus gdu for user CPU, system CPU and wall
time. `unattributed_cpu` is the part of the user plus system difference
that the record assigns to no cause.

`tuning_justified` covers the whole record. It asks whether this evidence
supports changing the poll.

## Left to the collector

Pin both builds, the worker count, host, permissions, filesystem, data,
cache state and summary scope. Alternate the order. No check can tell
whether that happened.
