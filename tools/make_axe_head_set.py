#!/usr/bin/env python3
"""Writes the drawn pieces of the axe head example (docs/axe-head.md) as a command script.

    python3 tools/make_axe_head_set.py        writes tools/parts/axe-head-set.json

The finished head is tools/parts/axe-head.json. Its eye is oval, and Sand core makes round cores only, so
the core, the core box and the bar that fills the eye (its ends are the core prints) are drawn here. Sand
pattern makes the pattern from the head with that bar. tools/make_test_parts.sh then builds the design,
tests/axe-head-set.sc, and tools/check_axe_head_set.py measures it. The numbers' sources are in the page.
"""

import json
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = ROOT / "tools/parts/axe-head-set.json"
INCH = 25.4

# From the book (NAVTRA 10578-C; the printed pages are in docs/axe-head.md).
SHRINK = 1 + (3 / 16) / 12  # brass
PRINT = 2 * INCH  # each core print
DRAG_END, COPE_END = 1, 5  # draft on the prints' ends, degrees
# The head: its eye in the middle, along Y, and how wide the head is there.
EYE, EYE_X, HEAD = (32, 13), 22, 58
# Our own choices (mm).
CLEARANCE = 0.25  # between the core and its seat, all round and at the ends
CLOSING = 1.5  # the cope's seat is this much longer at each end
VENT, PIN, PIN_HOLE = 4, 6, 6.3
CORE = HEAD + 2 * PRINT
HIGH = 7.5  # taller than half the eye: where the shapes that trim the prints' ends stop

# How far along X each piece is set aside; the head with its prints stays where it is.
PLACES = {"Casting": 150, "Core": -70, "Core box A": -140, "Core box B": -165}
COLOURS = {"Casting": "#9aa1ab", "Head with core prints": "#b5483a", "Core": "#d9b36c", "Core box A": "#e8a33d", "Core box B": "#5b8def"}


def command(command_id, **params):
    return {"command": command_id, "params": params}


def r4(x):
    return round(x, 4) + 0.0


def oval(grow, scale):
    """The eye's outline in X and Z, `grow` larger all round: 48 points, as in the head."""
    a, b = EYE[0] / 2 + grow, EYE[1] / 2 + grow
    turn = [math.tau * k / 48 for k in range(48)]
    return [[r4((EYE_X + a * math.cos(t)) * scale), r4(b * math.sin(t) * scale)] for t in turn]


def prism(name, plane, points, length, **more):
    return [
        command("sketch.create", plane=plane, name=name + " outline"),
        command("sketch.line", points=points, closed=True),
        command("sketch.finish"),
        command("solid.extrude", distance=r4(length), direction="symmetric", name=name, **more),
    ]


def seat_half(name, up, draft, longer):
    """Half of the bar that fills the eye and makes the prints: its ends lean by `draft`, narrower away from the split."""
    lean = math.tan(math.radians(draft))
    end = CORE / 2 + CLEARANCE + longer + EYE[1] / 2 * lean  # the clearance is there at the bottom of the seat too
    top = end - HIGH * lean
    ends = [[r4(-end), 0], [r4(end), 0], [r4(top), up * HIGH], [r4(-top), up * HIGH]]
    trim = name + " ends"
    return [
        *prism(name, "XZ", oval(CLEARANCE, 1), CORE + 40, operation="new", body_name=name),
        *prism(trim, "YZ", ends, 160, operation="new", body_name=trim),
        command("solid.combine", target=name, tools=[trim], operation="intersect", name=name + " trimmed"),
    ]


def core_box():
    """Two halves, open at both ends, with pins at three of the four corners, so they close one way only."""
    side, high = 8 * SHRINK, 16.5 * SHRINK
    long, wide = CORE * SHRINK, 60 * SHRINK
    steps = []
    for name, low in (("Core box A", -high), ("Core box B", 0)):
        steps.append(command("solid.box", length=r4(wide), width=r4(long), height=r4(high), corner=[r4(-side), r4(-long / 2), r4(low)], operation="new", body_name=name, name=name))
        steps += prism(name + " cavity", "XZ", oval(0, SHRINK), long + 40, operation="cut", targets=[name])
    for i, (x, y) in enumerate(((-1, -55), (45, -55), (-1, 48)), 1):
        at = [r4(x * SHRINK), r4(y * SHRINK)]
        steps.append(command("solid.cylinder", radius=PIN / 2, height=5, base=[*at, -1], axis="Z", operation="join", targets=["Core box A"], name=f"Box pin {i}"))
        steps.append(command("solid.cylinder", radius=PIN_HOLE / 2, height=5.1, base=[*at, -0.5], axis="Z", operation="cut", targets=["Core box B"], name=f"Box pin hole {i}"))
    return steps


def core():
    long = CORE * SHRINK
    return [
        *prism("Core", "XZ", oval(0, SHRINK), long, operation="new", body_name="Core"),
        command("solid.cylinder", radius=VENT / 2, height=r4(long + 2), base=[r4(EYE_X * SHRINK), r4(-long / 2 - 1), 0], axis="Y", operation="cut", targets=["Core"], name="Vent through the core"),
    ]


def head_with_prints():
    """What Sand pattern works on: a copy of the head, its eye filled, with the core prints on its two sides."""
    name = "Head with core prints"
    bars = [("Print bar below", -1, DRAG_END, 0), ("Print bar above", 1, COPE_END, CLOSING)]
    steps = [command("solid.move", bodies=["Casting"], copy=True, body_name=name)]
    for bar in bars:
        steps += seat_half(*bar)
    return steps + [command("solid.combine", target=name, tools=[bar[0] for bar in bars], operation="join", name="Eye filled, core prints on")]


def commands():
    head = json.loads((ROOT / "tools/parts/axe-head.json").read_text(encoding="utf-8"))["commands"]
    # Both halves of the box lie open side up.
    over = {"axis": [0, 1, 0], "angle": 180, "origin": [0, 0, 0]}
    steps = head + head_with_prints() + core() + core_box()
    steps += [command("solid.move", bodies=[name], translate=[x, 0, 0], name=name + " set aside", **(over if name == "Core box B" else {})) for name, x in PLACES.items()]
    return steps + [command("appearance.assign", bodies=[name], color=colour) for name, colour in COLOURS.items()]


def main():
    lines = ",\n".join(" " + json.dumps(s, separators=(",", ":")) for s in commands())
    TARGET.write_text('{"commands":[\n' + lines + "\n]}\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
