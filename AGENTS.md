# Working on MoldCraft (for people and coding agents)

This is a SolidCraft command plugin, written in Rust and built to WebAssembly. It builds molds
around a part in the open design using SolidCraft's own commands: a casting mold, an injection
mold's core and cavity inserts, a silicone pour box, a box planned from a reusable kit, a
silicone mold with a tight layer and doors, wooden frames for sand casting, a sand core with its
core box, and a rotocasting shell. README.md says what they do; the module comments say how. Open
issues are the work to pick up.

No host calls, unit tested natively:
- `src/plan.rs`: layout from numbers (parting height, spout and vent columns, keys, bolt holes,
  wall check).
- `src/mesh.rs`: the part's triangles (`model.mesh`): vertical columns through it, how far it
  reaches each way, draft.
- `src/survey.rs`: a grid of columns through the part: widest section, tops, bottoms, undercuts.
- `src/look.rs`: a close look, in columns 0.05 mm apart, at the undercuts another plugin found: what holds a half
  there against the mold's own parting, and the width it could miss. Its work is bounded (`WORK`): the check must
  never use up a run's fuel or memory.
- `src/parting.rs`: the parting surface that follows the outline (rays, sections, heights;
  rim steps smoothed so facet noise doesn't fold the loft; heights between rays curved like the
  loft).
- `src/layout.rs`: several cavities, runners, shot and clamp numbers, side actions' blocks,
  slivers (`SLIVER_MM3`).
- `src/slides.rs`: two slides of an injection mold opened in steps, to see whether they or their
  angle pins run into each other.
- `src/gates.rs` (`fan`, `tunnel`): the injection mold's fan and tunnel gates from numbers
  (`injection::gate_cut` finds the part's side for them and cuts them in `cut_feed`).
- `src/threads.rs` (`Thread::read`, `judge`, `note`): what each of the injection molded part's
  threads needs to come out of the mold (`injection::threads_needs` reads `model.threads` and
  `inspect.holes` and maps them into the mold).
- `src/slots.rs`: where each cavity goes (which part, turned, moved), and mapping points and
  ways between the part and the mold.
- `src/modular.rs`: a mold box planned from a reusable snap-together kit: the kit's pieces and
  sizes, the smallest box in each direction and the layers for the fill height, and the silicone
  volume (all pure, unit tested); its `make` then builds the walls and the silicone block with
  the part cut out by host calls.
- `src/base.rs`: the mold base's plates and pins.
- `src/press.rs`: the presses in the list (each number with its source, unknown left out), typed
  sizes, and the check of a mold against a press.
- `src/printbed.rs` (`Printer`, `over_upright`): the 3D printer's fields and room, and how far a piece is over
  it, turned on the bed the best way (used by the round mold).
- `src/bolts_base.rs` (`seam`, `Side`, `places`, `ridge`, `rods`): bolts, base plates and rod holes for a
  finished mold in two halves: where the halves part, where a side is whole enough for a lug, and which
  holes take a rod (`make` adds them; `docs/bolts-base-plan.md` says why it is its own tool).
  `tools/bolts_base_check.py` takes kept results apart and checks that the bolt holes line up.
- `src/round_mold.rs` (`profile`, `bands`, `Faces`, `choose`, `holes`): the round mold's parting inside the
  part's wall, what holds a piece on, the fewest pieces that fit the printer, and the bolt places (`make`
  builds it; `docs/round-mold-plan.md` says why that way). `calls` counts a run's host calls: keep it in
  step. `tools/round_mold_check.py` takes kept molds apart and measures what the pieces run into.
- `src/two_blocks.rs` (`plan`): two plain blocks for a hand press, laid out with the feed in the
  parting, and their sizes to saw and drill (`cut` cuts them, `refuse_undercuts` checks the part).
- `src/holder.rs` (`plan`, `screws`): the holder's plates, pockets, guide pins, pry slots and
  screw places for inserts in a press frame (`make` cuts them).
- `src/conformal.rs` (`Heights`, `rows`, `rows_round`, `path`): the injection mold's conformal
  cooling channel for printed inserts: the part's height map, the rows, and the path that keeps
  its distance from the part (`injection::conformal_cooling` pipes it and checks the cut).
- `src/core_block.rs` (`plan`, `screw_places`): the changeable core's block, flange, pocket and
  screws (`make` cuts them and the variants' blocks).
- `src/cutters.rs` (`needs`): the widest cutter that gets into every place of a cavity in the two plain
  blocks. A fine grid only proposes it (`two_blocks::Layout::job` puts it on the sheet, or "not sure" and no size).
- `src/walls.rs` (`Walls::take`): the second look, which decides: what a cutter leaves standing along the cavity's
  walls at one depth, and whether each place left is one plain corner (used by `src/cutters.rs`).
  `src/cutters/judge.rs` tests both on thousands of tabs, necks and slots, by what is left standing, and shares no
  code with them: keep it so. When you change either, run `cargo test judge -- --include-ignored` too (minutes).
- `src/vacuum.rs` (`surface`, `vent_places`, `webbing`, `breakers`, `draft`, `fits_bed`): the vacuum form's
  height map of the forming surface, its vents, webbing places and breakers, draft check and bed check (`make`
  builds the plug or mold and drills the vents).
- `src/outline.rs`: the stacked-outline silicone layer from the part's mesh (slabs, outer
  outlines, simplification, and the projected-prism outlines for the pour box, with `close_gaps`
  and `outer_only`).
- `src/keepout.rs`: where the layer over a flat supported face may be made flat: the face's
  footprint less the silicone's reach round what rises from it.
- `src/ring.rs`: the holes of an exposed pour side that a floor caps: candidate points on the silicone
  beside the part (from the survey grid, or along the part's own rim), how much of a hole should open
  into silicone there (`LayerMap`), and the choice of the pour hole (`find_pour`); and the separate
  pieces the part cuts the silicone into (`Regions`, `RegionMap`): which one a point or a hole is in.
- `src/pourbox.rs`: the pour box's shape choices and right-handed face-down frame (which side is
  down, which way is up, and local/world box mapping), and `prism_tail_calls` (the prism's
  host-call budget helper).
- `src/silicone_mold/choices.rs` and `src/silicone_mold/options.rs`: the Silicone Mold dialog's
  choices, and its settings as read and refused (`Options::read`).
- `src/silicone_mold/holes.rs`: the Silicone Mold's hole placing: clearances, picked points and their messages.
- `src/silicone_mold.rs` (pure helpers: axes of a face, flat-face frame and slab boxes,
  retention peg grid, boxes in the frame; curved support faces and their conformal inserts use
  `surface.unstitch` and `surface.thicken` on the picked face, with pegs along host normals; whether a
  backing insert has mold behind it, which keys are placed, what the notes about separate pieces of
  silicone say, where the mother mold is looked for in an undercut and on its way out (`way_out_points`,
  `deepest_points`; `mold_in_the_way` asks the host, counted in `door_calls`), and the run's host calls). `tools/pr3a_check.py` probes the designs that a set of its
  cases saves (holes open into silicone, insert thickness, keys, interference), which the cases' own
  numbers can't show: run it with `--pkg dist/solidcraft-mold` when you change these, and keep its case
  list in step with the fixtures.
- `src/offset_guard.rs`: which parts SolidCraft's round offset refuses, told from their faces and
  mesh before it is asked, and the least silicone a right offset leaves (the silicone mold's
  Automatic layer). One it doesn't foresee is caught by `offset_cut` (`host::attempt`): Automatic then
  begins again with outlines. A smooth layer can fail at its lofts, at their join or at a later cut
  (`loft_run`, `Drawing`, the loop round the cuts in `make`): each has a way on to steps, made from the
  sections already drawn. A door SolidCraft can't cut is tried twice and then left out (`try_piece`).
- `src/shell_charge.rs`: the shell mold's resin, measured on a grid through the part.
- `src/mold_table.rs`: the mold maker's pasted tables for the mold base: cells, column names, a row by its
  name, how many clamping screws its columns mean, the thicknesses in stock.
- `src/mold_base.rs`: the mold base (#74), one entry, as sketches and extrudes on named parameters. Its
  sizes, expressions, checks, volumes and what the dialog lists (`update_fields`) are pure and unit
  tested; `make` draws them. `tools/mold_base_check.py` works all 24 combinations out by hand: it writes
  their cases in `tests/`, and changes the parameters of the made bases and compares.
- `src/binder.rs`: the sand core's binder, the amounts to weigh and its job sheet.
- `src/ports.rs` (pure helpers: pour directions, port depth rules, the shared hole cutter used by
  both the silicone mold's manual/automatic ports and the stand-alone `mold-ports` entry).
- `src/support_shell.rs`: the support shell for a finished silicone (edge-marked filled slice
  grid for the drop-in / looseness / stable-seat checks, fine clearance-tied pocket grid whose
  holes the split check slides past the silicone, stacked ring slabs and silhouette prisms, anchored split pads, ribs, notches, keys and
  bolt ears; every shell piece checked to be one closed shell with `inspect.measure`; pure
  helpers unit tested, host calls in `make`). External `tools/support_shell_check.py` runs
  `inspect.interference` and `inspect.clearance` directly in the CLI on saved designs; the support
  shell itself needs neither in `runtime.commands` (the sand core and the flask use
  `inspect.interference`). `tools/layer_check.py` measures the silicone mold's layer
  the same way: run it when you change how the layer is made.

Before adding a feature or a helper to any tool, see `docs/reusable-features.md`: what every tool has that
the others could use, the shared code to start from, and which version to use where there are two.

Ribbon icons: `assets/icons/*.svg`, drawn by `tools/make_icons.py` in the app's icon subset and
colour roles (`plugin check` warns about anything outside it). Each ribbon slot has its own `label`.

Host calls (every command used must be in `plugin.json`'s `runtime.commands`):
- `src/check.rs`: **Check the part first**, one entry, and the same check in the casting, injection, silicone and
  shell molds: asks the Moldability plugin through `plugin.run` (docs/moldability.md says what that
  needs). Reading its replies and the wording are pure and unit tested. In a tool it uses only host
  calls the mold leaves over, so it never changes the mold; keep that so. A failure inside Moldability ends the mold's run too, so a part near its
  fuel limit is not asked about (`MOST_WORK`, measured: docs/moldability.md). An undercut Moldability finds on the bare
  part is held against the mold's own reply and a close look (`look::look`) before it is called a failure.
- `src/host.rs` (helpers), `src/features.rs` (spout, keys, bolts, reports), `src/mesh_part.rs`
  (mesh bodies as the casting mold's and silicone mold's parts: limits, making the copy a solid), `src/casting.rs`,
  `src/injection.rs` (and `src/insert.rs`, its insert molding; `src/core_block.rs`, its changeable core), `src/silicone.rs`,
    `src/modular.rs`, `src/silicone_mold.rs`, `src/ports.rs` (the `mold-ports` entry), `src/blow.rs` (the blow mold), `src/vacuum.rs` (the vacuum form),
    `src/shell.rs`, `src/support_shell.rs` (the support shell): one entry each.
- `src/silicone_mold/pouring.rs`: the Silicone Mold's pour hole and vents, one stage of its `make`.
- `src/flask.rs`: the sand casting frames, one entry: the sizes, boxes, volumes and cut list are
  pure and unit tested; `make` builds the boxes and reads the bodies back.
- `src/sandcore.rs`: the sand core, its seat and its core box, one entry: the numbers, volumes and
  checks on the hole are pure and unit tested; `make` builds the bodies and checks their volumes.
- `src/sandpattern.rs`: the sand pattern, one entry: the walls and their draft, what locks in the sand, the
  dowels' places and the job sheet are pure and unit tested; `make` takes the frames' sizes from
  `flask::layout` and the core's seat from `sandcore`. `tools/sand_pattern_check.py` measures the finished
  bodies of 51 patterns (dowel walls, sand on all six sides, draft), with the real frames and core: run it when
  you change any of the three. Steps that SolidCraft may refuse go through `host::attempt`.
- `src/pouring.rs`: the sand pattern's sprue, basin, runner, gates and feeder, for small aluminum parts only:
  every number has its source beside it, or says that it is our choice. Places and refusals are pure and unit
  tested; `sandpattern::make` builds them. `tools/sand_pouring_check.py` measures the finished bodies of 23
  patterns (each piece comes out of the sand, the closed mold is one hollow, the gates stay open with the core
  in, the pins and the board fit) and 6 refusals: run it when you change this or the frames' pins.

The dialog hook (`update_fields` in `src/lib.rs`, for entries with `dialog_hook` in the manifest): lists
choices and hides fields from what is in the other fields. SolidCraft also calls it before a script's run,
and gives it 10 million fuel and 250 ms, whatever the manifest asks for: keep it cheap, and give no lists
rather than fail (`MOST_CELLS`), because a hook that fails stops a script's run.

A failed command ends the run on SolidCraft 0.68.0: the plugin never sees the error, so it cannot catch
it, retry or reword it. (Unreleased host work, #25682, will hand the error back to the plugin; do not
rely on it until a release has it and `min_host_version` is raised.) So check what can fail first,
and keep the geometry off the edge cases the kernel refuses (faces lying on each other, pieces whose
edges are a hair apart, specks: `layout::DEBRIS_MM3`).

A run may make at most 256 host calls, and a progress step (`host::step`) counts as one too:
the curved split takes 3 per ray (up to 36, shared by a family's parts), and `injection::make`
budgets the rays from what else the run needs (keep its estimate honest when you add steps: the
sweep of combinations in the tests runs close to 256). The silicone mold counts what it will call
in `silicone_mold.rs` (`estimate_run_calls`, `outline_tail_reserve` and the counts they add up): the
calls certain to be made, and the most there can be (but for three rare things that `estimate_run_calls`
names and leaves to the limit below). When you add a call to `make` or to its stage in
`silicone_mold/pouring.rs`, add it there: to
both counts, or only to the most if the run may skip it. A run is refused up front only when the certain
calls pass 256; the stepped outlines pick their slabs to leave room for the most the rest can take; and
`host::limit_calls` ends a run that turns out not to fit with the plugin's own message. A case that pins
`host_calls` needs a row in the unit test that holds every pinned count between the two.
A failed command ends the run: don't call one to see if it works, and choose anything that can be refused (a mesh's
fineness: `host::look_before_meshing`) up front. A modelling step is the exception: `host::attempt` adds it with
`timeline.add`, which gives its error back in the reply, and takes it out again. Decide by that error, and say it
in the plugin's own words.

## Set up

- Rust stable with the `wasm32-unknown-unknown` target (`rust-toolchain.toml` asks rustup for it).
- `wasm-tools` (`cargo install wasm-tools --locked`); CI uses 1.263, 1.264 works too.
- `solidcraft-cli` 0.68.0 or later, from a SolidCraft release (the plugin needs SolidCraft 0.68.0:
  `min_host_version`). Put it on the PATH (on Windows it is in `C:\Program Files\SolidCraft`).
- Windows: `scripts\build.ps1` does what `scripts/build.sh` does and needs no `zip`.

## Check your work: all of these must pass before you commit

```sh
cargo test                                             # the layout's unit tests
scripts/build.sh                                       # builds dist/solidcraft-mold(.zip); scripts\build.ps1 on Windows
solidcraft-cli plugin check dist/solidcraft-mold       # manifest and component
python3 tools/dialog_check.py plugin.json              # every dialog drawable in the app
scripts/test.sh                                        # every case in tests/, in batches
python3 tools/check_pipe_spool_set.py                  # the sand casting set: volumes, overlaps, openings
python3 tools/check_axe_head_set.py                    # the axe head: volumes, draft, the core in its box and seat
```

`scripts/test.sh` runs `solidcraft-cli plugin test --require-cases` on every case in `tests/`,
in batches (the CLI takes at most 256 cases from one package); `scripts/test.sh CLI 200 K/5` runs
only batch K of 5, as CI does in five jobs side by side. It runs them inside SolidCraft's real plugin sandbox, on the test
parts there, and checks the reply and the resulting bodies. `--out DIR` keeps each result as a
design; `solidcraft-cli snapshot DIR/<case>.sc --out shot.png --view iso` draws it, and
`--section y=0 --view back` cuts it open. `tools/slide_check.py` opens a kept injection mold in steps
and measures what its slide runs into. `tools/moldability_check.py MOLDABILITY.zip OLDER.zip` (0.3.8 or newer, and 0.3.7) installs
MoldCraft and Moldability together in a scratch folder and tries every case of `src/check.rs`: run it when you
change that file (`plugin test` installs only this plugin, so CI sees only the case without Moldability).

## The manifest's size

SolidCraft refuses a `plugin.json` over 128 KiB. The build writes the package's copy without its
indentation, and with each field that several tools repeat written once in a top-level `$defs`
that the tools' fields name with `"$ref"` and change beside it (`tools/compact_manifest.py`;
SolidCraft 0.68.0 inlines them as it loads the manifest, and the tool stops the build unless its
copy expands back to `plugin.json` exactly). `scripts/build.sh` says the size, and warns over 90%;
`scripts\build.ps1` does the same with Python, and without it keeps every field in full. The repo's
copy stays indented and whole to read and edit: write each field out in full there, never a
`$ref`. Keep field descriptions to what someone filling the dialog needs.

## Rules

- **Add a test for what you fix**: a part made by a command script in `tools/parts/` (rebuild the
  `.sc` files with `tools/make_test_parts.sh`, with `SOLIDCRAFT_CLI` set to the 0.68.0 CLI, the
  minimum version, so the designs are in the format it reads, #92; mesh parts come from `tools/make_mesh_parts.py`)
  and a `tests/<name>.json` case, or a unit test.
  Rebuild (`scripts/build.sh`) before `plugin test`: it tests the package, cases included. Where a volume can be worked out by hand (a box mold with no extras), check it.
- **SolidCraft quirks**: a body renamed to the name of one a join took away comes out "Body1"
  (so working copies get names never used as final ones); sketches a plugin makes can't be
  hidden; faces lying on each other fail booleans (keep surfaces off the part's faces); to grow
  a body, cut a block with it and `solid.combine`'s `offset` (`solid.shell` and
  `solid.offset_face` refuse many rounded parts); a loft
  through many sections kinks where neighbouring sections change abruptly (keep their points
  few and their heights smooth); `body.remove_history` refuses bodies sharing steps both ways
  (remove the splitter's history, not the inserts'); an intersection that leaves nothing ends the
  run (a cut that takes nothing only warns), so find out first (`inspect.classify_points`).
- **The part is never changed.** The cavity is a copy; the part is only hidden.
- **One run is one undo step and a failure changes nothing**: return an error rather than leave
  half a mold. Refuse what can't work with the reason and the fix, in the user's words (a wall too
  thin for the keys says how thick it must be).
- Pure-Rust dependencies only, that build for `wasm32-unknown-unknown` with no imports.
- One issue per pull request; say in it which checks you ran.

## Versions and releases

Written down for #61. `plugin.json`'s `version` is the version; `solidcraft-workshop.json`'s
`version` always equals it, and its `min_app_version` equals `plugin.json`'s `min_host_version`
(CI checks both on every push). `schema` in the workshop file is that file's own format, not a
version.

- **Pull requests never change a version** (`version` in either file, or `min_host_version`), so
  open PRs don't conflict over it. A change that needs a newer SolidCraft says so in its PR, and
  the maintainers raise `min_host_version` in a PR of its own, with the reason.
- **The maintainers release** after merging: one `Version X.Y.Z` commit on `main` that changes
  both files, then, once CI on that commit is green, a release published on GitHub's Releases
  page with the tag `vX.Y.Z` on `main` (CI refuses a tag that isn't `v` + `plugin.json`'s
  version, and attaches `solidcraft-mold.zip`). Several merges can go out in one release.
- **Which number**, while below 1.0: `0.MINOR.0` for a new tool, a new option, or a changed
  default or result; `0.MINOR.PATCH` for fixes, new refusals of what never worked, docs and tests.
  A release takes the largest of what it holds.
- **Release title and notes**: `MoldCraft X.Y.Z: <the main changes>`; the notes say what SolidCraft
  it needs and how to update, then what changed, by tool, with the PR or issue numbers and who
  made it. GitHub's releases are the changelog; there is no CHANGELOG file.

