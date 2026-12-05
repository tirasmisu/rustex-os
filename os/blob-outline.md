# Blob outline

What the liquid backdrop is supposed to be, from the later messages. Later words win.

- Six or seven discs, similar size, shares like 24/26/28/22, already filling the screen.
- Thin jello. Smooth, a bit see-through, one distinct outline each. They slide, squish, and grow or shrink to slip past each other and the wall.
- The wall behaves like another disc. A blob on the wall keeps its share of space.
- The outline is a few points joined by curves, not a circle. A center can push in and out.
- More points where discs touch, and more when several are touching. Fewer points on a free edge. A run on the wall keeps only its ends, because the bezel is that edge.
- Lines are feathered, not sharp corners.
- A corner is part of the outline only while the line is still on it. Once the line moves away, the corner lets go.
- Color fills the disc. Do not clip the color to an inner line. That left holes.
- Where two sections leave a gap, extend each section the way it was bending and place one eased crossing a little short of the real hit. The color fills across that join. That crossing is the outline. It is not a second line beside the first.
- The drawn line sits on the softened edge. Each free point is pulled toward its neighbors before it is drawn, which is the surface rounding off. It is not stepped ahead of the color.
- A pixel left black, including the top-left corner, is filled from a neighboring pixel.

## This build

- Seven discs, one sphere each, radius about 144. The falloff is linear in d², so the slope stays steep at the rim and a seam stays narrow.
- The bezel is a competitor, never the owner. A baked ramp, peak 190 over 20px, joins the runner-up, so a disc grows a rim against the frame and peels away on a curve. It does not square off a wide band of the screen.
- `net` is the strongest disc minus a smooth runner-up, minus a seam of 2. The third disc, or the bezel, only rounds a corner when it is within 42 of the runner-up.
- Each disc squashes about ±10% out of phase, so a seam between equal discs bends. The sample point is the pixel. Nothing is added to it.
- Color comes from a 128-step ramp indexed by `net`. The first 5 steps are a short feather, the next 6 are a quiet wet rim, and the body goes deeper toward the middle. There is no highlight painted inside the disc. The rim tint and the backdrop follow the liquid color: Aurora, Molten, Tokyo, Jade, or Mercury. Aurora is the one that comes up. System, second row, left and right, previews it. OK keeps it. Back puts the previous one back. The glass and the frost bar stay white.
- The coarse grid counts how many cells each disc owns. A disc under its share of the screen swells, up to +44px, and one that hogs the screen eases back. The drawn radius stays between 112 and 192, so a pinched disc cannot collapse into a sliver.
- Centers steer slowly and roll sideways when they come inside 106px. Inside 76px the push gets firm, so one disc cannot sit on top of another.
- Thickness, the 4×4 tiles, the glass pills, and the flat frost bar are unchanged. Discs stay on `UNDER`.

## Still open

A frame shows the backdrop in the seams, in the rounded corners where three discs meet, and in a thin peel along the bezel. On the frame that was checked, that was about 3% of the screen, and the outer row was mostly filled. That is the peel, not a missing triangle.

Do not put the ray ring, the box blur, the mean prepass, or the outside shadow back.
