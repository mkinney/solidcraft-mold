# Calling Moldability from MoldCraft

How **Check the part first** (`src/check.rs`) asks the [Moldability](https://github.com/mkinney/solidcraft-moldability)
plugin, and what SolidCraft's `plugin.run` needs and does. Found on SolidCraft 0.68.0 with real
installs of both plugins in a scratch folder. `python3 tools/moldability_check.py MOLDABILITY.zip OLDER.zip`
runs the cases again.

## What the call needs

```json
{"command": "plugin.run", "params": {
  "path": "<plugins folder>/moldability", "approval": "<hash>", "named": true, "entry": "check-part",
  "params": {"process": "injection", "material": "pp", "pull": "+z", "parting": 0, "bodies": ["Body1"]}}}
```

| Needed | Where MoldCraft gets it |
|---|---|
| The `plugin` command group | the permission "runs plugins", asked at install |
| `approval`, the hash of Moldability's package | `plugin.tools {"name": "moldability.check-part"}`, read anew each time |
| `path`, Moldability's own folder, whole | the user, once: no command tells a plugin where plugins are installed ([solidcraft#29840](https://github.com/tangency-labs/solidcraft/issues/29840)), and `plugin.inspect` is refused inside a plugin |
| Moldability's memory approved (512 MiB) | the user, when installing Moldability; read from `plugin.grants` |
| An entry that writes no file | `check-part`, in Moldability from 0.3.8 on ([CamCraftLabs#1228](https://github.com/mkinney/CamCraftLabs/issues/1228)) |

Moldability's older `check` can't be called: it exports a STEP file, and SolidCraft runs `plugin.run`
with no folders at all, whatever the user approved for either plugin.

One check costs MoldCraft one host call, and Moldability's own time does not count against
MoldCraft's 30 seconds.

## What happens in each case

A failed command ends the whole run on 0.68.0, so MoldCraft looks first. These are the smallest calls
that show each case:

| Case | Call | Reply |
|---|---|---|
| Not installed | `plugin.list {}` | no plugin with the id `moldability` |
| | `plugin.run` all the same | ends the run: `No such file or directory` |
| Turned off | `plugin.list {}` | `"disabled": true` |
| Older | `plugin.tools {"name": "moldability.check-part"}` | `{"tools": []}` |
| | `plugin.run` with `check` | ends the run: the folder ``is not a folder this command may use (it may use: none)`` |
| Not approved | `plugin.grants {}` | its record has no `memory_mib`; after a revoke there is no record |
| | `plugin.run` all the same | ends the run: `it asks for 512 MiB of memory, and plugins may use 128 MiB` |
| Another package than was approved | `plugin.run` with an old hash | ends the run: `approval does not match` |
| Moldability refuses (no such body, ...) | `plugin.run` | a normal reply: `{"schema": 1, "checked": false, "error": "...", "what_to_do": "..."}` |
| Moldability runs out of its 100 billion fuel, or a command of its own is refused | `plugin.run` | ends the run: `command plugin.run failed: Moldability: This plugin used all 100,000,000,000 fuel allowed` |
| MoldCraft may not run plugins | `plugin.list {}` | ends the run: no command says beforehand what a plugin itself was granted |
| In a dialog's preview | `plugin.preview {}` | `{"preview": true}`: previews run without the permission, so nothing is asked |

## What MoldCraft keeps

After a call that worked, MoldCraft keeps Moldability's folder and the plastic chosen in its own user
settings (`user-storage@0.1`), with which MoldCraft package it was. The mold tools ask Moldability only
when that is there and from this same package (an update has its permissions approved anew), so someone who never used the
button, or did not allow the permission, gets the same runs as before.

**Three ways the check can still end a run.** Two are there until SolidCraft tells a plugin the folder: a typed folder that
ends in `moldability` but is not there, and a kept folder that has moved since. The third is Moldability failing on a part
that MoldCraft took for an easy one (next section).

- The next run of any MoldCraft tool in the same session sees the failure in `plugin.last_failure`. If it was the
  kept folder, that run works and forgets the folder for good. If it was another one typed in the button, the good one stays.
- SolidCraft drops what a failed run wrote to the settings, and `plugin.last_failure` lasts only as long as the
  session. So if nothing of MoldCraft runs after the error, the next session has the same error once more.
- Giving the right folder in the button, or turning off **Check the part first** in the tool, ends it at once.
- Not tried: whether a dialog's preview in the app clears `plugin.last_failure` before the next run can read it.

SolidCraft counts each reading and writing of the settings as a host call; `host_calls` in a reply leaves those
out (one or two a run).

## A part that is too detailed for Moldability

SolidCraft gives Moldability 100 billion fuel for a call. Moldability (0.3.8) has no bound of its own on its work: it holds
up to about 6000 samples of the part's surface against every triangle of the part's mesh. When it runs out, its call
fails, and with it the run that asked: no mold. So MoldCraft works out beforehand how much a part asks, from what it has
measured and meshed for the mold anyway, and does not ask about one that is

- over 16 million: the area in mm² (at most 6000) x the triangles of MoldCraft's own mesh x how much coarser than 0.1 mm that mesh is, or
- over 500 faces.

The mold is made as without the check, and its first note says that the part was not checked (`too_detailed`). The button
says the same. In a mold for several parts the others are still checked.

The limit was measured on 658 parts (this repository's test parts, and plates, lids and boxes made for it) with a copy of
Moldability that may use more:

| Part | Fuel, billion | Asked |
|---|---|---|
| plate 6 mm thick, 6 mm holes 10 mm apart, 8 x 8 | 93 | no |
| the same, 9 x 9 | 121 | no |
| the same, 12 x 12 | 334 | no |
| the dearest part under the limit | 45 | yes |
| a 72 mm block with eight crossing bores, at 16.5 million | 151 | no |

It leaves out more than it must: 41 of the 187 test parts, of which one would run out, and a plate with only 4 x 4 such holes
(21 billion). That block is why the limit is not higher: it takes three times what any other part near it does. A part it leaves out can be
checked as a simpler copy. The numbers are for Moldability 0.3.8; once Moldability bounds its own work and answers
`"checked": false` ([CamCraftLabs#1228](https://github.com/mkinney/CamCraftLabs/issues/1228)), the limit can go.

It is measured, not proven. If Moldability still fails on a part under the limit, or one of its own commands is refused
(SolidCraft gives a plugin at most 16,384 triangles of a mesh), that run ends. SolidCraft's message then names Moldability after
`plugin.run failed:`, so MoldCraft knows that the folder was right and keeps it:

- The next mold is made without asking, and says why (`moldability_stopped`). MoldCraft keeps its parts (by their faces and
  area, at most 20) and does not ask this version of Moldability about them again. It can't know which part the failed run was
  about, so if you changed parts in between, it is the new one that is left out.
- Giving the folder again in the button asks about the part all the same. If that works, the part is off the list.

## A part that is a mesh

Moldability takes only solids; for a mesh body it answers `"checked": false`. The casting, injection and shell molds and
the button pass that on in one line. The silicone mold asks about the solid copy of the mesh that it cuts with, and its note says so; a copy with over 500
faces is not checked, like any other part so detailed. The copy is taken away only after the check
(`Check::last_then_remove_copy`): SolidCraft ends a run that asks about a body that is gone.

## The same numbers on both sides

| MoldCraft | Asked of Moldability |
|---|---|
| Opens along X, Y or Z | `pull` `+x`, `+y`, `+z` |
| Parting height, from the part's base | `parting`, a coordinate of the design: base + height, taken back from the grown cavity to the part |
| Parting that follows the outline | a flat plane at the part's widest section; the notes say so before the findings |
| Shrink % | not passed: Moldability takes it from the plastic chosen |
| Least draft, one number | not passed: the reply's `draft_used` has the angles Moldability asked for, outside and inside, and the notes give them beside MoldCraft's own |

A casting, shell or silicone mold is not filled under pressure, so there only draft and undercuts are told (asked
with polystyrene, which strips off the least undercut); for a silicone mold only undercuts, as a note, because the silicone
bends past them.

## An undercut that this mold does not have

Moldability sees the bare part and a flat parting. The mold can differ, so before its undercut is told as a
failure, MoldCraft looks closely (`src/look.rs`) at that place, in the mold's own cavity (hollow filled, insert in
it) and against its own parting. Each finding is judged by itself:

| At the finding's place | How it is told |
|---|---|
| something holds a half | as Moldability says |
| something would, but a side action takes all of it out | costly |
| neither insert has mold there, and a side action has | costly |
| nothing holds, and the look would see a hook 0.35 mm wide | a note that says why, with the width it could miss |
| nothing is seen, but the look could miss a hook wider than 0.35 mm | as Moldability says, with that width |
| a strip that may be only the rounding of a parting between its rays | as Moldability says, with the strip's width; a note if it is at most 1 mm wide and a flat parting holds at least twice as wide there; costly if a side action has a share in that place |

Where the mold's own reply has `undercuts`, only what a side action takes out is told as less than Moldability says.
What was lowered is always among the notes, never only in `findings`. `moldability_severity` keeps Moldability's own word.

**What the look can miss, in mm.** It looks only at faces that point the wrong way, in columns 0.05 mm apart whatever
the part's size, so it sees a hook from about 0.15 mm wide. Two things make that coarser: the part's mesh (as far as it
may be off a curved face), and large faces that point the wrong way, whose columns move apart so that the run stays
inside its fuel and memory. Mold less deep than 0.05 mm along the pull (0.3 mm against a parting that follows the outline)
counts as rounding.

**A parting that follows the outline** is known only on its rays. Mold shut in between two layers of the part (over a
snap bead, in a hole) is held whatever the parting's height. For anything else the injection mold asks its own inserts, as
they are cut, whether they have mold there (`inspect.classify_points`, at most 8 calls a part, only from those left over).

Measured with Moldability 0.3.8 by moving each half off in steps up to 45 mm. Moldability says "will fail" for each, and so
does the mold; its own coarser survey (`undercuts`) sees none of them:

| Part | Tool | Shared with the part |
|---|---|---|
| lid 60 x 40, bead 0.8 mm inside | injection | 36 mm³ |
| lid 60 x 40, bead 0.5 mm inside | injection, casting | 22.5 mm³ |
| lid 160 x 100, bead 1 mm inside | casting | 120 mm³ |
| box 200 x 120, clip 1 mm outside | casting | 20 mm³ |
| box 300 x 180, clip 2 mm outside | casting | 60 mm³ |
| box with a clip that two slides take the ends of | injection | less than 1 mm³: costly |
| box with a side hole and a bead in the wall across | injection | the bead fails, the hole (a slide takes it) is costly |

The casting, injection and shell cases in `tests/`, opened the same way:

- 11 molds have an undercut told as a note. In 8 the halves share nothing with the part and insert, in `tube` at most
  0.5 mm³. The other two are `tube` with two cavities, which can't be measured that way.
- Where a side action frees it (costly), molds with one cavity and no mold base share at most 4 mm³. Where that was
  looked at, it is a film 0.02 to 0.04 mm thick beside the slides' tips.
- `shell-taper-raised-mark-parted-at-the-mark` (1666 mm³) and `shell-rod-1200-through-its-middle` (5461 mm³) stay failures.
- One failure is stricter than the mold: `tube-flat-parting-side-actions`, four slides on a tilted tube, shares only 0.6 mm³.

With the check on, no run took more than 16.6 of the 20 billion fuel (that mold takes 16.5 without it) or 29 of the 64 MiB.

## What the reply holds

`moldability` in a mold tool's reply, and the button's reply itself:

| Field | Meaning |
|---|---|
| `status` | `ready`, `missing`, `off`, `older`, `not_approved`, `too_detailed`, `moldability_stopped`; for the button also `folder_needed`, `wrong_folder`, `part`; for a tool also `no_steps_left`, `last_check_failed` |
| `version` | Moldability's |
| `checked`, `not_checked` | the parts checked (for the button: true or false), and why others were not |
| `findings` | worst first: `severity` (`unsafe`, `will_fail`, `costly`, `note`), `part`, `what`, `near` (mm), `fix`, `rule`, `moldability_severity` |
| `findings_left_out` | how many Moldability left out of a very long list |
| `material`, `pull`, `parting` | what was asked |
| `draft_used` | `outside_deg` and `inside_deg` |
