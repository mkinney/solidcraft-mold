#!/usr/bin/env python3
"""Builds the pipe spool example in SolidCraft and reads its bodies back.

    python3 tools/check_navy_pipe_spool.py [path to solidcraft-cli]

Checks that the committed command script is the generator's, that the nine bodies have the
volumes worked out here by hand, that no two of them share volume (the mold is closed in the
design), that the openings are open, and that docs/navy-pipe-spool.md gives the same volumes.
"""

import json
import math
import subprocess
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True  # no __pycache__ beside the tools
import make_navy_pipe_spool as spool

ROOT = Path(__file__).resolve().parent.parent
# The kernel's shapes here are exact, so a volume may differ from the sum by rounding only
# (the script's coordinates are rounded to 0.0001 mm).
TOLERANCE = 1e-5
CUBIC_MM = spool.INCH**3


def cylinder(radius, length):
    return math.pi * radius**2 * length


def cone(r1, r2, length):
    """A cone's frustum."""
    return math.pi * length * (r1 * r1 + r1 * r2 + r2 * r2) / 3


def fillet_ring(at_radius, angle, f):
    """The ring a fillet of radius `f` adds in the corner between the pipe and a flange face that
    meet at `angle`: its area times the path of its centroid (Pappus)."""
    tangent = f / math.tan(angle / 2)  # corner to where the arc touches each side
    half = (math.pi - angle) / 2  # half the arc's angle
    kite, sector = tangent * f, f * f * half
    # Heights above the pipe: the kite's two triangles, and the sector cut out of it.
    kite_height = (2 * f + tangent * math.sin(angle)) / 6
    sector_height = f - 2 * f * math.sin(half) / (3 * half) * math.sin(angle / 2)
    area = kite - sector
    moment = kite * kite_height - sector * sector_height
    return 2 * math.pi * (at_radius * area + moment)


def volumes():
    """Each body's volume in cubic inches, by hand."""
    s = spool
    b, pipe, k = s.HALF_BODY, s.PIPE_RADIUS, s.SHRINK
    casting = (
        2 * cylinder(s.FLANGE_RADIUS, s.FLANGE_THICKNESS)
        + cylinder(pipe, s.BETWEEN_FLANGES)
        - cylinder(s.BORE_RADIUS, 2 * s.FLANGE_OUTER)
        + 2 * fillet_ring(pipe, math.pi / 2, s.FILLET)
    )
    # The pattern from its middle to one end, then twice.
    drafted = math.pi - math.atan2(s.RIM - pipe, s.DRAFT)
    half = (
        cylinder(pipe, b - s.DRAFT)
        + cone(pipe, s.RIM, s.DRAFT)
        + cylinder(s.RIM, s.FACE - b)
        + cone(s.RIM, s.BORE_RADIUS, s.DRAFT)
        + cylinder(s.BORE_RADIUS, s.PRINT_LENGTH)
        + fillet_ring(pipe, drafted, s.FILLET)
    )
    pattern = 2 * half * k**3
    core = cylinder((s.BORE_RADIUS - s.CORE_RADIAL_GAP) * k, 2 * (s.PRINT_END * k - s.CORE_END_GAP))
    sand_half = 4 * s.MOLD_X * s.MOLD_Y * s.MOLD_Z - pattern / 2
    frame = 4 * ((s.MOLD_X + s.FLASK_WALL) * (s.MOLD_Y + s.FLASK_WALL) - s.MOLD_X * s.MOLD_Y) * s.MOLD_Z
    # A lug overlaps the wall by what it reaches into it past the sand.
    lug = (s.LUG_IN + s.LUG_OVER - (s.LUG_IN - s.LUG_OUT)) * 2 * s.LUG_OVER * s.LUG_THICKNESS
    pins = len(s.PINS)
    radius = (s.BORE_RADIUS - s.CORE_RADIAL_GAP) * k  # the box makes the core
    side = radius + s.BOX_WALL
    long = s.PRINT_END * k - s.CORE_END_GAP
    core_box = 2 * (long + s.BOX_WALL) * 2 * side * side - cylinder(radius, 2 * long) / 2
    return {
        "Casting": casting,
        "Drag pattern": pattern / 2,
        "Cope pattern": pattern / 2,
        "Core": core,
        "Core box": core_box,
        "Drag sand": sand_half,
        "Cope sand": sand_half,
        "Drag flask": frame + pins * (lug + cylinder(s.PIN_RADIUS, s.PIN_HEIGHT)),
        "Cope flask": frame + pins * (lug - cylinder(s.HOLE_RADIUS, s.LUG_THICKNESS)),
    }


def points():
    """(body, point in inches, is it material, what that shows)."""
    s = spool
    x, y, z, w = s.MOLD_X, s.MOLD_Y, s.MOLD_Z, s.FLASK_WALL
    cx, cy = s.ASIDE["Casting"]
    bx, by = s.ASIDE["Core box"]
    wall = (s.BORE_RADIUS + s.PIPE_RADIUS) / 2
    out = [
        ("Casting", (cx, cy, 0), False, "the bore is open in the middle"),
        ("Casting", (cx - s.FLANGE_OUTER + 0.01, cy, 0), False, "the bore is open at one end"),
        ("Casting", (cx + s.FLANGE_OUTER - 0.01, cy, 0), False, "the bore is open at the other"),
        ("Casting", (cx, cy + wall, 0), True, "the pipe has a wall"),
        ("Core box", (bx, by, -0.01), False, "the core cavity is open at the top"),
        ("Core box", (bx, by, -s.BORE_RADIUS), False, "the core cavity is deep enough"),
        ("Core box", (bx + s.core_size()[1] / 2 + s.BOX_WALL / 2, by, -0.1), True, "the box has an end"),
        ("Core", (0, 0, 0), True, "the core is in the closed mold"),
    ]
    for half, up in (("Drag", -1), ("Cope", 1)):
        sand, flask = half + " sand", half + " flask"
        out += [
            (sand, (0, 0, up * 0.5), False, "the mold cavity is empty of sand"),
            (sand, (x - 0.1, y - 0.1, up * 0.5), True, "there is sand round the cavity"),
            (flask, (x - 0.1, y - 0.1, up * 0.5), False, "the flask is open inside"),
            (flask, (x - 0.1, y - 0.1, up * (z - 0.01)), False, "the flask is open to its face"),
            (flask, (x + w / 2, y - 0.1, up * 0.5), True, "the flask has a wall"),
        ]
    for px, py in s.PINS:
        out += [
            ("Drag flask", (px, py, 0.5), True, "a pin stands above the parting"),
            ("Cope flask", (px, py, 0.5), False, "the hole over the pin is open"),
            ("Cope flask", (px, py, s.LUG_THICKNESS - 0.01), False, "the hole goes through"),
            ("Cope flask", (px, py + 0.4, 0.5), True, "the hole has a lug round it"),
        ]
    return out


def read_back(cli):
    script = json.loads((ROOT / "tools/parts/navy-pipe-spool.json").read_text())["commands"]
    asked = points()
    queries = [spool.command("inspect.measure"), spool.command("inspect.interference")]
    queries += [spool.command("inspect.classify_points", body=body, points=[[spool.mm(v) for v in p]]) for body, p, _, _ in asked]
    with tempfile.TemporaryDirectory() as tmp:
        run, out = Path(tmp) / "run.json", Path(tmp) / "out.json"
        run.write_text(json.dumps({"commands": script + queries}))
        subprocess.run([cli, "run", str(run), "--results", "--quiet", "--json-out", str(out)], check=True)
        results = json.loads(out.read_text())
    return asked, results[len(script) :]


def main():
    cli = sys.argv[1] if len(sys.argv) > 1 else "solidcraft-cli"
    wrong = []
    committed = json.loads((ROOT / "tools/parts/navy-pipe-spool.json").read_text())["commands"]
    if committed != spool.commands():
        wrong.append("tools/parts/navy-pipe-spool.json is not what tools/make_navy_pipe_spool.py writes")
    # Two half cores pasted together must be the core. (The box is set aside by a later step.)
    steps = {c["params"].get("name"): c["params"] for c in committed}
    core, cavity = ({key: steps[step][key] for key in ("radius", "height", "base", "axis")} for step in ("Core", "Core cavity"))
    if core != cavity:
        wrong.append(f"the core box does not make the core: its cavity is {cavity}, the core {core}")
    asked, (measured, overlap, *classes) = read_back(cli)

    expected = volumes()
    bodies = {b["name"]: b for b in measured["bodies"]}
    if sorted(bodies) != sorted(expected) or measured["body_count"] != len(expected):
        sys.exit(f"the bodies are {sorted(bodies)}, not {sorted(expected)}")
    doc = (ROOT / "docs/navy-pipe-spool.md").read_text(encoding="utf-8").splitlines()
    for name, cubic_inches in expected.items():
        made, by_hand = bodies[name]["volume_mm3"], cubic_inches * CUBIC_MM
        print(f"{name:13} {made / 1000:10.1f} cm3, by hand {by_hand / 1000:10.1f}")
        if not math.isclose(made, by_hand, rel_tol=TOLERANCE):
            wrong.append(f"{name}: {made:.1f} mm3 made, {by_hand:.1f} mm3 by hand")
        if not bodies[name]["closed"]:
            wrong.append(f"{name} is not a closed solid")
        if not any(line.startswith(f"| {name} |") and f"{made / 1000:.1f} cm3" in line for line in doc):
            wrong.append(f"docs/navy-pipe-spool.md does not give {name} as {made / 1000:.1f} cm3")

    if overlap["count"] or overlap["unchecked"] or overlap["checked"] != len(expected):
        wrong.append(f"overlaps: {overlap['interferences']}, unchecked: {overlap['unchecked']}")
    else:
        print(f"no two of the {overlap['checked']} bodies share volume")

    for (body, point, material, what), reply in zip(asked, classes, strict=True):
        found = reply["results"][0]["class"]
        if found != ("inside" if material else "outside"):
            wrong.append(f"{body} at {point} in is {found}: {what}")
    print(f"{len(asked)} points checked")

    if wrong:
        sys.exit("\n".join(wrong))


if __name__ == "__main__":
    main()
