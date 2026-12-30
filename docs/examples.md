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
| [Grooved post](#grooved-post-a-part-that-locks-and-traps-air) | Casting mold, Modular box, Silicone box | what the tools say about a part that locks, and about trapped air |
| [Acorn](#acorn-a-thin-silicone-layer) | Silicone mold | a thin layer of silicone in a rigid shell |
| [Sensor housing](#sensor-housing-an-injection-mold-with-a-slide) | Injection mold | core, cavity, and a slide for a side opening |
| [Keychain tag](#keychain-tag-two-plain-blocks-for-a-hand-press) | Injection mold | two plain blocks for a hand press, and raised letters |
| [Travel bottle](#travel-bottle-a-blow-mold) | Blow mold | two halves round a hollow bottle |

The numbers come from SolidCraft 0.68.0, and tests check the main ones on every change. **Nobody has cast or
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

## Grooved post: a part that locks, and traps air

Part: [grooved-post.sc](../tests/grooved-post.sc), 40 mm across and 30 mm high, 30.94 cm³. A groove 8 mm high runs round
it, 32 mm across at its bottom. In its foot is a round pocket, 20 mm across and 10 mm deep, closed at the top.

This part shows two problems, so that you know what they look like when your own part has them.

### It locks in a rigid mold

![The casting mold cut open: a ring of the upper half reaches into the groove, and a post of the lower half fills the pocket](examples/grooved-post-locks.png)

**Casting mold**, with the settings as they come. The tool makes the mold, and warns: *the part has undercuts (top half near …): a
rigid casting would lock in the mold there.* Try the other way too:

| Opens along | Parting plane | What the tool reports | What holds the part |
|---|---|---|---|
| Z (top and bottom) | as it comes | an undercut in the top half | the ring in the groove |
| Y (front and back) | Halfway up the part | an undercut in both halves | the post in the pocket |

**Why:** a mold that opens up and down frees the pocket, but not the groove. One that opens front and back frees the groove, but
not the pocket. So no rigid mold in two halves works for this part. **Make the mold of silicone**, which can stretch, or change the
part.

### It traps air when you pour silicone round it

![The modular box cut open: silicone all round the post, and an empty hollow under it](examples/grooved-post-air.png)

**Modular box**, with the settings as they come. The post stands on its pocket, so the air in there can't get out, and the silicone
never fills it. The tool says so: *about 3.142 ml under the part stays empty: turn the part over, or plug the hollow
with clay before you pour.*

**Do this instead:** use **Silicone box**, with:

| Setting | Value |
|---|---|
| Face down | Top (+Z) |

Now the pocket looks up and the silicone runs into it.

**Expect:**

| What | Modular box, pocket down | Silicone box, pocket up |
|---|---|---|
| Inside | 76.2 × 76.2 mm, one layer | 60 × 60 × 40 mm |
| Silicone | 213.9 ml, without the 3.14 ml in the pocket | 113.1 ml, with the pocket filled |

**Watch for:**

- **Silicone box does not warn about trapped air.** With *Face down* as it comes, Bottom (-Z), the pocket stays empty here too, but the
  tool gives the same 113.1 ml and no warning. Look under your part yourself.
- **Casting mold does not warn about it either.** Its vents start at the top of the part. In the mold in the first picture, air can also
  stay under the ring, and no vent goes there.
- **No tool says how far the silicone must stretch.** Here the 40 mm foot has to come out through a ring of 32 mm: 25 % more.
  Look up what your silicone can take, or cut the mold down one side.

These numbers come from SolidCraft 0.77.0.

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
- **A round hole in a sloped wall may not work.** With an 8 mm round hole in place of this slot, the tool
  stopped with an error.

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

## More to try

| Part | Tool and settings | What it shows |
|---|---|---|
| [knob-on-nut.sc](../tests/knob-on-nut.sc) | Injection mold; *Parts*: Knob, *Insert*: Nut | plastic molded round a metal nut |
| [Pipe spool set](pipe-spool-set.md) | Sand core and Sand frames | every piece of a sand mold, in one design |
| [checkers-piece.sc](../tests/checkers-piece.sc) | Color Amounts; 12 pieces, metal powder, brass | how much resin and powder to weigh |

## Where the files are

Each part is a short command script in [tools/parts](../tools/parts), and each mold has a test case in
[tests](../tests) with the same settings and numbers. AGENTS.md says how to run them.
