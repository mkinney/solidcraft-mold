# Example: the US Navy pipe spool, a sand casting set

A short cast iron pipe with a flange at each end, with everything its sand mold is made of, in
one design.

**It is not ready to pour.** The sprue, runner, gates, risers and vents are missing. It is for
learning the parts of a mold, and it gives no melting or pouring instructions. Molten metal is
dangerous.

![The mold opened, with the casting, both pattern halves and the core box beside it](navy-pipe-spool.png)

To open it, take [`tests/navy-pipe-spool.sc`](../tests/navy-pipe-spool.sc), or build it:

```sh
solidcraft-cli run tools/parts/navy-pipe-spool.json --save navy-pipe-spool.sc
```

In the design the mold is closed: the cope sits on the drag with the core inside. The casting,
the pattern halves and the core box are set down beside it. The picture shows the cope turned
over to show the inside.

## Sources

- **The course**: US Navy training course *Patternmaker 3 & 2*, NAVTRA 10578-C (1973),
  figure 14-2, printed pages 368-369, with its text on pages 366-367.
- **The manual**: US Navy *Foundry Manual*, NAVSHIPS 250-0334 (1958), chapter III, tables 3 and 4
  and "Draft", PDF pages 27-28 (the copy used has no printed page numbers).

The design is modeled from the drawing's dimensions. No figure or text of either book is copied.

## The pieces

The volumes are those of the bodies SolidCraft makes.

| Piece | What it is for | Volume |
|---|---|---|
| Casting | The part wanted, at the drawing's size. | 983.6 cm3 |
| Drag pattern | The lower half of the shape that is rammed into the sand. | 1132.9 cm3 |
| Cope pattern | The upper half of it. | 1132.9 cm3 |
| Core | The sand bar that makes the bore. It rests in the hollows the pattern's ends (the core prints) leave. | 987.8 cm3 |
| Core box | What the core is rammed in. It makes half a core; two halves are pasted together (course, p. 367). | 1305.7 cm3 |
| Drag sand | The sand in the lower flask. | 11937.5 cm3 |
| Cope sand | The sand in the upper flask. | 11937.5 cm3 |
| Drag flask | The lower frame that holds the sand, with three pins. | 3529.7 cm3 |
| Cope flask | The upper frame, with three holes. One pin is alone at its end, so it goes on one way only. | 3510.7 cm3 |

## The order of work

1. Make two half cores in the core box and paste them together.
2. Put the drag pattern flat side down on a board with the drag flask round it, its pins pointing
   down past the board's edge, and ram the drag.
3. Turn the drag over.
4. Set the cope pattern on the drag pattern and the cope flask on the pins, and ram the cope.
5. Lift off the cope and draw both pattern halves out of the sand.
6. Set the core in the drag, in the hollows left by the core prints.
7. Close the cope onto the drag.

A real mold also needs its gating, risers and vents cut or molded before it is closed.

## The numbers

Inches, as on the drawing.

| What | Amount | Source |
|---|---|---|
| Flanges | 6 1/2 diameter, 13/16 thick | course, fig. 14-2 A, p. 368 |
| Between the flanges | 5 | course, fig. 14-2 A, p. 368 |
| Bore | 2 1/2 diameter | course, fig. 14-2 A, p. 368 |
| Pipe wall | 5/16 | course, fig. 14-2 A, p. 368 |
| Fillets | 1/4 radius | course, fig. 14-2 A, p. 368 |
| Finish on the pattern's flange faces and rims | 1/8 | course, fig. 14-2 B and D, p. 368 |
| Draft on both faces of each flange | 1/16 | course, fig. 14-2 D, p. 368 |
| Shrink allowance on the pattern and core box (gray iron, cored, up to 24) | 1/8 per foot | manual, table 4 |
| Core print length, for a core of 2 to 5 diameter | at least the diameter: 2 1/2 is used | manual, table 3 |
| Core's clearance in its prints | 0.004 on the radius, 0.01 at each end | our choice |
| Sand round the pattern's widest part | 2 | our choice |
| Sand past each core print | 3/4 | our choice |
| Flask wall | 3/4 | our choice |
| Core box walls and floor | 3/4 | our choice |
| Pins and holes | 0.50 and 0.52 diameter, lugs 1 thick | our choice |

The manual says there are no fixed rules for the length of core prints: table 3 gives lengths
found to work.

The casting body is at the drawing's size. The metal left for machining is on the pattern, so a
real casting comes out that much thicker at the flange faces and rims.

## Left out

Besides the sprue, runner, gates, risers and vents (the core's too):

- The course's crush fillet and crush strip, and its allowance for the cope print overhanging the
  core (fig. 14-2 D).
- Draft on the ends of the core prints and of the core box.
- The pattern's dowels and the screws that hold its flanges.
- A board for the pattern.

## Changing it

The numbers are in [`tools/make_navy_pipe_spool.py`](../tools/make_navy_pipe_spool.py), which
writes the command script. [`tools/check_navy_pipe_spool.py`](../tools/check_navy_pipe_spool.py)
builds it and reads the bodies back: their volumes against sums worked out by hand, no two
sharing volume, and the openings open. `tools/make_navy_pipe_spool_picture.py` draws the picture.
