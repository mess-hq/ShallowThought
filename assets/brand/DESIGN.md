# Drawing Shallow Thought

Start with the eyes. Shallow Thought has spent 37 years reviewing questions
at the Ministry. Reserve the raised brow for review, as the
[roadmap](../../ROADMAP.md#brand--give-shallow-thought-a-ministry-identity)
specifies. Keep the lids heavy even when the stamp comes down.

![Front construction with the tilt pivot, level drive and fixed shoulder pins above five pairs of hand contacts](proofs/construction.png)

The [editable master](source/character.cjs) draws every illustration.
The [terminal rows](poses.json) translate those gestures to half blocks.
Use the [delivery guide](README.md) for state selection, alt text, attribution
and reproduction commands.

## Draw the machine once

Measure from the top left of a **128 × 128** square. Left and right follow
the viewer. Coordinates describe edges in the upright drawing. Each unit
becomes four pixels in a 512 × 512 export. Leave at least six units clear
on all sides, even under a tilted corner or a torn paper edge.

| Part | Construction | What stays fixed |
| --- | --- | --- |
| CRT | Orange face at (12, 12), 96 × 60, radius 14. Repeat it eight units to the right in rust for depth. | All four corners start from the same curve. Inset two units for a radius of 12 inside the outline. |
| Screen | Recess at (19, 20), 75 × 45, radius 9. Glass at (21, 22), 71 × 41, radius 7. | Leave room on the right for the small dial at (100, 56). |
| Eyes | Amber lids centered at x = 42 and 71. Start at y = 45. Shorten the right lid for review. | Both eyes, glass, dial and highlight rotate together around (60, 42). |
| Drive | Cream box at (31, 80), 66 × 32, radius 6. Keep the slot at (39, 94) and the small lip below it. | The bottom stays at y = 112. The four stripes run rust, orange, amber and teal from left to right. |
| Arms | Pin a brass joint at each upper side of the drive, (32, 87) and (96, 87). | Both pins stay on the drive when the head rolls. Show a hinge at the elbow and run the forearm into the glove. |

Keep the silhouette readable against both cream and charcoal. Use a two-unit
dark contour around the orange case and gloves. The upper-left highlight,
rust return and shaded bottom edge describe depth. Preserve the hard pixel
steps at corners. Round the drawing before rotating it, then sample it once.

| Use | Color |
| --- | --- |
| Contour and glass | `#301a14` and `#1c1a1c` |
| Case, underside and return | `#fa6d16`, `#c54b15` and `#a83b16` |
| Eyes, brass and highlight | `#ffb524`, `#dc7925` and `#ff9d35` |
| Drive, glove and shade | `#f5cd8b`, `#ffedbc` and `#bd884d` |
| Stripe and lens rim | `#327975` |

## Pose from the hands back to the pins

Choose the point of contact first. Place the palm and wrist there, then
position the elbow so both links read. Draw the prop behind the fingers.
A cupped hand follows its corner as the head tilts. The knuckles of a free
hand rest at the same height as the bottom of the drive.

| Pose | Roll clockwise | Viewer’s left | Viewer’s right |
| --- | ---: | --- | --- |
| Idle | −7° | Cradle the low corner. Wrap the fingertips up the side. | Rest beside the drive. |
| Investigating | 0° | Close the fingers across the handle. Keep the enlarged eye inside the lens and the end of the handle visible. | Rest beside the drive. |
| Reviewing | 0° | Touch the chin and point along the bezel. | Pinch the bottom of the slip below the question mark. Leave the dot clear. |
| Concluded | +4° | Wrap the fist around the stamp and press its foot onto the paper. | Brace the low corner below the dial. |
| Inconclusive | −4° | Cup the case. | Cup the other corner. Both hands stay clear of the receipt coming from the drive. |

![Five poses aligned on pale and dark backgrounds](proofs/illustrations.png)

A stamp records a decision, including rejection. Its impression is an empty
rectangle. Keep checks, crosses and celebratory cues out of the stamp.
Use the two-line receipt only for an unresolved question. The official
[MESS seal](source/MESS-sunburst.svg) sits outside the portrait.

## Translate the gesture to a terminal

Work directly in the 22 × 16 pixel rows. Compare at **22 × 8 cells**.
Keep the stepped top corners, neck and drive level across all five frames.
Indicate tilt with the lids and the hand supporting the low side. Keep both
pins at (4, 11) and (17, 11), with the stripes in columns 12–15 of that row.
Use the negative space inside the lens, between the fingers and beside the
paper to keep the silhouettes distinct in monochrome.

The [15 × 6 mark](source/small-mark.svg) has no arms or props. Use it for
neutral situations. Keep a plain-text version of every message usable when
space, contrast or glyph widths make the art impractical.

## Change and check a pose

1. Edit the shared case or drive in `head` or `chassis`. For a gesture,
   edit the roll, elbows and grips in `poses`. Use `contacts` and `glove`
   to place the fingers and wrist. Adjust the corresponding terminal rows
   by hand. Never trace over an exported PNG.
2. Run [the offline build and verification](README.md#offline-reproduction).
   The manifest records exact bytes. [Construction checks](tools/regression.cjs)
   independently compare the upright corner pixels, shoulder locations,
   overlaps between parts before occlusion, and visible arms and grips after drawing.
   A deliberate change to a landmark needs a corresponding test and proof.
3. Compare the five exports at equal scale. Watch the drive baseline, pin
   centers and stripe order. Look for a detached wrist, a paper edge through
   a thumb, an obscured dial or dot, and a gap under the stamp. Overlap tests
   alone cannot tell whether a gesture looks natural.
4. Open [light](proofs/light.png), [dark](proofs/dark.png) and
   [monochrome](proofs/mono.png) at 100%. Read the receipt, find the ring
   around the magnified eye and check the compact mark. Cover the art in the
   [examples](proofs/examples.png) and read each decision in words.
