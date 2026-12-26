#!/usr/bin/env python3
"""The Mold Base worked out by hand, apart from the plugin's own code: every body's volume and box from
the sizes alone, for every combination of the three switches and of 4, 6 and 8 clamping screws.

Write the test cases of all 24 combinations (tests/mold-base-<screws>-screws-...json):
    python3 tools/mold_base_check.py --write-cases

Does a base follow its parameters? Change them in the designs the tool made, with solidcraft-cli and
without the plugin, and compare every body, and the holes in the B plate, with the calculation:
    solidcraft-cli plugin test dist/solidcraft-mold --out target/out
    python3 tools/mold_base_check.py target/out [4|6|8] [--markdown]

A few minutes for all 24; with a number of screws, only the eight bases with that many.

  1. one parameter after the other, then ten or more at once, then all back: all must match, with no
     failed feature;
  2. sizes that make no sense, one parameter at a time (a CHECK must fail) and in one command (it must
     be refused). A wrong body with no message is an error here.
"""
import itertools
import json
import math
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))

# The tool's own defaults: made up, from no catalog.
DEFAULTS = {
    "mold_width": 200, "mold_length": 240, "plate_a": 50, "plate_b": 60, "riser": 70, "stripper_plate": 22,
    "support_plate": 30, "plate_x1": 20, "clamp_top": 25, "clamp_bottom": 25, "riser_width": 35, "guide_pin_dia": 18,
    "guide_pin_x": 98, "guide_pin_y": 78, "screw_dia": 12, "screw_head_dia": 18, "screw_head_height": 12,
    "screw_depth": 24, "screw_x1": 60, "screw_x2": 20, "screw_x3": -60, "screw_y": 82, "hole_clear": 0.1,
}
SWITCHES = {"stripper": "stripper_plate", "support": "support_plate", "x1": "plate_x1"}
KINDS = [(n, on) for n in (4, 6, 8) for r in range(4) for on in itertools.combinations(SWITCHES, r)]

ONE_BY_ONE = {
    "mold_width": 210, "mold_length": 280, "plate_a": 65, "plate_b": 75, "riser": 90, "stripper_plate": 28,
    "support_plate": 40, "plate_x1": 30, "clamp_top": 30, "clamp_bottom": 32, "riser_width": 40, "guide_pin_dia": 20,
    "guide_pin_x": 100, "guide_pin_y": 80, "screw_dia": 10, "screw_head_dia": 20, "screw_head_height": 14,
    "screw_depth": 28, "screw_x1": 64, "screw_x2": 24, "screw_x3": -55, "screw_y": 80, "hole_clear": 0.25,
}
TOGETHER = {"mold_width": 260, "mold_length": 300, "plate_a": 70, "plate_b": 80, "riser": 85, "riser_width": 42,
            "guide_pin_x": 125, "guide_pin_y": 105, "screw_x1": 80, "screw_y": 110,
            "stripper_plate": 27, "support_plate": 36, "plate_x1": 24, "screw_x2": 30, "screw_x3": -80}
SENSELESS = [
    ("plate A 0 thick", {"plate_a": 0}),
    ("plate A -10 thick", {"plate_a": -10}),
    ("stripper plate 0 thick", {"stripper_plate": 0}),
    ("support plate 0 thick", {"support_plate": 0}),
    ("X-1 plate 0 thick", {"plate_x1": 0}),
    ("mold 0 wide", {"mold_width": 0}),
    ("mold -200 wide", {"mold_width": -200}),
    ("clearance -1", {"hole_clear": -1}),
    ("risers wider than half the mold", {"riser_width": 120}),
    ("guide pins beside the plates", {"guide_pin_x": 140}),
    ("guide pins on the plates' edge", {"guide_pin_y": 98}),
    ("guide pins 0 thick", {"guide_pin_dia": 0}),
    ("mold wider, screws left beside the risers", {"mold_width": 230}),
    ("mold shorter than the screws' places", {"mold_length": 110, "guide_pin_x": 35}),
    ("screws beside the plates", {"screw_y": 150}),
    ("screws all in the middle", {"screw_x1": 0}),
    ("screws deeper than plate B", {"screw_depth": 70}),
    ("screws through the guide pins", {"screw_x1": 95}),
    ("screw heads higher than the clamp plate", {"screw_head_height": 30}),
    ("screw heads thinner than the screws", {"screw_head_dia": 8}),
    ("second screws on the first", {"screw_x2": 60}),
    ("second screws on the first, on the other side", {"screw_x2": -60}),
    ("third screws on the first", {"screw_x3": 60}),
    ("third screws beside the plates", {"screw_x3": -130}),
]


def has(kind, size):
    screws, on = kind
    if size == "screw_x2":
        return screws > 4
    if size == "screw_x3":
        return screws == 6
    return size not in SWITCHES.values() or any(SWITCHES[s] == size for s in on)


def only(kind, sizes):
    """The sizes this base has."""
    return {k: v for k, v in sizes.items() if has(kind, k)}


def as_made(kind):
    return {**only(kind, DEFAULTS), **({"screw_x2": 0} if kind[0] == 6 else {})}


def name_of(kind):
    screws, on = kind
    return f"mold-base-{screws}-screws-" + ("-".join(on) if on else "no-extra-plate")


def screw_places(kind, g):
    x1 = g["screw_x1"]
    return {4: lambda: [x1, -x1], 6: lambda: [x1, g["screw_x2"], g["screw_x3"]],
            8: lambda: [x1, g["screw_x2"], -g["screw_x2"], -x1]}[kind[0]]()


def by_hand(kind, g):
    """Name -> (volume, box), from the sizes alone, for sizes that make sense."""
    def rod(d, h):
        return math.pi / 4 * d * d * h

    length, width, head, n = g["mold_length"], g["mold_width"], g["screw_head_height"], kind[0]
    pin_holes = 4 * rod(g["guide_pin_dia"] + 2 * g["hole_clear"], 1)
    hole = rod(g["screw_dia"] + 2 * g["hole_clear"], 1)
    bodies, z, at = {}, 0, {}
    # From the bottom up: the plate, its thickness, the area of the holes right through it, other holes.
    for name, size, holes, more in (
        ("Bottom clamp plate", "clamp_bottom", n * hole, n * (rod(g["screw_head_dia"] + 2 * g["hole_clear"], head) - hole * head)),
        ("Riser", "riser", n / 2 * hole, 0),
        ("Support plate", "support_plate", n * hole, 0),
        ("B plate", "plate_b", pin_holes, n * rod(g["screw_dia"], g["screw_depth"])),
        ("Stripper plate", "stripper_plate", pin_holes, 0),
        ("X-1 plate", "plate_x1", pin_holes, 0),
        ("A plate", "plate_a", pin_holes, 0),
        ("Top clamp plate", "clamp_top", 0, 0),
    ):
        if not has(kind, size):
            continue
        at[name], top = z, z + g[size]
        if name == "Riser":
            volume = (length * g["riser_width"] - holes) * g[size]
            inner = width / 2 - g["riser_width"]
            bodies["Riser front"] = volume, [-length / 2, -width / 2, z, length / 2, -inner, top]
            bodies["Riser back"] = volume, [-length / 2, inner, z, length / 2, width / 2, top]
        else:
            bodies[name] = (length * width - holes) * g[size] - more, [-length / 2, -width / 2, z, length / 2, width / 2, top]
        z = top
    under_b, top_of_a = at["B plate"], at["Top clamp plate"]

    def rods(name, places, d, volume, z0, z1):
        for i, (x, y) in enumerate(places, 1):
            bodies[f"{name} {i}"] = volume, [x - d / 2, y - d / 2, z0, x + d / 2, y + d / 2, z1]

    rods("Guide pin", [(sx * g["guide_pin_x"], sy * g["guide_pin_y"]) for sx in (1, -1) for sy in (1, -1)],
         g["guide_pin_dia"], rod(g["guide_pin_dia"], top_of_a - under_b), under_b, top_of_a)
    rods("Clamping screw", [(x, sy * g["screw_y"]) for x in screw_places(kind, g) for sy in (1, -1)],
         g["screw_head_dia"], rod(g["screw_head_dia"], head) + rod(g["screw_dia"], under_b - head + g["screw_depth"]),
         0, under_b + g["screw_depth"])
    return bodies


def expected(kind, g):
    return [{"name": n, "volume_mm3": round(v, 3), "bbox": {"min": b[:3], "max": b[3:]}} for n, (v, b) in by_hand(kind, g).items()]


def write_cases():
    for kind in KINDS:
        screws, on = kind
        bodies = expected(kind, as_made(kind))
        case = {
            "entry": "mold-base", "design": "empty.sc",
            "params": {"screws": str(screws), **{s: True for s in on}},
            "expect": {"reply": {"result": {"screws": screws}}, "model": {"body_count": len(bodies), "bodies": bodies}},
        }
        with open(os.path.join(HERE, "..", "tests", name_of(kind) + ".json"), "w") as f:
            json.dump(case, f, indent=1)
            f.write("\n")
    print(len(KINDS), "cases written")


def run(design, commands):
    """The replies to the commands, and why one was refused (the ones after it did not run)."""
    with tempfile.TemporaryDirectory() as folder:
        path, reply = os.path.join(folder, "change.json"), os.path.join(folder, "reply.json")
        with open(path, "w") as f:
            json.dump({"commands": [{"command": c, "params": p} for c, p in commands]}, f)
        ran = subprocess.run(["solidcraft-cli", "run", path, "--in", design, "--results", "--allow-errors", "--quiet", "--json-out", reply],
                             capture_output=True, text=True)
        if not os.path.exists(reply):
            sys.exit(f"solidcraft-cli gave no reply: {ran.stderr}")
        with open(reply) as f:
            out = json.load(f)
    return (out, None) if isinstance(out, list) else (out["results"], out["error"]["error"])


def mm(sizes):
    return [("parameters.change", {"name": k, "expression": f"{v} mm"}) for k, v in sizes.items()]


INSPECT = ("document.inspect", {"bodies": False})


def said(inspected):
    return [f"{f['name']}: {f['error'] or f['warning']}" for f in inspected["timeline"] if f["error"] or f["warning"]]


def compare(kind, g, inspected, measured, holes):
    """(volume by hand, volume measured, what is wrong)"""
    meant, made = by_hand(kind, g), {b["name"]: b for b in measured["bodies"]}
    wrong = said(inspected) + [f"{n} should not be there" for n in made if n not in meant]
    design = {p["name"]: p["value"] for p in inspected["params"] if p["name"] in DEFAULTS}
    if design != g:
        wrong.append(f"the parameters are {design}")
    for name, (volume, box) in meant.items():
        body = made.get(name)
        if body is None:
            wrong.append(f"{name} is missing")
        elif abs(body["volume_mm3"] - volume) > 1e-6 * abs(volume):
            wrong.append(f"{name} is {body['volume_mm3']:.1f} mm³, not {volume:.1f}")
        elif any(abs(a - b) > 1e-6 for a, b in zip(body["bbox"]["min"] + body["bbox"]["max"], box)):
            wrong.append(f"{name} is not in its place")
        elif body["kernel"]["shells"] != 1:
            wrong.append(f"{name} is in pieces")
    places = [(sx * g["guide_pin_x"], sy * g["guide_pin_y"], g["guide_pin_dia"] + 2 * g["hole_clear"]) for sx in (1, -1) for sy in (1, -1)]
    places += [(x, sy * g["screw_y"], g["screw_dia"]) for x in screw_places(kind, g) for sy in (1, -1)]
    for x, y, d in places:
        if not any(math.dist(h["center"][:2], (x, y)) < 1e-6 and abs(h["diameter"] - d) < 1e-6 for h in holes["holes"]):
            wrong.append(f"B plate has no {d:g} mm hole at {(x, y)}")
    return sum(v for v, _ in meant.values()), sum(b["volume_mm3"] for b in made.values()), wrong


def follow(design, kind):
    """The changes that make sense, one after the other in one design: a list of (change, by hand, measured, wrong)."""
    start = as_made(kind)
    changes = [("(as made)", {})] + [(f"{k} = {v}", {k: v}) for k, v in only(kind, ONE_BY_ONE).items()]
    together = only(kind, TOGETHER)
    changes += [(f"{len(together)} at once", together), ("(all back)", {})]
    commands, ends, before = [], [], {}
    for _, sizes in changes:
        values = {**{k: start[k] for k in before}, **sizes}
        if values:
            commands.append(("parameters.change", {"changes": {k: f"{v} mm" for k, v in values.items()}}))
        commands += [INSPECT, ("inspect.measure", {}), ("inspect.holes", {"body": "B plate"})]
        ends.append(len(commands))
        before = sizes
    replies, refused = run(design, commands)
    if refused:
        return [("a change that makes sense", 0, 0, [f"refused: {refused}"])]
    return [(name, *compare(kind, {**start, **sizes}, *replies[end - 3:end])) for (name, sizes), end in zip(changes, ends)]


def senseless(design, kind):
    """What SolidCraft says to each senseless change made one parameter at a time."""
    start, found = as_made(kind), []
    cases = [(name, sizes) for name, sizes in SENSELESS if all(has(kind, k) for k in sizes)]
    while cases:
        commands, ends = [], []
        for _, sizes in cases:
            commands += mm(sizes) + [INSPECT]
            ends.append(len(commands))
            commands += mm({k: start[k] for k in sizes})
        replies, refused = run(design, commands)
        for (name, sizes), end in zip(cases, ends):
            if end <= len(replies):
                found.append((name, [s for s in said(replies[end - 1]) if s.startswith("CHECK")], sizes))
            else:
                # SolidCraft refuses the change itself, which ends the run: go on after it.
                found.append((name, [f"refused: {refused}"], sizes))
                break
        cases = [c for c in cases if c[0] not in {f[0] for f in found}]
    return found


def refused_together(job):
    design, sizes = job
    return run(design, [("parameters.change", {"changes": {k: f"{v} mm" for k, v in sizes.items()}})])[1]


def main():
    if "--write-cases" in sys.argv:
        return write_cases()
    folder, markdown = sys.argv[1], "--markdown" in sys.argv
    kinds = [k for k in KINDS if not {"4", "6", "8"} & set(sys.argv) or str(k[0]) in sys.argv]
    designs = {k: os.path.join(folder, name_of(k) + ".sc") for k in kinds}
    missing = [d for d in designs.values() if not os.path.exists(d)]
    if missing:
        sys.exit(f"not there: {', '.join(missing)}")
    bad = changes = silent = 0
    with ThreadPoolExecutor(max(2, (os.cpu_count() or 4) - 2)) as pool:
        followed = pool.map(lambda k: follow(designs[k], k), kinds)
        nonsense = list(pool.map(lambda k: senseless(designs[k], k), kinds))
        jobs = [(designs[k], sizes) for k, found in zip(kinds, nonsense) for _, _, sizes in found]
        refusals = iter(pool.map(refused_together, jobs))
        for kind, results, found in zip(kinds, followed, nonsense):
            print(f"\n{'### ' if markdown else ''}{name_of(kind)}")
            if markdown:
                print("\n| Change | By hand, mm³ | Measured, mm³ |\n|---|---|---|")
            for name, meant, made, wrong in results:
                changes += 1
                bad += bool(wrong)
                print(("| {} | {:.1f} | {:.1f} |" if markdown else "{}: by hand {:.1f}, measured {:.1f}").format(name, meant, made), f"WRONG {wrong}" if wrong else "")
            for name, checks, _ in found:
                refusal = next(refusals)
                silent += (not checks) + (not refusal)
                if not checks or not refusal:
                    print(f"SILENT: {name}: one by one {checks}, in one command {refusal}")
    print(f"\n{changes} changes that make sense, {bad} wrong; {len(jobs)} senseless ones, each tried twice, {silent} silent")
    sys.exit(1 if bad or silent else 0)


if __name__ == "__main__":
    main()
