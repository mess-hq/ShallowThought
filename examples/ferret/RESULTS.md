# ST.2a · Offline results

[Protocol version 3](https://github.com/mess-hq/ShallowThought/blob/149309f03b721cacd95ea3911f10f0fee39da5ae/examples/ferret/PROTOCOL.md)
followed a review of the first run. [Its controls](#version-3-controls) come
first. The measurements in later sections are from version 1 with 113 cases.
[Version 4](PROTOCOL.md) adds a power check to the measurements and leaves
these controls unchanged.

## Version 3 controls

Checked on 2026-12-21 with [30b7b8e3e4b7](https://github.com/mess-hq/ShallowThought/commit/30b7b8e3e4b71a9c00d218238a4678756af48deb)
on a shared Linux x86-64 virtual machine, Rust 1.100.1, Go 1.27.4, Python 3.13.18.
Zero live calls. Captures, submissions, checks and correctness streams were
byte-identical across workflows. Both original files also matched the pinned
package and passed its runtime tests.

| File | Verdict in both workflows | Calls (timing) | Copied replay |
| --- | --- | ---: | ---: |
| Original | 115 passed | 5 (2) | 3, agrees |
| Changed escape | Rejected on tab | 3 (0) | 3, agrees |
| Corrupted U+FFFD | Rejected on replacement | 3 (0) | 3, agrees |
| Overwritten input | Rejected on ascii | 3 (0) | 3, agrees |

`[0,0,0,3,239,191,189]` produced `[34,239,191,189,239,191,189,239,191,189,34]`
instead of `[34,239,191,189,34]`. Version 1 had no valid U+FFFD in any case, so
a file with this mistake passed all 113 and the package check.

The last file produced every expected output and left
`[0,0,0,6,0,0,0,0,0,0]` in place of `[0,0,0,6,70,101,114,114,101,116]`.
The version 2 evaluator reported no change for it in any of the 115 cases.

The largest correctness stream is now 49,344 of 65,536 bytes. All managed
controls share assignment
`ee840c6372e12f9323efb5b936fea34c13487649a7ce02dd891524a5a4a14b3f`.

**Calibration is on hold.** This shared machine exceeded the noise limits
under version 1 and was not calibrated again. The [version 3
series](ST.2b-offline.md) on the trial host met them, but the power source
changed while it ran. A new one needs approval of version 4 first.

## Version 1 run

Measured on 2026-12-21 with [0685f7791dab](https://github.com/mess-hq/ShallowThought/commit/0685f7791dab064b95b67d7f824815067e27b2ea)
from `880cee6f6bbb8ba1b238fd36a70aa47fc2fd176d`, including [ST.1h](https://github.com/mess-hq/ShallowThought/pull/10).
Apple M2 Max, macOS 26.7.3 arm64, Rust 1.100.1, Go 1.27.4, Python 3.15.2.
[Reproduce the checks](README.md#walkthrough) on the [frozen inputs](frozen.json).

## Four controls

Both paths captured the same 1,698-byte prompt, 144-byte schema and
argument list. Each used one executable double per control, **zero live
calls**, no generation retries and no evaluator calls before review.
The two copies of each candidate, submission, contract, launcher, evaluator,
baseline and correctness streams were byte-identical across workflows.

| Workflow | File | Verdict | Calls (timing) | Copied replay |
| --- | --- | --- | ---: | ---: |
| Ordinary | Original | 113 passed | 5 (2) | 3, agrees |
| Ordinary | Changed escape | Rejected on tab | 3 (0) | 3, agrees |
| Managed | Original | 113 passed | 5 (2) | 3, agrees |
| Managed | Changed escape | Rejected on tab | 3 (0) | 3, agrees |

`[0,0,0,1,9]` produced `[34,92,117,48,48,48,57,34]` instead of
`[34,92,116,34]` on both rejections. The largest observed correctness
stream was 49,080 of 65,536 bytes. Files were 758 and 762 bytes.
The unchanged implementation matched the 48,948-byte original package
observations exactly. Both imports also passed the runtime package tests.

Managed acceptance, offline recovery and publication preserved the same
assignment `f2db71eeaa6140d40a4279dc0b0334e522dda894ff2327e8adaf870247112a44`.
Neither missing nor wrong approval started Go. Each accepted digest was
released only by its own grant. The recorded identities stayed fixed
through owner loss, with zero relaunches.

| File | Run | Attempt | Original deadline (Unix ms) |
| --- | --- | --- | ---: |
| Original | `run-0c59aa7ebe8dbd4acd33fd9fa69bdcfb` | `58ac1be3c91fd23c2b56f88d2d17047f` | 1797887353240 |
| Changed | `run-6b5bb9d14a37cb05327f743031a9c62b` | `1d0011560d156e7b7541571e5564c4ba` | 1797887360989 |

Ordinary handed off after review with 298 whole seconds in each case.
The two supplied deadlines ended 1,846 and 1,857 ms inside the original
limits. Each of the four replays ran after project and private state removal.

## Elapsed milliseconds

| Phase | Ordinary original | Ordinary changed | Managed original | Managed changed |
| --- | ---: | ---: | ---: | ---: |
| Setup | 1.55 | 1.49 | 116.43 | 117.08 |
| Generation and capture | 148.27 | 138.17 | 675.65 | 674.03 |
| Interruption handling | — | — | 11.26 | 10.74 |
| Automated review | 0.02 | 0.02 | 54.08 | 54.08 |
| Submission and handoff | 92.48 | 76.86 | 113.53 | 527.09 |
| Shared evaluator attempts | 3,700 | 2,720 | 3,689 | 2,778 |
| Copy, cleanup and verification | 3,278.00 | 3,096.13 | 3,087.85 | 3,055.56 |
| Decision | 0.25 | 2.71 | 0.24 | 1.02 |
| Total | 7,220.57 | 6,035.37 | 7,748.04 | 7,217.59 |

Separate package verification took 4.07 s and 3.76 s for the two passes.
These clocks describe the automated rehearsal. Manual preparation, review,
submission, handoff and other active human work are **unknown**. The
300-second window alone cannot show a five-minute saving if managed work
takes any active time. Count setup and post-run work too. Under five
ordinary active minutes, the [time gate](PROTOCOL.md) cannot be met.

## Calibration

The [288 raw measurements](samples.csv) took 74.168 s including builds.
A is the ordinary baseline, B the managed baseline. Both binaries hashed
to `da34068aafb19ecf7e94f88874d286ee6ee3be09a3a26fc5b7ce7566c4238eff`.
All six groups met the [predeclared limits](PROTOCOL.md#score-once-withhold-results-from-workers).
The table shows paired time differences relative to A. The band uses
ordered samples 7 and 18 of 24. Median B/op and allocs/op agreed for
both copies in every group.

| Batch | Median | Band | Median absolute gap | B/op | Allocs/op |
| --- | ---: | ---: | ---: | ---: | ---: |
| mix | −0.79% | −3.07% to +2.34% | 2.77% | 4,904 | 114 |
| short | +0.02% | −1.50% to +2.22% | 2.20% | 160 | 11 |
| escape | +0.91% | −2.00% to +2.54% | 2.65% | 776 | 13 |
| text | +1.48% | −0.25% to +3.95% | 2.54% | 224 | 11 |
| repeat | +0.41% | −0.50% to +1.91% | 1.62% | 176 | 7 |
| long | +0.03% | −1.00% to +1.30% | 1.25% | 1,912 | 8 |

During development, scratch directory names initially changed Go build
IDs even with identical sources. That pilot could not establish noise
under matched builds. A second build check stopped before sampling.
Using one fixed module name in separate directories and enforcing binary
equality removed the difference. The first matched development run also
passed (mix median −0.43%, median absolute gap 1.19%). The table above
uses the committed implementation's full series.

**Ready for a matched trial** once version 4 is approved and calibrated on
the trial host, subject to a separate live budget decision. No control
established a speedup, live model capability, human time saving or reason
to change Ferret. One file fit these examples.
The live response size and time needed for a real review remain unknown.
