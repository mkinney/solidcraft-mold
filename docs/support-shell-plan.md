# Issue #29: support shell for a finished silicone mold — plan and result

Status: **implemented (phases 1-3, polish, and review fixes in this PR).** Claimed by @usulrasolas.
Base: `main` at `78a6e0b` merged in (MoldCraft 0.11.0, SolidCraft 0.68.0 minimum; this PR changes no version, per #61).
Related: #2 (silicone mold), #20 (split `silicone_mold.rs`), open drafts #28 and #34.

## Goal

A rigid cradle for a cured silicone mold made by `silicone-mold` (or another silicone copy),
so the silicone can be used on its own once the mother mold comes off: it sits level on the
bench with its pour side up and the pour opening clear, supports the sides and base, does not
bond to or intersect the silicone, and lets the silicone go in and come out without force.

Scope guard: the run only creates shell bodies (`Support shell`, or `Support shell A` and
`Support shell B` when split). The picked silicone, any attached inserts and everything else in
the design keep their geometry, placement and volume, checked before and after. The support shell
itself only calls `inspect.measure` (already listed in `plugin.json`); for it,
`inspect.interference` and `inspect.clearance` are used only by the external checker `tools/support_shell_check.py`, which
runs them directly in SolidCraft CLI rather than inside the plugin sandbox, so
`runtime.commands` does not change. Every run stays inside the 256-call budget and refuses
before editing if it cannot.

## Decisions (agreed in the walkthrough)

| # | Decision | Agreed choice |
|---|---|---|
| D1 | Entry point | Separate `support-shell` entry reading a finished silicone body (option B). |
| D2 | What it fits | Standalone cured silicone **plus optional attached inserts** (`inserts`): backing/plate inserts or loose inserts kept with the silicone are fitted as one assembly and left untouched. Mother mold halves, doors, lid and removed loose inserts stay out. |
| D3 | Pour sides | All six world sides: floor opposite `pour_from`, rim open at the pour side, shell built around the silicone in place. Only `+Z` and `-Z` put the base parallel to XY in world coordinates; the reply reports the base side and notes how to turn the assembly for other sides. Nothing picked is moved or rotated. |
| D4 | Fit choices | All four: `auto` (default), `form` (tight), `silhouette`, `split`. |
| D5 | Auto order and split | `auto` steps **tight then silhouette, escalating to split when the silhouette is too loose**: one-piece form-fit pocket when the silicone drops straight in along the pour side; otherwise one-piece silhouette; if the silhouette's narrowest slice fills less than 90% of its outline, `auto` splits into two form-fit halves along X/Y/Z at the most balanced flat plane that releases with the clearance (or falls back to silhouette when the shell is too short for split pads or no axis has such a plane). `form` refuses a lock before edits; `split` forces two halves along `split_pull` (`auto` searches X, Y and Z, else refuses early). |
| D6 | Open top, ports | The shell never places or cuts pour holes or vents. Open-top silicones have none; the cradle's rim is open at the pour side, so a closed-top silicone's pour side stays exposed. No cutouts are made in the shell. |
| D7 | Defaults and ribs | 3 mm wall, 0.3 mm clearance, 3 mm base, 4 mm foot flange, two opposing 8 mm finger notches on, 20 ring slabs standard (32 high). External reinforcing ribs for heavy molds: `ribs: auto` (from 150 ml or a span of 120 mm up), `on`, `off`. Open windows stay a follow-up. |
| D8 | Printer bed | No bed inputs, checks or bed-driven splitting. The reply reports each piece's bounding box, base side and orientation. |
| D9 | Delivery | One PR, phases as commits: tight one-piece, silhouette, split, polish/docs/tests. |

## Inputs (`support-shell`)

| Field | Default | Range / choices | Meaning |
|---|---|---|---|
| `body` | design's only body | one closed body | The finished silicone body, e.g. `Silicone` from `silicone-mold`. |
| `inserts` | none | up to 8 closed bodies | Rigid pieces that stay attached to the silicone; fitted with it as one assembly, untouched. |
| `pour_from` | `+Z` | `-X`, `+X`, `-Y`, `+Y`, `-Z`, `+Z` | Side the pour opening faces; local up axis. |
| `fit` | `auto` | `auto`, `form`, `silhouette`, `split` | Pocket fit (D4/D5). |
| `outline_density` | `standard` | `standard` (20), `high` (32) | Ring slabs along the pour axis. |
| `clearance` | `0.3` | 0.1 to 1.0 mm | Gap between silicone/inserts and pocket. |
| `shell_wall` | `3` | 2 to 6 mm | Cradle wall thickness. |
| `base_thickness` | `3` | 2 to 6 mm | Floor under the assembly. |
| `foot_margin` | `4` | 0 to 20 mm | Extra all-round width of the flat foot flange. |
| `finger_notches` | `true` | on / off | Two opposing 8 mm round bites in the rim. |
| `ribs` | `auto` | `auto`, `on`, `off` | External vertical stiffening gussets. |
| `split_pull` | `auto` | `auto`, `X`, `Y`, `Z` | With `fit: split`: direction the halves pull apart. |
| `keys` | `true` | on / off | Square + round registration keys across the split seam. |
| `key_diameter`, `key_clearance` | `5`, `0.2` | mm | Key size and socket clearance. |
| `bolt_ears` | `true` | on / off | External pads across the seam with bolt holes. |
| `bolt_diameter` | `4.5` | 2 to 10 mm | Bolt hole clearance diameter. |

## How it is built

**Solid shape from the mesh (holes filled).** The silicone and any attached inserts are merged as
one triangle mesh. A column grid through it records where material runs along the pour axis,
marking every cell a mesh edge passes through (the same edge-marking as the silicone layer's
outline grid) so a fin thinner than a grid cell is still present; each horizontal slice fills its
interior holes, so a hollow silicone is read as its solid outer shape (never as an undercut or a
loose slice). From that grid:

- **Tight rim**: the highest level at which a one-piece form-fit pocket still accepts the
  assembly straight from the pour side (every lower slice fits inside every slice above it). The
  rim can stop below the pour side when the shape rounds or narrows inward above (a rounded
  block stops about 4 mm below its top); the top stays open there. The level found on the height
  slices is checked on the rings themselves: if one would close over a step in the silicone, the
  rim comes down to below that ring. `form` refuses when the rim
  would be less than 25% of the height.
- **Silhouette looseness**: `min filled slice area / silhouette area`; below 90% is "too loose"
  and `auto` escalates to split. A pawn is 13.5%, a smoothed sweep corner 84%, a raw sweep corner
  outline 9.9%; a block prism is 100% and stays a one-piece silhouette.
- **Silhouette stable seat**: the bottom contact footprint is the set of columns with material
  within 0.5 mm of the base. A silhouette cradle is marked stable when that footprint is at least
  15% of the silhouette and the assembly's centre of mass lies over it; otherwise the reply sets
  `stable_seat: false` and notes that a rounded or narrow bottom can rock or sit tilted in
  straight walls. A flat block, pawn, cup and thin-fin body pass; the rounded ball and lying tube
  fixtures are flagged.
- **Split release**: checked on the pocket that gets built (each ring slab's hole on the pocket
  grid, filled and drawn in by one cell), not on a model with a tolerance of its own. Sliding
  along the height, the upper half's ring passes all the silicone above that ring's bottom and
  the lower half's all below its top, so the outline of that silicone must fit the ring's hole.
  Sliding across, a ring only passes silicone at its own height: in each grid row, every cell
  from the silicone to the plane must be open, which leaves one interval of planes per row, and
  the plane must lie in all of them. The most balanced plane that passes in 8-92% of the axis is
  used, also where the room for it is narrower than a search step; a horizontal plane also has to
  leave room for the key and bolt pads, and a vertical one needs the height for them (two rows, or
  one with only keys or only bolt ears), so `auto` moves on to an axis that has the room. A refusal
  says for each axis whether the silicone locks, only planes near an end would do, or the pads
  have no room. The
  growth reaches at least two cells past the silicone, so rounding of one cell never counts as a
  lock. A silicone with no valid plane is refused, or falls back to silhouette in `auto`.

**Building.** The shell is built from stacked ring slabs (the outline builder): per height band,
a sketch with the outer loop grown by `clearance + wall` and the inner pocket loop grown by
`clearance`, extruded and joined onto the flat floor/foot slab, then history removed. The pocket
uses its own fine grid tied to the clearance (half the clearance or 0.25 mm, whichever is
more, and down to 0.22 mm on a body under 25 mm across; capped
at 360,000 cells and coarsened only for very large bodies); the outer wall uses the silicone
layer's outline grid. Both use edge-marked cells and the small stepped-layer padding, so thin
fins are kept and stepping/tracing can never make the pocket smaller than the silicone. Each ring
also reaches half a wall past the holes above and below it, so rings still join where the
silicone's side lies nearly flat (near a ball's poles). The floor
gap is exactly `clearance`; on the walls the gap is at least `clearance` and typically close to
it: cutting the floor away and measuring with `inspect.clearance` gave 0.43-0.73 mm side walls on
all 15 original fixtures at 0.3 mm requested. The reply reports `pocket_grid_mm` and
`pocket_gap_max_mm` (a conservative bound, `clearance + 2.95 * cell`), and adds a note above
`clearance + 0.75 mm` so a coarse pocket on a large body is never presented as a tight 0.3 mm
fit. Silhouette uses the same edge-marked prism shadow outline grown three ways as straight-walled
prisms (foot plate, wall ring, pocket).

**One solid per piece, no loose plug.** The ring-slab builder never cuts a block with SolidCraft's
offset of a hollow silicone (the prototype in mkinney's review left the cavity core inside the
pocket as a second body/shell), and the silhouette pocket is one extruded ring on one floor.
After the run, `inspect.measure` reports `kernel.shells` for every piece: the plugin refuses a
piece that does not have exactly one closed shell and puts `shells: 1` in each reply piece;
`tools/support_shell_check.py` checks the same on the saved designs. Split pads and keys are
measured from the assembly's real extent at the pad (the mesh clipped to its window: its own
height and the rings there in a split across, the whole height in a split along it) rather than
the whole-body bounding box: on a tapering pawn or raw sweep the top
key pads used to sit free in the air (3 shells per half), and now overlap the wall at that height
(1 shell per half). Ribs are outside gusset boxes joined to the outer wall and foot; notches are
two cylinders through opposite rim walls; split adds external key/bolt pads across the chosen
plane before `solid.split_body` (the plane comes from the release check, so it can sit
off-centre), then `features::keys` (square + round key with clearance) and bolt clearance holes
through both halves, named `Support shell A` / `B` with their pull directions. The reply gives
`split_plane` (origin and normal) with the pull axis.

**Finding from prototyping: no exact-offset generator.** Cutting an outer block with SolidCraft's
offset of the hollow silicone body leaves the cavity core inside the pocket (or a connecting
bridge through the pour hole), and offsetting a smooth lofted outer envelope was refused as
non-manifold after a long attempt. The single stacked-ring builder works on every body,
including silicones made by both the offset and stacked-outline layers of `silicone-mold`, so
`shell_method` is not an input; `outline_density` selects 20 or 32 rings.

**Ribs.** `auto` adds them for assemblies of 150 ml or more, or with a span of 120 mm or more; `on`/`off`
override. Gussets are 2.5 mm thick, run from near the foot to the rim, stay outside the pocket
and clear of the pad seams. Each rib is placed on the real wall at its own tangential position
and height, measured from the mesh with `material_extent` (the same real-shape anchoring as the
split pads), so round trays and tapered bodies get ribs joined to the wall all the way up rather
than floating on the bounding box; on a 200 x 120 x 50 box and a 100 mm round tray the shell
stays one shell after the floor is cut away.

**Removal and reply.** Finger notches default on. Reply: `summary`, `body`, `inserts`, `fit`,
`shell_method: "outline"`, `pour_from`, `base_side`, dimensions, `stable_seat` (true/false for a
silhouette, null otherwise), `pocket_grid_mm`, `pocket_gap_max_mm`, `ribs` mode/count,
`finger_notches`, `split_pull`, `split_plane` (origin and normal when split), `pieces` (name,
volume, `shells`, bbox, pull when split), `filament` (ml and grams at PLA 1.24 g/cm3, solid,
noting infill uses less), notes and `host_calls`. The run selects and fits what it made with
`host::reveal`. No printer-bed check (D8).

## Checks and validation

Unit tests (44 in `support_shell::tests` plus a manifest
description regression test): drop-in box, wide-base lock, filled hollow cavity, ring slabs, ribs
auto thresholds, box split at the centre, off-centre split pads / plane-at-the-end refusal, thin
fin kept in pocket and silhouette, narrow foot has no stable silhouette seat, split pads anchor
to the shape at their height, large bodies keep a finer pocket grid within the gap-note limit,
the extent in a window against walls worked out by hand (a hexagon, a flat step), round-bottomed
pots split at every size, a waist and lips that lock, rings that join round a ball, a hole
for each of two prongs or an arch's legs, and none for a post in a tray or a rod in a tube, the
split check's open cells inside the hole that is cut at any angle, a split off-centre, one in a
gap narrower than the search step, one the pads have no room for or leave to another axis, what
a refusal names, a one-piece rim that comes down below a step, pads clear of all the silicone the
halves of a split along the height pass, pads on the wall of a ring that holds a wider step, loose
pieces refused, a seat on separate feet and one on large feet judged to better than a grid cell,
the clearance beside, above and below a pad, pads that slide off past a step further along the pull, the wall that stands for most of a pad's height,
notches that open the rim of a prism, a taper, a neck on a shoulder, a post near one end, two
prongs and a thin skewed plate, stay in one wall, go through it and not along it,
start outside the lower rings and keep off the pads of the split, pads by the asked density, and the note
on a snug silhouette.

Plugin cases (43 in `tests/support-shell-*.json` on thirty-four cleaned silicone fixtures):

| Case | What it checks |
|---|---|
| `support-shell-block-open` | tight one-piece, 0.3 mm, 3 mm wall, no ribs, 2 notches, volume/host calls |
| `support-shell-block-open-ribs` | `ribs: on`, `foot_margin: 0`, 6 ribs, volume |
| `support-shell-block-open-silhouette` | explicit silhouette, trim prism, volume |
| `support-shell-block-open-pour-x` | `pour_from: +X`, base side `-X`, orientation note, volume |
| `support-shell-block-insert` | silicone + attached `Support insert 1` fitted together, both untouched |
| `support-shell-block-closed-silhouette` | closed-top silicone, open top, volume |
| `support-shell-block-closed-split-z` | horizontal split along Z, two halves with keys/bolts, pulls/pads/holes, `split_plane` |
| `support-shell-pawn-auto` | auto escalates to split along X (silhouette only 13% full), halves and pulls |
| `support-shell-pawn-silhouette` | explicit silhouette one-piece on a locking shape |
| `support-shell-pawn-form-refused` | `form` refuses the lock before editing with the fix |
| `support-shell-pawn-split-z-refused` | `split_pull: Z` is refused: the head can't pass the waist, whatever the plane |
| `support-shell-sweep-loft` | smoothed/lofted sweep-corner silicone splits along Z at 50% (regression: old check refused it) |
| `support-shell-raw-sweep` | auto escalates on the stacked-outline raw sweep corner body to split along Z at 19.3% near the base (clean release; the old +Y plane was refused after the rub fix) |
| `support-shell-tilted-split-refused` | a tilted box with no flat X/Y/Z plane within clearance is refused early |
| `support-shell-cup-silhouette` | cup/hollow part; `stable_seat: true` |
| `support-shell-tube-silhouette` | tube with doors fixture (standalone silicone); rounded side gives `stable_seat: false` and the rock/tilt note |
| `support-shell-block-outline` | silicone made by the stacked-outline layer (258 faces) |
| `support-shell-thin-fin` | 0.2 mm fin thinner than a grid cell is kept by the pocket (form) without interference |
| `support-shell-ball-silhouette` | rounded ball silicone has no stable silhouette seat: `stable_seat: false` and the note |
| `support-shell-tray-100` | 100 mm round open tray, default automatic ribs: 12 ribs on the real wall, one shell |
| `support-shell-box-200-split` | 200 x 120 x 50 box, `fit: split`: 20 ribs, split along X, within the fuel limit |
| `support-shell-hexagon` | hexagon block, 140 mm across corners, default ribs: all on the wall, one shell |
| `support-shell-prongs-split` | two prongs 5 mm apart share a wall and have a hole each |
| `support-shell-post` | a post in a tray's hollow adds no wall of its own |
| `support-shell-tee-split` | a T in plan split across, off-centre where the stem meets the crossbar |
| `support-shell-tee-split-pour-x` | the same T poured from +X: a split with the pour side turned |
| `support-shell-foot-split-z` | a 1 mm foot under a drum: the only planes along Z are 0.1 mm apart |
| `support-shell-tower` | a thin tower on a base: the rim stops where the base still lifts out |
| `support-shell-arch` | two legs and a bridge: every slab below the bridge is two rings |
| `support-shell-pin-auto` | a low disc under a pin: `auto` takes Z, the only axis with room for the pads |
| `support-shell-pins-auto` | four thin pins on a wide base: the pads of the Z split stay outside the base |
| `support-shell-table-split-z` | a plate on two pins: the pads stay outside the plate the upper half passes |
| `support-shell-mast-split-z` | a tall tower on a wide base: no pad stands loose in the pocket |
| `support-shell-ridge-split-x` | a step just under the rim: the key pads reach the wall of the ring that holds it |
| `support-shell-ridge-split-x-high` | the same at high density: the step is just under the top ring, whose pocket still makes room for it |
| `support-shell-step-beside` | a step 0.05 mm beside the key pads of a Z split: they keep the clearance |
| `support-shell-step-below` | a step 0.05 mm under the key pads of an X split: they keep the clearance |
| `support-shell-posts` | two posts with a gap in the middle of the rim: both notches are cut at a post |
| `support-shell-mushroom` | a Z split with its key pads up at the rim: the notches are cut beside them |
| `support-shell-dip-split-x` | a step with a dip where the key pads are: they slide off past the higher step beyond it |
| `support-shell-ell` | an L with a side wall in the middle of the rim: the notches go through a wall, not along it |
| `support-shell-feet-silhouette` | three corner feet, the weight over the fourth corner: `stable_seat: false` |
| `support-shell-prism` | a right-angled prism: both notches go through the wall, also on the sloping side |

`tools/support_shell_check.py` runs the suite into saved designs and checks geometry beyond
the JSON expectations: inputs keep volume and bbox, shell pieces closed and each exactly one
shell (`kernel.shells == 1`), full `inspect.interference {}` clean (only the fixture's
pre-existing silicone/insert peg overlap is allowed), `inspect.clearance` pairs with each shell
piece have no overlap and at least the asked gap, floor on the expected base plane, split halves do
not overlap, points above the closed top are outside the shell, and ribbed cases stay one shell
per piece after the floor is cut away; the halves of every split case also slide off past the
silicone without touching it, and the silicone of a one-piece shell lifts out. No other body may be left in the design. 40 cases are checked.
A separate run cut the floor off the saved designs and measured the remaining wall-to-silicone
gap with `inspect.clearance`: 0.43-0.73 mm on all 15 original checked cases at 0.3 mm requested
(the reply's conservative `pocket_gap_max_mm` bound is 1.038 mm for their 0.25 mm grid).

### Retest after the split rewrite

A separate matrix ran `support-shell` with both `fit: auto` and `fit: split` against 24 silicone
bodies across the layer methods of `silicone-mold` and the hand-built body in `Dust+Corner.sc`:

- **prism**: block, cone, cup (two fixtures), ring block, raw sweep corner
- **exact offset**: block, cup, tube, pawn
- **stepped outline**: block, block outline (258 faces), cone, wedge, sweep corner, raw sweep corner, lid
- **smoothed / loft**: block, cone, wedge, sweep corner, two legs, raw sweep corner
- **hand-built from `Dust+Corner.sc`**: `Silicone` (1101 faces), `Body6 (1)` (thin 3.8 ml body)

(These runs predate the third review pass, whose split check can pick a plane nearer the middle:
the raw sweep corner now splits at 19.3%, not 15.1%.)

Results after the review fixes (edge-marked release and pocket grids): every `fit: split` request
succeeded except `Body6 (1)`, which has no flat X/Y/Z plane within the 0.3 mm clearance (it
refuses early and auto stays on the one-piece silhouette with `stable_seat: false`). Every shell
piece produced by the 47 successful runs had exactly one closed shell (the single-shell check in
the plugin and checker). The previously refused smoothed and tapered bodies now split:

| body | method | split plane from the reply |
|---|---|---|
| sweep corner (loft/smoothed) | smoothed | Z at 50% |
| sweep corner (steps) | stepped | Z at 50% |
| wedge (smooth) | smoothed | X at 70.2% (auto escalates to split) |
| wedge (steps) | stepped | X at 70.3% (auto escalates to split) |
| raw sweep corner outline/smooth | stepped/smoothed | Z at 15.1% near the base (auto escalates to split) |
| raw sweep corner prism | prism | Z at 49.5% (auto form tight) |
| `Dust+Corner.sc` `Silicone` | hand-built | Z at 15.1% near the base (auto escalates to split) |
| cone smooth | smoothed | Z at 27.6% (auto escalates to split) |
| two-legs fallback | smoothed | Y at 49.9% (auto escalates to split) |
| pawn | offset | X at 50.1% (auto escalates) |
| tube | offset | Y at 50.5% (auto form tight) |

Auto results: tight one-piece for block prism/offset/outline, raw prism, cone prism/steps, cup,
ringblock and lid; one-piece silhouette for block smooth (90.4% fill), block steps (90.6% fill)
and `Body6 (1)` (14.2%, `stable_seat: false`); split for pawn X, cone smooth Z, sweep steps/loft
Z, wedge steps/smooth X, raw outline/smooth Z, two-legs Y, and Dust `Silicone` Z. All 47 valid
runs produced exactly one closed shell per piece; `Body6 (1)` split refuses (no flat plane).

Commands run before committing (SolidCraft CLI 0.70.0, host minimum 0.68.0):
`cargo test`, `scripts\build.ps1`, `solidcraft-cli plugin check dist/solidcraft-mold`,
`python tools/dialog_check.py plugin.json`, the support-shell cases in the real plugin sandbox,
the full suite through `scripts/test.sh`, and `python tools/support_shell_check.py`.

## Review fixes (mkinney, PR #35)

The technical points on the plan and the thin-fin note were folded into the implementation:

1. **No loose piece inside the cradle.** The shell never uses the offset-cut of a hollow silicone;
   it is built as ring slabs (or silhouette prisms) over a floor, and every final piece is checked
   with `inspect.measure` to have exactly one closed shell (`kernel.shells == 1`), reported as
   `shells` in the reply pieces and checked again by `tools/support_shell_check.py`. This also
   caught and fixed floating split pads on tapering bodies (the pawn and raw sweep split halves
   had 3 shells before; now 1).
2. **Outline gap stays close to the clearance.** The pocket uses a finer grid tied to the
   clearance (half the clearance or 0.25 mm, 0.22 mm on small bodies, 360,000-cell cap; 0.25 mm on the test
   fixtures, 0.34 mm on a 200 mm body) and edge-marked cells keep thin fins. The side gap is
   0.43-0.73 mm on the test fixtures rather than the old multiple millimetres; the reply reports
   `pocket_grid_mm` and a conservative `pocket_gap_max_mm`, and notes when the side gap can exceed
   `clearance + 0.75 mm` (large bodies).
3. **Silhouette stable seat.** The bottom contact footprint is compared with the silhouette and
   the centre of mass; a narrow or rounded base sets `stable_seat: false` and gets a note that
   straight walls do not hold it level and to use Split for a form-fit pocket. The ball and tube
   fixtures exercise it.
4. **Manifest commands.** The support shell itself uses only `inspect.measure`, already in
   `runtime.commands` (as is `inspect.interference`, for the sand core and the flask). For the
   shell, `inspect.interference` and `inspect.clearance` are only used by the external `tools/support_shell_check.py` through direct CLI runs on saved designs, so `plugin.json` needs no extra commands. This is stated in the plan and AGENTS.
5. **Thin fins.** The support shell's fit grid, release grid, ring growth grid and silhouette
   prism all mark every cell a mesh edge passes through (reusing `outline::material_runs`), and a
   new `support-shell-thin-fin` fixture and plugin case verifies a 0.2 mm fin is fitted without
   interference or loss.

### Second review pass (head 97f1aa9)

1. **Ribs follow the real wall.** Automatic ribs are now anchored to the assembly's real extent
   at each rib's own tangential position and height (`material_extent`, the same approach as the
   split pads) instead of the bounding box. A 100 mm round open tray with default automatic ribs
   makes 12 ribs on the wall and one closed shell; the 200 x 120 x 50 box's 20 ribs overlap the
   wall along its height. `tools/support_shell_check.py` now cuts the floor off every ribbed
   case and requires the remaining shell pieces to stay one closed shell each (the old box ribs
   would have fallen into 21 pieces); new plugin fixtures/cases cover `support-shell-tray-100`
   and `support-shell-box-200-split`.
2. **Large bodies stay inside the 20B fuel budget.** Release planes are tried from the middle
   outward and stop at the first success (one plane instead of every plane for centre splits);
   growth grids use boundary stamping when material is a minority and nearest-neighbour-first
   scans otherwise; the fit grid is about 160 cells across (never under 0.22 mm) rather than
   capped at 0.5 mm; and the release grid uses span/240. Locally on CLI 0.70.0 the reported fuel
   is 5.83B for the 100 mm tray (default ribs), 5.00B for the 200 x 120 x 50 box with
   `fit: split`, 7.38B / 8.90B for a 200 mm round tray auto / split (24 ribs), and 10.24B /
   12.16B for a 140 mm across, 91 mm high round-bottomed pot with `ribs: off` auto / split — all
   under the 20B limit with headroom. (The old code exhausted 20B on the 200 mm box split, 200 mm
   round tray split and the 140 mm pot.) The two new cases give regression coverage for the
   round 100 mm default-ribs and 200 mm split paths.
3. **Manifest help text.** Restored casting-mold's `body` help to its original "The parts to
   cast..." text, put the combined tool summary (now naming the support shell) back on the
   top-level `description`, and added a unit test checking both so the two cannot be confused
   again. The support-shell entry stays compact so `plugin.json` remains under the 128 KiB limit
   (130,716 bytes; `plugin check` and `dialog_check.py` clean).
4. **Raw-sweep split rub.** The release grid is finer (span/240) and checks within clearance +
   0.02 mm plus a fifth of the voxel diagonal (including the slice thickness) instead of
   clearance + half the cross-section diagonal. The raw-sweep corner's old +Y plane (which
   rubbed from 1-5 mm of +Y travel) is now rejected, and its clean Z plane at 15.1% near the
   base is chosen instead; both halves slide off without touching the silicone. The Dust+Corner
   `Silicone` still splits along Z at 15.1% (checked clean), so the tighter check did not cost
   that body its split.

### Third review pass (head 7342547)

1. **Ribs and pads on any outline.** `material_extent` clips the mesh to its window instead of
   marking a grid seen along the measured axis. Seen that way a flat top or bottom face is
   edge-on and each of its triangles counted at full width, so a rib went out to a far corner
   (a 140 mm hexagon came out as 9 closed shells). Clipping is exact: the solid's farthest point
   in a window that is open along the measured axis lies on its surface, so flat steps partway
   up are right too. Ribs are also measured only up to the rim, not on silicone above it.
2. **Split release is checked on the pocket itself.** The old check compared each slice with the
   slice at the plane, with a tolerance that fell below one grid cell from about 140 mm. It
   refused round-bottomed pots that split down the middle, and passed the pawn along Z, whose
   head can't get past its waist (77.7 mm3 into the silicone after 6 mm). Now each ring is
   checked against all the silicone it passes; see *Split release* above. The old
   `support-shell-pawn-split-z` case is therefore a refusal. The raw
   sweep's plane moves nearer the middle (15.1% to 19.3%); the other split cases keep theirs.
3. **Rings join on nearly flat sides.** Near a ball's poles the outline grows by more than the
   wall from one slab to the next: at 130 mm two rings missed each other (2 closed shells), at
   100 mm they met by 0.09 mm. Each ring now reaches half a wall past its neighbours' holes.
4. **The checker slides every split case.** `tools/support_shell_check.py` moves each half along
   its pull until it is past the silicone. It also passes `bodies` and `against` to
   `inspect.interference`; the `pairs` and `min_volume` it used before are not parameters of that
   command and were ignored.
5. **Every hole in a wall is cut.** Where two prongs stand close, their walls run into one outline,
   and only its largest hole was cut: the shell ran 6437 mm3 into the other prong. Each outline
   now gets all the holes in it. (Not in the review; found while checking the split.)
6. **What stands in a hollow is left alone.** A traced loop is filled, so a post in a tray, or a
   crumb in a hollow, lies inside one already; its own loop was drawn as well and came out solid,
   and the run ended on an internal error. Only the outermost loops count now. (Not in the review.)

### Fourth review pass (the review on #76, checked against this version)

1. **Planes between the search steps.** Planes were only tried at fixed steps, so room narrower
   than a step could be missed: a 1 mm foot under a drum leaves 1.52 to 1.63 mm along Z and was
   refused. The room itself is worked out now, and its middle is used when no step falls in it.
2. **Refusals that help.** A locked split no longer suggests Tight, which locks too. Where a split
   along the height only lacks room for the key and bolt pads, the message says that.
3. **No pads, no height limit.** With keys and bolt ears both off, a low shell can be split; the
   least height was asked for pads that were not there.

### Fifth review pass (ten reviewers on 0639ce5)

1. **One-piece shells the silicone lifts out of.** The rim comes from height slices, so it could
   lie up to half a slice above a step. Since the rings reach towards their neighbours, the ring
   above the step closed over it: a 12 mm base under a 4 mm tower, 400 mm in all, could not be
   lifted out. The rim is now checked on the rings. `tools/support_shell_check.py` lifts the
   silicone out of every one-piece case, and slides in steps of 15 mm at most.
2. **Shapes on two legs.** A slab with two outlines makes two bodies; only the first was joined,
   and the run ended on a `body.remove_history` error. All of them are joined now.
3. **Room for the pads, per axis.** `auto` took the best balanced axis and fell back to the
   silhouette when the pads had no height there, though another axis had it. The height asked
   for is that of the pads that are on. Refusals say what is in the way on each axis.

New cases: `support-shell-tower`, `support-shell-arch`, `support-shell-pin-auto`.

### After the merge of #77 (issues #78 and #79)

1. **Pads of a split along the height** were placed from the silicone within 4.5 mm of the plane.
   On a tall shape a ring is higher than that and has the hole of a wide base well above the base,
   so the pads could see only thin pins and land inside the pocket: a half ran into the base, or
   the pads stood loose. They are placed from the silicone at every height now, which is what the
   halves slide past.
2. **Pads of a split across** had a milder form of it: a pad above a step can lie in a ring made
   for the wider part under the step, and not reach its wall (the run stopped on an internal
   error). They start at the wall that stands there for most of the pad's height. A ring's hole
   makes room for a step just under or over the ring too, so that counts as well.
3. **Clearance round the pads.** A pad was placed from the silicone within its own width and
   height, so a step just beside, above or below it could be nearer than the clearance. The pads
   look one clearance further now. The pads of a split across also clear all the silicone at their
   height along the pull: a high ring lets a step slide through that a pad beside it would hit.
4. **Loose pieces.** The largest piece on each side was kept and the rest left in the design
   without a word. That is refused now.
5. **`stable_seat`** uses the convex hull of the contact patch, taken from the mesh, not the
   rectangle round it.
6. **Finger notches** are laid out on the wall as it is built, not on the whole body's box: from
   outside every ring in the notch's height into the pocket. They go to the middle of the rim or
   the nearest place that has a pocket and no pad of the split, which would fill the notch again,
   and where the notch goes through the wall and not along it (the inside corner of an L, the web
   of a U).
   Only cuts that take something off are counted. On `support-shell-pawn-auto` and
   `support-shell-raw-sweep` neither notch had met the shell.
7. **The silhouette note** says "sits loosely" only under the 90% at which `auto` calls it loose.

## Changes from the pre-implementation draft

- `shell_method` input removed: one ring-slab builder is used for all fits (see finding above).
- Tight pockets stop at the highest drop-in rim, which can be below the pour side; the reply
  notes how far, and the top is always open there.
- `auto` escalates from silhouette to split when the silhouette fill share is below 90% (the
  walkthrough's "if it was too loose then split escalates"; raised from 65% after retesting
  smoothed and stepped test models).
- Split release was rebuilt after the retest: the old trapped-gap column test refused smoothed
  and tapered bodies it should accept (a smoothed sweep corner, a smoothed wedge, a raw sweep
  corner outline/smooth body, the Dust+Corner `Silicone`). It now checks clearance-aware slice
  containment on the solid outer hull, searches planes along each axis (including off-centre
  ones) and reports `split_plane`.
- `outline_density` keeps standard 20 / high 32 ring slabs.
- No version change (pull requests never change versions per #61; main is 0.11.0); the module
  comments and docs note the single-shell, stable-seat, gap, rib-anchoring and fuel optimizations;
  14 fixtures and 21 plugin cases.

## Follow-ups

- `support_shell: true` on `silicone-mold` calling the same code.
- Open windows for filament saving and flexing.
- Printer-bed fit checks and automatic bed-driven splitting (wishlist, not this issue).
- Shells that stay on while mother-mold pieces or removed loose inserts are used.
- More than two pieces or side doors for an assembly locking along all three axes.
- A layout option that moves/rotates finished shell pieces for printing.
