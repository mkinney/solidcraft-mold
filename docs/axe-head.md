# Example: an axe head with a sand core

A small axe head with an oval hole (the **eye**) for a wooden handle, and what you need to make its sand
mold. It has few pieces, and everybody knows what it should look like.

- **Nobody has cast it yet.** The shapes were checked on the model, not in a foundry.
- **It is for decoration, not tested for chopping.**
- **Molten metal can kill.** This page does not teach melting or pouring and gives no pouring temperature:
  learn that from somebody trained.

![The finished head, the two halves of the core box, the core, and the two halves of the pattern with their dowels](axe-head.png)

**To open it:** download [axe-head-set.sc](../tests/axe-head-set.sc) (the *Download raw file* button) and open
it in SolidCraft. The picture also shows the pattern, which you make yourself below.

## The words

Metal is poured into a hollow in packed sand. The **pattern** is the shape you press into the sand to leave
that hollow. The lower half of the mold is the **drag**, the upper half the **cope**. A **core** is a loose
bar of hardened sand that keeps the metal out of the eye. Its two ends lie in hollows in the sand, its
**seats**, which the bars on the pattern leave: the **core prints**. **Draft** is a slight slope, so the
pattern comes out without tearing the sand.

## The pieces, and who makes them

| Piece | What it is for | Made by |
|---|---|---|
| *Casting* | the head you want, 118 x 88 x 24 mm, 102.7 cm³ | drawn |
| *Head with core prints* | the head with its eye filled and the prints on it; only to make the pattern from | **drawn** |
| *Drag pattern*, *Cope pattern*, two dowels | what you press into the sand | the tool **Sand pattern** |
| *Core* | makes the eye; 162 mm long, with a 4 mm hole for gas (the **vent**) | **drawn** |
| *Core box A*, *Core box B* | what you pack the core in, open at both ends | **drawn** |
| the two wooden frames | hold the sand | the tool **Sand frames** |

**Why the core is drawn:** the tool *Sand core* makes cores for round holes only. The eye is oval, so it
refuses: "that face is not the wall of a round hole". *Sand pattern* makes prints only for such a round core,
and refuses the head with its eye open, because the sand in the eye would lock. With the drawn prints it
works.

The drawn core and box are already larger for **brass**. **The metal you choose in *Sand pattern* must be the one
that the core is drawn for.** *Sand pattern* starts with cast iron, which makes the seats too short for this core: it
would not lie down in them, and no tool warns you.

For another metal, draw the core and its box again. In a copy of this repository, with Python and SolidCraft's
`solidcraft-cli`:

1. In [make_axe_head_set.py](../tools/make_axe_head_set.py), change the `3 / 16` in the line `SHRINK = 1 + (3 / 16) / 12`
   to the number for your metal, in inches per foot: cast iron `1 / 8`, steel `1 / 4`, aluminum `5 / 32`, bronze
   `3 / 16`. These are the numbers that *Sand pattern* uses.
2. Draw the pieces again, and build a design from them:

   ```sh
   python3 tools/make_axe_head_set.py
   solidcraft-cli run tools/parts/axe-head-set.json --save my-axe-head-set.sc
   ```

3. Open `my-axe-head-set.sc` in place of `axe-head-set.sc`.

## Make the pattern and the frames

1. **Sand pattern** on *Head with core prints*, with **Metal** brass and **The pattern splits** halfway up
   the part. Leave the rest as it is. It took about 20 seconds here. Expect two halves, a 6 mm and a 4 mm dowel, and no wall without draft.
2. **Sand frames** on *Head with core prints*, with the numbers in the job sheet of step 1: the frames meet at
   12 mm, with 52.1 mm of sand round it and 51 mm above and below. Expect 222.25 x 273.05 mm inside.

The job sheet does not know that these prints are drawn. It says "no core prints" and has **no step for the
core**: that is step 6 below.

## The order of work

1. **Make the pieces**: print or mill both pattern halves and both core box halves. Do not scale them again.
2. **Make the core.** Close the box and stand it on end on a flat board. Pack it with core sand and scrape the
   top flat. Push a 4 mm rod through the middle for the vent: the box does not make it. Open the box and
   harden the core. [Which binder](sand-core-binder.md) has the mix and the safety rules.
3. **Ram the drag.** Lay the drag half of the pattern on a flat board, flat side down, with the drag frame
   round it, upside down. Pack the sand and scrape it level. Turn it over.
4. **Ram the cope.** Put the cope half on the drag half and dust on parting powder. Set the cope frame on, the
   letters C and D on the same side. Pack the sand.
5. **Lift the cope off** and draw both pattern halves straight out.
6. **Do the hand work** in the next section. Then **set the core** in the drag's two seats. Its two ends are
   the same, so it can lie either way round.
7. **Close** the cope onto the drag, and clamp or weight the frames.

## Still to be made by hand

No piece here makes these, and we found no rule for a part this small, so we give no sizes:

- the **sprue**, the hole you pour into, with a runner to the head;
- the **gate**, where the metal enters the head;
- **vents**: a way out of the sand for the gas from both ends of the core's vent, and for the air in the mold;
- maybe a **riser**, a store of metal that feeds a thick place while it sets. *Sand pattern* points at the
  thick part beside the eye: about 24 mm, where most of the head is about 13.

Ask somebody who casts this metal to look at them before you pour.

## The numbers

| What | Value | From |
|---|---|---|
| Larger for shrinkage, brass | 3/16 in per foot (1.56 %) | the book, table 10-1, page 303 |
| Length of each core print | 2 in, before shrinkage | the book's chart, page 328 or 329*: 2 in for cores up to 1 1/2 in across, "ONLY as a guide". Using it for an oval core is our choice |
| Draft on the prints' ends | drag 1°, cope 5° | the same page: 1° for drag prints, 5 to 10° for cope prints. Using it for prints that lie level is our choice |
| The cope's seat is longer, so the mold closes over the core | 1.5 mm at each end | our choice. The book calls this the overhang (page 308); the text we read gives no size for it |
| Room between the core and its seat | 0.25 mm; 0.22 at the tightest place | our choice, not tested |
| Draft on the outline | 3° | our choice. The book's average is 1/8 in per foot, about 0.6° (page 304) |
| Which half has the dowels | glued into the cope, holes in the drag | the book, page 341 |
| Dowels | 6 and 4 mm | our choice, *Sand pattern*'s default |
| Eye, vent, core box walls and pins | 32 x 13 mm, 4 mm, as drawn | our choice |

**The book:** US Navy, *Patternmaker 3 & 2*, NAVTRA 10578-C (1973), free at
<https://archive.org/details/ERIC_ED098380>. We read its scanned text, not the page images; the pages are the
printed ones. (*) The text does not show where page 328 ends. The issue that this example comes from also names
the Navy's *Foundry Manual*, NAVSHIPS 250-0334. We could not open it, so nothing here rests on it.

## Two traps

They come from somebody's first try at another cored axe head, which was a struggle. It is not proven that they
were the cause.

- **A seat with no draft on its walls.** *Sand pattern* adds draft to upright flat walls, drawn prints too, and
  names a wall where it can't.
- **A seat exactly as large as the core.** *Sand core* does not make one: it asks for at least 0.05 mm of room.
  For prints and a core that you **draw yourself, no tool warns you**. Leave room for the core.

[check_axe_head_set.py](../tools/check_axe_head_set.py) compares every piece with the models that came with
[the idea for this example](https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/13), and checks that the core
fits its box and its seats.
