#!/usr/bin/env python3
"""Checks the axe head example (docs/axe-head.md): the drawn pieces, and what the tools make from them.

    python3 tools/check_axe_head_set.py [solidcraft-cli]     (after scripts/build.sh)

Builds tools/parts/axe-head-set.json, runs Sand pattern (loose halves, and the board) and Sand frames on it, and
measures the bodies:
- each volume is that of the models in issue 13, which were drawn before Sand pattern existed;
- the core shares no volume with its closed box or with the sand, nor the box's halves with each other;
- the core has room all round in its seat;
- every flat face of the pattern halves leans at least 1 degree the way it is drawn;
- the board comes out as one body, and Sand frames makes the frames that Sand pattern announces.
"""

import json
import math
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True  # no __pycache__ beside the tools
import make_axe_head_set as s
from make_pipe_spool_set import command, run

BLANK = "Head with core prints"
MIDDLE = 118 / 2  # the head's middle along X: Sand pattern makes the pattern larger about it
# The models of issue 13, in mm3, measured in SolidCraft. Their pattern has two 6 mm pins on the cope,
# 3.5 mm long, and two 6.3 mm holes in the drag, 4.1 mm deep; both are taken out of the numbers here.
ISSUE = {
    "Casting": 102692.598,
    "Core": 52435.279,
    "Core box A": 138629.884,
    "Core box B": 137860.405,
    "Drag pattern": 81837.087 + 2 * math.pi * 3.15**2 * 4.1,
    "Cope pattern": 82922.328 - 2 * math.pi * 3**2 * 3.5,
}
PLAY = {"Drag pattern": 0.3, "Cope pattern": 0.0}  # the dowels' play in Sand pattern's holes, on the diameter


def shared(reply):
    """The volume two bodies share; an answer that left a pair out is no answer."""
    if reply["unchecked"] or reply["truncated"]:
        sys.exit(f"could not be checked: {reply['unchecked']}")
    return sum(p["volume_mm3"] for p in reply["interferences"])


def least_draft(half, way):
    """In degrees. Left out: the dowels' round holes, and what looks straight at the parting (the split
    face, the holes' ends)."""
    up = [f["plane_normal"][2] * way for f in half["faces"] if f["surface_type"] == "plane"]
    return math.degrees(math.asin(min(u for u in up if u > -1 + 1e-9)))


def main():
    cli = sys.argv[1] if len(sys.argv) > 1 else "solidcraft-cli"
    if json.loads(s.TARGET.read_text(encoding="utf-8"))["commands"] != s.commands():
        sys.exit("tools/parts/axe-head-set.json is not what make_axe_head_set.py writes: run that first")
    plugin = str(s.ROOT / "dist" / json.loads((s.ROOT / "plugin.json").read_text(encoding="utf-8"))["id"])
    approval = run(cli, [command("plugin.inspect", path=plugin)])[0]["approval"]

    def tool(entry, **params):
        body = [{"type": "body", "name": BLANK}]
        return command("plugin.run", path=plugin, approval=approval, entry=entry, params={"body": body, **params})

    wrong = []

    def check(right, what):
        print(("ok     " if right else "WRONG  ") + what)
        if not right:
            wrong.append(what)

    with tempfile.TemporaryDirectory() as tmp:
        design, made = Path(tmp) / "set.sc", Path(tmp) / "made.sc"
        run(cli, s.commands(), save=design)
        pattern = {"metal": "brass", "parting": "middle"}
        reply, measured = run(cli, [tool("sand-pattern", **pattern), command("inspect.measure")], design=design, save=made)
        reply = reply["result"]
        dowels, planned = reply["dowels"], reply["frames"]

        # The core put into its seat: the pattern grew about the head's middle, the core about X = 0.
        seat_x = MIDDLE + (s.EYE_X - MIDDLE) * s.SHRINK
        core_x = s.EYE_X * s.SHRINK + s.PLACES["Core"]
        # The sand: a block, less the head with its prints, larger by the same share. Not less the pattern
        # itself, whose dowel holes would leave plugs of sand.
        molded = [
            command("solid.move", bodies=["Core"], translate=[seat_x - core_x, 0, 0]),
            command("solid.box", length=220, width=270, height=170, corner=[-50, -135, -85], operation="new", body_name="Sand"),
            command("solid.scale", bodies=[BLANK], factor=s.SHRINK, origin=[MIDDLE, 0, 0]),
            command("solid.combine", target="Sand", tools=[BLANK], operation="cut"),
            command("inspect.interference", bodies=["Core"], against=["Sand"]),
            command("inspect.clearance", pairs=[["Core", "Sand"]], clearance=2),
        ]
        # The box closed: half B turned back over half A, the core between.
        a, b, c = (s.PLACES[n] for n in ("Core box A", "Core box B", "Core"))
        boxed = [
            command("solid.move", bodies=["Core box B"], translate=[a - b, 0, 0]),
            command("solid.move", bodies=["Core box B"], axis=[0, 1, 0], angle=180, origin=[a, 0, 0]),
            command("solid.move", bodies=["Core"], translate=[a - c, 0, 0]),
            command("inspect.interference", bodies=["Core"], against=["Core box A", "Core box B"]),
            command("inspect.interference", bodies=["Core box A"], against=["Core box B"]),
        ]
        framed = tool("sand-frames", parting="height", parting_height=planned["height_mm"], sand_side=planned["sand_side_mm"],
                      sand_above=planned["sand_above_mm"], sand_below=planned["sand_below_mm"])
        jobs = [
            (molded, design),
            (boxed, design),
            ([command("model.faces", body="Drag pattern"), command("model.faces", body="Cope pattern")], made),
            ([tool("sand-pattern", form="board", **pattern)], design),
            ([framed], design),
        ]
        with ThreadPoolExecutor(len(jobs)) as pool:
            molded, boxed, faces, board, framed = pool.map(lambda job: run(cli, job[0], design=job[1]), jobs)

    bodies = {body["name"]: body for body in measured["bodies"]}
    check(all(body["closed"] for body in bodies.values()), "every body is closed")
    for name, want in ISSUE.items():
        volume = bodies[name]["volume_mm3"]
        if name in PLAY:
            volume += sum(math.pi / 4 * (d + PLAY[name]) ** 2 * dowels["hole_depth_mm"] for d in dowels["diameters_mm"])
        check(math.isclose(volume, want, rel_tol=1e-5), f"{name}: {volume:.1f} mm3, in the issue {want:.1f}")
    check(not reply["no_draft"], "Sand pattern names no wall without draft")
    for half, way in zip(faces, (-1, 1)):
        least = least_draft(half, way)
        check(least > 1 - 1e-3, f"{half['body']}: least draft {least:.3f} degrees")
    for what, answer in (("core and sand", molded[-2]), ("core and closed box", boxed[-2]), ("the box's halves", boxed[-1])):
        volume = shared(answer)
        check(volume < 0.01, f"{what} share {volume} mm3")
    # The seat's oval is larger along its two axes; between them the room is a little less.
    room = molded[-1]["near"][0]["distance_mm"]
    check(0.2 < room <= s.CLEARANCE * s.SHRINK + 1e-3, f"least room round the core in its seat: {room:.3f} mm")
    board, framed = board[0]["result"], framed[0]["result"]
    check(board["bodies"] == ["Pattern board"] and not board["no_draft"], "the pattern on a board is one body")
    check(framed["inside_mm"] == planned["inside_mm"], f"Sand frames are {framed['inside_mm']} mm inside, as announced")
    if wrong:
        sys.exit("\n".join(wrong))


if __name__ == "__main__":
    main()
