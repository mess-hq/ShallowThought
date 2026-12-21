# ST.2b · Ferret writeString calibration

**Hold before generation.** The host switched from battery to AC during the
only calibration. All six groups met the numerical noise limits. The power
transition leaves equal sampling conditions unverified under
[protocol v3](https://github.com/mess-hq/ShallowThought/blob/149309f03b721cacd95ea3911f10f0fee39da5ae/examples/ferret/PROTOCOL.md).
Both live turns remain unused.

## Offline verification

The trial used
[Shallow Thought `149309f03b72`](https://github.com/mess-hq/ShallowThought/commit/149309f03b721cacd95ea3911f10f0fee39da5ae)
with
[Ferret `57927983c207`](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/runtime/string_utils.go#L10-L44)
on one Apple M2 Max, macOS 26.7.3 arm64. Both workflows used one release
build of `tho` compiled with Rust 1.100.1, plus Go 1.27.4 and Python 3.15.2.
The offline preview selected Codex CLI 0.179.0 and one attempt.

Both workflows passed 115 cases with the original. Each rejected the changed
tab escape, corrupted U+FFFD and input mutation before timing. All eight
copied replays agreed. Both passing copies reproduced all 49,212 bytes of
the original package observations and passed the runtime tests in disposable
trees.

## Calibration

A and B were copies of the unchanged implementation. Their benchmark
binaries matched. The single series retained all 288 measurements across
24 alternating pairs. `measure.py` reported `noise_pass=true`.

Ratios are B/A for ns/op. The band spans ordered ratios 7 through 18.
The gap is the median absolute distance from 1. Both sides had the same
median bytes and allocations per operation.

| Group | Median | Band | Gap | B/op | Allocs/op |
| --- | ---: | ---: | ---: | ---: | ---: |
| mix | 1.00317 | 0.99134–1.01837 | 0.01595 | 4,904 | 114 |
| short | 1.00325 | 0.99113–1.01180 | 0.01131 | 160 | 11 |
| escape | 1.00060 | 0.99274–1.00954 | 0.00871 | 776 | 13 |
| text | 1.00139 | 0.99381–1.00582 | 0.00679 | 224 | 11 |
| repeat | 1.00188 | 0.98997–1.00767 | 0.00991 | 176 | 7 |
| long | 0.99929 | 0.99192–1.00563 | 0.00714 | 1,912 | 8 |

The retained sample CSV has SHA-256
`0d1a43708762e88992c6c8228eb01699727c48d8e7e28053fb5b7fb7f69bd772`.

The AC transition occurred 47.61 seconds after the sample file opened and
15.68 seconds before its final write. The configured power mode stayed at 0.
The operating system applied the AC profile and began charging. The samples
cannot establish the effect of that change. No measurements were removed or
repeated.

Only the pinned fixtures ran. There were zero provider calls. Model
behavior, implementation quality, first-use and recurring human effort, and
savings remain unknown. This evidence supports neither workflow over the
other. A new calibration would require a separately approved protocol.
