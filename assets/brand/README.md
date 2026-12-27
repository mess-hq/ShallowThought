# Shallow Thought at the Ministry

Shallow Thought is the second greatest computer of all time. He has spent
37 years in the Department of Unnecessary Investigations at the Ministry
of Extremely Serious Science (MESS). The output tray is still too small.

![The five portraits on light and charcoal backgrounds with the official Ministry seal](proofs/illustrations.png)

Use the [designer’s guide](DESIGN.md) to draw another gesture, choose a
size or check a color. The [construction grid](proofs/construction.png),
[joint map](proofs/contacts.png) and [shoulder study](proofs/shoulders.png)
show where the parts meet.

## Choosing a portrait

Use [poses.json](poses.json) for a terminal and the linked transparent
512 × 512 PNGs for illustration. Each PNG reserves at least 24 transparent
pixels on every side. Keep the square canvas intact. The following descriptions
are for standalone images. Use empty alt text when the image repeats nearby text.

| ID and export | Show when | Short alt text | Original reference in [source/](source/) |
| --- | --- | --- | --- |
| [idle](exports/idle.png) | Ready for a question | A sleepy orange computer rests his head on one glove. | `poses.png`, left |
| [investigating](exports/investigating.png) | A live investigation is confirmed | Shallow Thought peers through a magnifying glass. | `investigating.png` |
| [reviewing](exports/reviewing.png) | Inspecting a plan or evidence | Shallow Thought raises an eyebrow at a question on a slip. | `poses.png`, middle |
| [concluded](exports/concluded.png) | A decision is determinate, including a valid rejection | Shallow Thought stamps a sheet of paper. | `poses.png`, right |
| [inconclusive](exports/inconclusive.png) | Research genuinely leaves the question open | Shallow Thought prints an “IT DEPENDS” receipt. | `it-depends.png` |

**Write the condition in words first.** A portrait supplies no finding,
verification, approval, publication or merge status. Never infer a result
from color, expression or an exit code. Use the neutral compact mark or
omit art for missing, stale, invalid or unverified records, failed checks,
disconnections, interruptions, cancellations, unknown state and pending
permission. State what failed or which decision is needed.

![Labeled examples of a rejection, incomplete research and a missing record](proofs/examples.png)

[Read the same three examples with the artwork hidden.](proofs/text.png)

These are examples only. Reporting progress every 32 files requires ten
paired scans per layout, identical paths and sizes, and at least 5% lower
median CPU time on **each** layout.

| Reject the change | Inconclusive | Record unavailable |
| --- | --- | --- |
| Ten pairs each with matching paths and sizes. Deep improves from 1,250 to 1,100 ms. Wide regresses from 1,000 to 1,060 ms. | Only seven wide pairs finish before timeout. This sample cannot settle the question. | The evidence file is missing. No result can be checked. Select another record. |

## Placement and attribution

Keep the level orange CRT centered over the cream drive. Preserve the
half-lidded amber eyes, four stripes, brass elbows, small bezel dial and
tiny tray. Both shoulder mounts hide behind the drive. Use one portrait in
a spacious header alongside the product, local context and status. Keep
orange for identity, amber for attention, teal for confirmed success and
muted gray for context. Keep all states legible without color.

Place the [official 24-ray sunburst](source/MESS-sunburst.svg) on the right
when a graphic fits. Keep it separate from the little dial. In terminals
and anywhere the seal cannot fit, write **MESS**. A quiet header can have
one remark. Keep the personnel jokes here and out of prompts, evidence,
machine output, errors, permissions and confirmations. Preserve the existing
random opening, including the rare multiline case.

## Terminal handoff

[TUI.2](https://github.com/mess-hq/ShallowThought/issues/70) can embed the
bytes of [assets/brand/poses.json](poses.json) directly, for example with
Rust's `include_str!`. The five named `frames`, `compact`, RGB `palette` and
`monoInk` are all the data needed. No file reads at runtime, generation at
build time, font installation, probing, image protocols or animation.
The home screen also depends on [TUI.1](https://github.com/mess-hq/ShallowThought/issues/69).

1. Reserve **22 × 8 cells** for a 22 × 16 frame. Step down to the armless
   **15 × 6** [compact mark](exports/small-mark.svg) (15 × 12 pixels),
   then omit art before displacing a question, full identifier, deadline,
   warning, action or confirmation.
   Keep the input area still. Use plain text if block widths are uncertain.
2. Pair rows from the top. A dot inherits the user's background. Lowercase
   keys select RGB colors. Two dots give a space. Equal filled halves give
   `█` in the same ink and paper color. Otherwise use `▀` with the upper ink
   and lower background, or `▄` with lower ink when the upper half is empty.
   Reset styling at every line boundary.
3. A capital in the upper row consumes one ordinary cell, in `k` on cream
   `p` with `p` below. Only the receipt uses letters. At zero-based pixel
   coordinates, `IT` starts at (8, 12) and `DEPENDS` at (6, 14).
4. When RGB is unavailable, treat keys in `monoInk` as foreground and all
   other pixels as background. Use inverse video for the receipt letters.
   If that loses legibility, use text only.

The [grid diagram](proofs/grids.png) shows both drawings before pairing.
The [on-paper colors](source/on-paper.json) adjust only the light proof.
Keep the base RGB palette in the portable data. Open the unscaled xterm.js
captures at 100% for [light](proofs/light.png),
[dark](proofs/dark.png) and [monochrome](proofs/mono.png) terminals. Each
includes the compact mark and this no-art fallback.

```text
Shallow Thought   MESS
Record unavailable. The evidence file is missing.
Select another record.
```

## Sources and distribution

The [editable character](source/character.cjs) adapts the maintainer’s
BRAND.1a model sheet and source notes for [#68](https://github.com/mess-hq/ShallowThought/issues/68).
The [exporter](tools/export.cjs) enlarges each 64 × 64 drawing eight times
on a fixed canvas. The case stays upright in all five poses, with a common
idle eye line at both terminal sizes. The [roadmap](../../ROADMAP.md#brand--give-shallow-thought-a-ministry-identity)
reserves the raised eyebrow for review.

The [portable grids](poses.json) retain the five IDs, palette, monochrome
mapping and receipt positions. The upright page 7 reduction is the
editable `compact` array. [The product SVG](exports/small-mark.svg) comes
straight from those rows. The level frames and compact mark stay unchanged
through the page 8 shoulder refinement.

The maintainer's BRAND.1 packet identifies the three PNG masters as original
project work. They and the earlier [small mark](source/small-mark.svg) are
preserved byte for byte. The [old layout](source/pose-layout.json) records
the original crops and masks. The sheets and masks remain historical
references. The current build draws every pose from the shared construction.

Two comparisons answer different questions.

- [Registration](proofs/registration.png) overlays the five fitted exports
  at [d4a5f5a](https://github.com/mess-hq/ShallowThought/tree/d4a5f5a83bcc1266cc772e570f5e70c1f326db46/assets/brand)
  with the new drawings at equal scale. The [reference tool](tools/reference.cjs)
  reproduces the old PNGs from the historical inputs and checks their hashes.
- [Shoulders](proofs/shoulders.png) compares the immediately preceding
  registered portraits with approved option B. The [comparison tool](tools/shoulders.cjs)
  restores the old stacking order and caps for this proof only. It checks
  the result against SHA-256 hashes of the previous decoded 512 × 512 RGBA
  images, then checks every exported pixel. Both shoulder windows must
  change. Nothing outside them may change.

Shallow Thought owns the employee. The MESS website owns the
[pinned sunburst](https://github.com/mess-hq/mess-hq.github.io/blob/df621b12066ff1f92f6fce963474b1226aff2315/assets/MESS-sunburst.svg).
The local reference matches that revision exactly, dropping one extra
trailing newline from the packet. See the existing [project license](../../LICENSE)
and [website license](https://github.com/mess-hq/mess-hq.github.io/blob/df621b12066ff1f92f6fce963474b1226aff2315/LICENSE)
(Apache-2.0, including section 6 on trademarks). The packet supplies no
separate art license or individual credits. This guide grants no new rights.

## Website handoff

[BRAND.2](https://github.com/mess-hq/mess-hq.github.io/issues/3) uses its
own approved illustration for Fig. 01. Keep the arch, skyline, railway,
sunset, keyboard, loose cable, supporting hand and printed texture in
frame. Preserve the caption, motto and Case 001. Keep the employee in
one place. Do not add a second portrait or replace the scene with a
product export.

For visual comparison, pin the product commit and verify
`assets/brand/exports/idle.png` against [manifest.tsv](manifest.tsv)
from that revision. These SHA-256 values identify the **product** references.

| Reference | PNG SHA-256 |
| --- | --- |
| [Original at d4a5f5a](https://github.com/mess-hq/ShallowThought/blob/d4a5f5a83bcc1266cc772e570f5e70c1f326db46/assets/brand/exports/idle.png) | `49e67e0128200e0fa09eb78ecc60007f876d47cfbaa4d85d7eb7cd80f6dcec8a` |
| [BRAND.1a, hidden mounts](exports/idle.png) | `d11149376403f17050ba1d202d0b6225541d303eff1c35e2dc3c81f1c0207543` |

## Offline reproduction

Run from this directory. Export and basic checks use Node.js 24.22.3 and
ImageMagick 7.1.1-43 Q16 (`magick`, libpng 1.6.48, zlib 1.3.1).
[The manifest](manifest.tsv) records paths, PNG dimensions or SVG view
boxes, bytes and SHA-256 for sources, grids, exports and proofs.

```sh
node tools/kit.cjs check
node tools/kit.cjs export
```

Full reproduction also uses Chromium 156.0.8078.79 on Debian 13 x86-64,
DejaVu Sans, Serif and Sans Mono 2.37, xterm.js 6.0.0 and playwright-core 1.62.1 for
offline captures at 10 × 19 pixels per cell. These tools are independent
of Cargo and the product. With the packages already provisioned, set
`NODE_PATH` to their `node_modules` directory. To provision once with
network access, use a separate tool directory.

```sh
tools=$(mktemp -d)
npm install --prefix "$tools" --ignore-scripts --no-save --no-audit --no-fund @xterm/xterm@6.0.0 playwright-core@1.62.1
export NODE_PATH="$tools/node_modules"
export CHROMIUM=/usr/bin/chromium
```

```sh
node tools/kit.cjs verify
```

`check` validates the manifest, [shared layers and visible contacts](tools/regression.cjs),
[grid data](tools/grid.cjs) and every exported pixel against its drawing.
The [negative cases](tools/test.cjs) exercise malformed input, displaced
mounts, shoulder caps, reversed layers, missing pivots, broken contacts,
misaligned hardware, clipped paper, both retired marks and stale exports.
These checks need no browser or npm packages.

`verify` runs those checks and rebuilds twice in fresh temporary
directories. Both manifests must match the committed hashes. It also
compares the rasterized SVG to the compact grid, checks the terminal
buffer for wraps, cell widths and receipt colors, and captures all
three treatments with the same text fallback. The receipt checks use
a minimum 4.5∶1 ink-to-paper contrast ratio in both color treatments
and inverse video in monochrome.

After intentional source edits, use `node tools/kit.cjs build` to replace
the exports, proofs and manifest, then repeat `verify`. Keep the recorded
tool versions for byte comparisons. Rasterizers and fonts can change the
hashes. Inspect both backgrounds for halos, stray pixels and clipping,
especially the screen, gloves, paper edges and stamp.
