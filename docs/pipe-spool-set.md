# Example: a complete sand casting set, the US Navy pipe spool

A short cast iron pipe with a flange at each end, with everything its sand mold is made of, in one
design.

**It is not ready to pour.** The sprue, runner, gates, risers and vents are missing. The set is for
learning the parts of a mold. It gives no melting or pouring instructions. Molten metal is dangerous.

![The mold opened: cope and drag side by side, with the core, the casting, both pattern halves and both halves of the core box beside them](pipe-spool-set.png)

**To open it:** download [pipe-spool-set.sc](../tests/pipe-spool-set.sc) (the *Download raw file*
button) and open it in SolidCraft. There the mold is closed, with the core inside: hide *Cope sand* and
*Cope flask* to look in. The picture shows the cope turned over and the core lifted out.

## The pieces

| Piece | What it is for | Volume |
|---|---|---|
| *Casting* | the part you want, at the drawing's size | 983.6 cm³ |
| *Drag pattern*, *Cope pattern* | the lower and upper half of the shape you ram the sand round | 1121.1 and 1136.1 cm³ |
| *Core* | the sand bar that makes the bore; its ends rest in the hollows that the pattern's ends (the core prints) leave | 980.8 cm³ |
| *Core box bottom*, *Core box top* | what you ram the core in | 759.2 and 743.7 cm³ |
| *Drag sand*, *Cope sand* | the sand in the lower and upper frame | 15103.2 and 15088.1 cm³ |
| *Drag flask*, *Cope flask* | the wooden frames that hold the sand, marked D and C | 3920.0 and 3920.1 cm³ |

The drag pattern is a little smaller than the cope pattern: one of its prints has a flat, and so has the
core, so the core goes in one way only.

## The order of work

1. Make the core: close the core box, ram it from its open end, and open it.
2. **Ram the drag.** Put the drag pattern on a flat board, flat side down, with the drag flask upside
   down round it. Ram the sand.
3. **Turn it over.**
4. **Ram the cope.** Set the cope pattern on the drag pattern and the cope flask on the drag, with C and
   D on the same side. Ram the sand.
5. **Draw the pattern.** Lift the cope off and take both pattern halves out of the sand.
6. **Set the core** in the drag, its flat in the hollow with the flat.
7. **Close** the cope onto the drag.

A real mold also needs its sprue, runner, gates, risers and vents before you close it.

## How it was made

The set uses the plugin's own tools, so you can make one for your own part the same way:

1. Draw the casting as it leaves the sand: bigger by the shrink allowance, with the extra metal for
   machining.
2. **Sand core** on its bore gives the core, the core box and the *Core seat*.
3. Draw the pattern: the same shape, solid, with draft. Join the core seat to it: that makes the prints.
4. **Sand frames** round the pattern, meeting *Halfway up the part*, gives the two flasks.
5. Fill each frame with a block of sand, cut the pattern out of it, and split the pattern at the parting.

## The numbers

In inches, unless it says mm. Each number from the course was compared with the drawing itself.

**From the course's drawing**, figure 14-2, printed page 368:

| What | Amount | Part of the figure |
|---|---|---|
| Flanges | 6 1/2 across, 13/16 thick | A |
| Between the flanges | 5 | A |
| Bore | 2 1/2 | A |
| Pipe wall | 5/16 | A |
| Fillets between pipe and flanges | 1/4 radius | A, and D for the pattern |
| Surfaces to machine | flange faces and rims | A and B |
| Extra for machining | 1/8 | D |
| Draft on both faces of each flange | 1/16 | D |

**From the manual**, because the course's drawing gives no amount:

| What | Amount | From |
|---|---|---|
| Shrink allowance, gray iron up to 24 long | 1/8 per foot | table 4 |
| Core print, past the draft | 2 1/2, the core's diameter: the least the table gives | table 3 |

**Our own**, in neither book:

| What | Amount | From |
|---|---|---|
| Core's clearance in its prints | 0.2 mm | Sand core's default |
| Flat on one end of the core and its print | 0.7 of the core's radius from its middle | Sand core |
| Core box | walls 12 mm, open at one end | Sand core's default |
| Sand round the pattern | at least 2 | Sand frames' default |
| Flasks | 16 1/4 x 11 inside, 1 x 6 boards | Sand frames |

- **Course:** US Navy training course *Patternmaker 3 & 2*, NAVTRA 10578-C (1973), figure 14-2, printed
  pages 368-369. The text that goes with it is on pages 366-367.
- **Manual:** US Navy *Foundry Manual*, NAVSHIPS 250-0334 (1958), tables 3 and 4. It says itself that
  there are no fixed rules for core prints.

The design is modeled from the dimensions; no figure of either book is copied.

## Left out, or not as in the course

- Left out: sprue, runner, gates, risers and vents, the core's vent too.
- Left out of the pattern (all on page 368): the 1/8 crush fillet and the 1/16 x 5/8 crush strip where
  the core prints meet the flanges, the draft on the prints' ends, the cope's overhang there, and the
  dowels.
- The course makes two half cores in one half box and pastes them together (page 367). Here the box has
  two halves and makes the core in one piece.

The casting is at the drawing's size. A real one comes out thicker at the flange faces and rims, by the
metal left for machining. **Nobody has cast this set yet.**

## Changing it

The numbers are in [make_pipe_spool_set.py](../tools/make_pipe_spool_set.py), which builds the set with
the plugin's tools and writes it as [a command script](../tools/parts/pipe-spool-set.json).
[check_pipe_spool_set.py](../tools/check_pipe_spool_set.py) builds it both ways and checks each volume
against one worked out by hand, that no two bodies overlap in the closed mold, and that the openings are
open.
