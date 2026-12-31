# MoldCraft

A SolidCraft plugin that makes molds around a part. Pick the part and one of the tools. On the
Model tab they sit behind two buttons, **Plastic & resin molds** (injection, mold base, blow,
vacuum forming, then the poured resin and silicone molds) and **Metal casting** (sand pattern,
sand core and sand frames), beside **Check the part first**; the Plugins tab and the Plugins menu
list them too.

- **Casting mold**: a two-part mold to 3D print and pour resin, plaster or wax into.
- **Injection mold**: an injection mold's core and cavity inserts, with a parting surface that
  follows the part's outline (the SolidWorks Mold Tools kind), several cavities, side actions,
  sprue, runners, gates, ejector pins, cooling, a press frame, and the shot and clamp force.
- **Silicone box**: a box to pour silicone around the part, with how much silicone to mix.
- **Modular box**: a mold box planned from a reusable, snap-together kit: the pieces, the layers,
  the kits, and the silicone to mix.
- **Silicone mold**: a rigid mother mold that hugs the part with a thin layer of silicone
  between them, in two halves with doors for undercuts, so it takes a fraction of the silicone
  a box does.
- **Blow mold**: two halves round a bottle, split along its axis, with the neck open for the
  blow pin, a pinch land and flash pocket under the base, vents and cooling, and what it holds.
- **Vacuum form**: a male plug or a female mold for vacuum forming a plastic sheet, with vent
  holes where air is trapped, a draft and undercut check, webbing warnings and a bed-size check.
- **Sand frames**: the two wooden frames (cope and drag) for casting in sand, with the cut list and
  how much sand to have ready.
- **Sand pattern**: what you press into the sand: the part made larger for its metal, with draft, split
  or on a board that fits the frames, with core prints and a job sheet.
- **Sand core**: the loose sand core that forms a hole in a metal casting, and the two-half box to
  make it in.
- **Shell mold**: a thin two-part shell for cold rotocasting hollow parts, with how much resin to
  pour in.
- **Check the part first**: whether the part can be molded at all, with the free Moldability plugin.
- **Bolts & base**: lugs to bolt a finished mold's halves together, a base plate it sits in and bolts to,
  with a sealing ridge, and holes for rods.
- **Round mold**: a printed, bolted mold for a round part poured through one open face (a concrete
  bowl or planter): a jacket in sectors and a plate with the plug, each piece sized to your printer.

![The two halves of a casting mold laid out for printing](docs/halves.png)

Every tool previews as you change its settings, makes ordinary SolidCraft bodies in one undo
step, and never changes the part itself (it's copied, and hidden if you like).

## Which tool?

| You want to… | Use | Made of |
|---|---|---|
| Shoot plastic parts in a press | **Injection Mold**, with **Mold Base** for the plates round it | steel, aluminium or printed inserts |
| Shoot a few plastic parts by hand from sawn blocks | **Injection Mold** with **Two plain blocks** | aluminium |
| Blow a hollow bottle | **Blow Mold** | aluminium or steel |
| Vacuum form a plastic sheet | **Vacuum Form** (a male plug or a female mold) | printed, MDF or wood, resin or aluminium |
| Pour resin, plaster or wax into a rigid mold | **Casting Mold** | printed |
| Pour silicone round the part | **Silicone Box**, or **Modular Box** from a reusable kit | printed or the kit |
| Use little silicone in a rigid mother mold | **Silicone Mold**, then **Pour & Vents** and **Support Shell** | silicone in a printed shell |
| Spin hollow resin parts | **Shell Mold** | printed |
| Know how much colour or release to use | **Color Amounts** | |
| Cast metal in sand | **Sand Pattern**, **Sand Core** and **Sand Frames** | wood, printed or resin patterns |
| Know if the part can be molded at all | **Check the part first** (needs the free Moldability plugin) | |

Each tool's own section below says what it makes, its options and what it refuses. The guides in
`docs/` walk through a first mold: [first-mold.md](docs/first-mold.md), the [examples](docs/examples.md),
the [axe head](docs/axe-head.md) and the [pipe spool set](docs/pipe-spool-set.md).

| | |
|---|---|
| ![Conformal cooling: a channel in each insert that follows the part](docs/conformal-cooling.png) | ![A fan gate spreading from the runner along the part's side](docs/fan-gate.png) |
| Conformal cooling for printed inserts | A fan gate |
| ![A tunnel gate down through the core to the part's side](docs/tunnel-gate.png) | ![A slide through a round hole in the side of a housing](docs/round-hole-slide.png) |
| A tunnel gate | A slide through a round side hole |

## Check the part first

MoldCraft builds the mold; [Moldability](https://github.com/mkinney/solidcraft-moldability), another free
plugin, checks whether the part can be molded, and why not: walls too thin or too thick, no draft,
undercuts, sharp corners, ribs and bosses. **It is optional.** Without it every tool works as it always did, and this
button only says where to get it.

- **The button** changes nothing in the design. It lists the findings in plain words, worst first (will fail, costly, note), each
  with where it is and what to do, and the draft angles it asked for.
- **In the tools** (casting, injection, silicone and shell mold) the same check, with the tool's own part, opening
  direction and parting, puts the findings first in the notes. No finding stops the mold, and the
  mold is the same with and without it. Turn it off with **Check the part first** in the tool.
- **The first time**, install Moldability and allow its memory request, then give **Moldability's folder** in the button's dialog:
  SolidCraft does not tell MoldCraft where plugins are installed. Run it with the folder empty to see the usual
  places. The tools check too from then on. After an update of MoldCraft, use the button once more; it still knows the folder.
- **Undercuts**: Moldability sees the bare part and a flat parting. Where your mold differs (an insert, a filled hollow, a
  parting that follows the outline) or its side actions free it, the finding is told as a note or as costly, with the reason.
- **Very detailed parts are not checked**, such as a plate with 81 holes: Moldability could use up all the work SolidCraft
  allows it, and that would end the mold's run too. The mold is made, and one line says so. Check a simpler copy instead,
  for example with only a few of the holes.
- **If a run ends with "command plugin.run failed"**, run the tool again: it makes the mold and says in its notes what
  happened. Either Moldability's folder has moved (give it again in the button's dialog), or Moldability itself failed on
  this part (the message then goes on with "Moldability:"): the folder stays, and that part is not asked about again.
- It needs Moldability 0.3.8 or newer. An older one, or one that is turned off or not approved, gets one line that says what to do.
- It reads the part's shape from SolidCraft's mesh, so it can miss what Moldability's own full check finds,
  and it refuses parts in moved components. No finding is not a promise.

**Why MoldCraft asks to "run plugins":** to ask Moldability, and for nothing else. The permission is
broader than that (SolidCraft has none for a single plugin), so it is fair to know: MoldCraft looks up only Moldability and calls only its
check, which can't change the design. Leave the permission off and everything but this button works.
[What is asked and what comes back](docs/moldability.md).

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
  A parting that would leave a part's cavity closed inside one half is refused.
- **Lay out for printing** turns the top half over beside the bottom one.

### A mesh as the part

A mesh body (an inserted STL, OBJ or 3MF) can be picked like any other part. The mold is cut with a
copy of it made into a solid with the same flat facets; the mesh stays as it is, and the result says
it was a mesh, with its triangles and size.

An STL or OBJ file doesn't say its unit. When the size makes no sense as a mold, the tool's result
says so, with what the part would be in cm, inches or meters: a part shorter than the mold beside it is thick,
or a whole mold, with all its parts, over 1,000 mm long (both limits are our choice). A refusal says it too.
A box of 2 x 1 x 0.5 inches read as mm has a volume of 0.001 ml, and 16.4 ml in inches. The size is never changed for you: insert the file again in its own unit
(`units` of `file.insert_mesh`). An odd size inside these limits is not noticed, such as a part 30 cm
long that comes in as 30 mm: look at the size.

Measured with SolidCraft 0.68.0 on one computer busy with other work, with our own test mesh (a sphere
on a foot, 30 x 30 x 37 mm) and the default settings. A preview takes as long as the run.

| Triangles | What happens |
|---|---|
| 800 | made in 1 s |
| 5,000 | made in 6 s |
| 9,800 | made in 13 s |
| 16,380 | made in 34 s |

The limit is what SolidCraft hands a plugin of one body: 16,384 triangles and 8,192 corners. A closed
mesh in one piece with no hole through it reaches the corners first, at 16,380 triangles. A finer mesh is
cut with a **reduced copy** of it, to 8,000 triangles (our choice: about half the limit), and the picked
mesh stays as it is. SolidCraft then measures the two surfaces against each other, both ways, and the result
says about how far apart they are at the most, where, and how much volume the reduction took. (It measures from
points up to 0.5 mm apart, so the true farthest can be a little more: on one test mesh it said 0.0794 mm, where
measuring closer found 0.0799 mm.) If that is more than
**Reduce a fine mesh within** (0.1 mm, our choice), 16,000 triangles are tried, and if that is too far off as
well, the mesh is refused with the distance that would do, or, where that is over the 2 mm the field takes,
with the advice to simplify it in a mesh editor. 0 there reduces nothing: the message then gives
the two commands to do it by hand, Reduce Mesh and Convert Mesh. The Silicone Mold reduces none: do it by hand there.

Measured with the same test mesh made finer, reduced to 8,000 triangles, three runs at a time on one computer:

| Triangles | Farthest off | Volume | Whole run |
|---|---|---|---|
| 49,928 | 0.032 mm | -0.13% | 24 s |
| 199,712 | 0.031 mm | -0.15% | 28 s |
| 999,698 | 0.033 mm | -0.16% | 41 s |

A shape with finer detail loses more: read the distance in the result.

Also refused: a mesh that is not closed (Convert Mesh with Repair on closes its holes), one whose
parts only touch along an edge (repairing that one can lose volume: join the parts or move them apart
in a mesh editor), one with no thickness (thicken it in a mesh editor), and one of several separate
surfaces, apart or one inside another: the mold has one spout a part, so the other pieces would be
sealed in. Join them in a mesh editor, or insert each as its own file and pick them all. A figure
nearly always has undercuts, and two rigid halves lock on them: read the undercut note.

The mesh can be in a component, turned or moved any way, and that component can be the active one.

**The other tools** take a mesh the same way, with the same limits and refusals: Injection Mold, Blow Mold,
Vacuum Form, Shell Mold, Round Mold and Modular Box. What is different:

- **Injection Mold**: not with an insert or a changeable core; those compare and join solids. It has no threads
  to read on a mesh. The 20,000-triangle test mesh, reduced to 8,000, took nearly two minutes.
- **Shell Mold**: a mesh of at most 200 faces as a solid (facets that lie flat with each other are one face).
  Growing a part by the wall is what SolidCraft does slowest: 146 faces took about a minute, and 382 were
  refused after 24 s.
- **Round Mold**: a mesh's facets are its real shape, so its hollow gets none of the play that a solid's curved
  faces get for how closely they are read; a reduced mesh gets as much as the reduction moved it. A mesh you made
  into a solid yourself counts as a solid, and still gets it.
- **Blow Mold**: SolidCraft could not split the mold round the 20,000-triangle figure; a bottle of 384 triangles
  came out the same as from a solid.
- Sand Frames, Silicone Box and Color Amounts only measure the part, and take a mesh as it is.
- **Sand Pattern** and **Sand Core** work on the faces you pick, and a mesh has none: run Convert Mesh first.

## Injection mold

![Four cavities of a lid, parted at their rims, fed from one sprue: the core insert seen from above](docs/four-cavities.png)

- **Core and cavity inserts**: the cavity (A) insert, that the plastic comes in through, and
  the core (B) insert, that the part is pushed off.
- **The parting surface follows the part's outline**: the split runs round the part where it is
  widest seen along the opening direction, at each place's own height, then straight out to the
  insert's edge; inside the part it goes through the part's own material, and across a hole as a
  shut-off. **Split vertical walls** along their middle, or at their bottom edge (a lid open
  underneath: the line goes round the rim, not across its side) or top edge. Or choose a flat
  parting. Where the part reaches out only at a sharp edge at its very bottom or top (a side
  sloping out to its base), the line runs 0.25 mm in from that edge, not on it. Where the surface would run through a hole in the part's side and leave a loose
  piece of mold in it, the run is refused and says where: a flat parting through the hole's
  middle, or at the widest, with side actions, makes it.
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
- **Fan and tunnel gates** (Gate: Fan or Tunnel), with one cavity or several, in place of the
  plain edge gate. A **fan gate** spreads from the runner's end to a wide, thin slot along the
  part's side (12 mm wide by default, as thick as the gate, tapering to the runner over the width
  less the runner's diameter), so a flat or wide part fills evenly from one side. A **tunnel
  gate** (submarine gate) is a cone from the runner's end down through the core insert, 45° from
  the opening direction by default (20° to 60°), to the part's side 3 mm under the parting, with
  a 1.2 mm tip: the part shears it off as it is ejected, so the runner comes away by itself.
  Refused, with the fix: a tunnel deeper than the part's side under the parting, one whose side
  steps in, or one that would pass through the part on its way; either with two plain blocks.
  The reply gives the fan's length or the tunnel's length, and the shot counts their plastic.
- **Side actions** (slides): where an insert would lock on the part (a hole or a hook in its side),
  a slide is cut out of the inserts: the locked piece and its way out to the mold's side, with a
  body at least 12 mm square outside the part, sitting on the core at the parting. A thin piece
  of an insert the slide's head leaves at a hole's far end goes into the slide; one that touches
  no slide is refused, with where it is. An **angle
  pin** hole (15° by default, 5-25°) leans back through it into the cavity insert, so as the
  mold opens the pin drives the slide out; the reply gives the pin's size and how far the mold
  must open. Each slide's outer end slopes back from the parting at 2° more than its pin:
  the wedge behind it stays in the cavity insert as its **heel**, which locks the slide shut
  against the plastic's push and lifts clear before the pin starts to pull (the pin moves toward
  the part to make room; when both won't fit, the slide has no heel and says so; nor has it one in
  a wall so thin that the heel would cut into the slide's tip). Under an opening above the parting,
  the slide reaches down to the parting, so no ledge of the cavity insert is left under it to catch
  it; where the part is in the way of that, there is no slide and the reply says
  why. If the pin is out of the slide before the slide is clear, the reply says so. A slide that
  lies wholly under the parting has no angle pin, as the core insert over it is in the pin's way:
  pull it with a cylinder or a spring. A slide never goes through the inside of the part and out
  of its other wall: each window gets its own, or is listed as an undercut with the reason. So is
  an opening whose slide would run into another slide or its pin, and one in a wall that curves
  by more than 0.5 mm round it. Slides go the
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
- **Holder for inserts**: with a press frame, **Make the holder** adds two plates, made once in
  aluminum or steel, with a pocket each that the core or cavity insert drops into, so only the
  inserts (3D-printed, say) change from part to part. The inserts stand a little proud at the
  parting so the press clamps on them; the pockets have corner reliefs for the cutter that mills
  them, and room round each insert for a printed one's tolerance if you give it. The plates' size
  is worked out round the inserts, or yours, or **fits the press** chosen under Press: a platen
  press's mold size, or a vise press's largest mold (the side along the clamp the plates stack
  up along), refused with the size needed when the inserts don't fit in it. The sprue and the press's seats are in the A
  plate; bolts, ejector pins and cooling lines go on through; guide pins join the plates, one off
  the pattern; each insert is held by two screws from the back, and pry slots part the plates.
  What you print the inserts in is up to you. Not yet with side actions.
- **Changeable core**: the core insert in two, a fixed core and a **core block** round one detail
  (a text, a logo, a hole or no hole) that drops into a pocket through the fixed core from the
  back, so the detail changes by swapping the block, not the mold. Pick a body (a box, say) whose
  size marks the region; the block is the core inside it, from the back up to the parting, with
  a flange at its back that reaches further one way, so it goes in one way only, and two tapping
  holes for screws from behind (with the holder, through its B plate). Pick **variants**, other
  versions of the part drawn where it is and changed only in the region below the parting, and
  each gets a block of its own for the same pocket, set out beside the mold. One part, one
  cavity, split flat. Refused, with the fix: a region too near the insert's edge, a cooling line,
  bolt or key under it, screws that would reach the part, and a variant changed anywhere else.
  The reply notes where the block's sides meet the part (they leave a fine line there).
- **Insert molding**: pick a metal part (a nut, a disc) as the **Insert**, placed in the part
  where it goes, and the plastic is molded round it. The mold seats the insert, closes on its bare
  faces and fills its holes, so plastic stays out of a thread; the shot leaves the metal out. It
  parts flat, with one cavity, and applies no shrink allowance (the plastic cannot shrink freely
  onto the metal, and grown pins would no longer fit the insert's holes; the reply's shrink is 0). An
  insert closed inside the plastic, which nothing would hold, one that does not touch the part, one
  drawn inside the part's solid plastic with no pocket for it, and a direct sprue that would come
  down on the metal are refused. For a round insert (its outline as wide both ways and filling
  its circle, not a square) it checks the boss round it (at least 1.5 times its diameter) and the plastic
  under it (at least a sixth), from DuPont's design guide; no limits are claimed for other shapes.
- **Overmolding**: the same, with **The insert is: Plastic**: the insert is a plastic part
  molded before (the first shot, the substrate) and the part is the second plastic molded onto
  it, a soft grip on a handle, say. Make the first shot's own mold with Injection Mold on it alone.
  The checks for a metal insert are left out; the notes say where the mold must seal on the
  substrate, and that which plastics bond is for their makers' data sheets to say (no pairs are
  named).
- **Two plain blocks** for a hand or bench press whose nozzle meets the parting line: two sawn
  blocks, parted flat, for one part. The sprue and the runner are half in each block, the gate is in
  one block, and a vent runs out opposite it. Two holes for loose pins (the alignment keys' sizes)
  go through both blocks, drilled with the blocks clamped together, and placed so they close one
  way only; two pry slots are at the other corners. The reply is the sheet to work from: the blocks
  to saw, in whole millimetres, and every hole and slot measured from one corner, the same in both
  blocks. With a press picked or typed in, blocks or a shot too big for it are refused with the
  numbers (a press known by our estimate only gives a hint). The LNS page and the Galomb data sheet
  don't say which way the vise closes on their largest mold, so blocks that go in one way only are
  made, but called "may fit", with what to measure. On the Galomb the packing that brings the parting
  under the nozzle counts too. For the LNS and the EMCO the distance from the backing plate to the
  nozzle is not known: the reply lists it and says to measure it. Blocks too low for a typed press,
  or that need more clamp force or opening than it has, are made with a note. A part with undercuts
  is refused too: there are no side actions, ejector pins, cooling or bolts here. The vent depth
  (0.02 mm) is our starting value, not from a manual: check it for your plastic. No mold from this
  has been cut yet.
- **Shot and press numbers**: the plastic a shot takes (parts and feed, in cm³ and grams from
  the plastic's density), the area it presses on seen along the opening direction, and the force
  to hold the mold shut at the pressure you give (30 MPa by default) in kN and tonnes. Give your
  press's shot size and clamp force and it says when the mold needs more.
- **Press**: pick a press from the list, or type in its sizes, and the reply says whether the
  mold fits it, or why not: the mold's outside (the mold base, the holder, or the inserts) against
  the largest mold, the tie bars and the mold heights it takes (a low mold gets the riser it
  needs, if a riser leaves it no higher than the press takes), the opening against the part and
  what the angle pins need, the shot and the clamp force, and where the nozzle meets the mold.
  Only a press with the maker's own numbers can "fit"; ours are marked as estimates, a number
  nobody gives is left unchecked and listed, and with no size at all it says that nothing was
  checked.

  | Press | Numbers from |
  |---|---|
  | LNS 150A | [maker's page](https://www.techkits.com/products/model-150a) |
  | Galomb B-100 | [maker's data sheet](https://injectionmolder.net/wp-content/uploads/2026/01/Model-B-100-brochure-data-sheet.pdf) |
  | Morgan-Press MRG-C1A, MRG-M1A | [maker's page](https://www.made-rite.biz/) and [manual](https://www.made-rite.biz/general-5) |
  | EMCO 999 | estimate, from [our drawing of it](https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/12#issuecomment-7961486523) |

  The LNS, Galomb and EMCO are hand presses whose nozzle meets the parting line from the side, so
  they can't fill this mold's sprue: the check says so. Turn on **Two plain blocks** for them.

  Known limits: the opening checked is the least the mold needs (the part's height or what the
  angle pins need), with nothing added for the sprue, the runners or taking the part out, so give
  your press some extra. On the LNS, Galomb and EMCO the "largest mold" check turns the mold any
  way, not only the way the vise closes; two plain blocks are only turned round the sprue, which has
  to point at the nozzle, and "fit" only if they pass both ways round. The shot counts the sprue through the holder's back or
  the mold base's top clamp plate as far as the deepest seat; a sprue bushing's own bore is not
  counted, and the shot can come out a little over the plastic really used. The Morgans' mold plan
  area is from the maker's general list and their opening stroke is not known. The EMCO numbers
  are our estimate. The shot total outside the press check leaves out the sprue through the holder
  or the top clamp plate.
- **Ejector pin holes** up through the core to each part's underside, only where a level face is
  over the whole pin and 1 mm round it (fewer pins, with a note, where there is no room; none
  under a round or sloped underside). On a part with more than 250 faces, curved edges are read
  more coarsely: check the pins beside round holes. Under a small lid the cooling channels can
  leave room only along the middle, so the pins stand nearly in one line: turn cooling off to
  spread them.
- **Cooling channels** in both inserts, **shrink allowance** (0.5% by default), **alignment keys**
  and **bolt holes**.
- **Conformal cooling** (Cooling kind: Conformal), for 3D-printed inserts: instead of straight
  drilled holes, one channel in each insert that follows the part at the distance given (10 mm
  from the part's surface to the channel's middle by default). Seen from above it runs to and fro
  across the part in rows, a row either side of the sprue, turning straight across past the part;
  along a row it keeps the distance from the part's top (cavity insert) or underside (core
  insert), never nearer the parting or the insert's back than half its diameter and 2 mm, and
  never steeper than 45°. Both ends come out of the insert's side (and on through a mold base's A
  and B plates) for the water. The reply gives each channel's length and the ports. It can't be
  drilled, so it is for printed inserts only; it takes one part in one cavity, and is refused,
  with the fix, with side actions or lifters the part needs, a changeable core, two plain blocks,
  an insert too thin or too narrow for it, or a distance under half the diameter and 1.5 mm. The
  plugin checks that the channel took only steel (its volume is all cut from the insert), so it
  never breaks into the cavity, the sprue or the runner.
- **Checks**, read off the inserts as made: undercuts left (where a side action is needed but
  none could be made) and draft.
- **Threads** on the part (SolidCraft's own threads: a tapped hole, or the Thread command on a
  shaft or a hole), each with what it needs to come out of the mold, in the notes and the reply's
  `threads`. A hole's thread along the opening needs an **unscrewing core** (in the core insert, the
  cavity insert or both, from where the parting crosses it) or a collapsible core; a shaft's along
  the opening, an unscrewing ring. A shaft's thread across the opening needs nothing when the
  parting runs through its axis (the halves part off it, as a bottle neck's do); otherwise the note
  gives the flat parting height that would. A hole's thread across the opening needs a side core
  that unscrews. A cosmetic tapped hole (not modelled) is molded as its plain drilled hole, to be
  tapped afterwards. The mold itself is not changed by them.

The curved split is built from sections round the part (up to 36; fewer with many cavities, to
stay inside what one run may do) and lofts, made into a plain solid so they don't clutter the
design; the inserts keep their own steps.

## Silicone box

- **Box shape**: **Square** (default, the simple choice) makes a rectangular box round the part's
  bounding box. **Projected prism** follows the part's outline seen along the face-down axis, grown
  by the silicone thickness, and extrudes it into a prism-shaped box with the wall outside it. A
  round or shaped part takes less silicone than a square box; a boxy or rectangular part may use
  about the same or more, and the wall material is nearly the same either way. A pawn with the
  default 10 mm thickness, for example, takes 89.1 ml of silicone as a prism against 108.1 ml as
  a square.
- **Face down**: the side of the part that rests on the box floor; the box opens the opposite way.
  `-Z` (bottom) is the default upright orientation; `+Z`, `-X`, `+X`, `-Y` and `+Y` put that
  side down instead. A projected prism follows the part's shadow along this axis. The part is
  never moved or rotated: the box is built round it in that orientation.
- **Silicone thickness** is between the part and the box walls (all round the projected outline
  for Projected prism) and past the part's highest point toward the open side, away from the
  face-down floor; the **box wall** sits outside the silicone, with the **box floor** and
  **split in two** so the box comes off the cured silicone.
- The part stands **on the floor** (an open-faced mold: its base is where you pour later), or
  **up on a stalk**, so the silicone goes all round (cut it open; the stalk's hole is the pour
  hole).
- **Reply**: `shape` and `face_down` as chosen; `silicone_thickness_mm` is the requested
  thickness, and `prism_grid_mm` (Projected prism only; null for Square) is the grid cell used to
  trace it; `inside_mm` gives the extents across the floor's two axes and the depth along the
  up/open axis (for Projected prism these are the outline's extents, not a full rectangle), and
  `inside_area_mm2` is the area across the floor; `fill_axis` is the X, Y or Z coordinate axis
  running up, and `fill_to` is the signed world coordinate of the fill plane on that axis (with
  `+Z` face down, up is -Z, so `fill_to` is a negative Z value). The reply also says how much
  silicone to mix, in ml and grams. The prism trace is conservative: the silicone and wall are at
  least what you asked for, and filled narrow gaps or concave corners can add material beyond the
  nominal thickness.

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
  kits, and the silicone in ml and grams (**density** a setting, 1.1 by default).
- It warns that the box has **no bottom** (seal tape, film or a board well), that degassing the
  silicone in the box needs a box **twice the height** of the silicone, and says how much
  silicone the box holds round the part.
- **Estimate the filler** (off by default) says how much of the silicone is in the box's corners
  and sides, farther from the part than the thickness you chose: **fillers** there save silicone.
  Silicone in a notch of the part's outline is not counted. The estimate reads the part's
  triangles, and more than 16,384 of them stop the run: on a very detailed part, turn this off.
- A **hollow under the part**, open only onto the base plate, and a **cavity sealed inside** the
  part stay empty: the tool says so and leaves both out of the amount to mix.

The kit is the BBDINO Adjustable & Stackable Mold Housing Kit Mold Box. MoldCraft is **not
affiliated with BBDINO**; the maker's page:
<https://bbdino.com/products/bbdino-adjustable-mold-housing-kit-for-silicone-mold-making-plastic-silicone-mold-housing-kit-free-combination-mold-housing-kit-ideal-for-silicone-molds-soap-molds-wax-and-candle-molds-making>

## Silicone mold

A rigid mother mold with a tight silicone layer, for flexible molds that need far less silicone
than a pour box (a small curved part takes tens of ml, against hundreds for a pour box).

- **Silicone thickness**, 3 to 10 mm, is the layer between the part and the mother mold; the
  silicone is a body of its own and its volume gives the **ml and grams to mix**.
- **Layer built by**: SolidCraft's exact **offset** of the part (smooth); **stacked outlines**
  grown from the part's mesh (cells about r/8, at least 0.3 mm, capped at r/3 for large parts;
  padded for the trace simplification and a margin toward the requested thickness, with
  the loft chord reserve added only on lofted layers; stepped outlines without smoothing pay only
  the simplification padding (when that trace would need too many host calls, as when close-set
  teeth stay separate instead of merging, it falls back to the wider loft-padded trace and says
  so in a note), while
  steps kept when the outlines can't be lofted within tolerance keep the loft-padded slabs; holes through the part
  are filled), which works on any part; **smooth /
  loft**: the stacked outlines lofted smooth in short runs (usually a few percent fewer host calls
  than a step layer: 126 against 131 at standard density on the 30 x 20 x 10 block, 178 against 191
  at high density). Where the outline splits or joins (legs under a body), each loop is lofted by
  itself, with a step at that height. It refuses before editing when the outlines cannot be lofted
  within tolerance (one too slender or notched to sample without cutting into the layer, or a change
  too sharp between slabs; use Stacked outlines for steps there), and builds steps where SolidCraft
  refuses the smooth layer, as **Smooth the stacked layer** does; or the **simplified prism**: one
  extruded shadow of the part, grown by the layer thickness, built from a handful of host calls (35
  against 131 for the stacked outlines on that block). The prism traces its shadow on a grid up to
  about twice as fine as the slabs (half the slab cell, at least 0.25 mm, same grid-cell limit),
  keeping its contour close to the requested thickness, and keeps the layer at the part's widest
  silhouette and uses more silicone where the part narrows or is hollow (it takes no picked support
  or insert faces).
  **One connected solid per body**: a body holding several separate solids is refused with a
  message to join them or split the body and make one mold for each.
  A loft's sections stand where two slabs meet and go round both, so the layer keeps its thickness
  between them too, at shoulders and steps as well as on curved walls. `tools/layer_check.py`
  measures the gap from the part to the mold (`inspect.clearance`) on the block, cone, wedge, comb,
  fin, sweep corner, flange, figure, pawn, lid and two-leg cases: none is under the thickness asked.
  **Automatic** uses the offset where SolidCraft can make it, and otherwise the stacked outlines:
  for a mesh, a part with free-form faces or more than 100 faces (where the offset gets slow or
  refuses), a hole or a slot's round end whose radius is not over the layer (straight or tapered), a closed hollow narrower than
  twice the layer, and a round post exactly twice the layer from a wall or another post.
  **What the offset can't do**: SolidCraft refuses it on some other parts too, such as one with a very shallow
  notch (0.08 mm deep in a hole's rim) or openings about as small as the layer (6 x 4 mm windows with an 8 mm
  layer), and sometimes it comes out wrong, with hardly any silicone. Automatic then builds the stacked outlines
  instead and says so; **Exact offset** refuses, with what to change. A few parts keep it busy for minutes: pick
  Stacked outlines there.
  The **prism** says in a note about how much silicone the stacked outlines would take when that is
  much less, as on a corner sweep.
  **Stacked slabs density** is **standard** (20 slabs) or **high** (32 slabs, finer steps; it costs
  more of the run's 256 host calls and is checked against them, refusing with the fix if too few
  would remain). **Smooth the stacked layer** on Stacked outlines does the same lofting; it samples
  the slab sections at equal angles in short runs of up to four sections round the part's middle for
  convex loops, and **for concave loops always** (over 3% under the convex hull) round one middle
  that lies inside them all, else each loop's own centroid, or at equal arc length round its
  perimeter when the centroid rays do not hold (a sweep corner, tabs, notches); each ring is aligned
  to the one below, every vertex and chord is checked against the raw slab loop, and the ring is
  lightly smoothed while those checks pass. Points the outlines are straight through are then left out, as
  SolidCraft's time goes by the faces they make, and what is left is checked again. When an outline is too slender or notched to sample
  without cutting into the layer, or the shape changes too sharply between slabs, it falls back to
  the steps with a note (the fallback keeps the loft-padded slabs, so it is at least as thick as a
  straight stacked layer). Where SolidCraft refuses to loft some bands, those are steps; where it refuses the
  whole smooth layer, or to cut it or with it (over supported faces too), all of it is, from the same outlines. The reply says so. A slightly different silicone thickness mostly takes the
  smoothing.
- **A mesh** (an STL, OBJ or 3MF inserted in the design) can be the part, within the limits of the
  casting mold's: the mold is cut with a copy made into a solid, and the mesh stays as it is. It has
  no faces to pick for support or inserts: for those run Convert Mesh first.
- **Faces needing solid support**: pick faces of the part (thin or delicate areas): flat faces, or
  curved ones with the **exact offset** layer. The silicone over them changes by an **offset** from
  the layer (-9 to +9 mm; positive adds silicone, negative thins it; the result stays 1 to 20 mm and
  under the mold wall). Thicker silicone over a side face can reach into the wall where a registration
  key would sit: that key is left out, and a note names the offset that keeps it (2.1 mm with the
  default mold wall and keys). Over a free-form face the note only says that the key has no material
  there, and a key that would not have been placed anyway gets no such note. A **backing insert**
  stays with the cured silicone: flat faces take the real outline of the face on the part mesh (not
  its bounding rectangle), so the insert never reaches into a neighbouring cavity or the silicone
  around it; curved faces use a conformal insert that follows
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
  supported face on the part (for example a symbol-shaped face). **Rectangular** makes a rectangular
  insert whose face is the bounding rectangle around the supported face. On stacked outlines, stepped
  or lofted, the silicone over each supported flat face is flattened to the requested support thickness,
  so the insert is a clean prism in full contact with the silicone instead of a stair-notched plate;
  it stays outside the silicone boundary and trimmed against the mold. Where a boss or wall rises
  from the face, the layer within the silicone thickness of it is left as grown, so the silicone over
  and round it stays whole; there the insert keeps its nominal overall depth but is thinner along
  that protected band, by as much as the grown layer sits above the nominal support plane: a 1.5 mm
  plate is about 0.5 mm thick round a 1 mm boss. What rises can be too detailed to work that band out
  in one run: the face is then refused, with what to change.
  A face is refused when that silicone leaves too little mold behind it to cut an insert from (less
  than 15 % of the plate) or a pour hole leaves none: turn **Backing insert** off, use the **Block**
  style where a boss is in the way, or pick another face. Inserts are cut in the order the faces are
  picked: when one takes the place of a later one, leave that later face out; picking it first also
  works if enough mold is then left behind the other. On the **open top** an insert needs thinner
  silicone over the face (a negative offset), as the opening starts one full layer past it. A flat
  face on the **exposed side** takes none, with a floor or without: there is no silicone over it for
  an insert to back.
  Curved faces always follow the face tightly. With **Backing insert** off, the footprint is where
  the extra silicone goes: **Tight** thickens (or thins) it over the face itself; **Rectangular**
  also fills the bounding rectangle round the face out to the same height, on the exact offset,
  stacked outline and smooth layers. It only adds silicone, so the layer over a boss that rises
  inside the rectangle never gets thinner. It needs a flat face and an offset above 0.05 mm (at 0 the
  reply says nothing changed; a negative offset, or curved faces alone, is refused). Where the part
  drops away beside the face by more than the layer, rigid mold reaches under the rectangle's edge,
  and the reply says so. A second note tells where some of that mold looks thinner than 3 mm, which
  may not print or may snap; the look is a coarse one, so take it as a hint. Before anything is
  built, the run is refused where the rectangle would leave under 3 mm of mold round it, would
  thicken the silicone over another flat supported face lower down, or where the picked face lies on
  the exposed side, which has no silicone. A rectangle can also cut mold loose inside the silicone:
  in a pocket, or together with a parting, an exposed side or a second rectangle. That shows only in
  the finished pieces, so they are checked as they are cut, and the run is refused and undone when
  one is loose. Use **Tight** there. A door that comes out in separate pieces gets a note.
- **Retention pegs**: stand on the insert's surface along the face's true normal (on a curve, each
  peg follows its own point's normal) where the insert has material behind the face (a peg in a
  port or in a gap left by projecting geometry is left off). Their tips keep the rule: **normal**
  (2/3 of the silicone's thickness) or **short** (1/2), leaving cover over the part, with **ribs**, a
  flared **head**, or both. The **root** reaches 1 mm into the insert; on a stepped stacked-outline layer the real insert
  surface is measured at each peg (it can sit a cell outside the nominal layer) so the root still
  reaches it. **Peg root** is **clamped** (inside the insert, kept short of a plate's back face) or
  **stake** (plate style: through the plate, across the pocket gap and 1.5 mm into a matching
  clearance hole in the mold body behind it, holding the plate in position before the pour). Optional
  **Finger notch** cuts a round bite in the edge of a flat-face plate to help lift it out. Pegs on
  curved faces need a cylinder, cone, sphere or torus face; other curved faces can be backed with
  pegs off. The stacked-outline method supports flat supported faces only.
- **Peg density**: how close together the pegs stand, centre to centre, and the most one insert
  gets: **sparse** (4.5 peg diameters, up to 6), **standard** (the default: 3 diameters, up to 12) or
  **dense** (2.5 diameters, up to 24). A peg's diameter is 2/3 of its length, 1.2 to 6 mm. Sparse and
  dense keep every peg a diameter clear of the face's real edges, round ones and holes too, and on a
  face with room for more they space the pegs wider, out to the edges: sparse on a big square plate
  is one peg in each corner. A run makes at most 40 pegs, the faces you pick first getting theirs
  first, and each takes 2 to 5 of the 256 host calls a run may make, so a dense run that needs too
  many is refused with nothing changed. The reply gives each insert's pegs (`pegs`), the distance
  between its closest two (`peg_spacing_mm`), and a note when a limit held the number down or pegs
  were left off over a pour hole or vent.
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
  default 6) with the halves. Where only silicone gets into the undercut, there is no rigid mold to make a door
  from: it is left out, and the reply says so.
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
  cut after the ports, so a port in line passes through it). With a **floor over the pour side** the
  part's own face is up against the floor, so the automatic pour hole and vents go through the floor
  into the silicone beside the part. At least 25% of the pour hole has to open into silicone there;
  when no place found gives that much, the run is refused with what to change. Where the part cuts the
  silicone into separate pieces (a cup poured through a floor over its rim, a pocket in the exposed
  face), that pour hole goes to the piece round the part; where no place there takes 25% of it, to one
  where 25% opens into silicone in all, across the rim or inside it. The automatic vents go to the
  piece the pour hole opens into: for an automatic hole the one round the part if 25% of the hole, or
  half of what opens at all, is there, and else, as for a picked one, the piece under the hole's
  middle. Where the pieces can be told apart, the reply names every piece left without a pour hole or a
  vent, with its volume, and says how to fill it, unless it is in a closed hollow of the part, which no
  hole reaches; where they cannot, it says to check each piece. The way it gives can be to leave the
  floor off, and where only the floor holds a part of the mold inside the part, the reply says that it
  then stands loose and has to be held in place for the pour. While the silicone is in one piece, the
  places beside the part are looked for on a grid of 20 by 20 cells over it, which can miss a rim or
  rib thinner than a cell (5 mm on a 100 mm part): the run is then refused, or makes fewer vents or
  none and says so. Pick the pour point and the vents yourself there.
- **Manual ports**: in the tool, pick sketch points or face points for the pour spout and vents to
  replace the automatic placement (manual vents replace automatic vents, manual pour replaces the
  automatic spout); holes go down to the part (leaving a margin above it) or through the mold's
  material plus 1 mm. A point whose hole through the mold would miss the mold is refused. With a floor
  over the pour side they start just below the exposed face instead, so a point over the part is
  refused: pick one on the silicone beside it. A pour hole picked where less than 25% of it opens into
  silicone is made, with a note that it fills slowly. Picked holes that would run into each other are
  refused. The automatic pour hole keeps its funnel clear of picked vents (11.5 mm between centres at
  the default diameters); a run where they leave it no place is refused.
- **Pour & Vents** (the `mold-ports` entry, also on the Mold tab): a stand-alone tool to cut pour holes
  (with a funnel) and air vents after the mold exists, along any world side, at picked sketch or face
  points, through any bodies picked (mold pieces, silicone, ...), either down to a picked part with a
  margin or through the picked bodies plus 1 mm. It shares the same hole cutter as the silicone mold.
- The outline method works from the part's mesh, so at most 16,384 triangles, and takes 10 to 40
  seconds on a part like a corner sweep (a smooth layer of it at high density can take about two minutes
  on SolidCraft 0.74). The offset seldom takes a part made from a mesh, and is
  refused for a mesh that has more than 100 faces as a solid. SolidCraft's offset can also fail on a
  thin-walled part: the 40 x 30 x 12 mm lid with 2 mm walls in `tests/lid.sc` fails at the default 5 mm layer. Automatic builds that
  lid from stacked outlines; with Exact offset picked, set a 3 or 4 mm layer (both work on it).
  Curved supported faces use the exact offset (thickening or
  filling the picked face itself), so they also inherit whatever makes the offset refuse the part.
  Doors are straight boxes pulled one way with a gap; there is no draft or chamfer on them yet. Where SolidCraft
  can't cut a door, the mold is made without it, and the reply says where it locks.

## Support shell

A rigid cradle for a cured silicone mold once the mother mold comes off: it holds the flexible
silicone level on the bench with the pour opening up and clear, and lets it lift in and out
without force.

- **Silicone body** and **attached inserts**: pick the finished `Silicone` body (or another closed
  silicone copy) and, optionally, rigid pieces that stay on it (backing inserts, plates with
  pegs). The shell fits the picked bodies together as one assembly with a clearance; nothing
  picked is changed.
- **Fit**: **Tight** is a one-piece form-fit pocket that the silicone drops straight into along
  the pour side; its rim stops at the highest level where the shape still drops in, so a rounded
  top stays open. **Silhouette** is a one-piece straight-walled cradle from the largest outline
  across the height, for shapes that lock a tight pocket (it holds the widest part and leaves
  space around narrower parts). **Split** makes two form-fit halves that pull apart along X, Y
  or Z: the plane is chosen at the most balanced flat position where each half slides right off,
  every part of its pocket clear of all the silicone it passes, so it can sit off-centre
  where that is what lets a tapered or rounded shape release (for example near the wide base of
  a wedge or sweep corner); the halves are joined with registration keys and bolt ears along the
  seam, and the reply gives the split plane. A split that would leave loose pieces beside the two
  halves is refused. **Automatic** tries Tight, falls back to
  Silhouette, and escalates to Split when the silhouette would be too loose (its narrowest slice
  fills less than 90% of its outline). A Silhouette cradle checks its seat too: if the bottom
  contact patch is under 15% of the outline or the centre of mass sits outside it (a rounded or
  narrow base, or separate feet that are all to one side), the reply sets `stable_seat: false` and notes that the silicone can rock; Split
  gives a form-fit pocket that follows the bottom.
- **Pour side** is any of the six world sides, like the silicone mold: the floor is on the
  opposite side and the rim is open at the pour side. The shell never places or cuts pour holes
  or vents; any ports the silicone already has on its pour side stay exposed. Only `+Z` and
  `-Z` put the base parallel to the XY plane in world coordinates; the reply gives the base side and a note on
  turning the assembly for any other side.
- **Shell**: **clearance** 0.3 mm (0.1 to 1), **wall** 3 mm (2 to 6), **base thickness** 3 mm,
  **foot flange** 4 mm wider than the base (0 to 20), two opposing 8 mm **finger notches** in the
  rim, at its middle or the nearest place where they go straight through the wall and meet no pad (`finger_notches` in the reply counts those that were cut), and external **ribs** for heavy assemblies (automatic: from 150 ml or a span of
  120 mm up; on/off override). The fit follows the silicone's real outer shape with stacked ring
  slabs (20 standard, 32 high density), so it works on both offset and stacked-outline silicones.
  The pocket uses a fine grid tied to the clearance (half the clearance or 0.25 mm,
  whichever is more; down to 0.22 mm on a small body, coarsened only on very large bodies) and marks every grid cell a mesh edge touches, so
  thin fins are kept. The floor gap is exactly the clearance; the reply reports `pocket_grid_mm`
  and `pocket_gap_max_mm` and adds a note when the grid can leave the side gap wider than the
  asked clearance by more than 0.75 mm. Split pads and external ribs follow the shape's real
  extent at their own position and height, so they stay joined to a round or tapering wall above
  the floor.
- **Reply**: shell piece names (`Support shell`, or `Support shell A` / `Support shell B` with
  their pull directions), split plane when split, volumes, bounding boxes, `shells` (every piece
  is checked with `inspect.measure` to be one closed shell, no loose plug), orientation, fit,
  pour side, `stable_seat` for a silhouette, `pocket_grid_mm`, `pocket_gap_max_mm`, approximate
  filament use (solid volume at PLA density, infill uses less), notes and host calls.

## Blow mold

For extrusion blow molding: a tube of hot plastic (the parison) hangs between the open halves,
they close and pinch it shut under the bottle, and air blown in through the neck puts it against
the cavity. Pick the bottle, drawn solid or hollow (shelled, open at the neck), and give its axis,
neck up.

- **Halves** that meet on a plane through the bottle's axis, opening by default the bottle's
  narrower way across, so a flat bottle parts along its wide sides. The neck runs out through the
  top for the blow pin.
- **No core**: a bottle drawn hollow leaves the steel inside it as separate bodies when it is
  cut out, and those are taken out. Their volume is the bottle's **capacity**, given in the
  reply as drawn (to the top of the neck).
- **Pinch land and flash pocket** under the base: the land where the halves pinch the parison
  shut, and a pocket either side of the parting below it, open at the bottom, for the tail. It
  reaches 5 mm past the bottle each side, less where it would come within 1.5 mm of the lower
  bolt holes.
- **Vents** (shallow grooves across one half's parting face), **cooling lines** along the bottle
  behind it in each half, **keys** (one way only) and **bolt holes**, and a **shrink allowance**
  (2% by default).
- The reply gives the plastic in the bottle as drawn, the neck's size and the **blow-up ratio**
  (the bottle's widest across over its neck), with no limit claimed for it: check it against
  your plastic and parison.

It refuses a bottle with its neck at the low end of the axis given, one open through its middle
(a tube), an opening direction along the axis, and a flash pocket deeper than half the wall.

## Vacuum form

For vacuum forming (thermoforming): a heated plastic sheet is drawn over or into the mold and
pulled tight by vacuum. Pick the part, the shape the formed sheet takes, drawn solid, and the way
the sheet comes from (+Z by default).

- **Male plug**: the part on a base, the margin wider all round, so the sheet wraps below the part
  and is trimmed at the base's top; the formed part's inside is exact. Draw the part standing on
  its open side.
- **Female mold**: a block round the part, its top at the part's rim, the part cut into it and a
  floor under it; the formed part's outside is exact. Draw the part open side up. A part with a
  pocket or step in its top would leave a loose piece of the mold in the cavity, and is refused,
  saying where.
- **Vent holes** of the given diameter where the sheet traps air: at the foot of every wall and
  the bottom of every pocket, read from a height map of the surface the sheet lies on, at least
  the given spacing apart, straight down through the base, to print or drill.
- **Draft check**: the area of walls steeper than the least draft given, and of faces that lean
  over (undercuts: down-facing on a plug, up-facing in a cavity), with where the largest is.
- **Webbing**: where the sheet must reach down into a gap deeper than the webbing ratio times its
  width, it may fold into webs; the reply lists the places.
- **Webbing breakers** (a male plug only, off by default): a tapered post in each webbing place,
  centred across the gap on its floor, 0.6 of the valley's depth tall, as wide at its foot as half
  the gap or as the level floor allows (2 mm at least), tapering to 0.4 of that. The sheet is drawn
  down onto it instead of folding across the gap; the formed part gets a matching dimple there. A
  vent under a post is left out. A gap with no level floor wide enough is said so in the notes; a
  female mold is refused (help the sheet into its corners with a plug assist instead).
- **Bed**: give your former's forming area and most depth, and a mold that doesn't fit is refused
  with both sizes.

The draft, vent size and spacing, webbing ratio and shrink are yours to set for your sheet and
former: no number here is claimed as a rule for a material.

## Sand frames

The two wooden frames for casting in sand: the **drag** below and the **cope** on top, open at the
top and bottom, sized round the pattern or part. Up is +Z.

- **Sand** round, above and below the part (2 in each by default, our choice). The inside goes up
  to the next 1/4 in, and each frame to the next standard board, 1 x 4 to 1 x 12 (dressed dry
  sizes from the USDA *Wood Handbook*, Agriculture Handbook 72, 1974, table 5-5, page 5-12).
- The frames **meet** where the part is widest, halfway up it, or at a height. Finding the widest
  place reads the part's triangles, at most 16,384; for a more detailed part choose one of the
  other two, which work without this limit.
- **Sand grooves** round the inside of each frame, so the rammed sand has something to grip.
- **Locks** on the two ends: a long block on the cope drops between two blocks on the drag. One
  lock is off center and narrower than the other, so the cope does not close turned end for end.
  The locks do not stop a quarter turn: match the letters. **Screw holes** through them, if you like.
- Or **two round pins** in place of the locks: tight in the drag, a round hole and a slot in the cope. The
  slot takes up what the pins' distance is off, so any cope and any pattern board fits any drag. Two pins of
  12 mm and a hole and a slot are one founder's practice ([pins](https://youtu.be/cX2u6S5qV3Q?t=52),
  [slot](https://youtu.be/TEcmhvR2tOE?t=1376)); the second pin is thinner, our choice, so the cope does not
  close turned end for end.
- The frames are marked **C** and **D**: keep both letters on the same side. The result
  gives the **cut list** and how much **sand** to have ready, 10% spare included.
- The frames hold only the sand. **Metal must never touch wood**, so keep enough sand on every
  side; the tool does not check how much a metal needs. Clamp or weight the frames before pouring.

## Sand core

For one straight round hole right through a part to be cast in metal. Pick the round wall inside
the hole.

- **The core**: the hole's cylinder, in place in the part, with a **core print** at each end: the
  part of the core that sits in the mold. **Taper** (0 by default) makes one end thinner. The wide
  end keeps the hole's diameter, so the metal a taper leaves in the hole can be machined away.
- **Core print length**: by default from the US Navy *Foundry Manual*, NAVSHIPS 250-0334 (1958),
  table 3. The manual says there are no fixed rules for core prints, so change it if you know better.

  | Core diameter | Print at each end |
  |---|---|
  | up to 1 1/2 in | 2 in |
  | 1 1/2 to 2 in (not in the table, our choice) | 2 in |
  | 2 to 5 in | the core's diameter |
  | above 5 in | 6 in |

- **A flat on one print**, so the core goes into the mold one way only. It faces down (-X for an
  upright hole).
- **The core seat**: a see-through body, the core grown by the **core print clearance** (0.2 mm, our
  choice). The tool does not cut the mold. Use Combine, Cut with the seat on each mold half, and
  keep the tool for the second half. The seat also takes out the mold's own material in the hole.
  Split the mold through the core's axis, and make it reach past the part by more than the print
  and its clearance.
- **The core box**: two halves split along the core's axis, beside the design, with the casting
  mold's keys and bolt holes. **One end is open**: pack the sand in there and strike it off level.
- **Vent channel** (off by default): a channel through the whole core for the gas from the hot core.
  The box gets a hole in its closed end for a rod: put it in before you pack the sand, pull it out
  before you open the box.
- The result gives the core's volume and its **length to diameter** between the prints. A long thin
  core can bend or break. The tool has no limit to check this against.
- **How hard the metal lifts the core**, in grams, for aluminum, iron or steel, and brass or bronze: the metal
  it pushes aside between its prints, less its own sand. Only the sand over the prints holds it down. A core
  held at one end only tips up; the tool makes a print at both ends, and refuses a blind hole.
- **Core hardening**, with CO2 or dried in the air, says which sodium silicate to use: Type N or plain
  water glass generally does not set with CO2. The result gives the **amounts to weigh** for aluminum
  and for brass or bronze, 10% spare included, from the core's volume and your **packed sand density**
  (1.6 g/cm³ by default, our choice), and a **job sheet** with the steps and the safety lines. The help
  page, [Sand cores: which binder](docs/sand-core-binder.md), has the sources.

## Sand pattern

What you press into the sand to leave the shape that the metal fills. Pick the finished part and the
metal. Up is +Z, and the pattern is drawn out of the sand along Z.

![A split pattern with its dowels and core prints, and both halves on one board between the Sand frames](docs/sand-pattern.png)

- **Larger for the metal**, because metal shrinks as it cools. Per foot: cast iron 1/8 in, steel 1/4,
  aluminum 5/32, brass and bronze 3/16 (table 10-1, page 303), or type your own. **Extra metal** on the
  faces you pick, to machine later (0 by default; the dialog gives the amounts of pages 289-290). Rounds
  beside such a face go along with it. Where the part is split at the face that gets the metal, the pattern
  stays one piece with its flat back at the split.
- **Split** at a flat height: where the part is widest, halfway up, or at a height, as in Sand frames.
- **Draft**, a slight slope, on every upright flat or round wall: at least 1 degree outside (page 304),
  and 2 inside, as the book asks for more there without a number, so 2 is our choice. It only adds metal,
  and both halves grow the same at the split. Rounds next to such walls come off and go back on. A wall
  that can't get draft is **named, with the reason**.
- **A shape that locks in the sand is refused**, with the places, and a height that works if the tool
  finds one.
- **Core prints** for one straight round through hole that lies level in the split. They fit the core that
  Sand core makes: the tool leaves a hidden body, *Part for Sand core*, to run it on.
- **The sand you ask for is what is left** round the finished pattern, on all six sides. The pattern is larger
  than the part, so the job sheet gives slightly larger numbers to type in Sand frames.
- **Two loose halves**, with two dowels of different sizes as far apart as they go (page 341), so they close
  one way only, with at least 2 mm of pattern round each hole (our choice). Or **both halves on a board** that lies between the Sand frames.
  The board has a notch for each of the frames' locks, or, for frames with **two pins**, one round hole and one
  slot. The board's size comes from the frames' own numbers. Pins do not stop a board that lies wrong side up,
  so this one has a **D** cut in its drag side: that side goes to the drag.
- The result has a **job sheet**: what to print or mill, how to set Sand frames and Sand core, the sand to
  have ready, the steps in order (vents, a trial closing, blow out, look down the sprue, close), where thin
  sand between two faces needs a vent, and the warnings.

**Pouring patterns, for small aluminum parts in green sand only.** Each is a choice, off by default, and each
size is a starting value to change. For another metal, or a part above 2 kg, the tool says that it has no
numbers. "One founder" is one person's public videos, with no second source; "manual" is the US Navy *Foundry
Manual*, NAVSHIPS 250-0334 (1958), [this part of it](https://legacy.maritime.org/doc/foundry/part2.php).

![A ball's pattern on a board for frames with two pins: the sprue under its basin and the feeder stand on it, the gate leads to the runner on the other side](docs/sand-pouring.png)

| Pattern | Starting value | Source |
|---|---|---|
| **Sprue**, a loose piece, thin end down | 8 mm at the foot, 13 mm at the top | [one founder](https://youtu.be/m6W71s-cd_0?t=248); thinner toward the casting: manual, page 95 |
| **Basin** on the sprue, with a low ridge before it | 32 mm wide, 30 mm deep, ridge 7.5 mm above the floor | [one founder](https://youtu.be/m6W71s-cd_0?t=504); its length is our choice |
| **Runner** in the drag, below the gates and past the last one | 3 times the sprue foot's cross-section | below and past: [one founder](https://youtu.be/99n1fDkBEPw?t=279); 1:3:3: manual, page 96; 12 mm deep, 25 mm past: our choice |
| **Gates** in the cope, 0 to 4, on the side you pick | together 3 times the sprue foot's | manual, page 96; 6 mm thick, 20 mm long: our choice |
| **Feeder** on the thickest place, a loose piece | 1 1/2 times as wide as the place is thick | [place](https://youtu.be/XrIK-8stoiE?t=1084): one founder; width: manual, page 101. The result says when it is lower than 1 1/2 times its width (page 100) |

Runner and gates need the board, which holds them in place. A side where a gate would meet a **core print** is
refused, because the core would close the gate; the tool names the sides that work. A gate that is only
partly in front of a wall also fills the recess beside it: the result says where, how much metal that is, and which
sides are free of it. Leave more sand round them: the job sheet gives the
sand to set in Sand frames, with a hidden body, *Part for Sand frames*, that is as wide as all of it.

The other pages are those of the US Navy course *Patternmaker 3 & 2*, NAVTRA 10578-C (1973). **Not made:**
vents, and for other metals and larger parts sprue, runner, gates and risers: cut them in the sand by hand.
The result names a place that is much thicker than the rest, which may need a riser. The tool computes no flow
and no filling time, and gives no pouring temperature. **Nobody has cast from one of these patterns yet.**

## Shell mold

For **cold rotocasting**: a measured charge of resin goes into the closed shell, which is turned until
the resin has set on its walls and leaves a hollow part. Only the part's outside is molded.

- **The part** is drawn solid, or with a closed hollow, which is ignored (the reply says so). A part
  that is open, like a cup or a tube, is refused: close its opening or fill it first. So is one with
  a separate piece loose in its hollow.
- **The shell**: the part's outside grown by the **shell wall**, its outer edges rounded, split in two
  at the **parting plane**: where the part is *widest*, or *at a height*. It opens along X, Y or Z.
  A height that leaves the cavity closed inside one half is refused: choose another one. This is
  measured on the finished halves. A height that only just cuts into the part is not refused, and
  opens the cavity only a little.
- **The flange** stands out round the shell by the width you choose, with **alignment keys** on three
  sides (the first one square, the rest round, as in the casting mold) and a **bolt hole** at each
  corner. Each half's flange is as thick as the shell wall, or more where the keys need it (4.7 mm for
  the 6 mm keys).
- **No vent or fill hole**: the tool makes neither yet, so the only way into the cavity is between the
  two halves.
- **The charge**: how much resin to pour in, in cm³ and grams, for the finished wall thickness and the
  resin's density. It is measured from the part's shape: everything nearer to the surface than the
  finished wall. Take it as **within about 5 %** of an even wall. (On 18 shapes worked out by hand, from
  a 4 mm rod to a 300 mm cube, with walls of 0.5 to 5 mm, the most it was off is 1.2 %.) Places thinner
  than two finished walls come out solid, and that is counted. It leaves out what stays in the mixing
  cup. Cast one part, weigh it, and correct from there. A wall that leaves no hollow, or next to none
  (under 5 % of the resin), is refused. So is a wall too thin to measure on a very large or detailed
  part: on a 300 mm cube, under 1.45 mm. The message names a wall only when the tool has measured that
  it works; when a short search finds none, it says which way to go, without a number. It calls the part
  too thin for a hollow casting only when 0.2 mm, the least you can ask for, was measured to leave no
  hollow either. The density starts at
  1.05 g/cm³, the value for Smooth-Cast 65D in Smooth-On's *Technical Reference Chart, Urethane
  Plastic*: type in your own resin's.
- **Checks**: undercuts and draft, as for the casting mold. **Lay out for printing** turns the top half
  over beside the bottom one.

## Color amounts

A job sheet, not a mold: **Color Amounts** (the `color-amounts` entry, on the Mold tab) measures
the part and says how much resin to mix for a number of pieces, with 10% extra, and how much mica,
dye or metal powder goes in, with the source of each number. Metal powder takes room the resin
would fill, so there is less resin. It changes nothing in the design. The help page,
[Adding color, and mold release](docs/color-and-release.md#color-amounts-in-moldcraft), says how
to use the color and what is safe; your own resin's data sheet wins.

## Mold base

**Mold Base** (the `mold-base` entry) makes the plates, risers, guide pins and clamping screws of a mold base,
with sizes that you can change afterwards. MoldCraft brings no catalog: the sizes come from your own table,
or you type them. The default sizes are made up.

1. **Table of sizes**: copy your table with its line of column names and paste it. Then choose a **Size**, a row
   by its name. In mm, with places from the middle of the mold, X along its length:

   | Column | Means |
   |---|---|
   | `Size` | the name of the row |
   | `Width`, `Length` | of all plates |
   | `X GP`, `Y GP`, `Pin 25` | the guide pins: places and diameter |
   | `UAS-X1`, `UAS-X2`, `UAS-X3`, `UAS-Y` | the clamping screws. X2 and X3 empty: 4 screws. X2 is 0 and X3 filled: 6. X2 with another value: 8 |
   | `Stripper Plate`, `Support Plate` | their thickness; if a column is there twice, the first one counts |
   | `End` | the last column, with something in every row: it ends the row if the paste loses its line breaks |

   Other columns are not used, and the reply names them.
2. **List of thicknesses**: the plates you can get, as columns `A`, `X-1`, `B`, `Riser` and `End`. Then pick each
   thickness from its list, or type it.
3. **Stripper plate**, **Support plate** and **X-1 plate** are switches, all off at first.

SolidCraft keeps the tables on your computer, so for the next mold you only choose. Switch **Keep the tables** off
to forget them.

- Each size is a parameter in the parameter table, group **Mold base** (`mold_width`, `plate_a`, `riser`,
  `guide_pin_dia`, `screw_x1`, ...). Change one, and the plates and holes follow. The tool is not needed again.
- The guide pins and screws have places of their own: they do not move when the plates get bigger.
- A size that can't work makes a sketch named **CHECK ...** fail in the timeline, and the name says
  what is wrong. The body you see then can be wrong too, so look there after a change.
- Not in it yet: ejector plates, return pins, bushings, the guide pin that is moved so that the mold closes one way
  only, clamp plates wider than the mold, and the screws between the top clamp plate and the A plate.
- One base in a design. The number of screws and the switches are fixed once it is made.

What could follow it: [the plan](docs/mold-base-plan.md).

## Bolts & base

For a finished mold in two halves, from **Silicone Mold** or **Casting Mold**. **Bolts & Base** (the
`bolts-base` entry, under **Plastic & resin molds**) adds to it:

- **Bolts** across the parting: pairs of lugs on two opposite sides, where the wall behind them is whole.
  Their backs slope at 45°, so each half still prints with its parting face up, with room for a washer
  and a socket. A half has to be as thick as a lug beside the parting (6 mm for M4), clear of the base's rim: on
  one that is thinner the run is refused, and the message says how low the rim has to be or which bolt fits.
- **Base plates**, on one end or both. The mold sits in a rim and bolts down, with the bolt heads sunk into the
  base. The rim (and the ridge, if it is that low) has gaps where a rod comes out low in the mold's side, and where the heads and nuts of a level
  parting's bolts need the room. A door down at the base comes out only once the base is off. Where the silicone comes out at that side, a ridge on the base fits a groove cut in the mold,
  and in any door or insert that comes down to the base: put a thin bead of plasticine or sealant in it. Take both ends for a mold you turn over: one to pour the
  silicone on, one to cast on.
- **Holes for rods**, when you pick the part: one in line with each plain round hole straight through it,
  through the mold, the silicone and the base. Threaded holes get none. Holes as wide in one line share a rod. Holes whose rods would run into each other
  get none, and the reply says so. A rod holds the part in place while the silicone cures, and
  forms the hole in the casting. Coat it with release agent, and pull it before you open the mold.

Leave **Mold pieces** empty to take `Mold top` and `Mold bottom` with their doors and inserts, and
`Silicone`. Add any pour holes and vents first, and lay the halves out for printing afterwards: they have to
be closed. The reply gives the bolts' and rods' numbers and lengths. It changes the halves themselves, in one undo
step. Run it once per mold, for everything you want: a second run is refused. When a base covers a pour hole or
a vent, the reply says so: leave that base off while you pour.

It works on more than silicone molds: a casting mold with a thinner wall or steel core pins, a pour box split in
two, a sand core's box. [Where else they fit](docs/reusable-features.md) goes through every tool.

The base, its ridge and the rods are ideas from
[Mould Maker](https://github.com/Mechmoth/solidcraft-mould-maker) by Mot.

## Round mold

For parts that are round about one axis and poured through one open face: bowls, planters and rings in
concrete or plaster. **Round Mold** (the `round-mold` entry, under **Plastic & resin molds**) makes:

- a **jacket** round the outside, in 2 to 16 sectors that pull off sideways, with flanges to bolt
  them together;
- a **plate** on the far side with the plug that fills the hollow. When it is too big for the printer it
  is split halfway between the jacket's joints, so each jacket sector is bolted to the plate pieces on
  both sides of a split.

Pick the part and its **Pour side**: the flat face you pour into, which for a bowl is its foot. Give
your printer's size, and the tool takes the fewest pieces that fit it and come off the part (or set
**Jacket sectors** yourself, an even number). If no count fits standing up, it takes pieces that fit lying on the
flat face of a joint, and says so: those want supports in the hollow. Bolt and dowel holes go through every joint; the reply says how
many bolts, how long, and how much the mold holds.

To pour, turn the mold over so that the plate is down. The bolts stick out under it: stand it on blocks.
Seal the joints from outside with tape, clay or a thin bead of sealant. Take the jacket off first, then lift the
plug out. Use a release agent: a hollow with straight walls grips the plug, and the reply says when yours has them.

**Not for molten metal**: the mold is printed plastic. A big pour of resin can get hot enough to soften it too.

Some parts are refused before anything is made: a part whose outside or hollow would hold a piece on
(the message says where), one with a hole through its side, and one too shallow for the bolts through its
joints (under about 25 mm deep with M6 bolts and 8 mm flanges): the message says which smaller bolt fits, or to
clamp the joints.

Finding the radius that parts the jacket from the plug is from
[Mould Maker](https://github.com/Mechmoth/solidcraft-mould-maker) by Mot; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Example: a sand casting set

![The mold opened, with every piece labeled: cope and drag, core, casting, pattern halves and core box](docs/pipe-spool-set.png)

The cast iron pipe spool of the US Navy course *Patternmaker 3 & 2*, NAVTRA 10578-C (1973), figure
14-2, pages 368-369, with all its mold's pieces in [one design](tests/pipe-spool-set.sc), made with
**Sand core** and **Sand frames**. **It is not ready to pour**: sprue, runner, gates, risers and
vents are missing. The order of work: ram the drag, turn it over, ram the cope, draw the pattern, set
the core, close. [The pieces, the numbers and their sources](docs/pipe-spool-set.md).

A smaller one: [an axe head with a sand core](docs/axe-head.md) for its oval eye, for decoration. **Sand pattern** and
**Sand frames** make its pattern and frames; its core and core box are drawn. Nobody has cast it yet.

## Use it

Install the latest release from **Preferences › Plugins › Install from URL…** with
`Cyber-Tec-3D/solidcraft-mold` (SolidCraft then offers updates), or install
`solidcraft-mold.zip` with **Install plugin…**. Select the part and choose a tool on the **Mold**
tab (or **Plugins › MoldCraft**).

From an agent or a script, the entries are `solidcraft-mold.casting-mold`,
`solidcraft-mold.injection-mold`, `solidcraft-mold.silicone-box`,
`solidcraft-mold.modular-box`, `solidcraft-mold.silicone-mold`, `solidcraft-mold.mold-ports`,
`solidcraft-mold.sand-frames`, `solidcraft-mold.sand-core`, `solidcraft-mold.sand-pattern`, `solidcraft-mold.shell-mold`,
`solidcraft-mold.mold-base`, `solidcraft-mold.round-mold`, `solidcraft-mold.bolts-base`
and `solidcraft-mold.check-part`; their fields are in `plugin.json`.

**Your first mold?** [What we wish we had known](docs/first-mold.md): short tips from real tries with silicone,
sand casting and small injection molds. [Example parts](docs/examples.md): one for each kind of mold,
with the settings and the numbers to expect.

## Limits

- Silicone box, **Projected prism**: separate projected outlines are refused before editing,
  because they would make disconnected boxes; choose Square, or orient or join the part so it
  projects to one outline.
- The prism is traced on a grid: the silicone and wall are at least what you asked for, and
  filled narrow gaps or concave corners can add material beyond the nominal thickness. If the
  part is too large for the grid (a cell over a quarter of Silicone thickness or over 2/5 of Box
  wall), the refusal names the limit: choose Square, or increase Silicone thickness if the
  silicone limit was hit, increase Box wall (or reduce Silicone thickness) if the wall limit was
  hit, or both if both were.
- Gaps narrower than Box wall between cavities are closed into one cavity, so no thin webs are
  left.
- A body with many separate outlines whose prism would exceed the run's 256 host calls is refused
  before editing: choose Square or simplify the part.
- The modular box uses one kit per layer (each layer needs its own four corners) and the blocks
  go in pairs: one layer of the BBDINO kit makes sides of up to 177.2 mm square (or longer
  rectangles), so a bigger part is refused with what to do instead. The walls are plain bodies of
  the right size, not printable copies of the kit's pieces. A part with about a thousand separate
  hollows underneath (961 worked, 1,024 did not) stops the run: SolidCraft can't cut it out.
- Several cavities are copies of one part (or one each of up to 4 parts), gated on their -v sides
  (-Y opening along Z). Side actions leave by the layout's outer sides only.
- The curved parting is found on up to 36 rays round the part: very spiky outlines are followed
  roughly. Check the undercut report.
- The sand frames are for wood: they are not checked against a 3D printer's size. The sand is not
  made as a body, so **Pour & Vents** has nothing to cut there: the sprue, gates, risers and vents
  are yours to make in the sand, or, for a small aluminum part, with Sand pattern's pouring patterns.
- A sand core is for one straight round through hole a run, ending on flat faces square to it.
  Blind, stepped, chamfered or slanted holes are refused, and so are core prints that would run
  into the part, and a part that sticks into the hole. A side hole or groove inside the hole is not
  formed by the core; the reply says so.
- The smallest hole a sand core is made for is 0.67 mm across: in a thinner core the flat can't stop it
  going in the wrong way.
- The sand core adds no shrink allowance: scale the part first if the metal needs one. It makes no
  sprue, gates or risers, and does not check the core's strength.
- Bolts & base needs a mold whose outside is square to the axes, in two halves that meet on one flat
  parting; its pieces must be under 16,384 triangles. A low mold may have no room for bolts to the base
  beside those across the parting: the rim holds it then, and the reply says so. The base doesn't fill
  an open top down to the silicone.
- The round mold is cut from one round block, so a part that flares out gets a thick jacket at its narrow
  end. It adds no draft or shrink allowance, doesn't check that the wall holds the weight of the pour, and
  has no core pins for side holes. The plate isn't cut into rings, so a very big one can still be too
  big for the printer. On the outside, undercuts that lean less than about 2° (more on coarse curves) are let by;
  the hollow may get 0.3 mm narrower on the plug's way out (more on coarse curves).
- A sand pattern splits flat and is drawn along Z only. SolidCraft adds draft only to exactly upright flat
  and round walls: one that leans a little, or is curved another way, keeps its slope and is named. So is one
  that runs into a round that SolidCraft did not make itself (from an imported file), and one that SolidCraft
  can't tilt because of what is beside it. The part may have at most 2,000 faces, 3,500 edges and 16,384
  triangles; a finely curved one is read more coarsely to stay under that.
- A sand pattern's extra metal goes on flat faces and round walls. It is refused, with the place and what to do,
  where it would close a gap or a hole or run over a low step beside the face whose top is not picked too, on an
  inside round smaller than the metal is thick, and where SolidCraft can't do it beside slanted or curved faces
  that run smoothly into each other. On a free-form side, or a round end that is picked without the sides it runs into, that wall gets no
  draft and is named. A round that no longer fits comes out smaller, and the reply says so.
- A sand pattern can't have a **pocket that opens at the split**, as in a pan or a cover split at its rim: its
  sand would have to hang from the other half, and the tool refuses that. A pocket that opens away from the
  split works, if the outside walls do not get wider toward its mouth.
- A sand pattern makes no **odd-side block** (a bed that holds a part whose parting is not flat while the drag
  is rammed): the pattern itself splits flat only. It needs a parting surface that follows the part, both
  halves split and given draft along it, and only then a block cut to that surface.
- The shot numbers are estimates: the clamp force uses the pressure you give, not a flow
  simulation.
- Sand Pattern, Sand Core, insert molding and a changeable core need a solid: run Convert Mesh on a mesh first.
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
- The shell mold is for cold rotocasting only, not heated rotomolding. It takes one part, splits on a
  flat plane, and has no feet or frame mounts.
- The shell mold calls a part open when over a third of the space it takes up is air closed in on
  most sides. A hollow with even a small opening is refused, and so is a thin ring; a shallow recess
  is molded as drawn.
- SolidCraft can refuse to grow an awkward part by the shell wall, which stops the run and
  changes nothing: try a thinner wall, or simplify the part's smallest details.
- The charge assumes an even wall. Real ones come out thicker in corners and where the resin pools.
- A run may make at most 256 steps in SolidCraft, so big combinations (many cavities, a mold base
  and side actions with a parting that follows the outline) can be refused: the message says
  what to drop (a flat parting is the cheapest).

## Build and test

See [AGENTS.md](AGENTS.md). Before you add to a tool, see [what the tools can share](docs/reusable-features.md).

## Licence

MIT or Apache-2.0, at your option.
