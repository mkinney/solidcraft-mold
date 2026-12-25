#!/usr/bin/env python3
"""Builds the pipe spool sand casting set (docs/pipe-spool-set.md) with this plugin's own tools.

    python3 tools/make_pipe_spool_set.py [solidcraft-cli] [package folder]

Run scripts/build.sh first: the package is dist/<id> unless given. Sand core makes the core, its box
and the prints' shape; Sand frames makes the flasks; plain commands make the rest. The result is
written as a command script that needs no plugin, tools/parts/pipe-spool-set.json, with the design
it makes, tests/pipe-spool-set.sc, and the picture, docs/pipe-spool-set.png.

Lengths here are in inches, as on the drawing; SolidCraft gets millimetres. The sources of the
numbers are in docs/pipe-spool-set.md.
"""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INCH = 25.4

# The drawing. tools/parts/pipe-spool.json is the finished casting at these sizes.
HALF_BODY = 5 / 2
FLANGE = 13 / 16
FLANGE_RADIUS = 6.5 / 2
BORE_RADIUS = 2.5 / 2
PIPE_RADIUS = BORE_RADIUS + 5 / 16
FILLET = 1 / 4
# The pattern.
SHRINK = 1 + (1 / 8) / 12
FINISH = 1 / 8  # on the flange faces and rims
DRAFT = 1 / 16  # on both faces of each flange
PRINT = 2 * BORE_RADIUS  # past the draft
FACE = HALF_BODY + FLANGE + FINISH
RIM = FLANGE_RADIUS + FINISH
# Our choices, the tools' defaults (mm).
CLEARANCE = 0.2  # round the core in its prints
SAND = 50.8
GROOVE = 6.35

# Where the pieces that are not in the closed mold are set down (x, y).
ASIDE = {
    "Casting": (18, 10),
    "Drag pattern": (18, 2.5),
    "Cope pattern": (18, -5),
    "Core box bottom": (18, -11),
    "Core box top": (18, -15.5),
}

COLOURS = {
    "#9aa1ab": ["Casting"],
    "#b5483a": ["Drag pattern", "Cope pattern"],
    "#d9b36c": ["Core"],
    "#b8ab93": ["Drag sand", "Cope sand"],
    "#a9793f": ["Drag flask"],
    "#d9b27c": ["Cope flask"],
    "#5b8def": ["Core box top"],
    "#e8a33d": ["Core box bottom"],
}


def mm(inches):
    return round(inches * INCH, 4)


def command(command_id, **params):
    return {"command": command_id, "params": params}


def revolve(name, half):
    """A pattern-size body turned about X, from half its outline as (x, radius), end first."""
    outline = half + [(-x, r) for x, r in reversed(half)]
    points = [[mm(x * SHRINK), mm(r * SHRINK)] for x, r in outline]
    return [
        command("sketch.create", plane="XY", name=name + " outline"),
        command("sketch.line", points=points, closed=True),
        command("sketch.finish"),
        command("solid.revolve", axis="x", angle=360, name=name, body_name=name, operation="new"),
    ]


def casting():
    return json.loads((ROOT / "tools/parts/pipe-spool.json").read_text(encoding="utf-8"))["commands"]


def cored_blank():
    """What Sand core works on: the casting with its finish and shrink allowance, flat faces."""
    half = [(-FACE, 0), (-FACE, RIM), (-HALF_BODY, RIM), (-HALF_BODY, PIPE_RADIUS)]
    bore = command(
        "solid.cylinder", radius=mm(BORE_RADIUS * SHRINK), height=mm(2 * FACE * SHRINK + 1), axis="X",
        base=[mm(-FACE * SHRINK - 0.5), 0, 0], operation="cut", targets=["Cored blank"], name="Cored hole",
    )
    return revolve("Cored blank", half) + [bore]


def pattern():
    """The pattern: its prints are the core's seat."""
    half = [(-FACE - DRAFT, 0), (-FACE - DRAFT, BORE_RADIUS), (-FACE, RIM), (-HALF_BODY, RIM), (-HALF_BODY + DRAFT, PIPE_RADIUS)]
    corners = [[mm(s * (HALF_BODY - DRAFT) * SHRINK), mm(PIPE_RADIUS * SHRINK), 0] for s in (-1, 1)]
    return revolve("Drag pattern", half) + [
        command("solid.fillet", edges=corners, radius=mm(FILLET * SHRINK), name="Pattern fillets"),
        command("solid.combine", target="Drag pattern", tools=["Core seat"], operation="join", name="Core prints"),
        command("solid.remove", bodies=["Cored blank"]),
    ]


SAND_CORE = {
    "body": [{"type": "body", "name": "Cored blank"}],
    "hole_face": [{"type": "face", "body": "Cored blank", "point": [0, mm(BORE_RADIUS * SHRINK), 0]}],
    # Sand core counts from the blank's flat face; the pattern's face stands out by its draft.
    "print_length": mm((DRAFT + PRINT) * SHRINK),
    "print_clearance": CLEARANCE,
}
SAND_FRAMES = {
    "body": [{"type": "body", "name": "Drag pattern"}],
    "parting": "middle",
    "sand_side": SAND, "sand_above": SAND, "sand_below": SAND,
    "groove_width": GROOVE, "groove_depth": GROOVE,
}


def sand(name, inside, bottom, frame):
    """The sand in one frame: its inside with the grooves, less the pattern."""
    def block(grow, low, height, **more):
        length, width = (v + 2 * grow for v in inside)
        return command("solid.box", length=length, width=width, height=height, corner=[-length / 2, -width / 2, low], **more)

    height, grooves = frame["height_mm"], len(frame["groove_heights_mm"])
    steps = [block(0, bottom, height, operation="new", name=name, body_name=name)]
    for i in range(1, grooves + 1):
        h = height * i / (grooves + 1)  # evenly spaced; the reply's heights are rounded
        steps.append(block(GROOVE, bottom + h - GROOVE / 2, GROOVE, operation="join", targets=[name], name=f"{name} in groove {i}"))
    return steps + [command("solid.combine", target=name, tools=["Drag pattern"], operation="cut", keep_tools=True, name=f"{name}: pattern drawn")]


def finish(frames, boxes):
    """From the tools' bodies to the named set, laid out. `boxes`: each body's bounding box."""
    steps = []
    for half, bottom in (("drag", -frames["drag"]["height_mm"]), ("cope", 0)):
        name = half.capitalize()
        steps.append(command("body.rename", body=frames[half]["body"], name=name + " flask"))
        steps += sand(name + " sand", frames["inside_mm"], bottom, frames[half])
    steps.append(command(
        "solid.split_body", body="Drag pattern", plane={"origin": [0, 0, 0], "normal": [0, 0, 1]},
        keep_name_at=[0, 0, -INCH], body_names=["Cope pattern"], name="Pattern split at the parting",
    ))
    # The core box is as high above its parting as below it. Both halves are laid open side up,
    # their partings level with the mold's.
    low, high = boxes["Core box bottom"]["min"], boxes["Core box top"]["max"]
    box_middle = [(a + b) / 2 for a, b in zip(low, high)]
    for name, (x, y) in ASIDE.items():
        start = box_middle if name.startswith("Core box") else [0, 0, 0]
        turn = {"axis": [1, 0, 0], "angle": 180, "origin": start} if name == "Core box top" else {}
        move = [mm(x) - start[0], mm(y) - start[1], -start[2]]
        steps.append(command("solid.move", bodies=[name], translate=move, name=name + " set aside", **turn))
    return steps


def run(cli, steps, design=None, save=None):
    """Runs the steps, on a design if given, and gives their results."""
    with tempfile.TemporaryDirectory() as tmp:
        script, out = Path(tmp) / "run.json", Path(tmp) / "out.json"
        script.write_text(json.dumps({"commands": steps}))
        call = [cli, "run", str(script), "--results", "--quiet", "--json-out", str(out)]
        call += ["--in", str(design)] if design else []
        call += ["--save", str(save)] if save else []
        done = subprocess.run(call, capture_output=True, text=True)
        if done.returncode:
            sys.exit((done.stderr + (out.read_text() if out.exists() else ""))[-4000:])
        return json.loads(out.read_text())


def build(cli, save, plugin=None):
    """Builds the set with the plugin's tools and saves it."""
    plugin = str(plugin or ROOT / "dist" / json.loads((ROOT / "plugin.json").read_text(encoding="utf-8"))["id"])
    approval = run(cli, [command("plugin.inspect", path=plugin)])[0]["approval"]

    def tool(entry, params):
        return command("plugin.run", path=plugin, approval=approval, entry=entry, params=params)

    with tempfile.TemporaryDirectory() as tmp:
        tools = Path(tmp) / "tools.sc"
        steps = casting() + cored_blank() + [tool("sand-core", SAND_CORE)]
        steps += pattern() + [tool("sand-frames", SAND_FRAMES), command("inspect.measure")]
        replies = run(cli, steps, save=tools)
        frames, measured = replies[-2]["result"], replies[-1]
        boxes = {b["name"]: b["bbox"] for b in measured["bodies"]}
        run(cli, finish(frames, boxes), design=tools, save=save)


def write_script(cli, built, target):
    """The design's history as a command script that needs no plugin, with its colours."""
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "history.json"
        subprocess.run([cli, "script", str(built), "--out", str(out)], check=True, capture_output=True)
        steps = json.loads(out.read_text())["commands"]
    steps += [command("appearance.assign", bodies=bodies, color=colour) for colour, bodies in COLOURS.items()]
    lines = ",\n".join(" " + json.dumps(s, separators=(",", ":")) for s in steps)
    target.write_text('{"commands":[\n' + lines + "\n]}\n", encoding="utf-8", newline="\n")


def picture(cli, design, out):
    """The mold opened, every piece labelled. Small plates carry the warning as their labels."""
    steps = [
        command("solid.move", bodies=["Cope sand", "Cope flask"], axis=[1, 0, 0], angle=180, origin=[0, 0, 0], translate=[mm(-22), 0, 0]),
        command("solid.move", bodies=["Core"], translate=[0, mm(-14), 0]),
    ]
    for i, warning in enumerate(("Not ready to pour", "No sprue, runner", "No gates, risers", "No vents")):
        corner = [mm(-27), mm(-12 - 2.6 * i), 0]
        steps.append(command("solid.box", length=8, width=8, height=1, corner=corner, operation="new", body_name=warning))
    camera = {"target": [mm(-2), mm(-2.8), 0], "yaw": 0, "pitch": 1.0, "distance": 1330}
    with tempfile.TemporaryDirectory() as tmp:
        script = Path(tmp) / "open.json"
        script.write_text(json.dumps({"commands": steps}))
        call = [cli, "snapshot", str(script), "--in", str(design), "--out", str(out), "--camera", json.dumps(camera)]
        call += ["--labels", "bodies", "--no-grid", "--no-axes", "--width", "1300", "--height", "760"]
        subprocess.run(call, check=True, capture_output=True)


def main():
    args = sys.argv[1:]
    cli = args[0] if args else "solidcraft-cli"
    script, design = ROOT / "tools/parts/pipe-spool-set.json", ROOT / "tests/pipe-spool-set.sc"
    with tempfile.TemporaryDirectory() as tmp:
        built = Path(tmp) / "built.sc"
        build(cli, built, args[1] if len(args) > 1 else None)
        write_script(cli, built, script)
    subprocess.run([cli, "run", str(script), "--save", str(design), "--quiet"], check=True)
    picture(cli, design, ROOT / "docs/pipe-spool-set.png")


if __name__ == "__main__":
    main()


