#!/usr/bin/env python3
"""Opens a made injection mold in steps and measures what each slide runs into.

The slide stays on the core insert and moves out as its angle pin drives it, while the cavity insert
lifts off. At every step this asks SolidCraft (`inspect.interference`) what volume the slide shares
with the cavity insert, and with the core insert it slides on. A mold that opens shares none.

Keep the design of a case with `solidcraft-cli plugin test dist/solidcraft-mold --out DIR`, then:

    python3 tools/slide_check.py DIR/<case>.sc --slide "Side action 1" --way 0,1,0 --travel 2.884

`--way` and `--travel` are the reply's `pulls` and `travel_mm`. The design must not be laid out for
printing. Exits with 1 when the slide catches, or a step could not be measured.
"""
import argparse
import json
import math
import subprocess
import sys


def vector(text):
    v = [float(x) for x in text.split(",")]
    if len(v) != 3:
        raise argparse.ArgumentTypeError("three numbers, as 0,1,0")
    return v


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("design")
    a.add_argument("--slide", default="Side action 1")
    a.add_argument("--way", type=vector, required=True, help="the way the slide pulls")
    a.add_argument("--travel", type=float, required=True, help="how far it pulls, mm")
    a.add_argument("--pull", type=vector, default=[0.0, 0.0, 1.0], help="the way the mold opens")
    a.add_argument("--angle", type=float, default=15.0, help="the angle pin's angle, degrees")
    a.add_argument("--open", type=float, default=40.0, help="how far to open the mold, mm")
    a.add_argument("--cavity", default="Cavity insert")
    a.add_argument("--core", default="Core insert")
    a.add_argument("--cli", default="solidcraft-cli")
    o = a.parse_args()

    tan = math.tan(math.radians(o.angle))
    driven = min(o.travel / tan, o.open)
    # Close together at first and while the pin drives the slide, then on to fully open.
    opened = [0.0, 0.1, 0.3] + [driven * i / 12 for i in range(1, 13)]
    opened += [driven + (o.open - driven) * i / 6 for i in range(1, 7)]
    opened = sorted({round(h, 4) for h in opened})
    out = [min(h * tan, o.travel) for h in opened]

    commands = []

    def walk(against, places):
        """Moves the slide from place to place (it starts and ends at 0), checking at each."""
        at = [0.0] * 3
        for p in [*places, [0.0] * 3]:
            by = [q - r for q, r in zip(p, at)]
            if any(abs(x) > 1e-9 for x in by):
                commands.append({"command": "solid.move", "params": {"bodies": [o.slide], "translate": by}})
            at = p
            commands.append({"command": "inspect.interference", "params": {"bodies": [o.slide], "against": [against]}})

    # Seen from the cavity insert the slide drops as it moves out; on the core it only moves out.
    walk(o.cavity, [[s * w - h * p for w, p in zip(o.way, o.pull)] for h, s in zip(opened, out)])
    walk(o.core, [[s * w for w in o.way] for s in out])
    r = subprocess.run([o.cli, "run", "-", "--in", o.design, "--results", "--quiet"], input=json.dumps({"commands": commands}), capture_output=True, text=True)
    if r.returncode:
        sys.exit(r.stderr or r.stdout)
    checks = [x for c, x in zip(commands, json.loads(r.stdout)) if c["command"] == "inspect.interference"]

    undecided = []

    def shared(x):
        if x["unchecked"] or x["pairs_not_checked"]:
            undecided.extend(u["reason"] for u in x["unchecked"])
            return math.nan
        return sum(i["volume_mm3"] for i in x["interferences"])

    n = len(opened)
    print("opened mm  slide out mm  shared with cavity mm3  with core mm3")
    good = True
    for i, (h, s) in enumerate(zip(opened, out)):
        cavity, core = shared(checks[i]), shared(checks[n + 1 + i])
        good = good and cavity == 0.0 and core == 0.0
        print(f"{h:9.3f}  {s:12.3f}  {cavity:22.4f}  {core:13.4f}")
    for reason in undecided:
        print(f"not measured (nan): {reason}")
    print("the slide comes out free" if good else "NOT ALL MEASURED" if undecided else "THE SLIDE CATCHES")
    sys.exit(0 if good else 1)


if __name__ == "__main__":
    main()
