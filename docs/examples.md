# Example parts: one for each kind of mold

New to MoldCraft? Take a part from this page, use the settings beside it, and compare your result with
the numbers. The parts are our own plain shapes, free to use under this repository's licences.

**To try one:** open the part's link, download the file (the *Download raw file* button), and open it in
SolidCraft. Choose the tool on the **Mold** tab and change only the settings listed. Everything else
stays as it comes.

| Part | Tool | What it shows |
|---|---|---|
| [Checkers piece](#checkers-piece-an-open-mold) | Casting mold | the simplest mold: one open piece |
| [Chess pawn](#chess-pawn-a-mold-in-two-halves) | Casting mold | two halves with keys, a spout and vents |
| [Board game pawn](#board-game-pawn-a-silicone-box) | Silicone box | a box to pour silicone in |
| [Acorn](#acorn-a-thin-silicone-layer) | Silicone mold | a thin layer of silicone in a rigid shell |
| [Sensor housing](#sensor-housing-an-injection-mold-with-a-slide) | Injection mold | core, cavity, and a slide for a side opening |
| [Keychain tag](#keychain-tag-two-plain-blocks-for-a-hand-press) | Injection mold | two plain blocks for a hand press, and raised letters |
| [Travel bottle](#travel-bottle-a-blow-mold) | Blow mold | two halves round a hollow bottle |
| [Float](#float-a-shell-to-turn-while-the-resin-sets) | Shell mold | a hollow part from a measured charge of resin |
| [Fluted cup](#fluted-cup-a-box-from-a-kit) | Modular box | a silicone box from a snap-together kit |
| [Checkers piece](#checkers-piece-again-a-plug-for-vacuum-forming) | Vacuum form | a plug with vent holes for a thin plastic tray |
| [A pawn's silicone](#a-pawns-silicone-a-shell-to-hold-it) | Support shell | two halves that hold a soft mold in shape |
| [Planter](#planter-a-bolted-mold-for-concrete) | Round mold | a big mold in pieces that fit a printer |

The numbers come from SolidCraft 0.68.0 (from the float on: 0.77.0), and tests check the main ones on every change. **Nobody has cast or
molded a part from these molds yet**, so they show what the tools make, not a proven recipe.

## Checkers piece: an open mold

![An open mold with the shape of a checkers piece in it, beside a plain plate](examples/checkers-piece.png)

Part: [checkers-piece.sc](../tests/checkers-piece.sc), 32 mm across and 7 mm high, 4.69 cm³.

**Casting mold**, with:

| Setting | Value |
|---|---|
| Pour spout | off |
| Air vents | 0 |
| Registration keys | off |
| Clamp bolt holes | off |
| Lay out for printing | on |

**Why:** the back is flat and the walls slope, so the piece comes out of one open mold. You pour into
the open side, so it needs no spout, vents, keys or bolts.

**Expect:** a block of 56 × 56 × 31 mm in two pieces, and no undercuts. *Mold top* is the mold.
*Mold bottom* is only a flat plate: you can leave it out.

## Chess pawn: a mold in two halves

![Half of the chess pawn's mold, with the spout at the top and a vent beside it](examples/chess-pawn.png)

Part: [chess-pawn.sc](../tests/chess-pawn.sc), 30 mm across and 45 mm high, 10.47 cm³.

**Casting mold**, with:

| Setting | Value |
|---|---|
| Opens along | Y (front and back) |

**Why:** the rims and the collar would lock in a mold that opens up and down. Split through its middle,
the pawn comes out of both halves.

**Expect:** a block of 54 × 54 × 69 mm, 3 keys, 4 bolt holes, a spout at the head, 2 vents, and no
undercuts.

**Watch for:** air under the foot's rim. The two vents start higher up, so they do not reach it.

## Board game pawn: a silicone box

![The pour box cut open, with the pawn standing on its floor](examples/game-pawn.png)

Part: [game-pawn.sc](../tests/game-pawn.sc), 15 mm across and 25 mm high, 2.06 cm³.

**Silicone box**, with the settings as they come.

**Why:** the pawn stands on the floor of the box, so its foot becomes the opening you pour into later.

**Expect:** 35 × 35 × 35 mm inside, and 40.8 ml of silicone to fill it. The tool tells you to mix a
little more than that.

**Watch for:** the head is 10 mm and the neck under it about 6.7 mm, so the silicone must stretch by
about half to let the head go. The tool does not warn about this. You may have to cut the mold down
one side.

## Acorn: a thin silicone layer

![The mold cut open: the acorn, the silicone round it, and the two rigid halves](examples/acorn.png)

Part: [acorn.sc](../tests/acorn.sc), 34 mm across and 46 mm high, 20.32 cm³.

**Silicone mold**, with the settings as they come.

**Why:** the cap's rim is the widest place, so the rigid halves part there and both pull straight off.
The stem is the highest point, and the pour hole for the silicone is right above it.

**Expect:** a block of 64 × 64 × 76 mm, a silicone layer 5 mm thick, 3 keys, 2 vents, no doors and no
undercuts. It takes **26.8 ml** of silicone (mix about 33 g). The Silicone box, with *Up on a stalk* so
that the silicone also goes all round, takes 171.8 ml for the same acorn.

**Watch for:** the silicone closes round the whole acorn, and the tool does not say so.

- **Before you pour:** nothing holds the acorn 5 mm above the floor of the mold. Hold it there yourself,
  for example on a few small pieces of cured silicone 5 mm thick.
- **After it cures:** the silicone has no opening. The pour hole stops at its outside. Cut the silicone
  open to take the acorn out, and cut a hole into it to pour your casting.

**If you try your own part:** when the mold opens along X or Y, the tool keeps a place free for a key at
the top, and the pour hole can move off the middle. Look where it went before you print.

## Sensor housing: an injection mold with a slide

![The core insert with its slide, and the cavity insert, laid out side by side](examples/sensor-housing.png)

Part: [sensor-housing.sc](../tests/sensor-housing.sc), 60 × 40 × 20 mm, open underneath, 11.67 cm³. The
walls are about 2 mm thick. Outside, they lean in by 1.5° both up and down from a line halfway up. One
wall has a slot of 12 × 6 mm for a cable, just above that line.

**Injection mold**, with:

| Setting | Value |
|---|---|
| Lay out for printing | on |

**Why:** the housing is widest halfway up, so the mold parts there, and both halves come off the sloped
walls. The slot would lock it in the mold, so the tool makes a slide. The slide sits on the core, right
at the parting line. As the mold opens, the angle pin pulls it out sideways.

**Expect:**

| What | Value |
|---|---|
| Block | 102.3 × 70.2 × 50.1 mm |
| Pieces | *Core insert*, *Cavity insert*, *Side action 1* |
| Keys, bolt holes, ejector pins | 3, 4, 4 |
| The slide | pulls to +Y, 4 mm angle pin, with a heel that locks it shut; the mold must open 13.1 mm to pull it clear |
| Undercuts left | none |
| Shot | 12.46 cm³ with the feed, 13.1 g at 1.05 g/cm³ |
| Clamp force | 73 kN at 30 MPa in the cavity (an estimate) |
| Too little draft | 0.25 % of the surface: the two short sides of the slot, which the slide frees |

**If you try your own part:**

- **Do not choose *Flat, at the widest section*** for a box that is open underneath. That goes by the most
  material in a cut, which is the solid roof here, and the walls then lock in the core.
- **A round hole in a sloped wall works too**, since version 0.23.0. With an 8 mm round hole in place of this slot
  ([sensor-housing-round-hole.sc](../tests/sensor-housing-round-hole.sc)), the tool makes one slide and leaves no
  undercuts.

## Keychain tag: two plain blocks for a hand press

![The flat bottom block, the top block turned over to show the tag and its letters cut into it, and the tag](examples/keychain-tag.png)

Part: [keychain-tag.sc](../tests/keychain-tag.sc), 60 × 22 mm and 3 mm thick, with a 5 mm hole for the ring and
the word KEY raised 1 mm. 3.95 cm³.

**Injection mold**, with:

| Setting | Value |
|---|---|
| Two plain blocks | on |
| Press | LNS 150A, or your own press |
| Shrink allowance | 0.5 %, as it comes. The dialog names a value for some other plastics |

**Why:** the back is flat and every wall slopes 3° the same way, also in the hole and on the letters. So the
whole tag lies in the top block, and the bottom block is a flat plate with half of the channel for the
plastic. The letters look mirrored in the block. That is right: they read the right way on the tag.

**Expect:**

| What | Value |
|---|---|
| Saw | two blocks of 100 × 54 mm, the top 20 mm thick, the bottom 15 mm |
| Drill, blocks clamped together | two 8.2 mm holes for loose 8 mm pins, and the 5 mm sprue, 15 mm deep |
| Shot | 4.41 cm³: the tag, 0.5 % bigger, is 4.01 and the feed is 0.40 |
| Press | fits the LNS 150A by size and shot. Measure where its nozzle meets the blocks, as the reply says |
| Undercuts, walls with too little draft | none |

**The cutters it needs:**

| Where | Widest cutter that fits |
|---|---|
| Letters | **2 mm**. They are 1 mm deep, at the bottom of a 3 mm pocket, so it must reach 4 mm down |
| Vent | **1.27 mm** (0.05 in), the smallest in the blocks. It is only 0.02 mm deep |
| Gate | 3 mm, 1 mm deep, in the top block only |
| Runner | 4 mm ball end, half in each block |

The sloped walls need a tapered cutter of 3° a side, or many thin steps that you polish smooth afterwards.

**What to do with the first parts** (from [notes of people with small presses](https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/12)):

- Wear what your press's manual asks for, and take temperatures from it and from the plastic's data sheet.
- Throw the first few parts away: the mold is still cold. Or warm the mold first.
- An end of the tag is missing? Trapped air, a cold mold or too little plastic can each cause it. Look at the
  vent first.
- A thin skin of plastic round the edge (flash)? You pulled too hard, or the blocks were not clamped well.
- The tag sticks? Look for cutter marks on the sloped walls and polish them out.
- Snap or cut the feed off at the gate. The mark it leaves is on the end with the ring.
- Write down the settings that gave a good part. They do not carry over to another press.

**If you draw your own tag:** give every wall some slope, keep the letters as wide as your cutter or wider, and
round the ends of their strokes. Keep them away from the edge too: on a real tag, a letter 0.3 mm from the edge
left a bump. Our 3°, 2 mm and 1 mm are our own choice, not limits from a book.

## Travel bottle: a blow mold

![One half of the blow mold, with the neck open at the top and the flash pocket under the base](examples/travel-bottle.png)

Part: [travel-bottle.sc](../tests/travel-bottle.sc), 44 mm across and 86 mm high, with walls of 1.5 mm.

**Blow mold**, with the settings as they come.

**Why:** the bottle is round, so it parts through its middle. The rounded shoulder and base have no sharp
corners for the plastic to be blown into.

**Expect:** two halves, together 74.9 × 74.9 × 107.7 mm, with 3 keys, 4 bolt holes, 2 vents and 2
cooling lines. The bottle holds **90.3 ml** to the top of its neck and takes 17.8 cm³ of plastic. Its
blow-up ratio is 2.2. The tool gives no limit for that number: check it against your plastic.

## Float: a shell to turn while the resin sets

![The two halves of the shell side by side, with the keys and bolt holes in their flanges](examples/float.png)

Part: [float.sc](../tests/float.sc), a solid 50 mm across and 80 mm high with rounded ends, 138.75 cm³.

**Shell mold**, with:

| Setting | Value |
|---|---|
| Finished wall thickness | 3 mm |
| Lay out for printing | on |

**Why:** you want the float hollow. You pour in a little resin, close the shell and keep turning it until the resin
has set on the walls. Only the outside is molded, so the part is drawn solid.

**Expect:**

| What | Value |
|---|---|
| Shell | two halves, 82 × 82 × 88 mm when closed, 4 mm thick |
| Flange | 12 mm wide, with 3 keys and 4 bolt holes |
| Resin to pour in | about **37.5 cm³**, 39.4 g at 1.05 g/cm³. By hand: 138.75 less the hollow of 101.20 is 37.55 |
| Undercuts | none |
| Too little draft | 50.2 % of the surface: the straight middle of the float |

**Watch for:**

- The straight middle drags as the halves come off. Use a release agent, or give your own part a slope of 1 to 2°.
- There is no fill hole. Pour the resin into one half, then close the shell.
- The amount is for an even wall, and leaves out what stays in the cup. Weigh the first part and correct from there.

## Fluted cup: a box from a kit

![The box cut open: the cup stands on the table, with silicone round it and in it](examples/fluted-cup.png)

Part: [fluted-cup.sc](../tests/fluted-cup.sc), 61 mm across and 70 mm high, with ten grooves down its side, 93.8 cm³.

**Modular box**, with the settings as they come.

**Why:** the cup stands with its mouth up, so the silicone runs into it and makes the core too. The grooves run straight
up and down, so they do not lock. Later you turn the mold over and pour through the open side, where the cup's base was.

**Expect:**

| What | Value |
|---|---|
| Box inside | 101.3 × 101.3 mm, 2 layers, 127 mm high |
| Pieces | 8 corners and 8 two-inch blocks, from **2 kits** |
| Silicone | 754.8 ml in the box, up to 82.7 mm. Mix 831 ml, about 914 g |

**Watch for:**

- That is a lot of silicone for one cup. Turn on **Estimate the filler**: about 365 ml of it is in the corners and at the
  sides, farther from the cup than you asked for.
- The box has no bottom. Seal it well to a board.
- To take the air out of the silicone in the box, you need a third layer. The tool says so.

## Checkers piece again: a plug for vacuum forming

![The plug: the checkers piece on a square base, with small vent holes round its foot and in its two hollows](examples/checkers-piece-vacuum-form.png)

Part: [checkers-piece.sc](../tests/checkers-piece.sc), the same piece as [above](#checkers-piece-an-open-mold).

**Vacuum form**, with:

| Setting | Value |
|---|---|
| Vent spacing | 6 mm |

**Why:** a warm plastic sheet is pulled down over the plug. That gives a thin tray with the shape of the piece in it. All
walls slope by 8° or more, so the sheet comes off.

**Expect:** one body of 62 × 62 × 17 mm with **28 vents** of 1 mm: 17 round the foot, 1 to 2 mm from the wall, and
11 in the two hollows of the top. No walls with too little draft, no undercuts and no places where the sheet may fold.

**Watch for:** the hollows. They are only 1.4 mm deep, but air stays in them. With the vent spacing as it comes, 15 mm,
the tool makes 6 vents, all round the foot, and does not say that the hollows get none. Look at the vents
before you print, and choose a smaller spacing if a hollow has none.

## A pawn's silicone: a shell to hold it

Part: [support-shell-pawn.sc](../tests/support-shell-pawn.sc), the finished silicone mold of a small pawn, 38 mm across
and 51 mm high, 22.75 cm³.

**Support shell**, with the settings as they come.

**Why:** a thin silicone mold sags on the table when you fill it. The shell holds it upright and in shape. *Fit* is on
*Automatic*: this silicone is narrow in the middle, so it can't drop into a shell in one piece, and the tool makes two halves.

**Expect:**

| What | Value |
|---|---|
| Pieces | *Support shell A* and *Support shell B*, which pull apart along X |
| Room round the silicone | 0.3 mm asked for. The tool works on a grid, and says that it can be up to 1.04 mm |
| Wall | 3 mm |
| Height | 54.3 mm |
| Plastic | 31.4 ml, about 39 g if you print it solid |

**Watch for:** the shell is built of thin layers, so on a round part its walls are stepped. That is normal.

## Planter: a bolted mold for concrete

![The mold cut open and turned over to pour: the plug stands on the plate, the jacket is bolted round it, and the concrete is in between](examples/planter.png)

Part: [round-planter.sc](../tests/round-planter.sc), 180 mm across at the rim and 120 mm high, with a 16 mm drain hole,
812.4 cm³.

**Round mold**, with the settings as they come. Set the printer's size to your own.

**Why:** the planter is too big for one print. The tool cuts the mold into pieces that fit a bed of 220 × 220 mm, and bolts
them together. You pour into the foot, so the rim comes out smooth, against the plate.

**Expect:**

| What | Value |
|---|---|
| Pieces | 4 for the jacket, 4 for the plate with the plug |
| Mold | 254 mm across, 132 mm high |
| Bolts | 16 of M6 × 30 mm, and 8 dowel pins of 6 mm |
| To fill it | **0.812 liters**. By hand: the outside 2148.85 less the hollow 1333.39 and the drain hole 3.02 is 812.45 cm³ |

**Watch for:**

- The picture shows the mold as you pour. In the design it stands the other way up: turn it over.
- The bolts stick out under the plate, so stand the mold on blocks.
- Seal every joint with tape or clay, or a runny mix leaks out.
- Use a release agent on the plug.
- It takes a lot of printing: the pieces have a volume of 4.04 liters.

## More to try

| Part | Tool and settings | What it shows |
|---|---|---|
| [knob-on-nut.sc](../tests/knob-on-nut.sc) | Injection mold; *Parts*: Knob, *Insert*: Nut | plastic molded round a metal nut |
| [Pipe spool set](pipe-spool-set.md) | Sand core and Sand frames | every piece of a sand mold, in one design |
| [Axe head](axe-head.md) | Sand pattern and Sand frames | a pattern to press into the sand, with a core for the eye |
| [checkers-piece.sc](../tests/checkers-piece.sc) | Color Amounts; 12 pieces, metal powder, brass | how much resin and powder to weigh |

## Where the files are

Each part is a short command script in [tools/parts](../tools/parts), and each mold has a test case in
[tests](../tests) with the same settings and numbers. AGENTS.md says how to run them.
