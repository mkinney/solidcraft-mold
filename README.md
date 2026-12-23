# MoldCraft

A SolidCraft plugin that makes molds around a part. Pick the part and one of the tools on the
**Mold** ribbon tab:

- **Casting mold**: a two-part mold to 3D print and pour resin, plaster or wax into.
- **Injection mold**: an injection mold's core and cavity inserts, with a parting surface that
  follows the part's outline (the SolidWorks Mold Tools kind), several cavities, side actions,
  sprue, runners, gates, ejector pins, cooling, a press frame, and the shot and clamp force.
- **Silicone box**: a box to pour silicone around the part, with how much silicone to mix.
- **Silicone mold**: a rigid mother mold that hugs the part with a thin layer of silicone
  between them, in two halves with doors for undercuts, so it takes a fraction of the silicone
  a box does.
- **Small-press mold**: two plain blocks for a hand or bench injection press, checked against the
  limits of your press.

![The two halves of a casting mold laid out for printing](docs/halves.png)

Every tool previews as you change its settings, makes ordinary SolidCraft bodies in one undo
step, and never changes the part itself (it's copied, and hidden if you like).

## Casting mold

- **The cavity**: the part's shape, cut out of a block that has the **wall** thickness you
  choose on every side. With a **shrink allowance**, the cavity is that many percent bigger.
- **Several parts** in one mold: pick them all.
- **The parting plane**, square to the direction the mold **opens along** (X, Y or Z): where
  the part is *widest* (a ball splits at its equator, a part with a flat base at the base, for
  an open-faced mold), *halfway up*, *at a height*, or *at a face you pick*.
- **Pouring is by gravity**, from the top (Z), whichever way the mold opens: a **spout** with a
  funnel down to each part's highest point, or **one sprue and runners** along the parting plane
  to every part. **Air vents** go up from the other high points.
- **Registration keys** (the first key is a tetragonal square block and the rest are round bumps on
  the bottom half, with matching sockets in the top, on three of the four wall centres so the halves
  fit one way only; spots cut away by an exposed face, door, insert, hole or secondary parting are
  skipped) and **clamp bolt holes** at the corners. Silicone mold runs keep the automatic pour hole
  and vents clear of the key places too.
- **Checks**: where the halves would lock on the casting (**undercuts**, with which half and
  where), and how much of the part has too little **draft**. *Show draft* colours the part.
- **Lay out for printing** turns the top half over beside the bottom one.

## Injection mold

![Four cavities of a lid, parted at their rims, fed from one sprue: the core insert seen from above](docs/four-cavities.png)

- **Core and cavity inserts**: the cavity (A) insert, that the plastic comes in through, and
  the core (B) insert, that the part is pushed off.
- **The parting surface follows the part's outline**: the split runs round the part where it is
  widest seen along the opening direction, at each place's own height, then straight out to the
  insert's edge; inside the part it goes through the part's own material, and across a hole as a
  shut-off. **Split vertical walls** along their middle, or at their bottom edge (a lid open
  underneath: the line goes round the rim, not across its side) or top edge. Or choose a flat
  parting.
- **Several cavities**: 2 to 8 copies of the part in two columns (an odd count leaves the last row half full), fed from one sprue in the
  middle by runners along each row and a cross runner between the columns, each gated on its -v
  side. With a parting that follows the outline, each cavity sits in a pocket that follows its
  outline, and the rest of the parting is level with the gates, so the runners lie on it. The
  reply gives each cavity's flow length from the sprue and says if they are balanced (2 and 4
  are; with more rows the outer ones fill last).
- **Family molds**: pick up to 4 different parts (a box and its lid, say) and each gets one
  cavity, all filled in one shot from one sprue. Each part is raised or lowered so its own
  parting meets the others' at one level, where the runners run; with a parting that follows
  the outline, each part's surface is found on its own (the parts share the rays, at least 16
  each). The flow lengths say which part fills first.
- **The feed**: one cavity is **edge gated** on the side you choose (-X by default; a sprue
  tapered 1.5° a side, a cold-slug well, a round runner and a thin gate), or fed by a **direct
  sprue** into its top. The keys go on the other three sides.
- **Side actions** (slides): where an insert would lock on the part (a hole or a hook in its side),
  a slide is cut out of the inserts: the locked piece and its way out to the mold's side, with a
  body at least 12 mm square outside the part, sitting on the core at the parting. An **angle
  pin** hole (15° by default, 5-25°) leans back through it into the cavity insert, so as the
  mold opens the pin drives the slide out; the reply gives the pin's size and how far the mold
  must open. Each slide's outer end slopes back from the parting at 2° more than its pin:
  the wedge behind it stays in the cavity insert as its **heel**, which locks the slide shut
  against the plastic's push and lifts clear before the pin starts to pull (the pin moves toward
  the part to make room; when both won't fit, the slide has no heel and says so). Slides go the
  shortest clear way (never through the gate's side), and the
  alignment keys move along their sides to keep out of the slides' way. With several cavities
  each gets its own, only out through the layout's outer sides (never through another cavity or
  the runners), and **turn cavities** (on by default) turns each a quarter turn at a time so its
  side holes face outwards. When a run hasn't the steps for every slide, it makes what it can and
  says so. Undercuts trapping less than 2 mm³ of mold are slivers of the parting surface, not
  undercuts, and are left alone.
- **Lifters**: where the core locks under a bead or hook inside the part, which nothing can pull
  out sideways, a lifter is cut out of the core: a head round the locked piece on a rod leaning
  8° (your choice, 3-20°) back through the core's bottom, so as the ejector plate pushes it up
  with the part it slides away from the undercut. The reply gives the ejector stroke it needs. A
  core cooling channel a rod would cross is filled in, so it can't leak. With a mold base, the
  rod carries on through the support plate to a slot in the retainer plate that it slides along.
- **Mold base**: plates round the inserts, as in a two-plate mold: top and bottom **clamp
  plates** (standing out past the rest for the press's clamps), **A and B plates** holding the
  inserts, a **support plate**, **spacer rails**, and the **ejector and retainer plates** between
  them, with 4 **guide pins** (one off the pattern so the halves only go together one way), 4
  **return pins**, a **knock-out hole**, and the ejector pins, cooling channels, bolt holes and
  lifter rods carried on through the plates, and pockets in the A and B plates for the slides to
  travel into. **Screws** (M6 clearance by default) in counterbores: four from the top clamp
  plate into the A plate, four up through the bottom clamp plate and rails into the B plate (tap
  their holes there), and counterbores for the inserts' bolts, each clear of the pins, cooling
  and slides; left out with a note when a run hasn't the steps for them. The ejector stroke is
  worked out from the parts'
  height and any lifters, or give it; the reply gives the shut height.
- **Press frame**: inserts of the size you give, centred on the sprue so it lines up with the
  press's nozzle, with a recess for the **locating ring** and a counterbore for a **sprue
  bushing**. A frame too small for the part and its feed is refused with the size it needs.
- **Shot and press numbers**: the plastic a shot takes (parts and feed, in cm³ and grams from
  the plastic's density), the area it presses on seen along the opening direction, and the force
  to hold the mold shut at the pressure you give (30 MPa by default) in kN and tonnes. Give your
  press's shot size and clamp force and it says when the mold needs more.
- **Ejector pin holes** up through the core to each part's underside, **cooling channels** in
  both inserts, **shrink allowance** (0.5% by default), **alignment keys** and **bolt holes**.
- **Checks**, read off the inserts as made: undercuts left (where a side action is needed but
  none could be made) and draft.

The curved split is built from sections round the part (up to 36; fewer with many cavities, to
stay inside what one run may do) and lofts, made into a plain solid so they don't clutter the
design; the inserts keep their own steps.

## Silicone box

- The part stands **on the floor** (an open-faced mold: its base is where you pour later), or
  **up on a stalk**, so the silicone goes all round (cut it open; the stalk's hole is the pour
  hole).
- **Silicone thickness** round and over the part, the box's wall and floor, and **split in
  two** so the box comes off the cured silicone.
- The result says how much silicone to mix, in ml and grams.

## Silicone mold

A rigid mother mold with a tight silicone layer, for flexible molds that need far less silicone
than a pour box (for a 60 x 60 x 35 mm part, about 30 ml against hundreds).

- **Silicone thickness**, 3 to 10 mm, is the layer between the part and the mother mold; the
  silicone is a body of its own and its volume gives the **ml and grams to mix**.
- **Layer built by**: SolidCraft's exact **offset** of the part (smooth), or **stacked outlines**
  grown from the part's mesh (steps about a grid cell, r/8 and at least 0.3 mm, off the layer; holes
  through the part are filled), which works on any part. **Automatic** uses the offset unless the part
  has faces from a mesh or a hollow curve tighter than the layer, where the offset refuses.
  **Stacked slabs density** is **standard** (20 slabs) or **high** (32 slabs, finer steps; it costs
  more of the run's 256 host calls and is checked against them, refusing with the fix if too few would
  remain). **Smooth the stacked layer** lofts each band between slab sections resampled at equal
  angles round the part's middle (a simple two-section loft per band, joined), turning the steps into
  a smooth skin; a slab with several loops or a loop that is not star-shaped around the middle falls
  back to the steps with a note.
- **Faces needing solid support**: pick faces of the part (thin or delicate areas): flat faces, or
  curved ones with the **exact offset** layer. The silicone over them changes by an **offset** from
  the layer (-9 to +9 mm; positive adds silicone, negative thins it; the result stays 1 to 20 mm and
  under the mold wall). A **backing insert** stays with the cured silicone: flat faces take the real
  outline of the face on the part mesh (not its bounding rectangle), so the insert never reaches into
  a neighbouring cavity or the silicone around it; curved faces use a conformal insert that follows
  the face (a finite backing behind the real cavity for more silicone, or the filled cavity out to
  the wall for less). Mixed flat and curved faces work in one run.
- **Support insert style**: **Block** (default) is the monolithic insert through the mold wall on a
  flat face. **Plate** is a thin face-depth insert behind the silicone (**Support plate depth**, 3 mm
  default, 1.5 to 5 mm), sitting outside the silicone boundary and pocketed into the mold body, so
  the wall stays solid behind it and the plate lifts out and can be reused; on a stacked outline
  layer any mold material left in front of its mating face is cleared so the plate keeps a flat
  exposed face and its finger notch stays usable. The same depth sets the
  conformal backing on curved faces. A plate must leave mold wall behind it; a depth that does not
  fit is refused with the largest depth that does.
- **Reinforcement footprint**: **Tight** (default) makes the insert follow the real outline of the
  supported face on the part (for example a symbol-shaped face). **Plate** makes a rectangular
  insert whose face is the bounding rectangle around the supported face. On the stacked outline
  method the silicone over each supported flat face is flattened to the requested support thickness,
  so the insert is a clean prism in full contact with the silicone instead of a stair-notched plate;
  it stays outside the silicone boundary and trimmed against the mold. Curved faces always follow
  the face tightly.
- **Retention pegs**: stand on the insert's surface along the face's true normal (on a curve, each
  peg follows its own point's normal) where the insert has material behind the face (a peg in a
  port or in a gap left by projecting geometry is left off). Their tips keep the rule: **normal**
  (2/3 of the silicone's thickness) or **short** (1/2), leaving cover over the part, with **ribs**, a
  flared **head**, or both. The **root** reaches 1 mm into the insert; on a stepped stacked-outline layer the real insert
  surface is measured at each peg (it can sit a cell outside the nominal layer) so the root still
  reaches it. **Peg root** is **clamped** (inside the insert, kept short of a plate's back face) or
  **stake** (plate style: through the plate, across the pocket gap and 1.5 mm into a matching
  clearance hole in the mold body behind it, holding the plate in position before the pour). Optional
  **Finger notch** cuts a round bite in the edge of a flat-face plate to help lift it out. At most 12
  pegs per insert and 40 a run. Pegs on curved faces need a cylinder, cone, sphere or torus face;
  other curved faces can be backed with pegs off. The stacked-outline method supports flat supported
  faces only.
- **Inserts**: where the mold would lock and no door can slide out sideways, a **loose insert** comes
  out through the parting plane after the other half is off (found automatically, up to **most pieces**),
  and you can pick faces of the part to add an insert over (**Faces to free with an insert**) and the
  direction it comes out.
- **Secondary parting**: a second flat plane (through a flat face you pick, or square to X, Y or Z at a
  distance from the part's low side) that cuts the top half, the bottom half or both in two, so a mold
  that cannot open as two halves comes apart in more pieces. The reply gives each new piece's name and
  the way it slides (the original piece slides the opposite way).
- **Mold wall** outside the layer (the keys sit in it).
- **Parting** and **opens along** as in the casting mold: the mother mold splits in two halves
  with registration keys.
- **Doors**: where a half would lock on the part (a hole or a hook in its side), a separate piece
  pulls out sideways, cut from the half with a small **gap**; up to **most pieces** (2 to 8,
  default 6) with the halves.
- **Exposed face**: leave one side of the part (bottom, top, left, right, front or back) uncovered: the
  mold stops at the part's face there, with no silicone or wall beyond it, so the part comes out that
  way. A **base/floor** option adds a fused floor slab over the exposed side (thickness set; side
  default bottom -Z, any side definable) while the silicone keeps its exposed surface flush with the
  part's face; set the parting at that face and the floor splits off as a base plate carrying the
  alignment keys (its thickness is checked against the key size). With no floor and the parting at the
  exposed face the mold is one piece. An exposed bottom or side does not stop pouring from the top.
- **Top** and **pour from**: pouring is from the chosen side (world +Z by default), closed with a
  **pour hole** and **air vents** up from the part's high points, or **open** to pour into, with an
  optional **lid** that fits the opening. Fully open top works with the part's bottom exposed too; the
  pour side being both exposed and open is refused with the fix. **Automatic ports at inserts**:
  *pass through* cuts the spout or vent through an insert in line with it, *move clear* shifts the
  automatic ones to high points off the square-cut inserts' footprints (a curved conformal insert is
  cut after the ports, so a port in line passes through it).
- **Manual ports**: in the tool, pick sketch points or face points for the pour spout and vents to
  replace the automatic placement (manual vents replace automatic vents, manual pour replaces the
  automatic spout); holes go down to the part (leaving a margin above it) or through the mold's
  material plus 1 mm.
- **Pour & Vents** (the `mold-ports` entry, also on the Mold tab): a stand-alone tool to cut pour holes
  (with a funnel) and air vents after the mold exists, along any world side, at picked sketch or face
  points, through any bodies picked (mold pieces, silicone, ...), either down to a picked part with a
  margin or through the picked bodies plus 1 mm. It shares the same hole cutter as the silicone mold.
- The outline method makes a stepped layer (20 slabs from the part's mesh, so at most 16,384
  triangles) and takes 30 to 60 seconds on a part like a corner sweep; the offset is smooth but
  refuses a part made from a mesh. Curved supported faces use the exact offset (thickening or
  filling the picked face itself), so they also inherit whatever makes the offset refuse the part.
  Doors are straight boxes pulled one way with a gap; there is no draft or chamfer on them yet.

## Small-press mold

![The bottom block of a small-press mold, the top one see-through](docs/small-press.png)

A first version, for one solid part: two plain blocks, split flat, to cut on a CNC.

- **The parting** is at the part's *widest* section, *halfway up* or *at a height*, square to
  **opens along** (X, Y or Z). The cavity is bigger by the **shrink** you type.
- **The feed** lies on the parting, half in each block: a round **sprue** in from the end of the
  blocks and a round **runner**. One **gate**, cut in one block, goes into the **gate side** you choose
  at the part's middle. One shallow **vent** goes out opposite it.
- **Two pins** on the bottom block and holes in the top one, at opposite corners but not evenly: turned
  half round with their sides level, the blocks don't close. **Two pry slots** are at the other corners.
- **Your press**: type the largest blocks it takes (along the sprue, across it, and closed) and its
  shot volume, from its manual or measured. Blocks or a shot (part, runner, gate and sprue) too big for
  them are refused, with the numbers. A limit left at 0 is not checked, and the reply says so. There is
  no list of presses.
- **Checks**: the part's **draft**, and the finished blocks are read back before the reply: each one
  closed solid of the right volume, no overlap, and nothing that catches as they open.
- **It refuses** what it can't make, with the fix: a part with undercuts (it makes no slides), a gate
  or vent with no part behind it, a part that reaches out in the way of the feed, pins, slots or a sprue
  the metal round the part has no room for, and pins so short that the turned blocks would close with them in the pry slots or the sprue.

**The sizes it starts with are our starting values, not from a manual**: 12 mm of metal round the part,
sprue 6 x 12 mm, runner 3 x 8 mm, gate 1 x 1 x 1 mm, vent 1.5 x 0.02 mm, pins 5 x 5 mm with 0.05 mm
clearance, pry slots 12 x 3 x 1.5 mm, and 1° as the least draft. Change them to suit your plastic, cutters and
press. The shrink starts at 0. The tool says nothing about pressure, clamp force or safety: follow
your press's manual.

## Use it

Install the latest release from **Preferences › Plugins › Install from URL…** with
`Cyber-Tec-3D/solidcraft-mold` (SolidCraft then offers updates), or install
`solidcraft-mold.zip` with **Install plugin…**. Select the part and choose a tool on the **Mold**
tab (or **Plugins › MoldCraft**).

From an agent or a script, the entries are `solidcraft-mold.casting-mold`,
`solidcraft-mold.injection-mold`, `solidcraft-mold.silicone-box`,
`solidcraft-mold.silicone-mold`, `solidcraft-mold.mold-ports` and
`solidcraft-mold.small-press-mold`; their fields are in `plugin.json`.

**Your first mold?** [What we wish we had known](docs/first-mold.md): short tips from real tries with silicone,
sand casting and small injection molds.

## Limits

- Several cavities are copies of one part (or one each of up to 4 parts), gated on their -v sides
  (-Y opening along Z). Side actions leave by the layout's outer sides only.
- The curved parting is found on up to 36 rays round the part: very spiky outlines are followed
  roughly. Check the undercut report.
- The shot numbers are estimates: the clamp force uses the pressure you give, not a flow
  simulation.
- The analysis reads the part's triangles at 0.05 mm (coarser for very detailed parts), so very
  thin features can be missed.
- Slides have an angle pin hole and a heel, but no wear plates or gib rails; lifters sit in a
  plain slot. Pins, guides, bushings and screws are bought parts.
- The parting surface that follows the outline is a loft through up to 36 sections, which
  SolidCraft can still refuse on an awkward shape: if a run stops at "Parting solid", try the
  walls split at the bottom or top edge, fewer cavities, or a flat parting. When it comes out
  flat anyway (a part lying on its side, symmetric about the parting), the mold is split flat.
- Undercuts are worked out from the parting surface each insert was cut by, and each one is
  confirmed on the inserts themselves before it gets a side action. Mold base plates are plain plates
  with the holes the mold needs: screws, pins and bushings are bought parts.
- A run may make at most 256 steps in SolidCraft, so big combinations (many cavities, a mold base
  and side actions with a parting that follows the outline) can be refused: the message says
  what to drop (a flat parting is the cheapest).

- The small-press mold makes one cavity with a flat parting: no slides, ejectors or cooling. Undercuts
  under 0.3 mm (or 1% of the part's height), or narrower than its 48 by 48 lines through the part, can be missed.

## Build and test

See [AGENTS.md](AGENTS.md).

## Licence

MIT or Apache-2.0, at your option.
