#!/usr/bin/env python3
"""Measures what Sand Pattern makes, on parts of tests/ and on boxes made here (rounded corners and rims,
tall and flat ones, split at an end), with SolidCraft's own commands.

    python3 tools/sand_pattern_check.py [--cli solidcraft-cli] [--pkg dist/solidcraft-mold] [part ...]

Run scripts/build.sh first. For each part it makes the loose pattern and the board, and checks, from
the saved bodies and not from the tool's reply:

- size: the part, made larger here by the table's shrinkage, lies wholly inside the pattern; the
  pattern is as high as it, and wider only by its draft (and by its core prints);
- the pattern's bodies share no volume;
- draft: every flat, cylindrical or conical wall has its least draft, or is one the reply names;
- the halves' outlines at the parting are less than 0.01 mm apart;
- every dowel hole has 2 mm of pattern round it and past its end;
- the sand: Sand Frames is run as the job sheet says, and on all six sides at least the sand that was
  asked for lies between the pattern and the frames' inside, bottom and top;
- the board: the cope of those frames is lifted by the board, and the board touches neither frame, turned
  end for end it does;
- the core that Sand Core makes as the job sheet says lies in the prints with its clearance.

Prints one line for each part and ends with an error when one is wrong.
"""
import argparse
import json
import math
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Inches per foot: NAVTRA 10578-C, table 10-1, page 303.
TABLE = {"cast-iron": 1 / 8, "steel": 1 / 4, "aluminum": 5 / 32, "brass": 3 / 16, "bronze": 3 / 16}
# Part, metal, and the settings the part needs; `turn`: laid down first, by degrees about Y.
PARTS = [
    ("pipe-spool", "cast-iron", {"parting": "middle"}),
    ("cube", "steel", {}),
    ("block", "aluminum", {"parting": "middle"}),
    ("cylinder", "brass", {}),
    ("l-block", "bronze", {}),
    ("plate-with-two-bosses", "cast-iron", {}),
    ("pocket-block", "aluminum", {}),
    ("round-corner-block", "brass", {}),
    ("raised-l", "steel", {}),
    ("cup", "aluminum", {}),
    ("wedge", "cast-iron", {}),
    ("cylinder-40-x-60", "bronze", {"parting": "middle", "turn": 90}),
    ("short-spool", "cast-iron", {"parting": "middle", "turn": 90}),
    ("stepped-block", "steel", {}),
    ("ball", "aluminum", {}),
    ("cone", "steel", {}),
    ("plaque", "aluminum", {}),
    ("bar-200-x-20", "brass", {"parting": "middle"}),
]
# Boxes made here: length, width, height, the radius of the upright edges and of the top rim (which makes the
# tool take all rounds off and put them back).
SHAPES = {
    "corners 25 rim 4": (120, 80, 40, 25, 4),
    "corners 30 rim 4": (120, 80, 40, 30, 4),
    "corners 15 rim 3": (60, 40, 30, 15, 3),
    "corners 15": (60, 40, 30, 15, 0),
    "corners 19 rim 2": (80, 40, 24, 19, 2),
    "tall": (60, 60, 100, 0, 0),
    "tall corners 20 rim 5": (60, 60, 100, 20, 5),
    "tall at its top": (50, 50, 150, 10, 0),
    "taller": (60, 60, 200, 0, 0),
    "low block": (60, 60, 38, 0, 0),
    "low corners 25 rim 3": (60, 60, 38, 25, 3),
    "flat": (200, 120, 8, 0, 0),
    "flat corners 30 rim 2": (200, 120, 12, 30, 2),
    "big": (300, 200, 60, 40, 6),
}


def at_height(h, **more):
    return {"parting": "height", "parting_height": h, **more}


def on_face(body, *points, mm):
    return {"finish_faces": [{"type": "face", "body": body, "point": p} for p in points], "allowance": mm}


def machined(name, base, mm):
    x, y, z, *_ = SHAPES[name]
    return {"finish_faces": [{"type": "face", "body": "Shape", "point": [x / 2, y / 2, 0 if base else z]}], "allowance": mm}


PARTS += [
    ("corners 25 rim 4", "cast-iron", {"parting": "middle"}),
    ("corners 25 rim 4", "steel", {"parting": "middle"}),
    ("corners 30 rim 4", "steel", {"parting": "middle"}),
    ("corners 15 rim 3", "cast-iron", {"parting": "middle"}),
    ("corners 15", "steel", {"parting": "middle"}),
    ("corners 19 rim 2", "steel", {"parting": "middle", "dowel_diameter": 4}),
    ("tall", "steel", at_height(78, sand_below=10, **machined("tall", True, 6.4))),
    ("tall", "cast-iron", at_height(78, sand_below=10, **machined("tall", True, 3.2))),
    ("tall corners 20 rim 5", "steel", at_height(60, sand_side=10, sand_above=10, sand_below=10)),
    ("tall at its top", "steel", at_height(150, sand_below=34, sand_side=25)),
    ("taller", "cast-iron", at_height(0, sand_above=34, **machined("taller", False, 3.2))),
    ("low block", "steel", at_height(0, **machined("low block", False, 6.4))),
    ("low block", "cast-iron", at_height(38, **machined("low block", True, 3.2))),
    ("low corners 25 rim 3", "steel", {"parting": "middle", "sand_side": 30}),
    ("flat", "steel", at_height(0, sand_side=10, sand_above=80)),
    ("flat corners 30 rim 2", "cast-iron", {"parting": "middle", "dowel_diameter": 3}),
    ("big", "steel", {"parting": "middle", "sand_above": 58, "sand_below": 58}),
    # Rounds at the feet of a rib and of a boss, which do not touch; extra metal on faces with round corners and a
    # round rim, and on the end that the part is split at; a split at a top that has more than three decimals.
    ("rib-and-boss", "cast-iron", at_height(0)),
    ("rib-and-boss", "steel", at_height(0)),
    ("round-corner-plate", "cast-iron", at_height(0, **on_face("Round corner plate", [60, 40, 20], mm=3.2))),
    ("round-corner-plate", "steel", at_height(0, **on_face("Round corner plate", [60, 40, 0], mm=3.2))),
    # A low boss on such a plate, its top picked too, as the refusal without that says.
    ("round-corner-low-boss", "cast-iron", at_height(0, **on_face("Round corner low boss", [10, 40, 12], [60, 40, 14], mm=3.2))),
    ("round-rim-block-tight", "cast-iron", at_height(0, **on_face("Tight rim block", [50, 35, 40], mm=3.2))),
    ("hub-blank", "cast-iron", at_height(0, **on_face("Hub", [0, 0, 0], mm=3.2))),
    ("plate-five-sixteenths", "cast-iron", at_height(7.9375)),
]
# Extra metal beside something low, in both amounts: a raised face and end pads picked with what is round them, and
# a chamfer and an imported round at the foot of a boss.
for metal, mm in (("cast-iron", 3.2), ("aluminum", 1.6)):
    PARTS += [
        ("raised-face-flange", metal, at_height(0, **on_face("Flange", [35, 0, 21.6], [60, 0, 20], mm=mm))),
        ("plate-end-pads", metal, at_height(0, **on_face("Pad plate", [10, 40, 14], [110, 40, 14], [60, 40, 12], mm=mm))),
        ("boss-chamfered-foot", metal, at_height(0, **on_face("Chamfered foot", [10, 40, 12], [60, 40, 42], mm=mm))),
        ("boss-foot-round-imported", metal, at_height(0, **on_face("Imported boss", [10, 40, 12], [60, 40, 42], mm=mm))),
    ]
DRAFT, INSIDE = 1.0, 2.0  # degrees, the tool's defaults
MEET = 0.01
DOWEL_WALL = 2.0  # mm, the tool's own choice
SAND = 50.8  # mm, the dialog's default on every side
FRAME = 19.05  # mm, the frames' boards; the lock blocks on the X ends are as thick again


def command(name, **params):
    return {"command": name, "params": params}


class Host:
    def __init__(self, cli, pkg):
        self.cli, self.pkg = cli, str(Path(pkg).resolve())
        self.approval = self.run([command("plugin.inspect", path=self.pkg)])[0]["approval"]

    def tool(self, entry, params):
        return command("plugin.run", path=self.pkg, approval=self.approval, entry=entry, params=params)

    def run(self, steps, design=None, save=None):
        with tempfile.TemporaryDirectory() as tmp:
            script, out = Path(tmp) / "run.json", Path(tmp) / "out.json"
            script.write_text(json.dumps({"commands": steps}))
            call = [self.cli, "run", str(script), "--results", "--quiet", "--json-out", str(out)]
            call += ["--in", str(design)] if design else []
            call += ["--save", str(save)] if save else []
            done = subprocess.run(call, capture_output=True, text=True, timeout=170)
            reply = json.loads(out.read_text()) if out.exists() and out.read_text().strip() else {"error": done.stderr[-600:]}
            if isinstance(reply, dict):
                raise RuntimeError(json.dumps(reply.get("error"))[:600])
            return reply


def outline(mesh, z):
    """The edges of a half's flat face at the parting: those with that face on one side only."""
    flat = lambda t: all(abs(mesh["positions"][i][2] - z) < 1e-4 for i in t)
    count = {}
    for t in mesh["triangles"]:
        if flat(t):
            for a, b in ((t[0], t[1]), (t[1], t[2]), (t[2], t[0])):
                pa, pb = (tuple(round(c, 6) for c in mesh["positions"][i][:2]) for i in (a, b))
                key = (min(pa, pb), max(pa, pb))
                count[key] = count.get(key, 0) + 1
    return [k for k, n in count.items() if n == 1]


def off(points, edges):
    """The farthest that a point is from the nearest edge."""
    worst = 0.0
    for x, y in points:
        best = math.inf
        for (ax, ay), (bx, by) in edges:
            dx, dy = bx - ax, by - ay
            t = max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy or 1.0)))
            best = min(best, math.hypot(x - ax - t * dx, y - ay - t * dy))
        worst = max(worst, best)
    return worst


def dowel_wall(mesh, way, z, at, diameter, deep):
    """The pattern left round a dowel's hole in one half, up to DOWEL_WALL past its end: from the hole's own
    wall to the nearest other surface. Below 0 when the hole breaks out, minus infinity without a hole."""
    def own(p):
        return math.hypot(p[0] - at[0], p[1] - at[1]) < diameter / 2 + 0.02 and (p[2] - z) * way < deep + 0.02

    best, found = math.inf, False
    for t in mesh["triangles"]:
        c = [mesh["positions"][i] for i in t]
        if all(abs(p[2] - z) < 1e-4 for p in c):
            continue
        if all(own(p) for p in c):
            found = True
            continue
        # What lies between the parting and DOWEL_WALL past the hole's end, seen from above.
        for level, keep in ((z, way), (z + way * (deep + DOWEL_WALL - 0.02), -way)):
            cut = []
            for a, b in zip(c, c[1:] + c[:1]):
                u, v = (a[2] - level) * keep, (b[2] - level) * keep
                if u >= 0:
                    cut.append(a)
                if u * v < 0:
                    cut.append([a[k] + (b[k] - a[k]) * u / (u - v) for k in range(3)])
            c = cut
        if not c:
            continue
        flat = [p[:2] for p in c]
        sides = list(zip(flat, flat[1:] + flat[:1]))
        turns = [(b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]) for a, b in sides]
        best = min(best, 0.0 if min(turns) > 1e-9 or max(turns) < -1e-9 else off([at], sides))
    return best - diameter / 2 if found else -math.inf


def shape(name):
    """The commands for one of SHAPES."""
    x, y, z, corner, rim = SHAPES[name]
    steps = [command("solid.box", length=x, width=y, height=z, corner=[0, 0, 0], body_name="Shape")]
    if corner:
        steps.append(command("solid.fillet", edges=[[a, b, z / 2] for a in (0, x) for b in (0, y)], radius=corner))
    if rim:
        c = corner * (1 - math.sqrt(0.5))
        middles = [[x / 2, 0, z], [x / 2, y, z], [0, y / 2, z], [x, y / 2, z]]
        steps.append(command("solid.fillet", edges=middles + [[a, b, z] for a in (c, x - c) for b in (c, y - c)], radius=rim))
    return steps


def lean(face, way):
    """A wall's draft in degrees along the pull, or None for a face that is no wall with numbers."""
    if face["surface_type"] == "plane":
        a = math.degrees(math.asin(max(-1.0, min(1.0, face["plane_normal"][2] * way))))
        return a if a < 45 else None
    axis = (face.get(face["surface_type"]) or {}).get("axis")
    if face["surface_type"] == "cylinder" and abs(axis[2]) > 1 - 1e-9:
        return 0.0
    if face["surface_type"] == "cone" and abs(axis[2]) > 1 - 1e-9:
        return abs(face["cone"]["half_angle_deg"])
    return None


def on(face, p):
    """Whether a point is on the face's surface, near enough to be meant."""
    d = [p[i] - face["point"][i] for i in range(3)]
    if face["surface_type"] == "plane":
        return abs(sum(a * b for a, b in zip(d, face["plane_normal"]))) < 0.05
    s = face[face["surface_type"]]
    x, y, _ = s.get("origin") or s["apex"]
    return abs(math.hypot(p[0] - x, p[1] - y) - math.hypot(face["point"][0] - x, face["point"][1] - y)) < 0.5


def check(host, part, metal, settings, folder):
    wrong, design, settings = [], ROOT / "tests" / (part + ".sc"), dict(settings)
    name, part = part, "-".join([part, metal] + [str(v) for v in settings.values() if not isinstance(v, list)]).replace(" ", "-")
    if name in SHAPES:
        design = folder / (part + ".sc")
        host.run(shape(name), None, design)
    if "turn" in settings:
        bodies = [b["name"] for b in host.run([command("inspect.measure")], design)[0]["bodies"]]
        laid = folder / (part + "-laid.sc")
        host.run([command("solid.move", bodies=bodies, axis=[0, 1, 0], angle=settings.pop("turn"), origin=[0, 0, 0])], design, laid)
        design = laid
    factor = 1 + TABLE[metal] / 12
    before = host.run([command("inspect.measure")], design)[0]["bodies"][0]
    lo, hi = before["bbox"]["min"], before["bbox"]["max"]
    loose = folder / (part + "-loose.sc")
    params = {"metal": metal, **settings}
    reply = host.run([host.tool("sand-pattern", params)], design, loose)[0]["result"]
    # Machined at its split, the pattern stands higher or lower than the part.
    lift = reply["moved_up_mm"]
    z, halves = reply["parting_z"], [b for b in reply["bodies"] if b.endswith("pattern")]
    if not reply["core"]:  # the reply rounds it, and the sheet's height does not
        z = lo[2] + reply["frames"]["height_mm"]
    middle = [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, z]
    meshing = lambda t: [command("model.mesh", body=b, tolerance=t) for b in halves]
    for fine in (0.002, 0.004, 0.008, 0.016):
        try:
            meshes = host.run(meshing(fine), loose)
            break
        except RuntimeError as e:  # more than 16,384 triangles
            if fine == 0.016:
                raise e
    probe = [command("model.faces", body=b) for b in halves]
    # What the dowels' holes take out is no fault: taken out of what is held against the pattern too.
    pins = reply["dowels"] or {"at": [], "diameters_mm": [], "hole_depth_mm": 0}
    deep = pins["hole_depth_mm"] + 0.1
    plugs = lambda target: [command("solid.cylinder", diameter=d + 0.4, height=2 * deep, base=[x, y, z - deep], axis="Z", operation="cut", targets=[target])
                            for (x, y), d in zip(pins["at"], pins["diameters_mm"])]
    probe += [
        command("inspect.interference", bodies=reply["bodies"]), command("inspect.measure"),
        command("solid.move", bodies=[reply["part"]], copy=True, body_name="Larger"),
        command("solid.scale", bodies=["Larger"], factor=factor, origin=middle),
        *([command("solid.move", bodies=["Larger"], translate=[0, 0, lift])] if lift else []), command("inspect.measure"), *plugs("Larger"),
        command("solid.combine", target="Larger", tools=halves, operation="cut", keep_tools=True), command("inspect.measure"),
    ]
    out = host.run(probe, loose)
    n = len(halves)
    faces, clash, pieces, larger, left = out[:n], out[n], out[n + 1], out[n + 4 + bool(lift)], out[-1]
    body = lambda m, name: next((b for b in m["bodies"] if b["name"] == name), None)

    big, rest = body(larger, "Larger"), body(left, "Larger")
    outside = rest["volume_mm3"] if rest else 0.0
    if outside > 1e-3 * big["volume_mm3"] ** (2 / 3):
        wrong.append(f"{outside:.3f} mm3 of the larger part is outside the pattern")
    boxes = [body(pieces, h)["bbox"] for h in halves]
    low = [min(b["min"][i] for b in boxes) for i in range(3)]
    high = [max(b["max"][i] for b in boxes) for i in range(3)]
    core = reply["core"]
    tall = (high[2] - low[2]) - (big["bbox"]["max"][2] - big["bbox"]["min"][2]) - settings.get("allowance", 0) * factor
    if abs(tall) > 1e-3 and not core:
        wrong.append(f"height off by {tall:.4f}")
    reach = max(high[2] - z, z - low[2])
    grown = [((high[i] - low[i]) - (big["bbox"]["max"][i] - big["bbox"]["min"][i])) / 2 for i in range(2)]
    allowed = reach * math.tan(math.radians(DRAFT)) + 1e-3
    if not core and not all(-1e-3 <= g <= allowed for g in grown):
        wrong.append(f"wider by {grown} a side, the draft allows {allowed:.3f}")
    shared = sum(p["volume_mm3"] for p in clash["interferences"])
    if shared > 0.01 or clash.get("unchecked"):
        wrong.append(f"bodies share {shared:.4f} mm3, unchecked {clash.get('unchecked')}")

    named, least, walls = [w["at"] for w in reply["no_draft"]], math.inf, 0
    for h, f in zip(halves, faces):
        way = 1 if h.startswith("Cope") else -1
        for face in f["faces"]:
            a = lean(face, way)
            hole = any(math.hypot(face["point"][0] - x, face["point"][1] - y) < 0.6 * reply["dowels"]["diameters_mm"][0] for x, y in reply["dowels"]["at"]) if reply["dowels"] else False
            if a is None or hole or abs(face["point"][2] - z) < 1e-6:
                continue
            walls += 1
            if a < DRAFT - 1e-4 and not any(on(face, [middle[i] + (p[i] - middle[i]) * factor + (lift if i == 2 else 0) for i in range(3)]) for p in named):
                wrong.append(f"{h}: the wall at {[round(c, 1) for c in face['point']]} has {a:.3f} degrees and is not named")
            elif a >= DRAFT - 1e-4:
                least = min(least, a)

    apart = None
    if n == 2:
        # The dowels' holes are not the pattern's outline.
        holes = reply["dowels"]["at"] if reply["dowels"] else []
        near = lambda p: any(math.hypot(p[0] - x, p[1] - y) < reply["dowels"]["diameters_mm"][0] for x, y in holes)
        rims = [[e for e in outline(m, z) if not near(e[0])] for m in meshes]
        apart = max(off({p for e in a for p in e}, b) for a, b in (rims, rims[::-1])) if all(rims) else math.inf
        if apart > MEET:
            wrong.append(f"the halves' outlines are {apart:.4f} mm apart")

    walled = None
    if reply["dowels"]:
        for h, m, f in zip(halves, meshes, faces):
            cope = h.startswith("Cope")
            for at, d in zip(pins["at"], pins["diameters_mm"]):
                # The hole as it was made: tight in the cope, with play in the drag.
                made = [2 * x["cylinder"]["radius"] for x in f["faces"] if x["surface_type"] == "cylinder"
                        and math.hypot(x["cylinder"]["origin"][0] - at[0], x["cylinder"]["origin"][1] - at[1]) < 0.01]
                left = dowel_wall(m, 1 if cope else -1, z, at, max(made, default=d), pins["hole_depth_mm"])
                walled = left if walled is None else min(walled, left)
        if walled < DOWEL_WALL - 0.02:
            wrong.append(f"only {walled:.3f} mm of pattern round a dowel's hole")

    # The board between the frames, as the job sheet says: the height as it is written there.
    written = re.search(r"At a height, ([-\d.]+) mm", next(x for x in reply["job_sheet"] if x.startswith("FRAMES")))
    boarded = folder / (part + "-board.sc")
    frames = {"body": [{"type": "body", "name": reply["frames"]["round"]}], "parting": "height", "parting_height": float(written[1])}
    for k in ("sand_side", "sand_above", "sand_below"):
        frames[k] = reply["frames"].get(k + "_mm", settings.get(k, SAND))
    replies = host.run([host.tool("sand-pattern", {**params, "form": "board"}), host.tool("sand-frames", frames)], design, boarded)
    board, made = replies[0]["result"], replies[1]["result"]
    thick = 19.05
    drag, cope, plate = made["drag"]["body"], made["cope"]["body"], board["bodies"][0]
    fit = [
        command("solid.move", bodies=[drag], translate=[0, 0, 0]),
        command("solid.move", bodies=[cope], translate=[0, 0, thick]),
        command("inspect.interference", bodies=[plate, drag, cope]), command("inspect.measure"),
        command("solid.move", bodies=[plate], axis=[0, 0, 1], angle=180, origin=middle, translate=[0, 0, 0]),
        command("inspect.interference", bodies=[plate, drag, cope]),
    ]
    boxes = {b["name"]: b["bbox"] for b in host.run([command("inspect.measure")], boarded)[0]["bodies"]}
    lower, upper, sand = boxes[drag], boxes[cope], {}
    for i, sides, wood in ((0, ("-X", "+X"), 2 * FRAME), (1, ("-Y", "+Y"), FRAME)):
        sand[sides[0]] = low[i] - lower["min"][i] - wood
        sand[sides[1]] = lower["max"][i] - wood - high[i]
    sand["below"], sand["above"] = low[2] - lower["min"][2], upper["max"][2] - high[2]
    for side, left in sand.items():
        asked = settings.get("sand_" + side, SAND) if side in ("below", "above") else settings.get("sand_side", SAND)
        if left < asked - 1e-3:
            wrong.append(f"{left:.2f} mm of sand {side}, asked for {asked}")
    out = host.run(fit, boarded)
    shared, turned = (sum(p["volume_mm3"] for p in out[i]["interferences"]) for i in (2, 5))
    if shared > 0.01 or out[2].get("unchecked"):
        wrong.append(f"the board runs into the frames by {shared:.3f} mm3")
    if turned < 1:
        wrong.append("the board also goes in turned end for end")
    if made["inside_mm"] != board["frames"]["inside_mm"]:
        wrong.append(f"frames {made['inside_mm']} inside, the pattern says {board['frames']['inside_mm']}")

    # The core in the prints.
    if core:
        blank = core["for_sand_core"]
        holes = host.run([command("inspect.holes", body=blank)], loose)[0]["holes"]
        hole = next(h for h in holes if abs(h["axis"][2]) < 1e-6 and abs(h["center"][2] - z) < 0.01)
        axis, c = hole["axis"], hole["center"]
        wall = [c[0] + axis[0] * hole["depth"] / 2, c[1] + axis[1] * hole["depth"] / 2, c[2] + hole["diameter"] / 2]
        made = host.run([
            host.tool("sand-core", {"body": [{"type": "body", "name": blank}], "hole_face": [{"type": "face", "body": blank, "point": wall}], "print_length": core["print_length_mm"]}), *plugs("Core"),
            command("solid.combine", target="Core", tools=halves, operation="cut", keep_tools=True), command("inspect.measure"),
        ], loose)
        rest = body(made[-1], "Core")
        if rest and rest["volume_mm3"] > 1e-2:
            wrong.append(f"{rest['volume_mm3']:.3f} mm3 of the core is outside the prints")
    layer = " ".join(f"{k} {v:.1f}" for k, v in sand.items())
    line = f"{name:22} {metal:10} x{factor:.5f}  dowel wall {walled if walled is None else round(walled, 2)}  sand {layer}  outside {outside:.4f} mm3  height {tall:+.4f}  wider {max(grown):.3f}  walls {walls} least {least:.3f}  named {len(named)}  apart {apart if apart is None else round(apart, 5)}  core {bool(core)}  calls {reply['host_calls']}/{board['host_calls']}"
    return line, wrong


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("--cli", default="solidcraft-cli")
    ask.add_argument("--pkg", default=str(ROOT / "dist/solidcraft-mold"))
    ask.add_argument("--keep", help="keep the designs in this folder")
    ask.add_argument("parts", nargs="*")
    args = ask.parse_args()
    host = Host(args.cli, args.pkg)
    jobs = [p for p in PARTS if not args.parts or p[0] in args.parts]
    bad = 0
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(8) as pool:
        folder = Path(args.keep or tmp)
        folder.mkdir(parents=True, exist_ok=True)
        for (part, *_), job in [(j, pool.submit(check, host, *j, folder)) for j in jobs]:
            try:
                line, wrong = job.result()
            except (RuntimeError, KeyError, StopIteration, subprocess.TimeoutExpired) as e:
                line, wrong = part, [f"{type(e).__name__}: {e}"]
            print(line, *("\n    WRONG: " + w for w in wrong), flush=True)
            bad += bool(wrong)
    print(f"{len(jobs) - bad} of {len(jobs)} parts right")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
