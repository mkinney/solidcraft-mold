# After the mold base: how the other steps could follow

**Mold Base** covers the first step of the routine that a mold maker described in issue #74. This page says how
the steps after it could become tools of their own, and what SolidCraft's plugin interface allows for each
today. "Tried" means: a small test plugin made the call inside the sandbox of SolidCraft 0.68.0, on a
made-up part, and the volumes or places were compared with a calculation by hand. Nothing here is built yet.

One tool for each step, not one for all: a run may make 256 host calls, and the largest mold base takes 195.

## 1. Inserts from your own parting surface

*Pick the part, your surface and the size of the inserts; get a core and a cavity insert.*

| Needed | Call | Result |
|---|---|---|
| Cut the part out of a block | `solid.move` (copy), `solid.combine` | works; **Injection Mold** does it already |
| Split along a surface that is one face | `solid.split_body` with `tool: {body, point}` | works, also with a curved face |
| Split along a surface of several faces | the same call | **does not work**: it takes the one face and extends it. No error, a wrong split |
| The same, another way | `surface.thicken` makes a cutter, then `solid.combine` (intersect, and cut) | works: both halves as by hand (a step of three faces) |

The surface must reach past the block on all sides. The tool would check that first, then that both inserts are
one piece and together have the block's volume. Not tried: surfaces of many small faces, which
`surface.thicken` may refuse. A refused call ends the run, and the plugin can't try another way.

## 2. Bringing core and cavity into the base

*Pick the two inserts; get them in their place, with the pockets in the plates.*

| Needed | Call | Result |
|---|---|---|
| Place an insert by the base's parameters | `solid.move` with expressions in `translate` | works: a changed parameter moves it |
| Cut its pocket | `solid.combine` (cut, `keep_tools`) | works: the pocket follows too |
| Fetch it from another design | `component.insert_design` | needs the `file` permission, which each user must approve; refused without it |
| The same, without a file | `component.paste_from_design` | allowed, but the user has to copy in the other design first. Only the refusal with nothing copied was tried |

Simplest for today: the user copies the inserts into the design of the base, and the tool places them and cuts
the pockets, with the clearance as a parameter. It needs no new permission.

## 3. Ejector pins and other parts from a table, placed by a sketch

*Pick a face or a sketch with points, a row of your table and the length; get the parts and their holes.*

| Needed | Call | Result |
|---|---|---|
| Pick the points in the dialog | a selection field that accepts `sketch_point` | in SolidCraft's plugin guide; not tried, it needs the app's window |
| Read where they are | `sketch.inspect` | works |
| One part, placed many times | `component.create`, `occurrence.copy` | works |
| Hold each one on its point | `joint.create` (rigid, to the sketch's point) | works: the pin moves with the point |
| Holes at all points | `solid.hole` with the sketch and a parameter as diameter | works: they follow |
| The table | the reader of **Mold Base** (`src/mold_table.rs`), other column names | works, by pasting |

At three to four calls for each part, 10 pins fit easily and 50 would be near the limit. Ejector pins would
come first, then guide pins and bushings, which are the same with other columns. Locating rings, sprue
bushings and support pins fit the same way. Cooling lines, lifters and sliders are shapes of their own, not a
row in a table, and need their own plan.

The base has no ejector plates yet: they come before the pins. 61 calls are left for them.

## What the interface does not allow today

- **Reading a table file that the user picks.** A dialog has no file field. A folder can be picked and read for
  one run (`folders@0.1`), but by SolidCraft's plugin guide neither the dialog's lists nor the preview get
  access to it, so they would stay empty (not tried, it needs the app's window). Hence pasting, with the tables kept for the next mold (`user-storage@0.1`).
- **Trying something and going on after an error.** A refused call ends the run, so a tool must check first.
- **Reacting to a later change.** Parameters, joints and pockets follow by themselves; the plugin does not run
  again. So each tool leaves its checks in the design, as **Mold Base** does.
- **Opening another design tab,** or taking something from it without the user.

## Order

1. Ejector plates in **Mold Base**. 2. Ejector pins from a table. 3. Inserts from your own surface.
4. Inserts into the base. Each one is useful alone, and a mold maker should try each before the next starts.
