#!/usr/bin/env python3
"""Writes tools/parts/navy-pipe-spool.json, the pipe spool sand casting example.

The sources, with their pages, are in docs/navy-pipe-spool.md. Below, "course" is NAVTRA 10578-C
(1973), "manual" is NAVSHIPS 250-0334 (1958) and "ours" is a choice of this example.
Lengths are in inches, as on the drawing; the script SolidCraft runs is in millimetres.
"""

import json
from pathlib import Path

INCH = 25.4

# The finished casting: course, figure 14-2 A.
BETWEEN_FLANGES = 5.0
FLANGE_THICKNESS = 13 / 16
FLANGE_RADIUS = 6.5 / 2
BORE_RADIUS = 2.5 / 2
WALL = 5 / 16
FILLET = 1 / 4

# The pattern.
SHRINK = 1 + (1 / 8) / 12  # gray iron, 1/8 in per foot: manual, table 4
FINISH = 1 / 8  # on the flange faces and rims: course, figure 14-2
DRAFT = 1 / 16  # on both faces of each flange: course, figure 14-2 D
PRINT_LENGTH = 2 * BORE_RADIUS  # at least the core's diameter: manual, table 3

# The core: its clearance in the prints is ours.
CORE_RADIAL_GAP = 0.004
CORE_END_GAP = 0.01

# The sand, flasks and core box: all ours.
SAND_ROUND = 2.0
SAND_PAST_PRINTS = 0.75
FLASK_WALL = 0.75
BOX_WALL = 0.75
LUG_OUT = 0.6  # from the flask's wall to the pin
LUG_IN = 0.7  # from the pin back into the wall
LUG_OVER = 0.6  # from the pin outwards, and each side of it
LUG_THICKNESS = 1.0
PIN_RADIUS, HOLE_RADIUS = 0.25, 0.26
PIN_HEIGHT = 0.89  # above the parting
PIN_SIDE = 1.2  # the two pins at one end, each side of the middle

# Where the pieces that are not part of the closed mold are set down beside it (x, y): ours.
ASIDE = {
    "Casting": (18, 8),
    "Drag pattern": (18, 0),
    "Cope pattern": (18, -8),
    "Core box": (18, -15),
}

# Derived.
PIPE_RADIUS = BORE_RADIUS + WALL
HALF_BODY = BETWEEN_FLANGES / 2
FLANGE_OUTER = HALF_BODY + FLANGE_THICKNESS  # half the casting's length
FACE = FLANGE_OUTER + FINISH  # the pattern's flange face at the rim
RIM = FLANGE_RADIUS + FINISH
PRINT_END = FACE + DRAFT + PRINT_LENGTH  # half the pattern's length
MOLD_X = PRINT_END * SHRINK + SAND_PAST_PRINTS
MOLD_Y = MOLD_Z = RIM * SHRINK + SAND_ROUND
PINS = [
    (-MOLD_X - FLASK_WALL - LUG_OUT, -PIN_SIDE),
    (-MOLD_X - FLASK_WALL - LUG_OUT, PIN_SIDE),
    (MOLD_X + FLASK_WALL + LUG_OUT, 0.0),  # one at this end: the flasks close one way only
]


def mm(v):
    return round(v * INCH, 4)


def command(command_id, **params):
    return {"command": command_id, "params": params}


def revolve(name, profile, scale=1.0):
    """A body turned about X from its half profile of (x, radius)."""
    points = [[mm(x * scale), mm(r * scale)] for x, r in profile]
    return [
        command("sketch.create", plane="XY", name=name + " profile"),
        command("sketch.line", points=points, closed=True),
        command("sketch.finish"),
        command("solid.revolve", axis="x", angle=360, name=name, body_name=name, operation="new"),
    ]


def solid(kind, body, operation, step, **params):
    if operation == "new":
        params["body_name"] = body
    else:
        params["targets"] = [body]
    return command(kind, operation=operation, name=step or body, **params)


def cylinder(body, radius, length, start, operation="new", step=None):
    """A cylinder along X."""
    return solid("solid.cylinder", body, operation, step, radius=mm(radius), height=mm(length), base=[mm(start), 0, 0], axis="X")


def box(body, low, high, operation="new", step=None):
    size = [mm(b - a) for a, b in zip(low, high)]
    return solid("solid.box", body, operation, step, length=size[0], width=size[1], height=size[2], corner=[mm(v) for v in low])


def upright(body, radius, x, y, z, height, operation, step):
    """A pin or a hole, along Z."""
    return solid("solid.cylinder", body, operation, step, radius=mm(radius), height=mm(height), base=[mm(x), mm(y), mm(z)], axis="Z")


def corner(x, r, scale=1.0):
    return [mm(x * scale), mm(r * scale), 0]


def split_at_parting(body, keep_at, other, step):
    return command(
        "solid.split_body",
        body=body,
        plane={"origin": [0, 0, 0], "normal": [0, 0, 1]},
        keep_name_at=[mm(v) for v in keep_at],
        body_names=[other],
        name=step,
    )


def casting():
    b, o, rim, pipe = HALF_BODY, FLANGE_OUTER, FLANGE_RADIUS, PIPE_RADIUS
    profile = [(-o, 0), (-o, rim), (-b, rim), (-b, pipe), (b, pipe), (b, rim), (o, rim), (o, 0)]
    return revolve("Casting", profile) + [
        command("solid.fillet", edges=[corner(b, pipe), corner(-b, pipe)], radius=mm(FILLET), name="Fillets"),
        cylinder("Casting", BORE_RADIUS, 2 * o + 1, -o - 0.5, "cut", "Bore"),
    ]


def pattern():
    b, pipe, end, print_radius = HALF_BODY, PIPE_RADIUS, PRINT_END, BORE_RADIUS
    half = [(-end, 0), (-end, print_radius), (-FACE - DRAFT, print_radius), (-FACE, RIM), (-b, RIM), (-b + DRAFT, pipe)]
    profile = half + [(-x, r) for x, r in reversed(half)]
    edges = [corner(b - DRAFT, pipe, SHRINK), corner(-b + DRAFT, pipe, SHRINK)]
    return revolve("Drag pattern", profile, SHRINK) + [
        command("solid.fillet", edges=edges, radius=mm(FILLET * SHRINK), name="Pattern fillets"),
    ]


def core_size():
    """The core's radius and length: what is in the closed mold, and what the core box makes."""
    return (BORE_RADIUS - CORE_RADIAL_GAP) * SHRINK, 2 * (PRINT_END * SHRINK - CORE_END_GAP)


def sand_and_core():
    x, y, z = MOLD_X, MOLD_Y, MOLD_Z
    radius, length = core_size()
    return [
        box("Drag sand", (-x, -y, -z), (x, y, z)),
        command("solid.combine", target="Drag sand", tools=["Drag pattern"], operation="cut", keep_tools=True, name="Pattern drawn"),
        split_at_parting("Drag sand", (x - 0.2, y - 0.2, -1), "Cope sand", "Parting of the sand"),
        split_at_parting("Drag pattern", (0, 0, -1), "Cope pattern", "Parting of the pattern"),
        cylinder("Core", radius, length, -length / 2),
    ]


def flasks():
    x, y, z, w = MOLD_X, MOLD_Y, MOLD_Z, FLASK_WALL
    halves = [("Drag flask", -z, 0.0, -LUG_THICKNESS), ("Cope flask", 0.0, z, 0.0)]
    steps = []
    for name, low, high, _ in halves:
        steps.append(box(name, (-x - w, -y - w, low), (x + w, y + w, high)))
        steps.append(box(name, (-x, -y, low - 1), (x, y, high + 1), "cut", name + " inside"))
    for i, (px, py) in enumerate(PINS, 1):
        out = -1 if px < 0 else 1
        a, b = sorted((px - out * LUG_IN, px + out * LUG_OVER))
        for name, _, _, lug_low in halves:
            steps.append(box(name, (a, py - LUG_OVER, lug_low), (b, py + LUG_OVER, lug_low + LUG_THICKNESS), "join", f"{name} lug {i}"))
        steps.append(upright("Cope flask", HOLE_RADIUS, px, py, -0.1, LUG_THICKNESS + 0.2, "cut", f"Pin hole {i}"))
        steps.append(upright("Drag flask", PIN_RADIUS, px, py, -0.01, PIN_HEIGHT + 0.01, "join", f"Pin {i}"))
    return steps


def core_box():
    """Half a dump box: it makes half a core, and two halves are pasted together (course, p. 367)."""
    radius, length = core_size()
    half_length = length / 2
    side = radius + BOX_WALL
    return [
        box("Core box", (-half_length - BOX_WALL, -side, -side), (half_length + BOX_WALL, side, 0)),
        cylinder("Core box", radius, length, -half_length, "cut", "Core cavity"),
    ]


def set_aside():
    return [
        command("solid.move", bodies=[name], translate=[mm(x), mm(y), 0], name=f"{name} set aside")
        for name, (x, y) in ASIDE.items()
    ]


def commands():
    return casting() + pattern() + sand_and_core() + flasks() + core_box() + set_aside()


if __name__ == "__main__":
    out = Path(__file__).resolve().parent / "parts" / "navy-pipe-spool.json"
    lines = ",\n".join("  " + json.dumps(c) for c in commands())
    out.write_text('{"commands":[\n' + lines + "\n]}\n", newline="\n")
    print(out.name)
