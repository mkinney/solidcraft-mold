#!/usr/bin/env python3
"""Checks the pipe spool sand casting set (docs/pipe-spool-set.md), which closes in the design.

    python3 tools/check_pipe_spool_set.py [solidcraft-cli]     (after scripts/build.sh)

Builds the set twice, from its command script and again with the plugin's tools. Each time, every
body must have the volume worked out here by hand, no two may overlap, and the openings must be open.
"""

import json
import math
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True  # no __pycache__ beside the tools
import make_pipe_spool_set as s

PI, K = math.pi, s.SHRINK
BOARD, DRESSED = 0.75, 5.5  # a dressed 1 x 6
INSIDE = (16.25, 11.0)  # the flasks' inside, each up to the next 1/4 in
CLEAR = s.CLEARANCE / s.INCH
# The core, and its flat: 0.7 of its radius off the axis, over three quarters of one print.
RADIUS, PRINT = s.BORE_RADIUS * K, (s.DRAFT + s.PRINT) * K
LENGTH = 2 * (s.FACE * K + PRINT)
FLAT, FLAT_LONG = 0.7 * RADIUS, 0.75 * PRINT


def cylinder(radius, length):
    return PI * radius**2 * length


def cone(r1, r2, length):
    return PI * length * (r1 * r1 + r1 * r2 + r2 * r2) / 3


def segment(r, d):
    """What a flat `d` off the middle takes off a disc."""
    return r * r * math.acos(d / r) - d * math.sqrt(r * r - d * d)


def fillet_ring(at_radius, angle, f):
    """The ring a fillet of radius `f` adds between the pipe and a flange face that meet at
    `angle`: its area times its centroid's path (Pappus)."""
    tangent = f / math.tan(angle / 2)
    half = (PI - angle) / 2  # half the arc's angle
    kite, sector = tangent * f, f * f * half
    kite_height = (2 * f + tangent * math.sin(angle)) / 6
    sector_height = f - 2 * f * math.sin(half) / (3 * half) * math.sin(angle / 2)
    return 2 * PI * (at_radius * (kite - sector) + kite * kite_height - sector * sector_height)


def volumes():
    """Each body's volume in cubic inches."""
    pipe, rim = s.PIPE_RADIUS, s.RIM
    casting = (
        2 * cylinder(s.FLANGE_RADIUS, s.FLANGE) + cylinder(pipe, 2 * s.HALF_BODY)
        - cylinder(s.BORE_RADIUS, 2 * (s.HALF_BODY + s.FLANGE)) + 2 * fillet_ring(pipe, PI / 2, s.FILLET)
    )
    # The pattern from its middle to one end. A print is a clearance thicker than the core, so it
    # starts a little way up the drafted face.
    seat = RADIUS + CLEAR
    up = s.DRAFT * K * (rim * K - seat) / (rim * K - RADIUS)
    drafted = PI - math.atan2(rim - pipe, s.DRAFT)
    pattern = (
        K**3 * (cylinder(pipe, s.HALF_BODY - s.DRAFT) + cone(pipe, rim, s.DRAFT) + cylinder(rim, s.FACE - s.HALF_BODY)
                + fillet_ring(pipe, drafted, s.FILLET))
        + cone(rim * K, seat, up) + cylinder(seat, LENGTH / 2 + CLEAR - s.FACE * K - up)
    )
    drag_pattern = pattern - segment(seat, FLAT + CLEAR) * FLAT_LONG
    # The core box: walls of 12 mm, open at one end; 6 mm keys, one square and two round, with
    # sockets 0.2 mm bigger all round; four 3.4 mm bolt holes.
    side = RADIUS + 12 / s.INCH
    half_box = (LENGTH + 12 / s.INCH) * 2 * side * side - cylinder(RADIUS, LENGTH) / 2 - 4 * cylinder(1.7 / s.INCH, side)
    keys = lambda d: (d**3 / 2 + 2 * PI * d**3 / 12) / s.INCH**3
    x, y = INSIDE
    groove = s.GROOVE / s.INCH
    grooves = 2 * groove * ((x + 2 * groove) * (y + 2 * groove) - x * y)
    sand = x * y * DRESSED + grooves
    # Lock blocks of 1 1/2 x 2 in, four of them or as much in tongues; then the letters.
    frame = ((x + 2 * BOARD) * (y + 2 * BOARD) - x * y) * DRESSED - grooves + 4 * BOARD * 1.5 * 2
    return {
        "Casting": casting,
        "Drag pattern": drag_pattern,
        "Cope pattern": pattern,
        "Core": cylinder(RADIUS, LENGTH) - segment(RADIUS, FLAT) * FLAT_LONG,
        "Core box bottom": half_box + segment(RADIUS, FLAT) * FLAT_LONG + keys(6),
        "Core box top": half_box - keys(6.4),
        "Drag sand": sand - drag_pattern,
        "Cope sand": sand - pattern,
        "Drag flask": frame - 0.5 * 0.075,
        "Cope flask": frame - 0.4 * 0.075,
    }


def points():
    """(body, point in inches, is it material)."""
    cx, cy = s.ASIDE["Casting"]
    end = s.HALF_BODY + s.FLANGE - 0.01
    out = [("Casting", (cx + x, cy, 0), False) for x in (-end, 0, end)]
    out += [("Core", (0, 0, 0), True), ("Core", (LENGTH / 2 - 0.1, 0, -FLAT - 0.05), False)]
    for name in ("Core box top", "Core box bottom"):
        bx, by = s.ASIDE[name]
        out += [(name, (bx, by, -0.05), False), (name, (bx, by, -RADIUS - 0.2), True)]
    for half, up in (("Drag", -1), ("Cope", 1)):
        x, y = INSIDE[0] / 2, INSIDE[1] / 2
        out += [
            (half + " sand", (0, 0, up * 0.5), False),  # the cavity
            (half + " sand", (LENGTH / 2 - 0.1, 0, up * 0.5), False),  # the core's seat
            (half + " sand", (0, 0, up * (DRESSED - 0.1)), True),
            (half + " sand", (x + 0.1, 0, up * DRESSED / 3), True),  # in a groove
            (half + " flask", (x - 0.1, y - 0.1, up * (DRESSED - 0.01)), False),
            (half + " flask", (x + 0.4, y - 0.1, up * 0.1), True),
        ]
    return out


def check(cli, what, steps=(), design=None):
    asked, want = points(), volumes()
    queries = [s.command("inspect.measure"), s.command("inspect.interference")]
    queries += [s.command("inspect.classify_points", body=b, points=[[s.mm(v) for v in p]]) for b, p, _ in asked]
    measured, overlap, *classes = s.run(cli, [*steps, *queries], design=design)[len(steps):]
    made = {b["name"]: b for b in measured["bodies"]}
    if sorted(made) != sorted(want):
        return [f"{what}: the bodies are {sorted(made)}, not {sorted(want)}"]
    wrong = []
    for name, inches in want.items():
        volume, by_hand = made[name]["volume_mm3"], inches * s.INCH**3
        print(f"{what}: {name:16} {volume / 1000:9.1f} cm3, by hand {by_hand / 1000:9.1f}")
        # Coordinates are rounded to 0.0001 mm.
        if not made[name]["closed"] or not math.isclose(volume, by_hand, rel_tol=1e-5):
            wrong.append(f"{what}: {name} is {volume:.1f} mm3, by hand {by_hand:.1f}")
    if overlap["count"] or overlap["unchecked"] or overlap["checked"] != len(want):
        wrong.append(f"{what}: overlaps {overlap['interferences']}, unchecked {overlap['unchecked']}")
    for (body, point, material), reply in zip(asked, classes, strict=True):
        found = reply["results"][0]["class"]
        if found != ("inside" if material else "outside"):
            wrong.append(f"{what}: {body} at {point} in is {found}")
    return wrong


def main():
    cli = sys.argv[1] if len(sys.argv) > 1 else "solidcraft-cli"
    script = json.loads((s.ROOT / "tools/parts/pipe-spool-set.json").read_text(encoding="utf-8"))["commands"]
    wrong = check(cli, "script", steps=script)
    with tempfile.TemporaryDirectory() as tmp:
        built = Path(tmp) / "built.sc"
        s.build(cli, built)
        wrong += check(cli, "tools", design=built)
    if wrong:
        sys.exit("\n".join(wrong))
    print("no two bodies overlap, and every opening is open")


if __name__ == "__main__":
    main()
