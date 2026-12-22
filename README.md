# MoldCraft

A SolidCraft plugin that makes molds around a part. Pick the part and one of four tools on the
**Mold** ribbon tab:

- **Casting mold**: a two-part mold to 3D print and pour resin, plaster or wax into.
- **Injection mold**: an injection mold's core and cavity inserts, with a parting surface that
  follows the part's outline (the SolidWorks Mold Tools kind), several cavities, side actions,
  sprue, runners, gates, ejector pins, cooling, a press frame, and the shot and clamp force.
- **Silicone box**: a box to pour silicone around the part, with how much silicone to mix.
- **Modular box**: a mold box planned from a reusable, snap-together kit: the pieces, the layers,
  the kits, and the silicone to mix.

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
- **Registration keys** (bumps on the bottom half, sockets in the top, on three sides so the
  halves fit one way only) and **clamp bolt holes** at the corners.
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

## Modular box

A box planned from a reusable, snap-together mold box kit, instead of a printed one. The first
preset is the BBDINO adjustable mold housing kit (the preset data is one table, so a second kit
can be added beside it).

- The part stands **on the base plate**, the open side of the mold down, up is +Z.
- **Silicone thickness** round and over the part (12.7 mm by default). The tool picks the
  smallest box in each direction from the kit's pieces, and the number of layers for the fill
  height.
- It makes the box walls as **plain bodies** (no snap ridges) and the **silicone block with the
  part cut out**. The reply gives the pieces ("8 corners, 8 two-inch blocks"), the layers, the
  kits, and the silicone in ml and grams (**density** a setting, 1.08 by default).
- It warns that the box has **no bottom** (seal tape, film or a board well), that degassing the
  silicone in the box needs a box **twice the height** of the silicone, and says how much
  silicone the box holds round the part; when the box is more than an inch longer than the part
  and its gap need in a direction, it hints to fill the empty side with a block to save
  silicone.
- **Show the blocks** (off by default) draws the walls as the kit's pieces — every corner and
  every straight block of the parts list, each a plain rectangle at its measured size, measured
  not a duplicate — and a box needing more pieces than one run can draw falls back to plain walls
  and says so.

The kit is the BBDINO Adjustable & Stackable Mold Housing Kit Mold Box. MoldCraft is **not
affiliated with BBDINO**; the maker's page:
<https://bbdino.com/products/bbdino-adjustable-mold-housing-kit-for-silicone-mold-making-plastic-silicone-mold-housing-kit-free-combination-mold-housing-kit-ideal-for-silicone-molds-soap-molds-wax-and-candle-molds-making>

## Use it

Install the latest release from **Preferences › Plugins › Install from URL…** with
`Cyber-Tec-3D/solidcraft-mold` (SolidCraft then offers updates), or install
`solidcraft-mold.zip` with **Install plugin…**. Select the part and choose a tool on the **Mold**
tab (or **Plugins › MoldCraft**).

From an agent or a script, the entries are `solidcraft-mold.casting-mold`,
`solidcraft-mold.injection-mold`, `solidcraft-mold.silicone-box` and
`solidcraft-mold.modular-box`; their fields are in `plugin.json`.

## Limits

- The modular box uses one kit per layer (each layer needs its own four corners) and the blocks
  go in pairs: one layer of the BBDINO kit makes sides of up to 177.2 mm square (or longer
  rectangles), so a bigger part is refused with what to do instead. The walls are plain bodies of
  the right size, not printable copies of the kit's pieces.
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

## Build and test

See [AGENTS.md](AGENTS.md).

## Licence

MIT or Apache-2.0, at your option.
