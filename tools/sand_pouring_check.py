#!/usr/bin/env python3
"""Measures the pouring patterns of Sand Pattern (sprue, basin, runner, gates, feeder) and the pins of Sand
Frames on saved bodies, with SolidCraft's own commands.

    python3 tools/sand_pouring_check.py [--cli solidcraft-cli] [--pkg dist/solidcraft-mold] [case ...]

Run scripts/build.sh first. For each case it makes the pattern, and Sand Frames as the job sheet says, fills
the frames with sand round the pattern, and checks, not from the tool's reply:

- the bodies share no volume, and the frames go together with the board between them, but not when the cope and
  the board, or the board alone, is turned end for end;
- the sprue and the feeder come straight up out of the cope's sand, the cope's sand then comes up off the
  pattern, and the pattern comes up out of the drag's sand: nothing is shared on the way;
- the closed mold is one hollow: with the board taken away, everything that metal fills hangs together;
- the sprue and the feeder reach the top of the cope;
- on every side at least the sand that was asked for lies between the hollow and the wood;
- runner and gates have three times the cross-section of the sprue's foot, cut through the bodies;
- at least 10 mm of sand lies between the sprue and the pattern;
- with the core of Sand Core in its prints, the gates are still open over all of their cross-section, measured
  2 mm off the part's side;
- the board for frames with pins has the D in its drag side, and not in the other.

Parts whose core would close a gate have to be refused, with the sides that work.

Prints a line for each case and ends with an error when one is wrong.
"""
import argparse
import math
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from sand_pattern_check import FRAME, ROOT, SAND, SHAPES, Host, command, shape

THICK = 19.05  # mm, the board's default
STEPS = (0.5, 10.0)  # mm, how far apart things are when they are held against each other
HAIR = 0.02  # mm, how far touching bodies are pushed into each other, to see over how much they touch
LEAST_WAY = 10.0  # mm2, the least that two parts of the hollow touch over
ALL = {"sprue": True, "runner": True, "feeder": True}
MIDDLE = {"parting": "middle"}
PINS = {"align": "pins"}
CASES = {
    "bosses": ("plate-with-two-bosses", {**ALL, "gate_thickness": 4}),
    "bosses with pins": ("plate-with-two-bosses", {**ALL, **PINS, "gate_side": "back"}),
    "ball": ("ball", ALL),
    "ball left": ("ball", {**ALL, **PINS, "gate_side": "left"}),
    "cylinder right": ("cylinder", {**ALL, "gate_side": "right", "basin": False}),
    "rounded block": ("round-corner-block", {**ALL, **MIDDLE}),
    "l-block": ("l-block", {**ALL, **PINS}),
    "gate beside a leg": ("l-plate-long-leg", {**ALL, "parting": "height", "parting_height": 0}),
    "thin block": ("block", {**ALL, **MIDDLE, "gate_thickness": 3, "gates": 2, "gate_width": 4}),
    "plate three gates": ("flat corners 30 rim 2", {**ALL, "parting": "height", "parting_height": 3, "gates": 3}),
    "in the drag": ("low block", {**ALL, "parting": "height", "parting_height": 38}),
    "in the cope": ("low block", {**ALL, **PINS, "parting": "height", "parting_height": 0, "sand_side": 25, "sand_above": 30, "sand_below": 30}),
    "corners": ("corners 25 rim 4", {**ALL, **MIDDLE, "gate_side": "left", "gates": 2, "sprue_foot": 10, "sprue_top": 16}),
    "loose ball": ("ball", {"sprue": True, "feeder": True}),
    "loose corners": ("corners 15 rim 3", {**MIDDLE, **PINS, "sprue": True, "feeder": True}),
    "pattern only, pins": ("corners 15 rim 3", {**MIDDLE, **PINS, "form": "board"}),
    "runner only": ("pocket-block", {"runner": True, "gate_side": "back"}),
    "wide sprue": ("low block", {**ALL, "parting": "height", "parting_height": 0, "basin": False, "sprue_top": 30}),
    "wide sprue, loose": ("low block", {"sprue": True, "basin": False, "sprue_top": 40, "gate_length": 10}),
    "bore along y, left": ("bored 80 50 60 y 30", {**ALL, **MIDDLE, "gate_side": "left"}),
    "bore along x, front": ("bored 80 60 60 x 30", {**ALL, **MIDDLE, **PINS}),
    "bore along x, back": ("bored 80 50 40 x 16", {**ALL, **MIDDLE, "gate_side": "back", "gates": 2}),
    "gate beside the bore": ("bored 160 50 40 y 16", {**ALL, **MIDDLE, "gates": 2}),
}
# A gate on these sides would run along a core print; with the sides that the refusal has to name.
REFUSED = {
    "bored 80 50 60 y 30, front": ("Left (-X) or Right (+X)", {}),
    "bored 80 50 60 y 30, back": ("Left (-X) or Right (+X)", {"gate_side": "back"}),
    "bored 80 60 60 x 30, left": ("Front (-Y) or Back (+Y)", {"gate_side": "left"}),
    "bored 80 50 50 x 24, right": ("Front (-Y) or Back (+Y)", {"gate_side": "right"}),
    "bored 80 50 40 x 16, right": ("Front (-Y) or Back (+Y)", {"gate_side": "right"}),
    "bored 80 50 40 y 16, front": ("Left (-X) or Right (+X)", {}),
}


def bored(name):
    """The commands for a block with a bore through its middle: length, width, height, the bore's way and diameter."""
    x, y, z, way, d = name.split()[1:]
    x, y, z, d = float(x), float(y), float(z), float(d)
    base = [-5, y / 2, z / 2] if way == "x" else [x / 2, -5, z / 2]
    return [
        command("solid.box", length=x, width=y, height=z, corner=[0, 0, 0], body_name="Shape"),
        command("solid.cylinder", diameter=d, height=(x if way == "x" else y) + 10, base=base, axis=way.upper(), operation="cut", targets=["Shape"]),
    ]


def check_refused(host, name, folder):
    part, side = name.split(", ")
    sides, settings = REFUSED[name]
    design = folder / (name.replace(" ", "-").replace(",", "") + ".sc")
    host.run(bored(part), None, design)
    try:
        host.run([host.tool("sand-pattern", {"metal": "aluminum", "form": "board", **ALL, **MIDDLE, **settings})], design)
    except RuntimeError as e:
        said = str(e)
        return f"{name:28} refused", [] if "core print" in said and sides in said else [f"refused for something else: {said}"]
    return name, ["a gate that the core closes is not refused"]

DRAWS = ThreadPoolExecutor(12)


def shared(reply):
    if reply.get("unchecked"):
        return math.inf
    return sum(p["volume_mm3"] for p in reply["interferences"])


def check(host, name, folder):
    part, settings = CASES[name]
    params = {"metal": "aluminum", **settings}
    if "runner" in settings:
        params["form"] = "board"
    lift = THICK if params.get("form") == "board" else 0.0
    design, wrong = ROOT / "tests" / (part + ".sc"), []
    stem = name.replace(" ", "-").replace(",", "")
    if part in SHAPES or part.startswith("bored"):
        design = folder / (stem + "-part.sc")
        host.run(shape(part) if part in SHAPES else bored(part), None, design)
    made = folder / (stem + ".sc")
    r = host.run([host.tool("sand-pattern", params)], design, made)[0]["result"]
    frames = {"body": [{"type": "body", "name": r["frames"]["round"]}], "parting": "height", "parting_height": r["frames"]["height_mm"]}
    frames.update({k: r["frames"][k + "_mm"] for k in ("sand_side", "sand_above", "sand_below")}, **{k: v for k, v in settings.items() if k == "align"})
    framed = folder / (stem + "-framed.sc")
    f = host.run([host.tool("sand-frames", frames)], made, framed)[0]["result"]
    if f["inside_mm"] != r["frames"]["inside_mm"]:
        wrong.append(f"frames {f['inside_mm']} inside, the pattern says {r['frames']['inside_mm']}")
    drag, cope, pins, bodies = f["drag"]["body"], f["cope"]["body"], f.get("pins", {}).get("bodies", []), r["bodies"]
    z = r["parting_z"]
    boxes = {b["name"]: b["bbox"] for b in host.run([command("inspect.measure")], framed)[0]["bodies"]}
    wood = [2 * FRAME + (FRAME if pins else 0), FRAME]
    lo = [boxes[drag]["min"][i] + wood[i] for i in range(2)] + [boxes[drag]["min"][2]]
    hi = [boxes[drag]["max"][i] - wood[i] for i in range(2)] + [boxes[cope]["max"][2]]
    middle = [(lo[i] + hi[i]) / 2 for i in range(2)] + [z]
    loose = [b for b in bodies if b.startswith(("Sprue", "Feeder"))]
    pattern = [b for b in bodies if b not in loose and not b.startswith("Dowel")]
    move = lambda names, dz: command("solid.move", bodies=names, translate=[0, 0, dz])
    against = lambda a, b: command("inspect.interference", bodies=a, against=b)
    turn = lambda names: command("solid.move", bodies=names, axis=[0, 0, 1], angle=180, origin=middle, translate=[0, 0, 0])

    # The frames with the board between them, and turned end for end. The halves of a loose pattern are no board.
    out = host.run([move([cope], lift), command("inspect.interference", bodies=[drag, cope, *pins, *bodies]), turn([cope]), command("inspect.interference", bodies=[drag, cope, *pins])], framed)
    if shared(out[1]) > 0.02:
        wrong.append(f"frames, pins and pattern share {shared(out[1]):.3f} mm3")
    if shared(out[3]) < 1:
        wrong.append("the cope also closes turned end for end")
    if lift:
        out = host.run([move([cope], lift), turn(pattern), command("inspect.interference", bodies=[drag, cope, *pins, *pattern])], framed)
        if shared(out[2]) < 1:
            wrong.append("the board also goes in turned end for end")
        if pins:
            # In the D's upright stroke, over the +X end beside the pin's block of 38.1 mm.
            x, y = boxes[drag]["max"][0] - FRAME, (middle[1] + FRAME + boxes[drag]["max"][1]) / 2 - 8.89 + 2.54
            out = host.run([command("inspect.classify_points", body=pattern[0], points=[[x, y, z + 0.5], [x, y, z + lift - 0.5]])], framed)[0]
            if [q["class"] for q in out["results"]] != ["outside", "inside"]:
                wrong.append(f"no D in the board's drag side alone: {out['results']}")

    # Sand in both frames, rammed round what is there.
    box = lambda name, a, b: command("solid.box", length=hi[0] - lo[0], width=hi[1] - lo[1], height=b - a, corner=[lo[0], lo[1], a], body_name=name)
    sand = [
        box("Drag sand", lo[2], z), box("Cope sand", z + lift, hi[2] + lift),
        command("solid.combine", target="Drag sand", tools=pattern, operation="cut", keep_tools=True),
        command("solid.combine", target="Cope sand", tools=pattern + loose, operation="cut", keep_tools=True),
    ]
    filled = folder / (stem + "-sand.sc")
    host.run(sand, made, filled)
    stuck, ways = 0.0, [([b], "Cope sand") for b in loose] + [(["Cope sand"], pattern), (pattern, "Drag sand")]
    if not lift and len(pattern) == 2:
        # Each half stays in its own sand, and is drawn out of it.
        ways[-2:] = [(["Cope sand"], [p for p in pattern if p.startswith("Cope")]), ([p for p in pattern if p.startswith("Drag")], "Drag sand")]
    def drawn(names, still):
        steps, at = [], 0.0
        for s in STEPS:
            steps += [move(names, s - at), against(names, still if isinstance(still, list) else [still])]
            at = s
        return host.run(steps, filled)[1::2]

    # The slowest part, and none of them needs another.
    for (names, still), replies in zip(ways, DRAWS.map(lambda w: drawn(*w), ways)):
        for s, reply in zip(STEPS, replies):
            stuck = max(stuck, shared(reply))
            if shared(reply) > 0.05:
                wrong.append(f"{names} and {still} share {shared(reply):.3f} mm3 when they are {s} mm apart")

    # The hollow: the board cut out of its middle, and the cope's side let down onto the drag's.
    x0, y0, x1, y1 = lo[0] - 200, lo[1] - 200, hi[0] + 200, hi[1] + 200
    slab = lambda name, a, b: command("solid.box", length=x1 - x0, width=y1 - y0, height=b - a, corner=[x0, y0, a], body_name=name)
    steps, parts = [], list(pattern)
    if lift:
        one, high = pattern[0], max(boxes[b]["max"][2] for b in bodies)
        low = boxes[one]["min"][2]
        steps.append(command("solid.move", bodies=[one], copy=True, body_name="Lower"))
        parts = []
        if low < z - 0.01:
            steps += [slab("Below", low - 5, z), command("solid.combine", target="Lower", tools=["Below"], operation="intersect")]
            parts.append("Lower")
        if boxes[one]["max"][2] > z + lift + 0.01:
            steps += [command("solid.move", bodies=[one], copy=True, body_name="Upper"), slab("Above", z + lift, high + 5), command("solid.combine", target="Upper", tools=["Above"], operation="intersect"), move(["Upper"], -lift)]
            parts.append("Upper")
        if loose:
            steps.append(move(loose, -lift - 2 * HAIR))
    if loose or lift:
        # Bodies hang together when they share something once each is pushed a hair into the one below it. The
        # runner is a body of its own when the board between it and the gates is gone: "Lower (1)".
        apart = folder / (stem + "-apart.sc")
        found = host.run([*steps, command("inspect.measure")], made, apart)[-1]["bodies"]
        parts = [b["name"] for b in found if b["name"] in parts or b["name"].startswith(("Lower (", "Upper ("))]
        uppers = [b for b in parts if b.startswith("Upper")] if lift else parts[1:]
        names = parts + loose
        touch, unread = {}, None
        # SolidCraft gives up on some pairs at one overlap and reads them at another.
        for hair in (HAIR, 1.5 * HAIR):
            steps = [move(uppers, -hair)] if uppers and len(uppers) < len(parts) else []
            reply = host.run([*steps, command("inspect.interference", bodies=names)], apart)[-1]
            for q in reply["interferences"]:
                touch.setdefault(frozenset((q["a"], q["b"])), q["volume_mm3"] / hair)
            unread = [q for q in reply.get("unchecked", []) if frozenset((q["a"], q["b"])) not in touch]
            if not unread:
                break
        reached, last = {names[0]}, None
        while reached != last:
            last = set(reached)
            reached |= {b for pair, area in touch.items() if area > LEAST_WAY and pair & last for b in pair}
        if "runner" in settings and reached != set(names):
            wrong.append(f"metal can't get from {sorted(reached)} to {sorted(set(names) - reached)}: they touch over {touch} mm2, not read: {[(q['a'], q['b']) for q in unread]}")
        sprue = [b for b in loose if b.startswith("Sprue")]
        if sprue:
            near = host.run([command("inspect.clearance", pairs=[[sprue[0], b] for b in (uppers if lift else pattern)], clearance=60)], apart)[0]
            if near.get("overlaps") or near.get("unchecked_count"):
                wrong.append(f"the sprue's sand could not be measured: {near}")
            beside = min((q["distance_mm"] for q in near["near"]), default=math.inf)
            if beside < 10 - 0.02:
                wrong.append(f"only {beside:.2f} mm of sand between the sprue and the pattern")
        ends = [b["bbox"] for b in found if b["name"] in names]
        box = {"min": [min(e["min"][i] for e in ends) for i in range(3)], "max": [max(e["max"][i] for e in ends) for i in range(3)]}
        if loose and abs(box["max"][2] - hi[2]) > 2 * HAIR + 0.01:
            wrong.append(f"the sprue or feeder ends {hi[2] - box['max'][2]:.2f} mm under the cope's top")
        room = min([box["min"][i] - lo[i] for i in range(2)] + [hi[i] - box["max"][i] for i in range(2)])
        below = box["min"][2] - lo[2]
        if room < settings.get("sand_side", SAND) - 0.02 or below < settings.get("sand_below", SAND) - 0.02:
            wrong.append(f"only {room:.2f} mm of sand beside the hollow, {below:.2f} below")
    else:
        room = below = math.nan

    areas = ""
    if "runner" in settings:
        p = r["pouring"]
        foot, runner, gates = math.pi / 4 * settings.get("sprue_foot", 8) ** 2, p["runner"], p["gates"]
        cut = lambda w, h: h * (w - h * math.tan(math.radians(1)))
        sections = [cut(runner["width_mm"], runner["depth_mm"]), gates["count"] * cut(gates["width_mm"], gates["thickness_mm"])]
        areas = f"  sections {foot:.0f} : {sections[0]:.0f} : {sections[1]:.0f}"
        if "gate_width" not in settings and any(not 2.99 * foot < s < 3.1 * foot for s in sections):
            wrong.append(f"the sections are not 1 : 3 : 3:{areas}")
    if r["core"]:
        # Sand Core as the job sheet says, set in the cope's prints; then a slice across the gates.
        blank = r["core"]["for_sand_core"]
        found = host.run([command("inspect.holes", body=blank), command("inspect.measure")], made)
        hole = next(h for h in found[0]["holes"] if abs(h["axis"][2]) < 1e-6)
        ends = next(b["bbox"] for b in found[1]["bodies"] if b["name"] == blank)
        c, a = hole["center"], hole["axis"]
        wall = [c[0] + a[0] * hole["depth"] / 2, c[1] + a[1] * hole["depth"] / 2, c[2] + hole["diameter"] / 2]
        axis, sign = {"front": (1, -1), "back": (1, 1), "left": (0, -1), "right": (0, 1)}[settings.get("gate_side", "front")]
        thin, k = 0.1, 1 - axis
        at = ends["max"][axis] + 2 if sign > 0 else ends["min"][axis] - 2 - thin
        size, corner = [0, 0, gates["thickness_mm"] - 0.01], [0, 0, z + lift + 0.01]
        size[axis], corner[axis], size[k], corner[k] = thin, at, ends["max"][k] - ends["min"][k], ends["min"][k]
        out = host.run([
            host.tool("sand-core", {"body": [{"type": "body", "name": blank}], "hole_face": [{"type": "face", "body": blank, "point": wall}], "print_length": r["core"]["print_length_mm"]}),
            move(["Core"], lift), command("solid.box", length=size[0], width=size[1], height=size[2], corner=corner, body_name="Slice"),
            # The core first: the slice falls into pieces, and a cut takes only one of them.
            command("solid.combine", target=pattern[0], tools=["Core"], operation="cut", keep_tools=True),
            command("solid.combine", target="Slice", tools=[pattern[0]], operation="intersect", keep_tools=True), command("inspect.measure"),
        ], made)
        left = sum(b["volume_mm3"] for b in out[-1]["bodies"] if b["name"].startswith("Slice")) / thin
        areas += f"  open with the core in {left:.0f}"
        if left < 0.98 * sections[1]:
            wrong.append(f"the core leaves {left:.1f} mm2 of the gates' {sections[1]:.1f}")
    return f"{name:28} sand beside {room:.1f} below {below:.1f}  most shared on the way {stuck:.4f} mm3{areas}  calls {r['host_calls']}/{f['host_calls']}", wrong


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("--cli", default="solidcraft-cli")
    ask.add_argument("--pkg", default=str(ROOT / "dist/solidcraft-mold"))
    ask.add_argument("--keep", help="keep the designs in this folder")
    ask.add_argument("cases", nargs="*")
    args = ask.parse_args()
    host, names, bad = Host(args.cli, args.pkg), args.cases or [*CASES, *REFUSED], 0
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(12) as pool:
        folder = Path(args.keep or tmp)
        folder.mkdir(parents=True, exist_ok=True)
        for name, job in [(n, pool.submit(check_refused if n in REFUSED else check, host, n, folder)) for n in names]:
            try:
                line, wrong = job.result()
            except (RuntimeError, KeyError, StopIteration, subprocess.TimeoutExpired) as e:
                line, wrong = name, [f"{type(e).__name__}: {e}"]
            print(line, *("\n    WRONG: " + w for w in wrong), flush=True)
            bad += bool(wrong)
    print(f"{len(names) - bad} of {len(names)} cases right")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
