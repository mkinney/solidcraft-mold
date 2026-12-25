#!/usr/bin/env python3
"""Geometry checks for the support shell cases beyond the plugin test expectations.

Runs the support-shell cases in tests/ through `solidcraft-cli plugin test --out DIR` for a
staged package (or uses an existing --out DIR) and checks on the saved designs:
  1. The picked silicone (and inserts) keep their volume and bounding box; only shell bodies
     are added, and every shell piece is closed and has exactly one shell (no loose plugs).
  2. `inspect.interference {}` finds no overlap involving a shell body (a pre-existing
     silicone/insert peg overlap is allowed), with no unchecked or truncated pairs.
  3. `inspect.clearance` shows no overlap and at least the asked gap between each shell piece and
     the silicone (and inserts), and the shell floor is on the base plane.
  4. Closed-top cases keep the pour side open: test points above the middle are outside the
     shell, and split halves do not overlap each other.
  5. Ribbed cases stay one shell per piece after the floor is cut away, so ribs reach the wall
     above the floor instead of standing loose on the foot.
  6. Split halves slide clear of the silicone: in every split case each half moves along the pull
     the reply gives until it is past the silicone, and `inspect.interference` stays empty all
     the way (a waist can pass at 1 to 2 mm of travel and catch at 6). In a one-piece case the
     silicone, with its inserts, lifts out on the pour side the same way.

The cases are checked side by side (--jobs, default 3: the CLI itself uses several threads).

Usage: python tools/support_shell_check.py [--out DIR] [--skip-run] [--jobs N] [case ...]
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = ROOT / "tests"

# case stem -> design fixture, shell bodies, input bodies, base axis/sign, open-top point checks
CASES = {
    "support-shell-block-open": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-open-ribs": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-open-silhouette": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-open-pour-x": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (0, -1), []),
    "support-shell-block-insert": ("support-shell-block-insert.sc", ["Support shell"], ["Silicone", "Support insert 1"], (2, -1), []),
    "support-shell-block-closed-silhouette": ("support-shell-block-closed.sc", ["Support shell"], ["Silicone"], (2, -1), [[15, 10, z] for z in (11, 12, 13, 14, 16, 18)]),
    "support-shell-block-closed-split-z": ("support-shell-block-closed.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), [[15, 10, z] for z in (0, 5, 10, 12, 14, 16)]),
    "support-shell-pawn-auto": ("support-shell-pawn.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-pawn-silhouette": ("support-shell-pawn.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-sweep-loft": ("support-shell-sweep-loft.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-raw-sweep": ("support-shell-raw-sweep.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-cup-silhouette": ("support-shell-cup.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-tube-silhouette": ("support-shell-tube.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-outline": ("support-shell-block-outline.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-thin-fin": ("support-shell-thin-fin.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-ball-silhouette": ("support-shell-ball.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-tray-100": ("support-shell-tray-100.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-box-200-split": ("support-shell-box-200.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-post": ("support-shell-post.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-prongs-split": ("support-shell-prongs.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-tee-split": ("support-shell-tee.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-tee-split-pour-x": ("support-shell-tee.sc", ["Support shell A", "Support shell B"], ["Silicone"], (0, -1), []),
    "support-shell-foot-split-z": ("support-shell-foot.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-hexagon": ("support-shell-hexagon.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-tower": ("support-shell-tower.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-arch": ("support-shell-arch.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-pin-auto": ("support-shell-pin.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-pins-auto": ("support-shell-pins.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-table-split-z": ("support-shell-table.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-mast-split-z": ("support-shell-mast.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-ridge-split-x": ("support-shell-ridge.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-ridge-split-x-high": ("support-shell-ridge.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-step-beside": ("support-shell-step-beside.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-step-below": ("support-shell-step-below.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-posts": ("support-shell-posts.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-dip-split-x": ("support-shell-dip.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-ell": ("support-shell-ell.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-mushroom": ("support-shell-mushroom.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-feet-silhouette": ("support-shell-feet.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-prism": ("support-shell-prism.sc", ["Support shell"], ["Silicone"], (2, -1), []),
}
# Cases with ribs whose attachment above the floor is checked by cutting the floor off.
RIBBED = {
    "support-shell-block-open-ribs": ["Support shell"],
    "support-shell-tray-100": ["Support shell"],
    "support-shell-box-200-split": ["Support shell A", "Support shell B"],
    "support-shell-hexagon": ["Support shell"],
}
# How far a half of a split case, or the silicone of a one-piece case, slides at first, mm; from
# there on every SLIDE_STEP mm until it is clear.
SLIDE_TRAVELS = (0.5, 1, 2, 3, 4, 6, 8, 10, 15, 20, 30)
SLIDE_STEP = 15
ALLOWED_PREEXISTING = {("Silicone", "Support insert 1")}


def cli(args, **kw):
    return subprocess.run(["solidcraft-cli", *args], capture_output=True, text=True, encoding="utf-8", **kw)


def measure(design: Path, tmp: Path):
    out = tmp / "measure.json"
    r = cli(["eval", str(design), "--json-out", str(out), "--quiet"])
    if r.returncode != 0 or not out.exists():
        raise RuntimeError(f"measure failed for {design}: {r.stderr[-300:]}")
    return json.loads(out.read_text(encoding="utf-8"))


def run_checks(design: Path, commands, tmp: Path, tag: str):
    script = tmp / f"{tag}.json"
    out = tmp / f"{tag}-out.json"
    script.write_text(json.dumps(commands), encoding="utf-8")
    r = cli(["run", str(script), "--in", str(design), "--results", "--json-out", str(out), "--quiet"])
    if not out.exists():
        raise RuntimeError(f"check script failed for {design}: {r.stderr[-300:]}")
    return json.loads(out.read_text(encoding="utf-8"))


def slide(stem: str, design: Path, moved, against, axis: int, sign: int, length: float, tmp: Path):
    """Slides the bodies `moved` until they are `length` away; what they run into on the way."""
    travels = [t for t in SLIDE_TRAVELS if t < length]
    while travels[-1] + SLIDE_STEP < length + 1:
        travels.append(travels[-1] + SLIDE_STEP)
    travels.append(length + 1)
    commands, at = [], 0
    for travel in travels:
        move = [0, 0, 0]
        move[axis] = sign * (travel - at)
        at = travel
        commands.append({"command": "solid.move", "params": {"bodies": moved, "translate": move}})
        # `against` leaves out what stays where it is, such as the other half.
        commands.append({"command": "inspect.interference", "params": {"bodies": moved, "against": against}})
    pull = "-+"[sign > 0] + "XYZ"[axis]
    what, failures = f"{stem}: `{', '.join(moved)}` slid", []
    replies = run_checks(design, commands, tmp, f"{stem}-{moved[0][-1]}-slide")
    for travel, hit in zip(travels, replies[1::2]):
        if hit["unchecked"] or hit.get("truncated") or hit["budget_exceeded"]:
            failures.append(f"{what} {travel:g} mm along {pull}: check incomplete")
        for h in hit["interferences"]:
            failures.append(f"{what} {travel:g} mm along {pull} runs {h['volume_mm3']:.3g} mm3 into {h['a']} / {h['b']}")
    return failures


def slide_failures(stem: str, design: Path, inputs, bodies, tmp: Path):
    """Slides each half off along the pull the case's reply gives."""
    expect = json.loads((TESTS / f"{stem}.json").read_text(encoding="utf-8"))["expect"]["reply"]["result"]
    failures = []
    for piece in expect["pieces"]:
        name, pull = piece["name"], piece["pull"]
        axis, sign = "XYZ".index(pull[1]), 1 if pull[0] == "+" else -1
        length = max(bodies[n]["bbox"]["max"][axis] for n in inputs) - min(bodies[n]["bbox"]["min"][axis] for n in inputs)
        failures += slide(stem, design, [name], inputs, axis, sign, length, tmp)
    return failures


def run_case(stem: str, out_dir: Path, tmp: Path):
    """Runs one case from a package of its own, so cases can run side by side. The package offers
    the support shell alone: `plugin test` also runs every entry that has no case, with its
    defaults, and that would be every other tool, each time."""
    stage = tmp / "solidcraft-mold"
    shutil.copytree(ROOT / "dist" / "solidcraft-mold", stage, ignore=shutil.ignore_patterns("tests"))
    manifest = json.loads((stage / "plugin.json").read_text(encoding="utf-8"))
    manifest["runtime"]["entries"] = [e for e in manifest["runtime"]["entries"] if e["name"] == "support-shell"]
    (stage / "plugin.json").write_text(json.dumps(manifest), encoding="utf-8")
    (stage / "tests").mkdir()
    shutil.copy(TESTS / f"{stem}.json", stage / "tests")
    shutil.copy(TESTS / CASES[stem][0], stage / "tests")
    r = cli(["plugin", "test", str(stage), "--out", str(out_dir)])
    return [] if r.returncode == 0 else [f"{stem}: plugin test failed: {(r.stdout + r.stderr)[-600:]}"]


def check_case(stem: str, out_dir: Path, root: Path, run: bool):
    """Runs one case (unless its design is there already): what is wrong with it, as a list of lines."""
    fixture, shells, inputs, (base_axis, base_sign), points = CASES[stem]
    failures = []
    tmp = root / stem
    tmp.mkdir()
    if run:
        failures += run_case(stem, out_dir, tmp)
    design = out_dir / f"{stem}.sc"
    if not design.exists():
        failures.append(f"{stem}: no saved design")
        return failures
    params = json.loads((TESTS / f"{stem}.json").read_text(encoding="utf-8")).get("params", {})
    gap, base = params.get("clearance", 0.3), params.get("base_thickness", 3.0)
    source = measure(TESTS / fixture, tmp)
    result = measure(design, tmp)
    src_b = {b["name"]: b for b in source["bodies"]}
    res_b = {b["name"]: b for b in result["bodies"]}
    for name in inputs:
        if name not in res_b:
            failures.append(f"{stem}: input `{name}` missing after the run")
            continue
        a, b = src_b[name], res_b[name]
        if abs(a["volume_mm3"] - b["volume_mm3"]) > 1e-6 or a["bbox"] != b["bbox"]:
            failures.append(f"{stem}: input `{name}` changed")
    if loose := sorted(set(res_b) - set(src_b) - set(shells)):
        failures.append(f"{stem}: loose bodies left in the design: {', '.join(loose)}")
    for name in shells:
        if name not in res_b or res_b[name].get("closed") is not True or res_b[name]["volume_mm3"] <= 0:
            failures.append(f"{stem}: shell `{name}` missing, open or empty")
        elif res_b[name].get("kernel", {}).get("shells") != 1:
            failures.append(f"{stem}: shell `{name}` has {res_b[name].get('kernel', {}).get('shells')} closed shells, not one solid")
    config = [[b, name] for name in shells for b in inputs]
    commands = [
        {"command": "inspect.interference", "params": {}},
        {"command": "inspect.clearance", "params": {"pairs": config, "clearance": max(2.0, 2 * gap)}},
    ]
    if len(shells) == 2:
        commands.append({"command": "inspect.clearance", "params": {"pairs": [[shells[0], shells[1]]], "clearance": 0.05}})
    if points:
        commands.append({"command": "inspect.classify_points", "params": {"body": shells[-1], "points": points}})
    replies = run_checks(design, commands, tmp, stem)
    inter = replies[0]
    if inter.get("unchecked") or inter.get("truncated") or inter.get("budget_exceeded"):
        failures.append(f"{stem}: interference check incomplete")
    for hit in inter.get("interferences", []):
        pair = tuple(sorted((hit["a"], hit["b"])))
        if any(hit["a"] == s or hit["b"] == s for s in shells) or pair not in ALLOWED_PREEXISTING:
            failures.append(f"{stem}: interference {hit['a']} <-> {hit['b']} ({hit.get('volume_mm3')} mm3)")
    clear = replies[1]
    if clear.get("overlaps") or clear.get("unchecked_count") or clear.get("truncated"):
        failures.append(f"{stem}: clearance overlaps or incomplete: {clear.get('overlaps')} {clear.get('unchecked')}")
    for pair in clear.get("near", []):
        if pair["distance_mm"] < gap - 1e-6:
            failures.append(f"{stem}: {pair['a']} <-> {pair['b']} gap {pair['distance_mm']:.4f} < {gap} mm")
    # Floor on the base plane: along the base axis the shell ends the clearance and the base
    # thickness past the input's end on that side.
    if len(shells) == 1:
        end_in = min(res_b[n]["bbox"]["min"][base_axis] for n in inputs) if base_sign < 0 else max(res_b[n]["bbox"]["max"][base_axis] for n in inputs)
        lo_sh = res_b[shells[0]]["bbox"]["min"][base_axis] if base_sign < 0 else res_b[shells[0]]["bbox"]["max"][base_axis]
        expected = end_in + base_sign * (gap + base)
        if abs(lo_sh - expected) > 1e-3:
            failures.append(f"{stem}: base plane {lo_sh} != {expected}")
    if len(shells) == 2:
        halves = replies[2]
        if halves.get("overlaps") or halves.get("unchecked_count"):
            failures.append(f"{stem}: split halves overlap: {halves.get('overlaps')}")
        if points:
            classes = replies[3]["results"]
            if any(r["class"] != "outside" for r in classes):
                failures.append(f"{stem}: pour side covered: {[r['class'] for r in classes]}")
    elif points:
        classes = replies[2]["results"]
        if any(r["class"] != "outside" for r in classes):
            failures.append(f"{stem}: pour side covered: {[r['class'] for r in classes]}")
    if stem in RIBBED:
        # Cut everything on the base side of the silicone up to just above the pocket floor;
        # ribs that only met the foot fall off, leaving more closed shells than shell pieces.
        base_ext = min(res_b[n]["bbox"]["min"][base_axis] for n in inputs) if base_sign < 0 else max(res_b[n]["bbox"]["max"][base_axis] for n in inputs)
        floor_top = base_ext + base_sign * gap
        all_lo = [min(b["bbox"]["min"][i] for b in result["bodies"]) - 100 for i in range(3)]
        all_hi = [max(b["bbox"]["max"][i] for b in result["bodies"]) + 100 for i in range(3)]
        if base_sign < 0:
            all_hi[base_axis] = floor_top + 0.01
        else:
            all_lo[base_axis] = floor_top - 0.01
        center = [(all_lo[i] + all_hi[i]) / 2 for i in range(3)]
        size = [max(all_hi[i] - all_lo[i], 1e-3) for i in range(3)]
        cut_script = tmp / f"{stem}-ribcut.json"
        cut_script.write_text(json.dumps([{"command": "solid.box", "params": {
            "length": size[0], "width": size[1], "height": size[2], "center": center,
            "operation": "cut", "targets": shells}}]), encoding="utf-8")
        cut_design = tmp / f"{stem}-ribcut.sc"
        rc = cli(["run", str(cut_script), "--in", str(design), "--save", str(cut_design), "--quiet"])
        if rc.returncode != 0 or not cut_design.exists():
            failures.append(f"{stem}: rib cut check failed to run: {rc.stderr[-200:]}")
        else:
            cut = measure(cut_design, tmp)
            extra_shells = sum(b.get("kernel", {}).get("shells", 0) for b in cut["bodies"] if b["name"] not in inputs)
            if extra_shells != len(shells):
                failures.append(f"{stem}: after cutting the floor off, ribs leave {extra_shells} closed shells instead of {len(shells)} (ribs are not joined to the wall)")
    if len(shells) == 2:
        failures += slide_failures(stem, design, inputs, res_b, tmp)
    else:
        # The silicone, with its inserts, has to lift out on the pour side, away from the base.
        length = max(res_b[n]["bbox"]["max"][base_axis] for n in inputs) - min(res_b[n]["bbox"]["min"][base_axis] for n in inputs)
        failures += slide(stem, design, inputs, shells, base_axis, -base_sign, length, tmp)
    print(f"checked {stem}")
    return failures


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=None)
    ap.add_argument("--skip-run", action="store_true")
    ap.add_argument("--jobs", type=int, default=3)
    ap.add_argument("cases", nargs="*", metavar="case")
    args = ap.parse_args()
    if unknown := [c for c in args.cases if c not in CASES]:
        ap.error(f"no such case: {', '.join(unknown)}")
    out_dir = Path(args.out) if args.out else Path(tempfile.mkdtemp(prefix="support-shell-out-"))
    out_dir.mkdir(parents=True, exist_ok=True)
    stems = args.cases or list(CASES)
    tmp = Path(tempfile.mkdtemp(prefix="support-shell-check-"))
    with ThreadPoolExecutor(max(1, args.jobs)) as pool:
        failures = [f for found in pool.map(lambda stem: check_case(stem, out_dir, tmp, not args.skip_run), stems) for f in found]
    shutil.rmtree(tmp, ignore_errors=True)
    if failures:
        print("\nFAILURES:")
        for f in failures:
            print(" -", f)
        sys.exit(1)
    print(f"support shell checks passed ({len(stems)} cases)")


if __name__ == "__main__":
    main()
