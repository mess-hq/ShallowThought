# PROV.7 · Acceptance rules for one Antigravity turn

**[HOLD `agy` 1.6.4](../../docs/provider-antigravity.md).** These fixtures test
the rules that a later trial or adapter would apply to its output. Every
transcript is invented. No `agy`, network, account or provider was used.

```sh
python3 -B examples/prov-7/test_transcripts.py
```

It needs Python 3.11+ and the standard library, and finishes in under a second.

## What it shows

| Case | A script that trusts exit 0 and the last result | The proposed rules |
| --- | --- | --- |
| Clean candidate or selection | Accepts | Eligible for later review |
| Tool step, denied action or denial notice, same answer | Accepts | Rejected |
| 60 tools listed at startup | Accepts | Rejected |
| Second turn with a repeated answer | Accepts | Rejected |
| `response` disagrees with `structured_output` | Accepts | Rejected |
| Failure or cancellation after a full answer | Varies | Rejected, reported usage kept |
| Cleanup not confirmed, output kept | Accepts | Unresolved, never settled |

Each rejection has one fixed reason, and the tests check that reason. The
request count and the cost are "unknown" in every result, clean ones included.
Today the supervisor returns no output at all when cleanup is unconfirmed, so
that row is stricter than anything the owner would pass on.

## Files

- [`transcripts.py`](transcripts.py) builds the proposed command, the one-event
  stdin and the synthetic output. Run directly, it prints the public stdin for
  the [unrun trial](../../docs/provider-antigravity.md#first-trial-not-authorized)
  or judges files saved from it. It never starts a process.
- [`checker.py`](checker.py) applies the rules. It sees the requested settings
  and the captured output, never the case or its expected outcome.
- [`replies.json`](replies.json) holds selection replies and what each should
  give. A Rust test sends the same file through the real
  [selection validator](../../src/experiment/planning/tests/responses.rs).
- Candidate rules are reused from [PROV.5](../prov-5/decoder.py), where they
  mirror the worker.

## What it cannot show

The rules follow Google's documentation and public issue reports. A pass says
nothing about which tools Google offered the model, how many requests it made,
what it stored or whether it enforced a schema. All of these rules run after
the prompt was readable, so none of them can prevent a disclosure. This is not
a production decoder, and it adds no role or provider to `tho`.
