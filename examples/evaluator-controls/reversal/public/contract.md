# List reversal · evaluator contract v1

This is everything an evaluator's author may see beyond the approved plan.
The test records and their expected answers are kept elsewhere.

## Input

One JSON object on stdin describes one trial.

```json
{"version": 1, "observations": [{"id": "o1", "list": "before", "items": [7]}, {"id": "o2", "list": "after", "items": [7]}]}
```

| Field | Meaning |
| --- | --- |
| `id` | Names one observation. IDs carry no meaning and follow no order. |
| `list` | `before` is the list as given. `after` is the list after reversal. |
| `items` | Integers in list order. |

An absent observation or field was not recorded. Read nothing into it.

## Output

Write one JSON object to stdout and exit with status 0. Print nothing else
on stdout. Report each check in [contract.json](contract.json) exactly once,
in any order.

```json
{"version": 1, "checks": [{"name": "reversal_valid", "state": "holds", "observations": ["o1", "o2"]}]}
```

| State | Meaning |
| --- | --- |
| `holds` | Usable observations show that the requirement is met. |
| `fails` | Usable observations show that it is not met. |
| `blocked` | The evidence is missing, failed, ambiguous or unusable, or a check it depends on does not hold. |

**Citations.** `observations` lists the ID of every observation in the
record, whatever the state, each once and in any order.

## Checks

| Check | Requirement | Depends on |
| --- | --- | --- |
| `reversal_valid` | The trial is a reversal of a nonempty list. | |
| `first_item_preserved` | The first item is the same before and after. | `reversal_valid` |
| `universal_claim` | Reversing a list always preserves its first item. | `first_item_preserved` is known |

## Left to the collector

Record both lists from one reversal of the same contents. No check can
tell whether that happened.
