# Shallow Thought at the Ministry

Shallow Thought is the second greatest computer of all time. He has spent
37 years in the Department of Unnecessary Investigations at the Ministry
of Extremely Serious Science (MESS). The output tray is still too small.

![The five portraits on light and charcoal backgrounds with the official Ministry seal](proofs/illustrations.png)

Use the [designer’s guide](DESIGN.md) to draw another gesture, choose a
size or check a color. Compare the [five head poses](proofs/heads.png)
with the level reference, then check the [construction grid](proofs/construction.png)
and [joint map](proofs/contacts.png).

## Choosing a portrait

The [desktop](../../desktop/README.md#desktop-portraits) uses its own
[smooth portraits](../../desktop/assets/portraits/). The table below links
to the **512 × 512 pixel art PNGs** for native terminal graphics. Each
pixel portrait reserves at least 24 transparent pixels
on every side. Keep the whole square. For Unicode, use the same ID in
[poses.json](poses.json). Use empty alt text when an image repeats nearby text.

| ID and export | Show when | Short alt text | Original reference in [source/](source/) |
| --- | --- | --- | --- |
| [idle](exports/idle.png) | Ready for a question | A sleepy orange computer leans into the glove on the left. | `poses.png`, left |
| [investigating](exports/investigating.png) | A live investigation is confirmed | Shallow Thought peers through a magnifier with one brow raised. | `investigating.png` |
| [reviewing](exports/reviewing.png) | Inspecting a plan or evidence | Shallow Thought turns to inspect a question slip. | `poses.png`, middle |
| [concluded](exports/concluded.png) | A decision is determinate, including a valid rejection | Shallow Thought looks down as he stamps the paper. | `poses.png`, right |
| [inconclusive](exports/inconclusive.png) | Research genuinely leaves the question open | Shallow Thought raises a brow and prints “IT DEPENDS”. | `it-depends.png` |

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

Keep the cream drive level as the orange CRT turns and tilts. Preserve the
half-lidded amber eyes, four stripes, brass elbows, small bezel dial and
tiny tray. The shoulders slide independently on the [rear of the drive](DESIGN.md#draw-the-arms-behind-the-drive).
Keep both mounts hidden in front and three-quarter views. Use one portrait
in a spacious header alongside the product, local context and status. Keep
orange for identity, amber for attention, teal for confirmed success and
muted gray for context. Keep all states legible without color.

Place the [official 24-ray sunburst](source/MESS-sunburst.svg) on the right
when a graphic fits. Keep it separate from the little dial. Write **MESS**
when the seal cannot fit or graphics are unavailable. A quiet header can have
one remark. Keep the personnel jokes here and out of prompts, evidence,
machine output, errors, permissions and confirmations. Preserve the existing
random opening, including the rare multiline case.

## Terminal handoff

[TUI.1](https://github.com/mess-hq/ShallowThought/issues/69) owns capability
detection, image protocols, rendering, cleanup and live terminal checks.
[TUI.2](https://github.com/mess-hq/ShallowThought/issues/70) owns the home
screen. The product can embed the files directly. The kit needs no custom
font, build-time artwork generator or runtime asset lookup.

![Five synthetic examples pair native PNG mockups and Unicode captures at the same cell size on charcoal.](proofs/terminal-dark.png)

[Compare the same layout on paper.](proofs/terminal-light.png) The left
column pairs the PNGs with text from the xterm.js capture on the right.
The kit samples the portraits and seal on both backgrounds and checks
that the title, state and prompt match pixel for pixel.

| Available space and display | Artwork |
| --- | --- |
| **22 × 8 cells**, supported native color | Center the matching [PNG](exports/) with its alpha intact. At a 1:2 cell ratio the square fills 16 × 8 cells. Give the separate [192 × 192 seal](exports/MESS-sunburst.png) 4 × 2 cells, or use MESS alone. |
| **22 × 8 cells**, uncertain or unavailable graphics | Use the corresponding 22 × 16 frame from [poses.json](poses.json) in color or single ink. |
| **15 × 6 cells**, tight space or unavailable evidence | Use the upright, armless `compact` grid. The [SVG](exports/small-mark.svg) shows the same 15 × 12 samples. |
| Less space, uncertain block widths or plain output | Omit artwork. Keep the name, MESS, actual state and available action in words. |

Protect the question, full identifier, deadline, warning, action and
confirmation before reserving space for art.

### Pair the Unicode rows

1. Pair rows from the top. A dot inherits the user's background. Lowercase
   keys select RGB colors. Two dots give a space. Equal filled halves give
   `█` in the same ink and paper color. Otherwise use `▀` with the upper ink
   and lower background, or `▄` with lower ink when the upper half is empty.
   Reset styling at every line boundary.
2. A capital in the upper row consumes one ordinary cell, in `k` on cream
   `p` with `p` below. Only the receipt uses letters. At zero-based pixel
   coordinates, `IT` starts at (8, 12) and `DEPENDS` at (6, 14).
3. When RGB is unavailable, treat keys in `monoInk` as foreground and all
   other pixels as background. Use inverse video for the receipt letters.
   If that loses legibility, use text only.

The [grid diagram](proofs/grids.png) shows both drawings before pairing.
The [on-paper colors](source/on-paper.json) adjust only the light grid proofs.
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
on a fixed canvas. The idle head leans into the left glove. Investigation
shows the left panel. Review turns toward the slip. The stamp draws the
eyes down and left. The receipt pose stays level with one raised brow.

The [portable grids](poses.json) retain the five IDs, palette, monochrome
mapping and receipt positions. The upright reduction is the
editable `compact` array. [The product SVG](exports/small-mark.svg) comes
straight from those rows. Its bytes stay fixed as the larger poses change.

The maintainer's BRAND.1 packet identifies the three PNG masters as original
project work. They and the earlier [small mark](source/small-mark.svg) are
preserved byte for byte. The [old layout](source/pose-layout.json) records
the original crops and masks. The sheets and masks remain historical
references. The current build draws every pose from the shared construction.

The three studies use distinct references.

- [Registration](proofs/registration.png) overlays the five fitted exports
  at [d4a5f5a](https://github.com/mess-hq/ShallowThought/tree/d4a5f5a83bcc1266cc772e570f5e70c1f326db46/assets/brand)
  with the new drawings at equal scale. The [reference tool](tools/reference.cjs)
  reproduces the old PNGs from the historical inputs and checks their hashes.
- [Shoulders](proofs/shoulders.png) ends at the level option B portraits
  at [a5c7626](https://github.com/mess-hq/ShallowThought/tree/a5c762649f3bb0e112e4457aa569d9c4886d294a/assets/brand).
  The [historical test](tools/shoulders.cjs) restores the former caps and
  paint order, verifies the original RGBA hashes and checks both 5 × 5
  windows in every pose. Exactly 10,880 decoded pixels change across the
  ten windows. All other pixels match.
- [Heads](proofs/heads.png) starts at that same option B revision. The
  [comparison](tools/heads.cjs) restores its [four head layers](tools/level.json)
  for the reference, then checks the new portraits against the approved
  targets. The [frozen hashes](tools/baselines.json) cover every other
  layer in paint order before occlusion, both RGBA images and the matching
  Unicode frame. Rebuilding the manifest never rewrites these references.

Shallow Thought owns the employee. The MESS website owns the
[pinned sunburst](https://github.com/mess-hq/mess-hq.github.io/blob/df621b12066ff1f92f6fce963474b1226aff2315/assets/MESS-sunburst.svg).
The local SVG matches that revision and the BRAND.1a source byte for byte.
The earlier BRAND.1 packet included one extra trailing newline.
See the existing [project license](../../LICENSE)
and [website license](https://github.com/mess-hq/mess-hq.github.io/blob/df621b12066ff1f92f6fce963474b1226aff2315/LICENSE)
(Apache-2.0, including section 6 on trademarks). The packet supplies no
separate art license or individual credits. This guide grants no new rights.

## Website handoff

The [desktop question page](../../desktop/assets/shallow-thought-hero.png)
and [Fig. 01](https://github.com/mess-hq/mess-hq.github.io/issues/3)
share the same 1337 × 1177 scene. The desktop embeds a PNG and the site
serves a WebP with identical alpha. Keep the arch, skyline, railway,
sunset, keyboard, loose cable, supporting hand and printed texture in
frame. Preserve the caption, motto and Case 001. Keep the employee in
one place. Do not add a second portrait or replace the scene with a
product export.

For the historical pixel art comparisons, pin the product commit and verify
`assets/brand/exports/idle.png` against [manifest.tsv](manifest.tsv)
from that revision. These SHA-256 values identify the **product** references.

| Reference | PNG SHA-256 |
| --- | --- |
| [Original at d4a5f5a](https://github.com/mess-hq/ShallowThought/blob/d4a5f5a83bcc1266cc772e570f5e70c1f326db46/assets/brand/exports/idle.png) | `49e67e0128200e0fa09eb78ecc60007f876d47cfbaa4d85d7eb7cd80f6dcec8a` |
| [Hidden mounts at a5c7626](https://github.com/mess-hq/ShallowThought/blob/a5c762649f3bb0e112e4457aa569d9c4886d294a/assets/brand/exports/idle.png) | `d11149376403f17050ba1d202d0b6225541d303eff1c35e2dc3c81f1c0207543` |
| [BRAND.1a, expressive idle](exports/idle.png) | `6c426c38327fb9f278e5d59f36a53d1e83ceab7a351e137f6dda8919a502ede8` |

## Offline reproduction

Run from this directory. Basic checks use Node.js 24.22.3 and
ImageMagick 7.1.1-43 Q16 (`magick`, libpng 1.6.48, zlib 1.3.1).
Export, build and verify also use `rsvg-convert` (librsvg 2.60.0,
Cairo 1.18.4) to preserve the seal’s antialiased edges. On Debian the
command comes from `librsvg2-bin`.
[The manifest](manifest.tsv) records paths, PNG dimensions or SVG view
boxes, bytes and SHA-256. The last column describes export transparency.
Portraits and the mark have binary coverage. The seal has graded alpha.

```sh
node tools/kit.cjs check
node tools/kit.cjs export
```

Full reproduction also uses Chromium 156.0.8078.79 on Debian 13 x86-64,
DejaVu Sans, Serif and Sans Mono 2.37, xterm.js 6.0.0 and playwright-core 1.62.1 for
offline captures at 10 × 19 px per cell and 12 × 24 px in the paired
terminal sheets. These tools are independent of Cargo and the product.
With the packages already provisioned, set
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
The [negative cases](tools/test.cjs) exercise malformed input, flattened
or swapped heads, displaced eyes and dials, moved mounts, shoulder caps,
hidden edits, reversed layers, missing pivots, broken contacts, misaligned
hardware, clipped paper, both retired marks and stale exports.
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
