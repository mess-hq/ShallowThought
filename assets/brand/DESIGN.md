# Drawing Shallow Thought

Register the drive first. Turn the monitor toward the object he’s holding,
then check where the glove meets the case. The [desktop portraits](../../desktop/assets/portraits/)
use smooth outlines. The [editable pixel drawing](source/character.cjs)
produces the native terminal portraits. The [Unicode reductions](poses.json)
follow the gesture by hand.

![Five expressions on paper and charcoal with the drives aligned. The bottom row shows the 64 px minimum.](proofs/illustrations.png)

| Where it appears | Artwork | Space to reserve |
| --- | --- | --- |
| Desktop | One [smooth portrait](../../desktop/README.md#desktop-portraits) alongside the text | Keep the full square at 148 pt in Settings or 146 pt in the reader. |
| Pixel illustration | One [transparent PNG](exports/) with a text label | Keep the whole square. Use integer multiples of 64 px, from 64 to 512 px. |
| Color terminal with native graphics | The same PNG and a separate [192 px seal](exports/MESS-sunburst.png) | Center the square in 22 columns × 8 lines. Leave a gutter before the copy. |
| Unicode terminal | The matching named frame in [poses.json](poses.json) | 22 columns × 8 lines in color or single ink |
| Narrow pane or unavailable record | Upright, armless [compact mark](exports/small-mark.svg) | 15 columns × 6 lines. Use the grid in a terminal. |
| Plain output, uncertain block widths or less space | **Shallow Thought** and **MESS** | Give the question, evidence, warnings and action all the room they need. |

## Draw the machine once

Count from (0, 0) at the top left of a **64 × 64** square. X grows to the
right, Y down. Left and right follow the viewer. The centers of the neutral
case, neck and drive fall halfway between columns 31 and 32. Keep three units
clear along **every** edge. A unit becomes an 8 × 8 block at export size,
so even the stamp and receipt leave 24 transparent pixels.

![Construction grid with center line, margin, hidden mounts, three stepped corner details and ten sRGB swatches](proofs/construction.png)

| Neutral view | Start | Size | Inset from each side, row by row |
| --- | --- | --- | --- |
| Case including the right panel | (8, 9) | 48 × 29 | 5, 3, 2, 1, 1 |
| Glass | (12, 13) | 34 × 21 | 3, 1, 1 |
| Drive | (16, 41) | 32 × 14 | 2, 1 |

For example, the top row of the drive spans x 18–45. The next spans
17–46, then the sides run straight at 16 and 47. Reverse the steps at
the bottom. Mirror every cut in all four corners of each part **before**
tilting the head. Use a one-unit outline. The upper-left highlight stays
on the front bezel. When the left panel shows, the bright bevel reaches
the last pixel below the upper-right cut.

- In the neutral study, set both amber lids at **y 24**, starting at x 18
  and 32. Each is 8 × 2 over four centered pixels. Set the dial center at
  (48, 31) and the vents at x 53–54 on rows 20, 23 and 26.
- Keep the neck in columns 27–36. Set the 11 × 2 feed slot at (20, 47).
  The four 2 × 7 stripes start at x 34, 37, 40 and 43 on row 45.
  Leave the ends of the vents, eyes, slot and stripes square.
- Align the **last drive row at 54** in every frame. Fit a new tool into
  the free space around the machine. Trimming the silhouette and scaling
  it to fit makes the desk jump whenever a prop appears.

## Turn the head

![Level portraits at a5c7626 above the five expressions. Gold differences follow the case, glass, eyes and dial.](proofs/heads.png)

Choose a row in `attitude`. The side depth counts the columns of casing
visible beyond the front bezel. The vents follow that side. A negative
slope lowers the left edge. The two integer shifts in `monitor` move the
case and glass in whole steps. Snap each lid and the dial as a unit so
the small shapes stay crisp. Keep the dial on the lower right of the front.

| Pose | Case x / width | Exposed depth | Slope | Dial center | Direction |
| --- | --- | --- | --- | --- | --- |
| Idle | 8 / 48 | 5 right | −0.11 | (49, 29) | Settle into the left glove. The left lid sits one row lower. |
| Investigating | 7 / 48 | 5 left | 0 | (50, 30) | Center the enlarged eye in the lens at (21, 25). Lift the other brow. |
| Reviewing | 4 / 46 | 6 left | −0.07 | (45, 29) | Turn toward the slip. Open the nearer eye to 5 × 3 under the brow. |
| Concluded | 9 / 48 | 7 right | +0.095 | (46, 32) | Dip into the right palm. Look down and left at the stamp. |
| Inconclusive | 8 / 48 | 5 right | 0 | (48, 31) | Hold level between both palms. Lift one brow above the receipt. |

Read the case position before tilt and the dial center after tilt.
The neck, drive, arms, hands and props keep their original layers. In
particular, the magnifier carries its own enlarged eye. Adjust the gaze
behind the lens without moving the lens or the hand.

## Draw the arms behind the drive

**Both shoulders ride on the back panel of the cream drive.** Each brass
pivot slides independently in a short vertical track inset from its end
of the panel. The upper arm turns on this pivot. A second pivot at the
elbow joins it to the forearm. The glove fits over the wrist.

![Idle in three-quarter view beside a rear study with the monitor removed and both arms raised. The shoulder pivots sit at different heights in two vertical tracks.](references/rear-mounts.png)

The two drawings show different gestures. The rear study exposes the
mechanism. The idle portrait shows how much of it the viewer should see.

- **Front and three-quarter views.** Follow each upper arm inward from
  its elbow. The rod should disappear behind the drive. Trace the edge
  of the drive through that crossing in one unbroken stroke. Keep both
  shoulder discs hidden and both elbows clear of the housing.
- **Side detail.** Preserve the top plane and vented side in perspective.
  Let the rear corner overlap the rod. A short shadow on the rod can
  suggest depth. Keep the side panel free of sockets and the top free of
  shoulder caps.
- **Rear view.** Show the two recessed tracks and round pivots. Place
  each pivot where the gesture needs it. Keep both rods clear of the
  housing as they swing outward.

Use this construction for all five poses, including desktop portraits
and the website illustration. The scene can change while the mechanical
connections stay the same. In a new pose, check that both elbows clear
the case and each forearm reaches its glove before adding a prop.

### Pixel portraits

Keep **option B** for the existing 64 × 64 artwork. The fixed points
**(16, 46)** and **(47, 46)** mark where the arms meet the silhouette
in this projection. The actual tracks sit farther inboard on the back.
Draw each upper arm and forearm, then add one brass pivot at the elbow.
Leave the shoulder ends plain. Paint the drive over both roots so the
ink edges run uninterrupted down the sides, with no gap at either arm.

![Joint map with five pairs of wrists, hidden shoulder origins and elbows. A close-up shows the review arms before and after the drive covers the roots.](proofs/contacts.png)

Choose the grip first. Seat the wrist in the glove, bend the elbow to meet
it and put the fingers in front of the handle or paper. The numbers below
are **elbow → wrist**. Reusing a grip reuses the entire arm.

| Grip | Elbow → wrist | Contact to keep |
| --- | --- | --- |
| `cradleL` | (7, 50) → (11, 42) | Cup the lower left corner. Wrap the fingertips up its side. |
| `cradleR` | (56, 50) → (52, 42) | Mirror the palm under the dial. Leave the dial clear. |
| `rest` | (55, 44) → (54, 52) | Let the fingers hang beside the drive, down to row 58. |
| `lens` | (6, 48) → (13, 42) | Grip the shaft. Leave its tip below the glove and one enlarged eye inside the ring. |
| `slip` | (56, 47) → (54, 39) | Pinch the slip below the question mark. Keep the dot visible. |
| `press` | (9, 40) → (8, 46) | Close the fist around the stem. Seat the stamp on paper. Leave the impression empty. |

### Check the five poses

Use the grips below to check hand placement from the viewer’s side.
Keep each elbow visible and each shoulder hidden, even when the hand
or its prop crosses the front of the machine.

| Pose and export | Left / right grip | Use | Standalone alt text |
| --- | --- | --- | --- |
| [Idle](exports/idle.png) | `cradleL` / `rest` | Ready for a question | A sleepy orange computer leans into the glove on the left. |
| [Investigating](exports/investigating.png) | `lens` / `rest` | Confirmed live work | Shallow Thought peers through a magnifier with one brow raised. |
| [Reviewing](exports/reviewing.png) | `cradleL` / `slip` | Inspecting a plan or evidence | Shallow Thought turns to inspect a question slip. |
| [Concluded](exports/concluded.png) | `press` / `cradleR` | A determinate decision, including rejection | Shallow Thought looks down as he stamps the paper. |
| [Inconclusive](exports/inconclusive.png) | `cradleL` / `cradleR` | Research genuinely leaves the question open | Shallow Thought raises a brow and prints “IT DEPENDS”. |

Feed the receipt through the slot on row 48. Widen it to x 15–35 by row
53. Keep the torn edge on row 60 and both palms on the case. Only the
outlined letters use half units. At 64 px judge the silhouette and supply
the words alongside it. Use empty alt text for a decorative repeat.

![Former caps above the approved hidden mounts. Gold marks the changed squares at the two shoulder positions in each pose.](proofs/shoulders.png)

The [registration overlay](proofs/registration.png) compares the original
fitted exports with today’s fixed canvas. The shoulder study above starts
later, with the already aligned portraits. It ends at `a5c7626`, the top
row of the [head study](proofs/heads.png). Between A and B only x 14–18
and 45–49 on rows 44–48 can change. The two studies share that reference
so a tilt can never count as a shoulder change.

## Color and hierarchy

Take sRGB values from `palette` in [poses.json](poses.json). For the four
stripes read **rust, orange, ochre, teal** from left to right. The smaller
drive uses the deeper rust `r` for the first stripe to keep it distinct at
one pixel. Preserve the difference between the amber eyes and brass.

| Key | Named sRGB | Role |
| --- | --- | --- |
| `o` · `f` | Shell orange `#F96C13` · orange light `#FF8035` | Case, arm faces, second stripe, top bevel |
| `t` · `r` | Burnt orange `#C64916` · deep rust `#8C3517` | Shadow, right panel, neck and joints |
| `d` · `k` | Glass `#151719` · ink `#321B15` | Screen, keyline, slot and type |
| `y` · `a` | Amber `#FFB820` · ochre `#FFB642` | Eyes and dial, then elbow brass and third stripe |
| `m` · `h` | Drive cream `#F6C883` · shade `#DBA966` | Drive face, lower rim and glove shadows |
| `i` · `p` | Glove `#FFE6AA` · paper `#FFF0C8` | Hands, highlights, slip and receipt |
| `v` · `g` | Rust `#B43814` · teal `#3E7972` | First and last stripes, stamp and lens rim |
| `z` · `l` | Lens `#244647` · glint `#95D4C5` | Magnified field and reflected light |
| `b` | Brown `#472211` | Dial surround at terminal scale |

Lead with the question or decision. Follow it with the evidence, limits
and available action. Use one portrait in a fixed area so the
input and reading order stay still. Put the Ministry’s [24-ray seal](source/MESS-sunburst.svg)
in the page furniture, away from the bezel. Write **MESS** if it cannot fit.

The [website scene](README.md#website-handoff) also appears in the desktop
composer. The website title pairs Fraunces 800 with 650 italic and the copy uses
DM Sans. Use the host monospace in a terminal. Keep the name readable
with all artwork hidden. Never put a check mark on the stamp or use a
color, prop or joke to grant permission, certify evidence or explain an error.

## Fit the terminal

![Five native PNG mockups beside their Unicode counterparts in xterm.js. Each pair has the same title, state and prompt.](proofs/terminal-dark.png)

Compare the [paper version](proofs/terminal-light.png) at the same size.
Both sheets use a synthetic investigation and **12 × 24 px** cells. The
PNG occupies **16 × 8 cells** inside the **22 × 8** slot, with three columns
clear on each side. The seal has its own **4 × 2** space beside MESS.
At other cell proportions, fit the entire square without stretching or
cropping it. Keep the title, state, action and prompt in place.

The PNG columns are design mockups. The Unicode columns come from
xterm.js. Use blocks when native support is uncertain, and words alone
when the available space, contrast or glyph widths cannot carry the art.

![Idle has staggered lids at full size. The compact mark keeps a level case and matching lids on row 3 in all three treatments.](proofs/grids.png)

Use zero-based samples before pairing. See the [pairing rules](README.md#terminal-handoff).

- **22 × 16 pixels → 22 × 8 cells.** Idle starts the lids at (7, 6) and
  (12, 5). Reverse their heights for the stamp. During investigation,
  place the left eye inside the lens. Review opens the right eye into a
  2 × 2 square beside the slip. Keep the receipt pose level with one brow
  lifted. The drive spans x 5–16, y 11–14. Keep the arm connections at (4, 12)
  and (17, 12), and `roag` stripes at x 12–15. Receipt paper can cover
  x 5–13 on rows 12–15. Keep `IT` at (8, 12) and `DEPENDS` at (6, 14).
- **15 × 12 pixels → 15 × 6 cells.** Drop the arms and props. Center the
  case, stand and drive on x 7. Cut one pixel off every housing corner.
  Keep the 15 × 8 case upright, the glint at (2, 0) and dial at (12, 6).
  Start the eyes at (3, 3) and (8, 3), three amber pixels across with
  one under the middle. The stand spans x 5–9 on row 8. Put the slot at
  x 3–6 on row 10 and the four stripes at x 8–11 on rows 9–10.
  Avoid the earlier tilt, vertical bar eyes and mirrored drive.

Check [paper](proofs/light.png), [dark](proofs/dark.png) and
[single ink](proofs/mono.png) at 100%. Follow the ring around the
magnified eye. Read the question mark and the receipt. When contrast,
glyph width or space fails, drop the illustration first.

![Terminal examples showing a rejection with a stamp, incomplete evidence with a receipt and a missing record with the neutral mark](proofs/examples.png)

![The same three examples without any artwork. Keep the current behavior, collect complete pairs, or select another record.](proofs/text.png)

Cover the pictures. A complete test can reject a change. An incomplete
sample can leave the research question open. A missing file prevents
checking the record. State the reason and available action in words.
Use neutral art or plain text for missing evidence, failed verification,
interruptions and pending approvals.

## Sketch a sixth gesture

1. Work in a study copy of [the drawing](source/character.cjs). Start
   with the nearest `poses` and `attitude` entries. Keep the shared
   construction intact. Reuse the free hand’s existing grip.
2. Place the object on its own layer, mark the contact and measure the
   wrist from the upper left. Choose an elbow in `hands`. Draw the glove
   relative to that wrist in `glove`. Run `arm` to the original mount.
   Let `portrait` paint the drive over the roots and the fingers over the grip.
3. Set the panel depth, tilt, gaze and brow in `attitude`. Check the
   light, dial and supporting palm after projection. If the prop crowds the
   margin, adjust the bend or grip. Check the overlap before painting and
   the silhouette afterward. An overlap alone cannot tell you whether the
   glove looks seated. Draw a separate terminal reduction by hand.
4. Keep the five shipping IDs until a product decision adds a state.
   For approved changes, add contact and visibility checks in
   [regression.cjs](tools/regression.cjs), keep historical comparisons
   tied to their original inputs and run the [offline checks](README.md#offline-reproduction).
   From this directory, `node tools/kit.cjs build` regenerates the kit
   and `node tools/kit.cjs verify` checks two fresh builds.
