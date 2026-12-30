# What MoldCraft's tools can share

MoldCraft has one tool for each kind of mold, and most of them solve something the others need too. This page
lists every feature that isn't tied to one kind of mold: what it does, which tools have it, where else it would
help, and the code to reuse. Read it before you add something to a tool.

It covers the sixteen tools in 0.24.0, and two that aren't released: **Round Mold** and **Bolts & Base**,
which came out of the [Mould Maker](https://github.com/Mechmoth/solidcraft-mould-maker) work.

- [Which tool has what](#which-tool-has-what)
- [The features, by job](#the-features-by-job)
- [Tool by tool: what each has to give, and what it could take](#tool-by-tool-what-each-has-to-give-and-what-it-could-take)
- [Bolts, bases and rods in every tool](#bolts-bases-and-rods-in-every-tool)
- [For the code: what to reuse](#for-the-code-what-to-reuse)
- [What to do next](#what-to-do-next)

**"Could use it" is an idea, not a promise.** Nobody has built or tried those, except in the section on bolts and
bases, where **Works** means it was run on a sample mold.

## Which tool has what

From each tool's dialog and code. **Yes**: it has it. **-**: it doesn't, and might use it. Empty: it makes no sense there.

| | Keys | Bolt holes | Shrink | Undercut check | Draft check | Frees undercuts | Laid out to print | Amount to mix or fill |
|---|---|---|---|---|---|---|---|---|
| Casting Mold | Yes | Yes | Yes | Yes | colors only | - | Yes | **-** |
| Injection Mold | Yes | Yes | Yes | Yes | Yes | Slides, lifters | Yes | Shot, clamp force |
| Silicone Box | - | - | - | | | | - | Silicone |
| Modular Box | | | - | | | | | Silicone |
| Silicone Mold | Yes | - | - | Yes | | Doors, inserts | Yes | Silicone |
| Support Shell | Yes | Yes, in ears | | Yes, for the drop-in | | Splits | - | Filament |
| Blow Mold | Yes | Yes | Yes | - | - | | - | Capacity, plastic |
| Vacuum Form | | | Yes | Yes | Yes | | | |
| Sand Frames | Locks | Screw holes | | - | - | | | Sand |
| Sand Core | Yes | Yes | - | | | | | Sand, binder |
| Sand Pattern | Dowels | | Yes, by the metal | Yes | Adds the draft | | | |
| Shell Mold | Yes | Yes | - | Yes | Yes | - | Yes | Resin |
| Round Mold | Dowels | Yes | - | Yes, per piece | | More pieces | - | Pour volume |

Check the Part, Pour & Vents, Color Amounts and Bolts & Base work on a mold or part that is already there, and Mold Base
makes plates without a part, so they aren't in this table.

## The features, by job

### Reading the part

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **A mesh as the part** (STL, OBJ, 3MF), made into a solid, reduced if it is too fine, with clear refusals and a word when its size looks like a wrong unit | Casting Mold, Injection Mold, Blow Mold, Vacuum Form, Shell Mold, Round Mold, Modular Box; the Silicone Mold without the reducing and the unit | Sand Pattern, once it can do without picked faces | `mesh_part::Ready` for one part (`read`, `copy`, `tell`), `casting::prepare` for several |
| **Several parts in one mold** | Casting Mold (any number), Injection Mold (up to 4) | Silicone Box, Shell Mold | `casting::prepare`, `slots::Slot` |
| **A part inside a turned or moved component** | All that read the mesh | | `host::part_mesh` |
| **Find a round hole** from its wall, and check it is straight and open | Sand Core. Bolts & Base finds all plain holes for rods | A core pin in Casting Mold, an ejector sleeve or core pin in Injection Mold | `sandcore::find_hole`, `check_ends`; `bolts_base::rods` |
| **Ask Moldability about the part first**, and tell its findings in the notes | Check the Part; Casting, Injection, Silicone and Shell Mold | Blow Mold, Vacuum Form, Silicone Box, Round Mold | `check::Check`, with `check::seen_flat` for a flat parting |
| **Tell a hollow part from an open one** | Shell Mold | Blow Mold (it needs the neck open), Color Amounts (a closed hollow) | `shell::open_share`, `surfaces` |
| **Outline of a picked face**, flat or curved | Silicone Mold | Injection Mold (text or a logo as the changeable core's region) | `silicone_mold::face_outline`, `curved_patch` |

### Where the mold opens

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **Widest section**, halfway, at a height, or at a picked face | Casting, Injection, Silicone Mold; Shell Mold and Sand Frames without the picked face | Shell Mold, Sand Frames: the picked face | `casting::flat_parting`, `plan::parting_height`, `survey::Survey` |
| **A parting that follows the outline** | Injection Mold | Casting Mold, for a part whose widest line isn't level. It costs 3 host calls a ray | `parting::Outline` |
| **Refuse a parting that seals the cavity** in one half, with a height that works | Casting Mold; Shell Mold measures the finished halves | Silicone Mold's rigid mold | `casting::closed_at`, `closed_inside`; `shell::opening` |
| **Six directions**, not only three axes | Silicone Box, Silicone Mold, Support Shell, Pour & Vents | Casting Mold, Shell Mold, Vacuum Form | `ports::Direction`, `pourbox::Frame3` |
| **A second cut**, for more pieces | Silicone Mold; Round Mold cuts in sectors | Casting Mold, and any mold too big for the printer | `silicone_mold` (in `make`), `round_mold::split` |

### Freeing what locks

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **Say where a half locks**, and on which side | Casting, Injection, Shell, Silicone Mold | Blow Mold: a handle or a deep panel can lock | `features::undercut_report`, `parting::undercut` |
| **A close look at one undercut**, 0.05 mm fine, against the mold's own parting | Casting, Injection, Silicone and Shell Mold, for Moldability's findings | Any undercut report: the usual grid can miss a small hook | `look::look` |
| **Group the locked places** into blocks to free | Injection Mold, Silicone Mold | Casting Mold, Shell Mold | `layout::trapped`, `one_opening_each` |
| **A piece that slides out sideways** | Injection Mold (slides with angle pins), Silicone Mold (doors by hand) | **Casting Mold** and **Shell Mold**: doors, as they open by hand | `silicone_mold::door_regions`, `cut_piece_with`; `layout::clear`, `through_a_wall` |
| **A piece that comes out inward** | Injection Mold (lifters), Silicone Mold (loose inserts) | Casting Mold: a loose insert | `silicone_mold::cut_piece` |
| **Do two moving pieces run into each other** | Injection Mold | Silicone Mold's doors, Round Mold's sectors | `slides::meet`, `clash` |
| **Swap one detail**: a block for a text or logo | Injection Mold (changeable core) | **Casting Mold** and **Silicone Box**: a name plate mold with a new name each time | `core_block::plan`, `make` |

### Lining up and holding together

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **Keys that fit one way only** (first square, rest round) | Seven tools | Silicone Box split in two | `features::keys`, `plan::key_positions` |
| **Keys left out** where a port or door takes the wall | Silicone Mold | Casting Mold, once it has doors | `plan::key_candidates`, `silicone_mold` |
| **Corner bolts, with a check of the wall** | Casting, Shell, Sand Core; Blow and Injection place their own | | `features::bolts`, `plan::check_wall` |
| **Lugs, base plate, sealing ridge, rods** | Bolts & Base, on a finished mold | [Its own section](#bolts-bases-and-rods-in-every-tool) | `bolts_base` |
| **Guide pins, one off the pattern** | Injection Mold (base and holder); Round Mold has dowels | Blow Mold for a metal mold | `base::plan`, `holder::plan` |
| **A frame made once, with inserts that change** | Injection Mold (holder) | Casting Mold and Blow Mold: print only the cavity | `holder::plan`, `make` |
| **Pry slots** | Injection Mold's holder and two blocks | **Casting Mold**, Shell Mold: resin glues halves together | `holder::plan`, `two_blocks::plan` |
| **Finger notches** | Silicone Mold (on inserts), Support Shell (in the rim) | Bolts & Base's plates, Round Mold's plate | Two different cuts: `silicone_mold::cut_finger_notch`, `support_shell::plan_notches` (on `main` since #83) |
| **Ribs on a tall wall** | Support Shell | Silicone Box: a tall printed wall bows under silicone | `support_shell::add_ribs` |

### Filling and venting

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **A spout with a funnel** at the highest point | Casting Mold, Silicone Mold; Pour & Vents where you pick | **Shell Mold**, which has no way in but the parting | `plan::spout_column`, `ports::cut_port` |
| **Vents at the high points** | Casting Mold, Silicone Mold | Shell Mold | `plan::vent_columns_allowed` |
| **Vents at low places**, for a sheet pulled down | Vacuum Form | Blow Mold: trapped air at the panels. The two vent searches aren't duplicates: one looks for tops, one for lows | `vacuum::surface`, `vent_places` |
| **Shallow grooves in the parting** | Blow Mold, Injection's two blocks | **Injection Mold**'s ordinary inserts, Casting Mold | in `blow::make`, `two_blocks::cut` |
| **One sprue and runners** for several cavities | Injection Mold, balanced; Casting Mold, simple | Casting Mold: the flow lengths | `layout::Layout`, `feed` |
| **Which pocket has no hole** to fill it | Silicone Mold | **Casting Mold**, for a part that cuts its cavity in two | `ring::RegionMap` |
| **Holes that would meet** | Silicone Mold | Pour & Vents, Casting Mold | `silicone_mold::holes::holes_that_meet` |
| **Cooling lines** clear of pins and screws | Injection Mold, Blow Mold | Vacuum Form in metal | in `injection`, `blow` |
| **A channel that follows the part** at a set distance, for printed pieces | Injection Mold (conformal cooling) | Blow Mold, Vacuum Form in printed metal | `conformal::rows`, `path` |
| **Fan and tunnel gates** | Injection Mold | | `gates::fan`, `tunnel` |

### Growing and shaping

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **Shrink allowance** about the part's middle | Casting, Injection, Blow, Vacuum Form, Sand Pattern (by the metal) | Shell Mold, Sand Core, Silicone Box and Silicone Mold (the casting shrinks) | `casting::shrink`, `prepare` |
| **Grow a part evenly**, with a second way when SolidCraft refuses | Silicone Mold | **Shell Mold**, which stops with a raw error on such parts | `silicone_mold::grown_by_outline`, `outline::layer_slabs` |
| **Know what the round offset refuses** before asking for it | Silicone Mold | **Shell Mold**, for the parts that end it with a raw error | `offset_guard::refused`, `least_layer` |
| **The part's shadow, grown** | Silicone Box, Silicone Mold, Support Shell | Casting Mold: a block that follows the part saves plastic | `outline::prism_box`, `prism` |
| **A hollow-free copy** of a part | Shell Mold | Silicone Box, Vacuum Form | `shell::solid_of` |
| **Flat areas less a clearance** | Silicone Mold | Ejector pins, key and lug places | `keepout::above`, `mask` |

### Does it fit the machine

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **3D printer**, turned on the bed | Round Mold | Every printed mold | `printbed::over_upright` |
| **Former's bed and depth** | Vacuum Form | | `vacuum::fits_bed` |
| **Press**: size, height, opening, shot and force, each with its source | Injection Mold | Blow Mold: clamp force from blow pressure and area | `press::check`, `layout::projected_area` |
| **Boards you can buy**, with a cut list | Sand Frames | Silicone Box from board or sheet | `flask::layout`, `board` |
| **A kit you own**, the fewest pieces | Modular Box | | `modular::layout` |
| **Blocks to saw and holes to drill**, from one corner | Injection's two blocks | Blow Mold and Casting Mold cut in metal | `two_blocks::plan` |
| **Sizes from your own table**, pasted once and kept | Mold Base | Injection Mold (its plates, press and holder), Bolts & Base (your bolts) | `mold_table::Table`, `host::setting`, `keep_setting` |
| **Sizes that stay parameters** after the run, with checks that fail by name | Mold Base | Round Mold, Sand Frames: the plain shapes, not what is cut from a part | `mold_base::make`, `checks` |

### What to buy, mix and check

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **How much to mix** | Silicone tools, Shell Mold, Sand Core, Sand Frames | **Casting Mold**: it has the cavity's volume but never says it | `casting::Prepared::volume`, `color::pour_volume` |
| **Extra for the cup**, and for several pieces | Color Amounts, Sand Core, Sand Frames | The silicone tools, Shell Mold, Casting Mold | `color::pour_volume` |
| **Color and filler amounts**, with sources | Color Amounts | Casting Mold, Shell Mold | `color::mica_grams`, `metal_mix` |
| **A job sheet** with steps and safety lines | Sand Core, Sand Pattern, Color Amounts | All, for one guided tool (#8) | `binder::sheet`, `color::sheet` |
| **Resin for an even wall** | Shell Mold | The weight of any hollow casting | `shell_charge::charge` |
| **How much silicone the corners waste** | Modular Box | **Silicone Box**: say when Projected prism or fillers pay | `modular::corner_ml` |
| **Bolt list with lengths** | Bolts & Base, Round Mold | All tools with bolts | `round_mold::bolt_length` |
| **Add the draft** to upright walls, with their rounds taken off and put back | Sand Pattern | **Round Mold**: its plug, where the hollow is straight; Casting Mold | `sandpattern::walls`, `add_draft` |
| **How much of the part has too little draft** | Injection, Shell, Vacuum Form | **Casting Mold** only colors it, though the README says it tells you how much | `features::draft_report` |
| **Webbing places**, and posts that prevent it | Vacuum Form | | `vacuum::webbing`, `breakers` |
| **Which threads need an unscrewing core** | Injection Mold | **Casting Mold**, Shell Mold: a thread across the opening locks there too | `threads::judge`, `note` |
| **Laid out to print** | Casting, Injection, Shell, Silicone Mold | Blow Mold, Support Shell's halves, Round Mold | `features::lay_out`, `lay_out_bodies` |

### Keeping a run safe

| Feature | Has it | Could use it | Code |
|---|---|---|---|
| **Read back what was made**: volume, overlap, openings | Sand Frames, Sand Core, Sand Pattern; Support Shell checks for one closed piece | **Every tool**. It catches a cut that took nothing | `flask::read_back`, `sandcore::volumes`, `host::boxes_and_shells` |
| **Loose pieces after a cut** | Injection, Vacuum Form, Silicone Mold, Round Mold; Support Shell since #83 | Casting Mold, Shell Mold, Blow Mold | One shared report: see #98 |
| **Count the calls first**, and refuse in plain words | Silicone Mold, Round Mold, Bolts & Base | Injection Mold, Silicone Box, Support Shell, which count by hand | `host::limit_calls`, `silicone_mold::Calls` |
| **Try a step SolidCraft may refuse**, and go another way when it does | Sand Pattern, Silicone Mold (the offset, its doors) | Any tool that ends with SolidCraft's own error | `host::attempt`, `take_back` |
| **Limits that name a size that works** | Shell Mold, Sand Core, Injection's holder | All refusals | `shell_charge::charge`, `holder::up`, `sandcore::least_print` |

## Tool by tool: what each has to give, and what it could take

The most useful one or two of each. The tables above have the rest.

| Tool | Best thing to give | First thing to take |
|---|---|---|
| Casting Mold | A mesh as the part; the sealed-cavity check | The amount to mix, then doors for undercuts |
| Injection Mold | Slides, the changeable core, the press check | Vent grooves in the parting |
| Mold Base | A table of your own sizes, parameters that stay | Lugs or straps to lift the plates |
| Silicone Box | A box that follows the part's shadow | Keys and bolts for the split box |
| Modular Box | How much silicone the corners waste | A base, as it has no bottom |
| Silicone Mold | Doors, stacked outlines, which pocket has no hole | Bolts across the halves |
| Support Shell | Notches that miss what is in the way, ribs, the split search | Laying its halves out to print |
| Blow Mold | Vent grooves, cooling along the part | The undercut check |
| Vacuum Form | Low-place vents, the bed check, webbing | Hollow-free copies |
| Sand Frames | Reading back what it made, the cut list | A bottom board |
| Check the Part | Moldability's findings in plain words | The part in a moved component, which it refuses |
| Sand Core | Reading a round hole, limits that name a size that works | Shrink allowance |
| Sand Pattern | Adding draft, steps it can take back | Laying its halves out to print |
| Shell Mold | The resin for an even wall | The second way to grow a part, then a fill hole |
| Color Amounts | Amounts for several pieces, with extra and sources | A closed hollow in the part |
| Pour & Vents | Holes in a mold that is already there | The check for holes that meet |
| Round Mold | Sectors, bolt lengths, sizing pieces to a printer | Shrink allowance |
| Bolts & Base | Lugs, base, ridge, rods | Finger notches in its plates |

Silicone Mold's pegs, backing inserts and changes in silicone thickness are for silicone only. So are the injection
mold's gates, ejector pins and angle pins for plastic under pressure, and the blow mold's pinch land.

## Bolts, bases and rods in every tool

- **Works**: run on a sample mold from that tool. With bolts and bases, the pieces were then taken apart in steps,
  with no overlap and every bolt hole in line. Nothing here has been printed or poured yet.
- **Needs code**: a sensible use that no tool does today.
- **No**: refused, or it runs but is no use. The reason is given.

| Feature | What it does | Use it now with |
|---|---|---|
| Lugs and bolts | Pairs of lugs across a flat parting, spread along two sides, only where the wall is whole. Sloped backs, so a half prints with its parting face up. | Bolts & Base |
| Base plate | A plate with a rim that the mold's foot sits in; bolts to the halves, heads sunk. One end or both. | Bolts & Base |
| Sealing ridge | A ridge on the base in a groove in the mold, round the silicone. | Bolts & Base |
| Rod holes | A hole through the mold in line with each plain round hole straight through the part. | Bolts & Base |
| Bolt list | How many bolts, and the length that takes two washers and a nut. | Bolts & Base, Round Mold |
| Printer fit | Sizes the pieces to a printer, turned on the bed or lying on a joint's face. | Round Mold |
| Sectors | Cuts a mold round an axis into the fewest pieces that fit the printer and come off the part. | Round Mold |
| Dowel holes | Holes that line pieces up, beside the bolts that hold them. | Round Mold |

### At a glance

| Tool | Lugs and bolts | Base plate | Rod holes |
|---|---|---|---|
| Silicone Mold | **Works** | **Works**, with the ridge | **Works** |
| Casting Mold | **Works** | **Works** | **Works** |
| Silicone Box, split in two | **Works** | **Works**, little need | **Works** |
| Sand Core's box | **Works** | **Works**, under the closed end | No |
| Blow Mold | **Works**, has its own | **Works**, as a stand | No |
| Injection Mold | No | No | No |
| Shell Mold | No, has its own | No | Needs code |
| Support Shell, split | No, has its own | No, has a foot | No |
| Round Mold | No, has its own | No, has a plate | Needs code |
| Modular Box | No, it snaps together | Needs code | Needs code |
| Vacuum Form | No, one piece | No | No |
| Sand Frames | No, wood | Needs code | No |

Pour & Vents and Color Amounts make no mold of their own. Cut pour holes and vents **before** running Bolts & Base:
it keeps lugs and rods off them. It can't keep them off holes cut later.

### Use cases, tool by tool

#### Silicone Mold

Its halves are held by keys alone, so this is the main use.

- **Bolt the halves** for the pour: silicone finds any gap.
- **A base under an exposed side**, with the ridge and a bead of plasticine, instead of taping it to a board.
- **Bases on both ends** for a mold you turn over: pour the silicone on one, cast on the other.
- **Rods through the part's holes** hold the part in place in the silicone, and form the holes in the casting.
  They also replace thin silicone pins, which bend.

#### Casting Mold

It has a bolt hole in each corner already. Two uses go further:

- **A thinner wall.** The corner holes are drilled through the wall, so they need at least 6.4 mm of it. With
  **Bolts** and **Registration keys** off in Casting Mold, and lugs from Bolts & Base, a 4 mm wall works. The lugs don't line
  the halves up as keys do: check the joint before you tighten.
- **A long mold.** Corner bolts leave the middle of a long side free to open; lugs go along it.
- **Steel core pins.** A round hole in the part is a printed pin in the mold, which is weak when it is thin. Pick the
  part under **Part, for rods**, and the pin is cut out for a steel rod. Pull the rod before you open the mold.
- **A base** keeps a mold with a narrow foot upright while it cures.

#### Silicone Box

Split in two, it has nothing to hold its halves together: until now you tape or clamp it.

- **Bolt the halves**: pick `Pour box` and `Pour box (1)`. The lugs stand on the default 2.5 mm wall.
- **A rod through the part's hole** holds a part that would float or shift.
- A base is only a stand here, as the box has a floor.

#### Sand Core

- **A base under the box's closed end** (**Base under** -X) stands the long, narrow box up while you pack sand in from
  the open end. Pick `Core box top` and `Core box bottom`. With a vent, the base covers the rod's hole at that end,
  so the rod stands on the base.
- **Lugs** on a long box, between its corner bolts, against the push of rammed sand.
- No rods: the box has its own hole for one, and the part isn't in the box.

#### Blow Mold

- It runs, but its own bolts do the job. Use it for a printed trial mold; lugs only get in the way on a metal
  mold in a machine.
- **A base** is a stand for a trial. The neck has to stay open.

#### Injection Mold

- **No lugs or base.** They can be made, but the press holds the mold shut, not bolts, and lugs stop the inserts from
  sitting in a holder or mold base.
- **No rod holes.** Nothing here checks a pin against injection pressure.

#### Shell Mold

- It bolts through its flange, and Bolts & Base refuses it: its sides are too low for a lug.
- A base is made but useless: the shell's dome holds the flange up out of the rim.
- **Needs code: a seal in the flange.** Only the bolts close the joint while the resin runs round it. The ridge and groove would go round
  the flange, inside the bolts.
- **Needs code: rods** through a hollow part's holes.

#### Support Shell

- Split shells have bolt ears of their own, and a foot. Nothing to add.

#### Round Mold

- It has bolts, dowels, a plate and sizing to the printer built in. Bolts & Base refuses its round outside.
- **Needs code: a rod for a drain hole.** A planter's drain is formed by a thin pin on the plug today.
- **Needs code: the ridge between two plate pieces**, which are only pressed together.

#### Modular Box

- **Needs code: a base with the ridge.** The kit has no bottom, and the tool says to seal it with tape or a board. A printed
  base with a rim for the kit's walls would fix that. Its walls are four bodies, not two halves, so Bolts & Base
  can't read it.

#### Vacuum Form, Sand Frames and Sand Pattern

- **Vacuum Form**: **needs code: splitting** a plug that is too big for the printer.
- **Sand Frames** are cut from boards, so printed lugs don't suit them. Metal can lift the cope: clamp or
  weight it, as that tool says. **Needs code: a bottom board** cut to the drag's size.
- **Sand Pattern** has its own dowels and board.

## For the code: what to reuse

### Shared by every tool

Start here before you write a helper. These are in use, and #98 lists every other function in every module.

| For | Use | File |
|---|---|---|
| Calling SolidCraft, progress, the call count | `run`, `step`, `calls`, `limit_calls` | `host.rs` |
| Which body was picked, its box and volume, its triangles | `parts`, `solid_box`, `part_mesh` | `host.rs` |
| Making, cutting, copying, naming and coloring bodies | `block`, `cut`, `copy`, `rename`, `colour`, `reveal` | `host.rs` |
| Reading a dialog's fields | `num`, `flag`, `positive`, `frame`, `flat_parting`, `shrink`, `keys` | `casting.rs` for now; #98 moves them |
| Filling a list or hiding fields as the dialog changes | `update_fields`, for an entry with `dialog_hook` | `lib.rs` |
| Keeping a setting on the computer | `setting`, `keep_setting` | `host.rs` |
| Unit tests that need SolidCraft's answers | `stand_in` | `host.rs` |
| Coordinates of a mold | `Frame` (opens along an axis), `Direction` (one of six sides), `Frame3` (any three axes) | `plan.rs`, `ports.rs`, `pourbox.rs` |
| Where to part, pour, vent, key and bolt; is the wall thick enough | `parting_height`, `spout_column`, `vent_columns`, `key_positions`, `bolt_positions`, `check_wall` | `plan.rs` |
| What material lies along a line through the part | `Columns`, `Survey` | `mesh.rs`, `survey.rs` |
| Places spread far apart | `spread` | `survey.rs` |
| Keys, bolts, holes, undercut and draft reports, laying out | `keys`, `bolts`, `hole`, `undercut_report`, `draft_report`, `lay_out` | `features.rs` |
| A pour hole or vent from any side | `cut_port` | `ports.rs` |
| A part's outline, grown | `slabs`, `layer_slabs`, `prism`, `prism_box` | `outline.rs` |
| Places where a half locks, and ways out | `trapped`, `clear`, `through_a_wall` | `layout.rs` |
| A mesh made solid | `find`, `solid_copy` | `mesh_part.rs` |
| How many faces and triangles a part has, and how coarse its mesh is | `Detail`, `details`, `mesh_tolerance` | `host.rs` |

### Where two versions exist, use this one

Each was tested against the others on 2026-12-25: the same inputs, then every case in `tests/` with the others taken out.
All 639 cases that `main` had then (0.17.0) still pass and make the same molds. The figures are in #98.

| Job | Use | Instead of the ones in |
|---|---|---|
| Vector maths | `mesh::dot`, `cross`, `sub`; `ring::unit` | `pourbox`, `shell_charge`, `silicone_mold`, `sandcore` |
| Area, point in polygon, hull | `outline::signed_area`, `point_in_polygon`, `convex_hull` | `keepout`, `silicone_mold`, `support_shell`, `modular` |
| Distance on a grid | `shell_charge::transform`, once it takes a plain grid | `outline` |
| Growing a shape on a grid | `outline::occupied_within` up to about 20 cells; past that a distance transform takes less fuel | |
| Thinning an outline | `outline::simplify` on a grid, `keepout::simplified` for decimals. **Keep both** | |
| Boxes between world and mold | `Frame3::world_box`, `local_bounds`, with the tool's own three axes | `core_block`, `injection`, `silicone_mold`, `support_shell` |
| Joining the pieces a cut leaves | `silicone_mold::merge_created`, `combine_merge` | `support_shell` |
| Rounding for a reply | `plan::round` | `holder` |

**Take care with `Frame3::from_face_down`.** On -X, -Y and -Z it runs u the other way from `Direction`, which is left-handed
there. Changing a tool from one to the other mirrors what it lays out.

### From the two new tools

The functions in the first table make no host calls and have unit tests.

| Code | Gives | To reuse it |
|---|---|---|
| `printbed::over_upright` | How far a piece that must print upright is over the printer, before it is made | Ready |
| `round_mold::clearance`, `bolt_length` | A bolt's hole, and the length to buy | Move to `features.rs` with the other bolts |
| `round_mold::Faces` | What of a part holds a mold piece that leaves in sectors | For parts round an axis only |
| `round_mold::profile`, `bands` | A radius inside a round part's wall. **Adapted from Mould Maker**: keep `THIRD_PARTY_NOTICES.md` with it | Ready |
| `bolts_base::seam` | Where two halves part, whichever has the keys | Ready |
| `bolts_base::Side::whole` | Whether a side has wall behind it all over a rectangle | Ready |
| `bolts_base::places` | Even spacing that steps aside for obstacles | Ready |
| `bolts_base::rods` | The holes of a part that can take a rod | Ready |

These make host calls and are private to their file for now:

| Code | Makes | To reuse it |
|---|---|---|
| `bolts_base::lug_body` | One lug with its sloped back, 2 to 4 calls | Make it public; it takes any two axes |
| `bolts_base::band` | A ridge or a groove round a rectangle, 3 calls | A round or free outline needs a version of its own |
| `round_mold::split` | A body in an even number of sectors, one call for every piece but the first | Make it public; the planes must share an axis |

The two new tools also copy some code that MoldCraft had. Fold these in when #98 settles which version stays:

| New code | Does the job of |
|---|---|
| `printbed::hull` | `outline::convex_hull`, `modular::hull` |
| `round_mold::Seat` | `pourbox::Frame3` |
| `round_mold::whole` | The loose-piece checks in `injection` and `vacuum` |
| `bolts_base::join` and `cut` | `host::cut`, and a join beside it |

Two rules that cost time to find, for anyone building on these:

- **Make the holes and flanges before the splits.** One drilled block, then cut, needs no copy, pattern or join a
  piece, and the holes line up by themselves.
- **Cut all the holes at once.** One by one, each cut is slower than the last: a 16-sector mold took 15 s that way and
  9 s with one cut, on the same computer.

## What to do next

In order of use for the work:

1. **How much resin to mix, from Casting Mold.** It has each cavity's volume and says nothing. Its README text also promises
   how much of the part has too little draft, which it only colors: `features::draft_report` gives it.
2. **Bolt lengths in the other tools' replies.** Casting, blow, shell, support shell and sand core give a hole's size or
   count and leave the length to the user. `bolt_length` is written.
3. **A base for the Modular Box**, which has no bottom today.
4. **A seal in the Shell Mold's flange.**
5. **The printer's size in the tools that make big pieces**, starting with Casting Mold, and then splitting them.
6. **Shell Mold's second way to grow a part**, and mesh parts in every tool. Between them they
   fix 7 of the 9 test parts that end Shell Mold in a raw error. Both are in #98.
7. **Doors for Casting Mold and Shell Mold.** The biggest job here, and the one that lets them make the most new parts.
8. **A rod for the Round Mold's drain hole.**

Related issues: #98 (one tested version of each shared method), #8 (one guided tool, whose job sheet wants the bolt, rod and print lists), #20 (splitting
`silicone_mold.rs`, begun in 0.22.0 with `silicone_mold/choices.rs`, `options.rs`, `pouring.rs` and `holes.rs`: put shared code in files of its own), #92 (keep test designs readable by 0.68.0).

## Keeping this page true

The pairings people are most likely to use have a case in `tests/bolts-base-*.json`: silicone mold, casting mold with
a thin wall and with a steel core pin, pour box, and core box. If one changes, change this page. The others were run
once, on 2026-12-24, on one sample mold each.

When you add a feature that isn't tied to one kind of mold, add it to its table above, with the tools that could use it.
