# Example: a cored axe head for sand casting

An axe head with an oval hole for a wooden handle, with the pattern and core box to sand cast it.

- **It has not been cast yet.** The numbers are checked against the books below and the shapes on
  the model, not in a foundry.
- **It is not a tool for chopping.** The shape is for decoration and has not been tested for use.

## The pieces

| Script in `tools/parts/` | Bodies | What it is for |
|---|---|---|
| `axe-head.json` | Casting | The finished head, 118 x 88 x 24 mm, about 103 cm³, at its final size. Nothing is molded from it directly. |
| `axe-head/pattern.json` | Drag pattern, Cope pattern | Pressed into the sand to form the mold. The bars sticking out of each side make the **core seats**. The pins are on the cope half, so the drag half lies flat on the molding board. |
| `axe-head/core-box.json` | Core box A, Core box B | A two-part box, open at both ends, that the core is rammed in. Three pins line the halves up. |
| `axe-head/core.json` | Core | What the rammed core should look like, 162 mm long with a 4 mm vent. The sand core forms the handle hole. |

Make a design from a script, then export the bodies from SolidCraft:

```sh
solidcraft-cli run tools/parts/axe-head/pattern.json --save axe-pattern.sc
```

The scripts are fixed for brass. Sprue, gate, riser and the mold's vents are **not** in these
models: add them by hand.

## The order

1. Make the two pattern halves and the two core box halves (3D printed, for example).
2. **The core.** Close the box, stand it on end on a flat board, ram core sand into it and scrape
   the top flat. Push a wire through for the vent (the box does not form it). Open the box and
   cure the core as your binder needs.
3. **The drag.** Lay the drag half of the pattern, the one with the holes, flat side down on the
   molding board. Ram the drag and turn it over.
4. **The cope.** Set the cope half on the drag half, pins in holes, add parting sand and your
   sprue and riser sticks, and ram the cope.
5. Part the mold, draw both halves of the pattern, cut the gate, and give the core's vent a way
   out of the sand at both ends.
6. Lay the core in the drag's seats, close the cope over it, and pour.

## The numbers

| | Value | From |
|---|---|---|
| Pattern, core box and core made larger for shrinkage, brass | 3/16 in per foot (1.56 %) | Patternmaker (1), table 10-1, p. 303 |
| Length of each core seat | 2 in (50.8 mm) before shrinkage | (1), p. 328: 2 in for cores up to 1 1/2 in across. The book calls its lengths a guide. Using it for an oval core is our choice. |
| Draft on the end faces of the core seats | drag 1°, cope 5° | (1), p. 328: 1° for drag prints, 5 to 10° for cope prints. Using them for seats on the parting line is our choice. |
| Extra length of the cope seat, so the mold closes over the core | 1.5 mm at each end, on top of the room below | our choice |
| Room between core and seat | 0.25 mm | our choice for 3D-printed patterns, not tested |
| Draft on the outline | 3° | our choice; (1), p. 304, asks for at least 1° and gives 1/8 in per foot (about 0.6°) as the average |
| Handle hole | oval, 32 x 13 mm | our design |
| Vent through the core | 4 mm | our choice |
| Pins and their holes | 6 mm and 6.3 mm | our choice |

The scripts scale the shapes for shrinkage together with the 0.25 mm and 1.5 mm on them. The vent
and pin diameters are not scaled.

(1) *Patternmaker 3 & 2*, NAVTRA 10578-C, U.S. Navy training manual, 1973. Page numbers are the
printed ones.

## With the plugin

No tool makes this set from the finished head yet. **Casting Mold** can make a two-part mold of
the head itself (for a wax or resin copy) if it opens **along Y**, so the handle hole runs the way
the halves pull. Opening along Z it reports undercuts: the mold inside the hole would be locked.
