#!/usr/bin/env python3
"""Measures the silicone layer of the silicone mold cases that grow it from outlines (#39).

Runs the cases through `solidcraft-cli plugin test --out DIR` on a staged copy of the built package
(or takes the designs of an earlier --out DIR), and checks on each saved design:
  1. `inspect.clearance`: no mold piece overlaps the part or comes nearer to it than the layer
     asked for.
  2. With --overlaps, `inspect.interference`: no two of the part, the silicone and the mold pieces
     overlap (up to half a minute a case).

Usage: python tools/layer_check.py [--cli PATH] [--out DIR] [--skip-run] [--jobs N] [--overlaps] [case ...]
(after scripts/build.sh)
"""
from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = ROOT / "tests"
CASES = [
    "silicone-mold-block-loft",
    "silicone-mold-block-outline",
    "silicone-mold-block-outline-smooth-dense",
    "silicone-mold-cone-outline-smooth",
    "silicone-mold-comb-outline",
    "silicone-mold-drafted-fin-loft",
    "silicone-mold-drafted-fin-outline",
    "silicone-mold-figure-loft",
    "silicone-mold-gutter-block-auto-outline",
    "silicone-mold-flange-loft",
    "silicone-mold-game-pawn-loft",
    "silicone-mold-lid-auto-outline",
    "silicone-mold-mesh-figure",
    "silicone-mold-raw-sweep-corner-loft",
    "silicone-mold-raw-sweep-corner-outline-smooth-high",
    "silicone-mold-sweep-corner-loft",
    "silicone-mold-thin-fin-outline-smooth-fallback",
    "silicone-mold-two-legs-loft",
    "silicone-mold-two-legs-outline-smooth",
    "silicone-mold-wedge-outline-smooth",
    "silicone-mold-wedge-outline-support-plate",
]
# The mold's own pieces; the part and the silicone are the other bodies.
MOLD = "Mold"
MADE = ("Mold", "Silicone", "Support insert", "Insert", "Door")
OVERLAP_MM3 = 0.01
# SolidCraft gives 3.9999999 for a flat gap of 4.
ROUNDING_MM = 1e-5


def script(cli, design, commands, tmp, tag):
    ask, reply = tmp / f"{tag}.json", tmp / f"{tag}-reply.json"
    ask.write_text(json.dumps({"commands": commands}), encoding="utf-8")
    r = subprocess.run([cli, "run", str(ask), "--in", str(design), "--results", "--json-out", str(reply), "--quiet"], capture_output=True, text=True, encoding="utf-8", errors="replace")
    if r.returncode != 0:
        raise RuntimeError(f"{tag}: {r.stderr[-300:]}")
    return json.loads(reply.read_text(encoding="utf-8"))


def run_case(cli, package, stem, out, tmp):
    """Runs one case alone in a copy of the package, and keeps its design in `out`."""
    stage = tmp / stem / package.name
    shutil.copytree(package, stage, ignore=shutil.ignore_patterns("tests"))
    (stage / "tests").mkdir()
    design = json.loads((TESTS / f"{stem}.json").read_text(encoding="utf-8"))["design"]
    for name in (f"{stem}.json", design):
        shutil.copy(TESTS / name, stage / "tests")
    made = tmp / stem / "out"
    # Entries without a case here fail with their defaults: only this case counts.
    r = subprocess.run([cli, "plugin", "test", str(stage), "--json", "--out", str(made)], capture_output=True, text=True, encoding="utf-8", errors="replace")
    result = next(c for c in json.loads(r.stdout)["cases"] if c["name"] == stem)
    if result["status"] != "passed":
        raise RuntimeError(result.get("message", "the case fails"))
    shutil.copy(made / f"{stem}.sc", out / f"{stem}.sc")


def check(cli, stem, design, tmp, overlaps):
    case = json.loads((TESTS / f"{stem}.json").read_text(encoding="utf-8"))
    r = case["params"].get("silicone_wall", 5)
    bodies = {b["name"]: b for b in script(cli, design, [{"command": "inspect.measure", "params": {}}], tmp, f"{stem}-measure")[0]["bodies"]}
    molds = [n for n in bodies if n.startswith(MOLD)]
    part = next(n for n in bodies if not n.startswith(MADE))
    # The layer is never this far off, so every piece is listed with its distance.
    # The commands measure solids: a mesh part is made into one first, in this copy of the design.
    first = [{"command": "mesh.convert", "params": {"body": part, "repair": True, "tolerance": 1e-6}}] if bodies[part].get("measured_by") == "mesh" else []
    ask = [*first, {"command": "inspect.clearance", "params": {"pairs": [[part, m] for m in molds], "clearance": 4 * r}}]
    if overlaps:
        ask.append({"command": "inspect.interference", "params": {}})
    gaps, *hits = script(cli, design, ask, tmp, f"{stem}-gaps")[len(first):]
    failures = [f"{stem}: {x['a']} and {x['b']} overlap" for x in gaps["overlaps"]]
    if gaps["unchecked_count"] or gaps["truncated"] or not gaps["near"]:
        failures.append(f"{stem}: the gap between the part and the mold was not fully checked")
    least = min((x["distance_mm"] for x in gaps["near"]), default=0)
    if least < r - ROUNDING_MM:
        failures.append(f"{stem}: {least:.3f} mm between the part and the mold, and the layer asked for is {r} mm")
    for hit in hits:
        if hit["unchecked"] or hit.get("truncated") or hit["budget_exceeded"]:
            failures.append(f"{stem}: overlaps not fully checked")
        failures += [f"{stem}: {h['a']} and {h['b']} overlap by {h['volume_mm3']:.3g} mm3" for h in hit["interferences"] if h["volume_mm3"] > OVERLAP_MM3]
    return f"{stem}: {least:.3f} of {r} mm, {bodies['Silicone']['volume_mm3'] / 1000:.3f} ml", failures


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--cli", default="solidcraft-cli")
    a.add_argument("--out", type=Path)
    a.add_argument("--skip-run", action="store_true", help="check the designs already in --out")
    a.add_argument("--jobs", type=int, default=3)
    a.add_argument("--overlaps", action="store_true")
    a.add_argument("cases", nargs="*")
    args = a.parse_args()
    package = ROOT / "dist" / json.loads((ROOT / "plugin.json").read_text(encoding="utf-8"))["id"]
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        out = args.out or tmp / "designs"
        out.mkdir(parents=True, exist_ok=True)

        def one(stem):
            try:
                if not args.skip_run:
                    run_case(args.cli, package, stem, out, tmp)
                return check(args.cli, stem, out / f"{stem}.sc", tmp, args.overlaps)
            except (OSError, RuntimeError, KeyError, StopIteration) as e:
                return f"{stem}: not checked", [f"{stem}: {type(e).__name__} {e}"]

        with ThreadPoolExecutor(args.jobs) as pool:
            for line, bad in pool.map(one, args.cases or CASES):
                print(line, flush=True)
                failures += bad
    for f in failures:
        print("FAIL", f)
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()
