#!/usr/bin/env python3
"""Offline geometry checker for the silicone mold's cases (standard library only).

Runs a set of the silicone mold's fixtures (and sanity pins) via `solidcraft-cli plugin test --out`
inside a temporary staged package, then inspects the saved `.sc` designs with
`solidcraft-cli run ... --in <design.sc> --results` to verify geometry invariants that
`plugin test` JSON expectations cannot assert:
  1. Capped pour: the holes through a floor over the exposed pour side (axis open, 25-point bottom
     disc, vents, volumes).
  2. Raised face: the backing insert over a face with a boss or a wall on it (thickness, volume),
     detached lumps via connected mesh components, boss/collar probes, pour path, and sampling of
     the Silicone <-> Support insert 1 pair where inspect.interference leaves it unchecked.
  3. Split silicone: the note, kernel.shells > 1, and >= 2 positive mesh lumps.
  4. Support keys: the keys kept and left out where the silicone over a supported face changes.
  5. Full `inspect.interference {}` clean across every checked build design (zero count,
     no budget_exceeded/truncated, empty unchecked except the documented pair).
  6. Refusal fixtures: passed only when `plugin test` passed them in this run.

What counts as checked: geometry is read from the saved designs. The plugin's reply is not
saved, so a reply value is taken from the fixture's expected reply, and only when `plugin test`
passed that case in this run and the fixture expects that value. A case `plugin test` failed
fails here too. What cannot be checked is listed as SKIP and not counted as passed: with
`--designs-dir` nothing is run by `plugin test`, so refusal cases are skipped, and so are the
reply checks of the other cases (their geometry is still checked on the given designs).

Usage:
  python tools/pr3a_check.py [--cli solidcraft-cli] [--pkg dist/solidcraft-mold]
"""

from __future__ import annotations

import argparse
import collections
import json
import math
import random
import re
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path, PureWindowsPath
from typing import Any

MAX_PROBES = 250
MIN_OPEN_PERCENT = 25
DISC_INNER_RATIO = 0.5
DISC_OUTER_RATIO = 0.9
C22 = 0.923_879_532_511_286_7
S22 = 0.382_683_432_365_089_8
SQRT1_2 = math.sqrt(0.5)

DIRECTIONS_8: tuple[tuple[float, float], ...] = (
    (1.0, 0.0),
    (SQRT1_2, SQRT1_2),
    (0.0, 1.0),
    (-SQRT1_2, SQRT1_2),
    (-1.0, 0.0),
    (-SQRT1_2, -SQRT1_2),
    (0.0, -1.0),
    (SQRT1_2, -SQRT1_2),
)

DIRECTIONS_16: tuple[tuple[float, float], ...] = (
    (1.0, 0.0),
    (C22, S22),
    (SQRT1_2, SQRT1_2),
    (S22, C22),
    (0.0, 1.0),
    (-S22, C22),
    (-SQRT1_2, SQRT1_2),
    (-C22, S22),
    (-1.0, 0.0),
    (-C22, -S22),
    (-SQRT1_2, -SQRT1_2),
    (-S22, -C22),
    (0.0, -1.0),
    (S22, -C22),
    (SQRT1_2, -SQRT1_2),
    (C22, -S22),
)

INSERT_AND_SILICONE = frozenset({"Silicone", "Support insert 1"})

ANALYTIC_PART_VOLUMES: dict[str, float] = {
    "Block": 30.0 * 20.0 * 10.0,
    "Small block": 10.0 * 10.0 * 10.0,
    "Cube": 5.0 * 5.0 * 5.0,
    "Drilled block": 40.0 * 40.0 * 12.0 - math.pi * 2.0 * 2.0 * 12.0,
    "Pocket block": 40.0 * 40.0 * 12.0 - math.pi * 6.0 * 6.0 * 6.0,
    "Thin tray": 100.0 * 100.0 * 30.0 - 97.0 * 97.0 * 28.5,
    "Post tray": 100.0 * 100.0 * 14.0 - 97.0 * 97.0 * 10.0 + math.pi * 4.0 * 4.0 * 8.0,
    "Disc": math.pi * 15.0 * 15.0 * 10.0,
    "Stepped": 60.0 * 40.0 * 10.0 + 10.0 * 10.0 * 6.0,
    "Split": 60.0 * 40.0 * 10.0 + 10.0 * 36.0 * 6.0,
    "Cup": math.pi * (20.0 * 20.0 * 30.0 - 17.0 * 17.0 * 29.0),
    "Wide cup": math.pi * (90.0 * 90.0 * 150.0 - 87.0 * 87.0 * 147.0),
    "Domes": 100.0 * 80.0 * 10.0 + 20 * math.pi * 2.0 / 3.0 * 4.5**3,
    "Low boss": 60.0 * 40.0 * 10.0 + 20.0 * 12.0 * 1.0,
}


class CheckError(RuntimeError):
    """Raised when CLI output cannot be parsed or an environment error occurs."""


@dataclass(frozen=True)
class CaseSpec:
    name: str
    group: str
    part: str
    is_refusal: bool = False
    is_sanity: bool = False
    expected_vents: int = 0
    expect_small_opening: bool = False
    support_depth: float | None = None
    support_plane_z: float = 14.0
    nominal_face_area: float | None = None
    insert_min_ratio: float = 0.5
    insert_max_ratio: float = 1.05
    cap_probe: tuple[float, float, float] | None = None
    collar_probes: tuple[tuple[float, float, float], ...] = ()
    face_adjacent_uvs: tuple[tuple[float, float], ...] = ()
    # Points (x, y, z) of the insert's contact with the silicone where that is not support_plane_z:
    # round a boss the silicone stands higher and the insert is thinner.
    stepped_contacts: tuple[tuple[float, float, float], ...] = ()
    allow_unchecked: bool = False
    expect_split_silicone: bool = False
    # A hollow in the exposed face, round (u, v, radius) or square (u0, v0, u1, v1), that the pour
    # hole and vents must keep out of.
    hollow: tuple[float, ...] | None = None
    # The same, but the vents alone: the pour hole is over the hollow's rim.
    hollow_vents: tuple[float, ...] | None = None
    expect_keys_count: int | None = None
    require_key_index: int | None = None
    missing_key_index: int | None = None
    expect_key_note: str | None = None
    expect_host_calls: int | None = None
    check_stepped_pour: bool = False
    expected_peg_silicone_layer: float | None = None
    expected_peg_count: int | None = None


THICKER_SILICONE_KEY_NOTE = (
    "a key left out where the thicker silicone over a supported face reaches it: "
    "set Change in silicone over supported faces to 2.1 mm or less to keep it"
)


CASES: tuple[CaseSpec, ...] = (
    # Capped pour: a floor over the exposed pour side
    CaseSpec("silicone-mold-block-exposed-top-floor-wall5", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-bottom-floor-pour-minus-z", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-outline", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-loft", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-prism", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-disc-exposed-top-floor", "capped-pour", "Disc", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-manual-ring", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-pour-too-wide-refused", "capped-pour", "Block", is_refusal=True),
    CaseSpec("silicone-mold-chess-pawn-exposed-bottom-floor-pour-too-wide-refused", "capped-pour", "Chess pawn", is_refusal=True),
    CaseSpec("silicone-mold-block-exposed-top-floor-pour-16", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-small-hole-exposed-top-floor", "capped-pour", "Drilled block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-vent-on-pour", "capped-pour", "Block", expected_vents=1),
    CaseSpec("silicone-mold-block-exposed-top-floor-same-vents-refused", "capped-pour", "Block", is_refusal=True),
    CaseSpec("silicone-mold-block-pour-and-vent-on-one-point-refused", "capped-pour", "Block", is_refusal=True),
    CaseSpec("silicone-mold-block-exposed-top-floor-manual-pour-16", "capped-pour", "Block", expected_vents=2, expect_small_opening=True),
    CaseSpec("silicone-mold-block-10-exposed-top-floor-keys", "capped-pour", "Small block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-keys", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-small-cube-exposed-top-floor-one-vent", "capped-pour", "Cube", expected_vents=1),
    CaseSpec("silicone-mold-block-exposed-top-floor-thicker-side-pour-24", "capped-pour", "Block", expected_vents=2),
    CaseSpec("silicone-mold-block-exposed-top-floor-manual-over-part-refused", "capped-pour", "Block", is_refusal=True),
    # Raised face: a boss or a wall on the supported face
    CaseSpec(
        "silicone-mold-stepped-block-outline-support-tight-1p5",
        "raised-face",
        "Stepped",
        support_depth=1.5,
        nominal_face_area=2300.0,
        cap_probe=(30.0, 20.0, 18.0),
        collar_probes=((23.0, 20.0, 15.0), (37.0, 20.0, 15.0), (30.0, 13.0, 15.0), (30.0, 27.0, 15.0)),
        face_adjacent_uvs=((5.0, 5.0), (5.0, 35.0), (55.0, 5.0), (55.0, 35.0), (10.0, 20.0), (50.0, 20.0)),
        allow_unchecked=True,
        check_stepped_pour=True,
    ),
    CaseSpec(
        "silicone-mold-stepped-block-outline-support-tight-3",
        "raised-face",
        "Stepped",
        support_depth=3.0,
        nominal_face_area=2300.0,
        cap_probe=(30.0, 20.0, 18.0),
        collar_probes=((23.0, 20.0, 15.0), (37.0, 20.0, 15.0), (30.0, 13.0, 15.0), (30.0, 27.0, 15.0)),
        face_adjacent_uvs=((5.0, 5.0), (5.0, 35.0), (55.0, 5.0), (55.0, 35.0), (10.0, 20.0), (50.0, 20.0)),
        allow_unchecked=True,
        check_stepped_pour=True,
    ),
    CaseSpec(
        "silicone-mold-stepped-block-outline-support-plate-1p5",
        "raised-face",
        "Stepped",
        support_depth=1.5,
        nominal_face_area=2300.0,
        cap_probe=(30.0, 20.0, 18.0),
        collar_probes=((23.0, 20.0, 15.0), (37.0, 20.0, 15.0), (30.0, 13.0, 15.0), (30.0, 27.0, 15.0)),
        check_stepped_pour=True,
    ),
    CaseSpec(
        "silicone-mold-stepped-block-outline-support-plate-3",
        "raised-face",
        "Stepped",
        support_depth=3.0,
        nominal_face_area=2300.0,
        cap_probe=(30.0, 20.0, 18.0),
        collar_probes=((23.0, 20.0, 15.0), (37.0, 20.0, 15.0), (30.0, 13.0, 15.0), (30.0, 27.0, 15.0)),
        check_stepped_pour=True,
    ),
    CaseSpec(
        "silicone-mold-split-block-outline-support-tight-3",
        "raised-face",
        "Split",
        support_depth=3.0,
        nominal_face_area=2040.0,
        insert_min_ratio=0.35,
        cap_probe=(30.0, 20.0, 18.0),
        collar_probes=((23.0, 20.0, 15.0), (37.0, 20.0, 15.0)),
        check_stepped_pour=True,
    ),
    # The same on a layer lofted smooth, round a 1 mm boss: the silicone beside it stays 1 mm higher.
    CaseSpec(
        "silicone-mold-low-boss-loft-support",
        "raised-face",
        "Low boss",
        support_depth=1.5,
        nominal_face_area=2160.0,
        cap_probe=(30.0, 20.0, 14.5),
        collar_probes=((17.0, 20.0, 14.5), (43.0, 20.0, 14.5), (30.0, 11.0, 14.5), (30.0, 29.0, 14.5)),
        face_adjacent_uvs=((5.0, 5.0), (5.0, 35.0), (55.0, 5.0), (55.0, 35.0), (15.0, 20.0), (45.0, 20.0), (30.0, 9.0), (30.0, 31.0)),
        # The insert is 0.5 mm thick in the band round the boss.
        stepped_contacts=(
            (16.5, 20.0, 15.0), (18.0, 16.0, 15.0), (19.5, 24.0, 15.0), (40.5, 16.0, 15.0), (42.0, 24.0, 15.0), (43.5, 20.0, 15.0),
            (24.0, 10.5, 15.0), (30.0, 12.0, 15.0), (36.0, 13.5, 15.0), (24.0, 26.5, 15.0), (30.0, 28.0, 15.0), (36.0, 29.5, 15.0),
        ),
        allow_unchecked=True,
    ),
    CaseSpec("silicone-mold-cup-exposed-floor-pour-minus-z", "capped-pour", "Cup", expected_vents=2, expect_split_silicone=True, hollow=(0.0, 0.0, 17.0)),
    CaseSpec("silicone-mold-cup-exposed-floor-pour-minus-z-picked-pour", "capped-pour", "Cup", expected_vents=2, expect_split_silicone=True, hollow=(0.0, 0.0, 17.0)),
    CaseSpec("silicone-mold-cup-exposed-floor-pour-minus-z-picked-inside", "capped-pour", "Cup", expected_vents=2, expect_split_silicone=True),
    CaseSpec("silicone-mold-block-blind-pocket-exposed-top-floor", "capped-pour", "Pocket block", expected_vents=2, expect_split_silicone=True, hollow=(20.0, 20.0, 6.0)),
    CaseSpec("silicone-mold-thin-tray-exposed-top-floor-prism", "capped-pour", "Thin tray", expected_vents=2, expect_split_silicone=True, hollow=(1.5, 1.5, 98.5, 98.5)),
    CaseSpec("silicone-mold-thin-tray-exposed-top-floor-pour-20", "capped-pour", "Thin tray", expected_vents=2, expect_split_silicone=True, hollow_vents=(1.5, 1.5, 98.5, 98.5)),
    CaseSpec("silicone-mold-thin-tray-exposed-top-floor-picked-astride", "capped-pour", "Thin tray", expected_vents=2, expect_split_silicone=True, hollow=(1.5, 1.5, 98.5, 98.5)),
    CaseSpec("silicone-mold-thin-tray-with-post-exposed-top-floor", "capped-pour", "Post tray", expected_vents=2, expect_split_silicone=True, hollow=(1.5, 1.5, 98.5, 98.5)),
    CaseSpec("silicone-mold-wide-cup-exposed-top-floor-pour-16", "capped-pour", "Wide cup", expected_vents=2, expect_split_silicone=True, hollow_vents=(0.0, 0.0, 87.0)),
    # Split silicone: a hollow cup's separate pieces
    CaseSpec("silicone-mold-cup-exposed-floor", "split-silicone", "Cup", expect_split_silicone=True),
    CaseSpec("silicone-mold-cup-exposed-floor-outline", "split-silicone", "Cup", expect_split_silicone=True),
    CaseSpec("silicone-mold-cup-exposed-floor-loft", "split-silicone", "Cup", expect_split_silicone=True),
    CaseSpec("silicone-mold-cup-exposed-floor-prism", "split-silicone", "Cup", expect_split_silicone=True),
    CaseSpec("silicone-mold-cup-exposed-floor-open-top", "split-silicone", "Cup", expect_split_silicone=True),
    CaseSpec("silicone-mold-cup-exposed-bottom-pour-minus-z", "split-silicone", "Cup", expect_split_silicone=True),
    # Support keys: which keys the changed silicone over a face leaves
    CaseSpec(
        "silicone-mold-support-offset-keys-build",
        "support-keys",
        "Block",
        expect_keys_count=3,
        require_key_index=0,
        expect_host_calls=48,
    ),
    CaseSpec(
        "silicone-mold-support-offset-keys-left-out",
        "support-keys",
        "Block",
        expect_keys_count=3,
        missing_key_index=0,
        expect_key_note=THICKER_SILICONE_KEY_NOTE,
    ),
    CaseSpec(
        "silicone-mold-support-offset-keys-insert",
        "support-keys",
        "Block",
        expect_keys_count=3,
        missing_key_index=0,
        expect_key_note="a key left out where a backing insert is",
        expected_peg_silicone_layer=8.0,
        expected_peg_count=2,
    ),
    CaseSpec(
        "silicone-mold-support-offset-keys-pour-side",
        "support-keys",
        "Block",
        expect_keys_count=3,
        missing_key_index=0,
    ),
    CaseSpec("silicone-mold-support-offset-keys-boss-side", "support-keys", "Stepped"),
    CaseSpec("silicone-mold-support-offset-keys-one-piece", "support-keys", "Block"),
    CaseSpec("silicone-mold-support-offset-side-face-wall-refused", "support-keys", "Block", is_refusal=True),
    # Sanity pins
    CaseSpec(
        "silicone-mold-block-outline-support-step-block",
        "sanity",
        "Block",
        is_sanity=True,
        expected_peg_silicone_layer=4.0,
        expected_peg_count=8,
    ),
    CaseSpec(
        "silicone-mold-block-outline-support-step-plate",
        "sanity",
        "Block",
        is_sanity=True,
        expected_peg_silicone_layer=4.0,
        expected_peg_count=8,
    ),
    CaseSpec(
        "silicone-mold-pawn-support-thicker",
        "sanity",
        "Pawn",
        is_sanity=True,
        expected_peg_silicone_layer=8.0,
        expected_peg_count=4,
    ),
    CaseSpec("silicone-mold-twenty-domes-outline-support-thicker", "sanity", "Domes", is_sanity=True),
    CaseSpec("silicone-mold-support-offset-thin-wall-refused", "sanity", "Block", is_refusal=True, is_sanity=True),
    CaseSpec("silicone-mold-host-calls-support-refused", "sanity", "Stepped", is_refusal=True, is_sanity=True),
)


@dataclass
class CaseResult:
    name: str
    group: str
    failures: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)
    skips: list[str] = field(default_factory=list)
    # Set when nothing of the case could be checked.
    not_run: bool = False

    @property
    def status(self) -> str:
        if self.failures:
            return "FAIL"
        return "SKIP" if self.not_run else "PASS"


@dataclass(frozen=True)
class Outcome:
    """What this run's `plugin test` says of one case: "passed", "failed" or "not run"."""

    verdict: str
    message: str = ""


NOT_RUN = Outcome("not run", "plugin test was not run (--designs-dir)")


@dataclass(frozen=True)
class Reply:
    """A case's expected reply.result and whether this run's `plugin test` verified it."""

    expected: dict[str, Any]
    outcome: Outcome

    def verified(self, key: str, check: str, res: CaseResult) -> tuple[bool, Any]:
        """(True, value) when `plugin test` verified `key` for this case. Otherwise `check` cannot
        run and is listed as skipped, unless the case failed, which fails its reply checks too."""
        if self.outcome.verdict == "passed":
            if key in self.expected:
                return (True, self.expected[key])
            res.skips.append(f"{check}: the fixture does not expect `{key}`, so plugin test did not verify it")
        elif self.outcome.verdict == "not run":
            res.skips.append(f"{check}: {self.outcome.message}")
        return (False, None)


# --- Pure geometry & frame helpers ---


def parse_direction(label: str) -> tuple[int, float]:
    table = {
        "-X": (0, -1.0),
        "+X": (0, 1.0),
        "-Y": (1, -1.0),
        "+Y": (1, 1.0),
        "-Z": (2, -1.0),
        "+Z": (2, 1.0),
    }
    if label not in table:
        raise ValueError(f"unsupported direction label: {label!r}")
    return table[label]


def to_local(p: tuple[float, float, float], axis: int, sign: float) -> tuple[float, float, float]:
    u_axis = (axis + 1) % 3
    v_axis = (axis + 2) % 3
    return (p[u_axis], p[v_axis], sign * p[axis])


def to_world(u: float, v: float, w: float, axis: int, sign: float) -> tuple[float, float, float]:
    out = [0.0, 0.0, 0.0]
    out[(axis + 1) % 3] = u
    out[(axis + 2) % 3] = v
    out[axis] = sign * w
    return (out[0], out[1], out[2])


def bbox_w_range(
    bbox_min: tuple[float, float, float],
    bbox_max: tuple[float, float, float],
    axis: int,
    sign: float,
) -> tuple[float, float]:
    ws = [sign * bbox_min[axis], sign * bbox_max[axis]]
    return (min(ws), max(ws))


def disc_offsets(radius: float) -> list[tuple[float, float]]:
    """Matches src/ring.rs::disc_samples: 1 centre + 8 inner (0.5 r) + 16 outer (0.9 r)."""
    out = [(0.0, 0.0)]
    for dx, dy in DIRECTIONS_8:
        out.append((dx * radius * DISC_INNER_RATIO, dy * radius * DISC_INNER_RATIO))
    for dx, dy in DIRECTIONS_16:
        out.append((dx * radius * DISC_OUTER_RATIO, dy * radius * DISC_OUTER_RATIO))
    return out


def build_pour_axis_points(
    u: float,
    v: float,
    exposed_w: float,
    block_top_w: float,
    axis: int,
    sign: float,
) -> list[tuple[float, float, float]]:
    """Four axis points: outer floor opening, mid-floor, just above exposed face, probe plane."""
    ws = (
        block_top_w - 0.25,
        0.5 * (exposed_w + block_top_w),
        exposed_w + 0.25,
        exposed_w - 0.25,
    )
    return [to_world(u, v, w, axis, sign) for w in ws]


def build_disc_probe_points(
    u: float,
    v: float,
    radius: float,
    w_probe: float,
    axis: int,
    sign: float,
) -> list[tuple[float, float, float]]:
    return [to_world(u + du, v + dv, w_probe, axis, sign) for du, dv in disc_offsets(radius)]


def open_enough(inside_count: int, total: int, min_percent: int = MIN_OPEN_PERCENT) -> bool:
    return total > 0 and inside_count * 100 >= min_percent * total


def chunked(items: list[Any], size: int = MAX_PROBES) -> list[list[Any]]:
    if size <= 0:
        raise ValueError("chunk size must be positive")
    return [items[i : i + size] for i in range(0, len(items), size)]


def sample_bbox_points(
    bbox_min: tuple[float, float, float],
    bbox_max: tuple[float, float, float],
    count: int = 480,
    seed: int = 20261222,
    inset: float = 0.05,
) -> list[tuple[float, float, float]]:
    lo = [bbox_min[i] + inset for i in range(3)]
    hi = [bbox_max[i] - inset for i in range(3)]
    for i in range(3):
        if hi[i] <= lo[i]:
            raise ValueError(f"bbox too thin for inset {inset} on axis {i}: {bbox_min}..{bbox_max}")
    rng = random.Random(seed)
    return [(rng.uniform(lo[0], hi[0]), rng.uniform(lo[1], hi[1]), rng.uniform(lo[2], hi[2])) for _ in range(count)]


def key_candidates_world(
    inner_min: tuple[float, float, float],
    inner_max: tuple[float, float, float],
    shell: float,
    parting: float,
) -> list[tuple[float, float, float]]:
    """Matches plan::key_candidates in the default +Z pull frame."""
    uc = 0.5 * (inner_min[0] + inner_max[0])
    vc = 0.5 * (inner_min[1] + inner_max[1])
    half = 0.5 * shell
    return [
        (inner_min[0] - half, vc, parting),
        (uc, inner_min[1] - half, parting),
        (uc, inner_max[1] + half, parting),
        (inner_max[0] + half, vc, parting),
    ]


def evaluate_key_probes(
    candidates: list[tuple[float, float, float]],
    bot_classes: list[str],
    top_classes: list[str],
    sil_classes: list[str],
    part_classes: list[str],
) -> list[dict[str, Any]]:
    out: list[dict[str, Any]] = []
    for i, c in enumerate(candidates):
        b = bot_classes[i] if i < len(bot_classes) else "unknown"
        t = top_classes[i] if i < len(top_classes) else "unknown"
        s = sil_classes[i] if i < len(sil_classes) else "unknown"
        p = part_classes[i] if i < len(part_classes) else "unknown"
        present = b == "inside" and t == "outside" and s == "outside" and p == "outside"
        out.append({"index": i, "point": c, "bottom": b, "top": t, "silicone": s, "part": p, "present": present})
    return out


# --- Pure parsing helpers ---


def parse_silicone_ml_from_summary(summary: str) -> float | None:
    m = re.search(r"\((\d+(?:\.\d+)?)\s*ml,\s*about\b", summary)
    return float(m.group(1)) if m else None


def has_speck_note(notes: list[str]) -> bool:
    return any("speck" in n.lower() for n in notes)


def has_small_opening_note(notes: list[str], share: int) -> bool:
    return any(n.startswith(f"only {share}% of the ") and "pour hole at the picked point" in n for n in notes)


def has_key_left_out_note(notes: list[str]) -> bool:
    return any("key left out" in n.lower() for n in notes)


def has_split_silicone_note(notes: list[str]) -> bool:
    return any("silicone was cut into" in n.lower() and "separate pieces" in n.lower() for n in notes)


def parse_split_note_values(notes: list[str]) -> tuple[int | None, float | None]:
    for n in notes:
        low = n.lower()
        if "silicone was cut into" in low and "separate pieces" in low:
            m_n = re.search(r"into\s+(\d+)\s+separate\s+pieces", low)
            m_ml = re.search(r"\((\d+(?:\.\d+)?)\s*ml\s+split\s+off\)", low)
            pieces = int(m_n.group(1)) if m_n else None
            ml = float(m_ml.group(1)) if m_ml else None
            return (pieces, ml)
    return (None, None)


def parse_cli_results(raw_stdout: str) -> list[dict[str, Any]]:
    """Parses JSON output from `solidcraft-cli run ... --results`."""
    text = raw_stdout.strip()
    if not text:
        raise CheckError("solidcraft-cli produced empty stdout")
    try:
        data = json.loads(text)
    except json.JSONDecodeError as exc:
        raise CheckError(f"solidcraft-cli stdout is not valid JSON: {exc}: {text[:240]!r}") from exc

    if isinstance(data, dict) and isinstance(data.get("results"), list):
        items = data["results"]
    elif isinstance(data, list):
        items = data
    else:
        raise CheckError(f"unexpected CLI results envelope keys: {type(data).__name__} {str(data)[:240]}")

    replies: list[dict[str, Any]] = []
    for idx, item in enumerate(items):
        if not isinstance(item, dict):
            raise CheckError(f"CLI result[{idx}] is not an object: {item!r}")
        if item.get("ok") is False or item.get("error"):
            raise CheckError(f"CLI command[{idx}] failed: {item.get('error') or item}")
        for key in ("result", "reply", "output"):
            if key in item and isinstance(item[key], dict):
                replies.append(item[key])
                break
        else:
            replies.append(item)
    return replies


def finite(value: Any, what: str) -> float:
    """The number, or an error: a comparison with NaN is always false, so a check could pass on it."""
    number = float(value)
    if not math.isfinite(number):
        raise CheckError(f"inspect.measure gave {number} for {what}, not a finite number")
    return number


def parse_measure_bodies(reply: dict[str, Any]) -> dict[str, dict[str, Any]]:
    raw = reply.get("bodies")
    if not isinstance(raw, list):
        raise CheckError(f"inspect.measure reply missing bodies list: {str(reply)[:200]}")
    out: dict[str, dict[str, Any]] = {}
    for entry in raw:
        if not isinstance(entry, dict) or not isinstance(entry.get("name"), str):
            continue
        bbox = entry.get("bbox") if isinstance(entry.get("bbox"), dict) else {}
        bmin = bbox.get("min")
        bmax = bbox.get("max")
        kernel = entry.get("kernel") if isinstance(entry.get("kernel"), dict) else {}
        out[entry["name"]] = {
            "name": entry["name"],
            "volume_mm3": finite(entry["volume_mm3"], f"the volume of `{entry['name']}`") if isinstance(entry.get("volume_mm3"), (int, float)) else None,
            "closed": entry.get("closed"),
            "bbox_min": tuple(finite(v, f"the box of `{entry['name']}`") for v in bmin) if isinstance(bmin, list) and len(bmin) == 3 else None,
            "bbox_max": tuple(finite(v, f"the box of `{entry['name']}`") for v in bmax) if isinstance(bmax, list) and len(bmax) == 3 else None,
            "shells": int(kernel["shells"]) if isinstance(kernel.get("shells"), int) else None,
        }
    return out


def parse_classify_results(reply: dict[str, Any], expected_len: int) -> list[str]:
    """One class per point asked, or an error: an unanswered point must not count as "outside"."""
    results = reply.get("results")
    if not isinstance(results, list) or len(results) != expected_len:
        got = len(results) if isinstance(results, list) else "no"
        raise CheckError(f"inspect.classify_points gave {got} results for {expected_len} points")
    out: list[str] = []
    for i, item in enumerate(results):
        cls = item.get("class") if isinstance(item, dict) else None
        if cls not in ("inside", "outside", "on"):
            raise CheckError(f"inspect.classify_points gave an unknown reply for point {i}: {one_line(repr(item))}")
        out.append(cls)
    return out


def extract_unchecked_pair(entry: Any) -> frozenset[str] | None:
    if isinstance(entry, (list, tuple)) and len(entry) == 2 and all(isinstance(x, str) for x in entry):
        return frozenset((entry[0], entry[1]))
    if not isinstance(entry, dict):
        return None
    for a_key, b_key in (("a", "b"), ("body_a", "body_b"), ("first", "second")):
        a, b = entry.get(a_key), entry.get(b_key)
        if isinstance(a, str) and isinstance(b, str):
            return frozenset((a, b))
    for seq_key in ("bodies", "pair"):
        seq = entry.get(seq_key)
        if isinstance(seq, list) and len(seq) == 2 and all(isinstance(x, str) for x in seq):
            return frozenset((seq[0], seq[1]))
    return None


def analytic_peg_volume_mm3(silicone_layer: float, peg_count: int, fraction: float = 2.0 / 3.0) -> float:
    """Analytic volume of `peg_count` default ribbed retention pegs inside silicone (`add_peg_at`)."""
    length = fraction * silicone_layer
    d = min(max(2.0 * length / 3.0, 1.2), 6.0)
    rib_h = 0.15 * d
    rib_t = max(0.3 * d, 0.4)
    shaft = math.pi * (0.5 * d) ** 2 * length
    rib_extra = 2.0 * math.pi * ((0.5 * d + rib_h) ** 2 - (0.5 * d) ** 2) * rib_t
    return peg_count * (shaft + rib_extra)


def extract_interference_volume(entry: Any) -> float | None:
    if not isinstance(entry, dict):
        return None
    for key in ("volume_mm3", "overlap_volume_mm3", "overlap_mm3", "volume"):
        val = entry.get(key)
        if isinstance(val, (int, float)) and not isinstance(val, bool) and math.isfinite(val):
            return float(val)
    return None


def check_interference(
    reply: dict[str, Any],
    allowed_unchecked: set[frozenset[str]],
    expected_peg_overlap: tuple[frozenset[str], float] | None = None,
) -> tuple[list[str], list[frozenset[str]]]:
    failures: list[str] = []
    matched_allowed: list[frozenset[str]] = []
    count = reply.get("count")
    if not isinstance(count, int) or isinstance(count, bool):
        failures.append(f"inspect.interference missing integer count: {reply!r}")
    elif expected_peg_overlap is None:
        if count != 0:
            failures.append(f"inspect.interference count={count} (expected 0): {reply.get('interferences')!r}")
    else:
        exp_pair, exp_vol = expected_peg_overlap
        tol = max(0.25, 0.02 * exp_vol)
        items = reply.get("interferences")
        if count != 1 or not isinstance(items, list) or len(items) != 1:
            failures.append(
                f"inspect.interference count={count} (expected 1 intentional peg overlap for "
                f"{' <-> '.join(sorted(exp_pair))}): {items!r}"
            )
        else:
            entry = items[0]
            pair = extract_unchecked_pair(entry)
            vol = extract_interference_volume(entry)
            if pair != exp_pair:
                failures.append(
                    f"inspect.interference unexpected pair {pair!r} "
                    f"(expected {' <-> '.join(sorted(exp_pair))}): {entry!r}"
                )
            elif vol is None:
                failures.append(f"inspect.interference missing numeric overlap volume for peg check: {entry!r}")
            elif abs(vol - exp_vol) > tol:
                failures.append(
                    f"inspect.interference {' <-> '.join(sorted(exp_pair))} volume={vol:.3f} mm3 "
                    f"(expected {exp_vol:.3f} +/- {tol:.3f} mm3 for retention pegs)"
                )

    for flag in ("budget_exceeded", "truncated"):
        val = reply.get(flag)
        if val is not False:
            failures.append(f"inspect.interference {flag}={val!r} (expected False)")

    unchecked = reply.get("unchecked")
    if not isinstance(unchecked, list):
        failures.append(f"inspect.interference missing unchecked list: {reply!r}")
        return (failures, matched_allowed)

    for entry in unchecked:
        pair = extract_unchecked_pair(entry)
        if pair is None:
            failures.append(f"inspect.interference unrecognized unchecked entry: {entry!r}")
        elif pair in allowed_unchecked:
            matched_allowed.append(pair)
        else:
            names = " <-> ".join(sorted(pair))
            failures.append(f"inspect.interference unexpected unchecked pair: {names} ({entry!r})")
    return (failures, matched_allowed)


# --- Pure mesh component & slicing helpers ---


def signed_triangle_volume(
    v0: list[float] | tuple[float, float, float],
    v1: list[float] | tuple[float, float, float],
    v2: list[float] | tuple[float, float, float],
) -> float:
    cx = v1[1] * v2[2] - v1[2] * v2[1]
    cy = v1[2] * v2[0] - v1[0] * v2[2]
    cz = v1[0] * v2[1] - v1[1] * v2[0]
    return (v0[0] * cx + v0[1] * cy + v0[2] * cz) / 6.0


def mesh_components(
    positions: list[list[float]],
    triangles: list[list[int]],
    weld_tol: float = 1e-4,
) -> list[dict[str, Any]]:
    """Groups triangles into vertex-welded connected components with signed volume."""
    if not positions or not triangles:
        return []
    key_to_id: dict[tuple[int, int, int], int] = {}
    vid_map: list[int] = []
    for p in positions:
        key = (round(p[0] / weld_tol), round(p[1] / weld_tol), round(p[2] / weld_tol))
        cid = key_to_id.get(key)
        if cid is None:
            cid = len(key_to_id)
            key_to_id[key] = cid
        vid_map.append(cid)

    parent = list(range(len(key_to_id)))

    def find(x: int) -> int:
        while parent[x] != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    def union(a: int, b: int) -> None:
        ra, rb = find(a), find(b)
        if ra != rb:
            parent[rb] = ra

    for a, b, c in triangles:
        wa, wb, wc = vid_map[a], vid_map[b], vid_map[c]
        union(wa, wb)
        union(wb, wc)

    vols: dict[int, float] = collections.defaultdict(float)
    counts: dict[int, int] = collections.defaultdict(int)
    for a, b, c in triangles:
        root = find(vid_map[a])
        vols[root] += signed_triangle_volume(positions[a], positions[b], positions[c])
        counts[root] += 1

    total = sum(vols.values())
    flip = -1.0 if total < 0.0 else 1.0
    comps = [{"triangles": counts[r], "volume_mm3": flip * vols[r]} for r in vols]
    comps.sort(key=lambda d: abs(d["volume_mm3"]), reverse=True)
    return comps


def check_silicone_lumps(
    components: list[dict[str, Any]],
    expected_split: bool,
    min_lump_mm3: float = 0.5,
) -> list[str]:
    if not components:
        return ["silicone mesh has no connected components"]
    positive = [c for c in components if c["volume_mm3"] > min_lump_mm3]
    if expected_split:
        if len(positive) < 2:
            return [f"expected >= 2 positive silicone lumps for split part, found {len(positive)}: {components}"]
        return []
    if len(positive) != 1:
        vols = ", ".join(f"{c['volume_mm3']:.3f} mm3" for c in positive)
        return [f"expected 1 positive silicone lump (no detached lumps), found {len(positive)}: [{vols}]"]
    return []


def slice_mesh_at_w(
    positions: list[list[float]],
    triangles: list[list[int]],
    w_plane: float,
    axis: int,
    sign: float,
) -> list[tuple[tuple[float, float], tuple[float, float]]]:
    segs: list[tuple[tuple[float, float], tuple[float, float]]] = []
    local = [to_local((p[0], p[1], p[2]), axis, sign) for p in positions]
    for a, b, c in triangles:
        pts = (local[a], local[b], local[c])
        ds = [p[2] - w_plane for p in pts]
        ds = [1e-9 if abs(d) < 1e-12 else d for d in ds]
        hits: list[tuple[float, float]] = []
        for i, j in ((0, 1), (1, 2), (2, 0)):
            if (ds[i] < 0.0) != (ds[j] < 0.0):
                t = -ds[i] / (ds[j] - ds[i])
                u = pts[i][0] + t * (pts[j][0] - pts[i][0])
                v = pts[i][1] + t * (pts[j][1] - pts[i][1])
                hits.append((u, v))
        if len(hits) == 2:
            p0, p1 = hits
            if math.hypot(p1[0] - p0[0], p1[1] - p0[1]) > 1e-9:
                segs.append((p0, p1))
    return segs


def chain_segments_into_loops(
    segments: list[tuple[tuple[float, float], tuple[float, float]]],
    tol: float = 0.05,
) -> tuple[list[list[tuple[float, float]]], list[str]]:
    """Clusters segment endpoints within `tol` and traces closed degree-2 loops."""
    if not segments:
        return ([], [])
    buckets: dict[tuple[int, int], list[int]] = collections.defaultdict(list)
    reps: list[tuple[float, float]] = []
    tol2 = tol * tol

    def cluster(pt: tuple[float, float]) -> int:
        bx = math.floor(pt[0] / tol)
        by = math.floor(pt[1] / tol)
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                for cid in buckets.get((bx + dx, by + dy), ()):
                    rx, ry = reps[cid]
                    if (pt[0] - rx) ** 2 + (pt[1] - ry) ** 2 <= tol2:
                        return cid
        cid = len(reps)
        reps.append(pt)
        buckets[(bx, by)].append(cid)
        return cid

    adj: dict[int, list[int]] = collections.defaultdict(list)
    edges: list[tuple[int, int]] = []
    for p0, p1 in segments:
        a, b = cluster(p0), cluster(p1)
        if a == b:
            continue
        eid = len(edges)
        edges.append((a, b))
        adj[a].append(eid)
        adj[b].append(eid)

    diagnostics: list[str] = []
    bad_deg = [vid for vid, eids in adj.items() if len(eids) != 2]
    if bad_deg:
        diagnostics.append(f"slice graph has {len(bad_deg)} vertices with degree != 2")

    used = [False] * len(edges)
    loops: list[list[tuple[float, float]]] = []
    for start_eid, (sa, sb) in enumerate(edges):
        if used[start_eid]:
            continue
        used[start_eid] = True
        path = [reps[sa]]
        prev, cur = sa, sb
        closed = False
        while True:
            path.append(reps[cur])
            if cur == sa:
                closed = True
                break
            nxt_eid = next((eid for eid in adj[cur] if not used[eid]), None)
            if nxt_eid is None:
                break
            used[nxt_eid] = True
            ea, eb = edges[nxt_eid]
            nxt = eb if ea == cur else ea
            prev, cur = cur, nxt
        if closed and len(path) >= 4:
            loops.append(path[:-1])
        else:
            diagnostics.append(f"open slice chain starting near {reps[sa]} ({len(path)} pts)")
    return (loops, diagnostics)


def polygon_signed_area(loop: list[tuple[float, float]]) -> float:
    n = len(loop)
    if n < 3:
        return 0.0
    s = 0.0
    for i in range(n):
        x0, y0 = loop[i]
        x1, y1 = loop[(i + 1) % n]
        s += x0 * y1 - x1 * y0
    return 0.5 * s


def polygon_centroid(loop: list[tuple[float, float]]) -> tuple[float, float]:
    area = polygon_signed_area(loop)
    if abs(area) < 1e-9:
        return (sum(p[0] for p in loop) / len(loop), sum(p[1] for p in loop) / len(loop))
    cx = 0.0
    cy = 0.0
    n = len(loop)
    for i in range(n):
        x0, y0 = loop[i]
        x1, y1 = loop[(i + 1) % n]
        cross = x0 * y1 - x1 * y0
        cx += (x0 + x1) * cross
        cy += (y0 + y1) * cross
    return (cx / (6.0 * area), cy / (6.0 * area))


def find_floor_holes(
    positions: list[list[float]],
    triangles: list[list[int]],
    w_plane: float,
    axis: int,
    sign: float,
    spout_uv: tuple[float, float],
    min_hole_area: float = 1.0,
) -> tuple[dict[str, Any] | None, list[dict[str, Any]]]:
    # A slice through mesh slivers can leave a loop open, and the hole would be missed: slice a hair
    # further out until every loop closes, or take the first slice when none does.
    loops: list[list[tuple[float, float]]] = []
    for k, further in enumerate((0.0, 0.05, 0.1, 0.15)):
        traced, broken = chain_segments_into_loops(slice_mesh_at_w(positions, triangles, w_plane + further, axis, sign))
        if k == 0 or not broken:
            loops = traced
        if not broken:
            break
    if not loops:
        return (None, [])
    info = []
    for lp in loops:
        area = abs(polygon_signed_area(lp))
        if area < min_hole_area:
            continue
        info.append({"area": area, "centroid": polygon_centroid(lp), "loop": lp})
    if not info:
        return (None, [])
    info.sort(key=lambda d: d["area"], reverse=True)
    holes = info[1:]
    if not holes:
        return (None, [])
    holes.sort(key=lambda h: math.hypot(h["centroid"][0] - spout_uv[0], h["centroid"][1] - spout_uv[1]))
    return (holes[0], holes[1:])


def check_insert_thickness(
    bbox_min: tuple[float, float, float],
    bbox_max: tuple[float, float, float],
    axis: int,
    expected_depth: float,
    tol: float = 0.05,
) -> list[str]:
    actual = bbox_max[axis] - bbox_min[axis]
    if abs(actual - expected_depth) > tol:
        return [f"insert thickness on axis {axis} is {actual:.4f} mm (expected {expected_depth:.4f} +/- {tol})"]
    return []


def check_insert_volume(
    volume_mm3: float,
    nominal_area_mm2: float,
    expected_depth: float,
    min_ratio: float = 0.5,
    max_ratio: float = 1.05,
) -> list[str]:
    nominal = nominal_area_mm2 * expected_depth
    lo = nominal * min_ratio
    hi = nominal * max_ratio
    if volume_mm3 < lo or volume_mm3 > hi:
        return [f"insert volume {volume_mm3:.3f} mm3 outside [{lo:.1f}, {hi:.1f}] (nominal {nominal:.1f} mm3)"]
    return []


# --- CLI runner helpers ---


def one_line(text: str, limit: int = 400) -> str:
    return " ".join(text.split())[:limit]


def run_cli(cmd: list[str]) -> subprocess.CompletedProcess[str]:
    try:
        return subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", check=False)
    except OSError as exc:
        raise CheckError(f"cannot run the CLI `{cmd[0]}`: {exc.strerror or exc}") from exc


def run_cli_commands(cli: str, commands: list[dict[str, Any]], design: Path | None, work_dir: Path, tag: str) -> list[dict[str, Any]]:
    script_path = work_dir / f"probe_{tag}.json"
    script_path.write_text(json.dumps({"commands": commands}), encoding="utf-8")
    cmd = [cli, "run", str(script_path)]
    if design is not None:
        cmd.extend(["--in", str(design)])
    cmd.append("--results")
    proc = run_cli(cmd)
    if proc.returncode != 0:
        raise CheckError(
            f"solidcraft-cli run failed (exit {proc.returncode}) for {tag}: "
            f"{one_line(proc.stderr or proc.stdout)}"
        )
    return parse_cli_results(proc.stdout)


def classify_batched(
    cli: str,
    design: Path,
    body_points: list[tuple[str, list[tuple[float, float, float]]]],
    work_dir: Path,
    tag: str,
) -> list[list[str]]:
    """Classifies multiple (body, points) requests in chunked <=250-point CLI runs."""
    commands: list[dict[str, Any]] = []
    spans: list[tuple[int, int]] = []
    for body, pts in body_points:
        start = len(commands)
        for batch in chunked(pts, MAX_PROBES):
            commands.append({"command": "inspect.classify_points", "params": {"body": body, "points": [list(p) for p in batch]}})
        spans.append((start, len(commands)))
    if not commands:
        return [[] for _ in body_points]
    replies = run_cli_commands(cli, commands, design, work_dir, tag)
    if len(replies) != len(commands):
        raise CheckError(f"{tag}: expected {len(commands)} CLI replies, got {len(replies)}")
    out: list[list[str]] = []
    for (_, pts), (start, end) in zip(body_points, spans):
        merged: list[str] = []
        offset = 0
        for r in replies[start:end]:
            # Compute expected length from matching command batch size.
            batch_len = len(commands[start + offset]["params"]["points"])
            merged.extend(parse_classify_results(r, batch_len))
            offset += 1
        out.append(merged[: len(pts)])
    return out


def entry_coverage_cases(manifest: dict[str, Any], tests_dir: Path, selected: list[str]) -> list[str]:
    """One fixture (the first by name) for each `runtime.entries` entry of the manifest that no
    selected case runs, so the staged package satisfies `--require-cases`."""
    entries = [e["name"] for e in manifest.get("runtime", {}).get("entries", [])]
    if not entries:
        raise CheckError("plugin.json lists no runtime.entries")
    by_entry: dict[str, list[str]] = {}
    for path in sorted(tests_dir.glob("*.json")):
        by_entry.setdefault(json.loads(path.read_text(encoding="utf-8")).get("entry"), []).append(path.stem)
    chosen = set(selected)
    cover: list[str] = []
    for entry in entries:
        cases = by_entry.get(entry, [])
        if not cases:
            raise CheckError(f"no fixture in {tests_dir} for entry {entry}")
        if chosen.isdisjoint(cases):
            cover.append(cases[0])
    return cover


def fixture_design(fixture: dict[str, Any], case_name: str) -> str | None:
    """The fixture's design, which has to be a file of the tests folder itself: a path would read,
    and stage, a file somewhere else."""
    name = fixture.get("design")
    if not isinstance(name, str):
        return None
    if name in ("", ".", "..") or PureWindowsPath(name).name != name:
        raise CheckError(f"{case_name}: the design {name!r} is not a bare file name")
    return name


def stage_package(pkg: Path, tests_dir: Path, specs: list[CaseSpec], work_dir: Path) -> Path:
    staged = work_dir / "pkg"
    staged_tests = staged / "tests"
    staged_tests.mkdir(parents=True, exist_ok=True)
    for fname in ("plugin.json", "plugin.wasm"):
        src = pkg / fname
        if not src.is_file():
            raise CheckError(f"package missing {src}")
        shutil.copy2(src, staged / fname)
    assets = pkg / "assets"
    if assets.is_dir():
        shutil.copytree(assets, staged / "assets", dirs_exist_ok=True)

    designs: set[str] = set()
    selected = list(dict.fromkeys(spec.name for spec in specs))
    manifest = json.loads((staged / "plugin.json").read_text(encoding="utf-8"))
    case_names = [*selected, *entry_coverage_cases(manifest, tests_dir, selected)]
    for case_name in case_names:
        src_case = tests_dir / f"{case_name}.json"
        if not src_case.is_file():
            raise CheckError(f"fixture missing: {src_case}")
        shutil.copy2(src_case, staged_tests / src_case.name)
        fixture = json.loads(src_case.read_text(encoding="utf-8"))
        design_name = fixture_design(fixture, case_name)
        if design_name is not None:
            designs.add(design_name)
    for design_name in sorted(designs):
        src_design = tests_dir / design_name
        if not src_design.is_file():
            raise CheckError(f"design missing: {src_design}")
        shutil.copy2(src_design, staged_tests / design_name)
    return staged


def run_plugin_tests(cli: str, staged_pkg: Path, out_dir: Path) -> tuple[bool, dict[str, Outcome]]:
    """Runs `plugin test`; returns whether it exited clean and each case's outcome by name."""
    out_dir.mkdir(parents=True, exist_ok=True)
    proc = run_cli([cli, "plugin", "test", str(staged_pkg), "--require-cases", "--json", "--out", str(out_dir)])
    try:
        cases = json.loads(proc.stdout)["cases"]
        outcomes = {
            c["name"]: Outcome({"passed": "passed", "skipped": "not run"}.get(c["status"], "failed"), c.get("message", ""))
            for c in cases
        }
    except (ValueError, KeyError, TypeError) as exc:
        raise CheckError(
            f"solidcraft-cli plugin test gave no report (exit {proc.returncode}): {one_line(proc.stderr or proc.stdout)}"
        ) from exc
    return (proc.returncode == 0, outcomes)


# --- Per-case invariant checks ---


def check_common(
    spec: CaseSpec,
    fixture: dict[str, Any],
    reply: Reply,
    bodies: dict[str, dict[str, Any]],
    source_part_vol: float | None,
    res: CaseResult,
) -> None:
    ran, notes = reply.verified("notes", "speck note", res)
    if ran and has_speck_note(notes):
        res.failures.append(f"unexpected speck note in reply: {notes}")

    expect_model = fixture.get("expect", {}).get("model", {})
    expect_count = expect_model.get("body_count")
    if not isinstance(expect_count, int):
        res.skips.append("body_count: the fixture does not pin it")
    elif len(bodies) != expect_count:
        res.failures.append(f"body_count={len(bodies)} (expected {expect_count}): {sorted(bodies)}")

    expect_total = expect_model.get("total", {}).get("volume_mm3")
    actual_total = sum(b["volume_mm3"] for b in bodies.values() if b["volume_mm3"] is not None)
    if not isinstance(expect_total, (int, float)):
        res.skips.append("total volume: the fixture does not pin it")
    elif abs(actual_total - float(expect_total)) > 1e-2:
        res.failures.append(f"total volume_mm3={actual_total:.6f} (expected {float(expect_total):.6f})")

    sil = bodies.get("Silicone")
    if sil is None or sil["volume_mm3"] is None:
        res.failures.append("missing Silicone body or volume_mm3 in inspect.measure")
    else:
        silicone = reply.expected.get("silicone")
        key = "silicone" if isinstance(silicone, dict) and "ml" in silicone else "summary"
        ran, value = reply.verified(key, "silicone volume against the reply", res)
        if ran:
            reply_ml = float(value["ml"]) if key == "silicone" else parse_silicone_ml_from_summary(value)
            actual_ml = sil["volume_mm3"] / 1000.0
            if reply_ml is None:
                res.skips.append(f"silicone volume against the reply: the summary gives no ml: {value!r}")
            elif abs(actual_ml - reply_ml) > 0.001:
                res.failures.append(f"Silicone volume {actual_ml:.4f} ml != reply {reply_ml:.3f} ml")

    part = bodies.get(spec.part)
    if part is None or part["volume_mm3"] is None:
        res.failures.append(f"missing part body `{spec.part}` or volume_mm3")
    else:
        if part["closed"] is not True:
            res.failures.append(f"part `{spec.part}` closed={part['closed']!r} (expected True)")
        if source_part_vol is None:
            res.skips.append(f"part `{spec.part}` unchanged: its volume in the source design could not be measured")
        elif abs(part["volume_mm3"] - source_part_vol) > 1e-3:
            res.failures.append(f"part `{spec.part}` volume changed: {part['volume_mm3']:.4f} vs source {source_part_vol:.4f}")
        analytic = ANALYTIC_PART_VOLUMES.get(spec.part)
        if analytic is not None and abs(part["volume_mm3"] - analytic) > 0.05:
            res.failures.append(f"part `{spec.part}` volume {part['volume_mm3']:.4f} != analytic {analytic:.4f}")


def check_capped_pour(
    spec: CaseSpec,
    cli: str,
    design: Path,
    fixture: dict[str, Any],
    reply: Reply,
    bodies: dict[str, dict[str, Any]],
    work_dir: Path,
    res: CaseResult,
) -> None:
    # Where to probe comes from the fixture; what the probes find comes from the design.
    params = fixture.get("params", {})
    pour_label = reply.expected.get("pour_from") or params.get("pour_from") or "+Z"
    axis, sign = parse_direction(pour_label)
    pour_hole = reply.expected.get("pour_hole")
    if not isinstance(pour_hole, dict) or not isinstance(pour_hole.get("at"), list) or len(pour_hole["at"]) != 3:
        res.failures.append(f"the fixture must pin pour_hole.at, or the pour path and vents are not checked: {pour_hole!r}")
        return
    at_world = tuple(float(x) for x in pour_hole["at"])
    diameter = float(pour_hole.get("diameter", params.get("pour_diameter", 10.0)))
    radius = diameter / 2.0
    u, v, block_top_w = to_local(at_world, axis, sign)

    part = bodies.get(spec.part)
    if part is None or part["bbox_min"] is None or part["bbox_max"] is None:
        res.failures.append(f"missing part bbox for `{spec.part}`")
        return
    part_min_w, exposed_w = bbox_w_range(part["bbox_min"], part["bbox_max"], axis, sign)
    w_probe = exposed_w - 0.25
    if not (part_min_w < w_probe < exposed_w):
        res.failures.append(f"probe plane w={w_probe} outside part span ({part_min_w}, {exposed_w})")
        return

    axis_pts = build_pour_axis_points(u, v, exposed_w, block_top_w, axis, sign)
    disc_pts = build_disc_probe_points(u, v, radius, w_probe, axis, sign)
    all_pts = axis_pts + disc_pts
    cls_top, cls_bot, cls_sil, cls_part = classify_batched(
        cli,
        design,
        [("Mold top", all_pts), ("Mold bottom", all_pts), ("Silicone", disc_pts), (spec.part, all_pts)],
        work_dir,
        f"{spec.name}_fill",
    )

    for idx, pt in enumerate(axis_pts):
        if cls_top[idx] != "outside" or cls_bot[idx] != "outside":
            res.failures.append(f"pour axis pt[{idx}] {pt} blocked by mold: top={cls_top[idx]}, bottom={cls_bot[idx]}")
        if cls_part[idx] != "outside":
            res.failures.append(f"pour axis pt[{idx}] {pt} hits part `{spec.part}`: {cls_part[idx]}")

    centre_sil = cls_sil[0]
    centre_part = cls_part[len(axis_pts)]
    if centre_sil != "inside":
        res.failures.append(f"bottom-disc centre {disc_pts[0]} not inside Silicone: {centre_sil}")
    if centre_part != "outside":
        res.failures.append(f"bottom-disc centre {disc_pts[0]} not outside `{spec.part}`: {centre_part}")
    inside_count = sum(1 for c in cls_sil if c == "inside")
    share = inside_count * 100 // len(disc_pts)
    if spec.expect_small_opening:
        if open_enough(inside_count, len(disc_pts)):
            res.failures.append(f"expected a pour hole under {MIN_OPEN_PERCENT}% open, got {share}%")
        ran, notes = reply.verified("notes", "small pour opening note", res)
        if ran and not has_small_opening_note(notes, share):
            res.failures.append(f"expected a note that the pour hole is {share}% open: {notes!r}")
    elif not open_enough(inside_count, len(disc_pts)):
        res.failures.append(f"bottom-disc open share {inside_count}/{len(disc_pts)} below {MIN_OPEN_PERCENT}%")
    if spec.hollow is not None:
        res.failures.extend(check_outside_hollow(spec.hollow, disc_offsets(radius), (u, v), [c == "inside" for c in cls_sil], "pour hole"))
    # An automatic pour hole's funnel, twice its width at the mold's face, leaves every vent open.
    vent_radius = 0.5 * float(params.get("vent_diameter", 3.0))
    if not params.get("pour_at"):
        for vp in params.get("vents_at") or []:
            vu, vv, _ = to_local(tuple(float(x) for x in vp), axis, sign)
            if math.hypot(vu - u, vv - v) < diameter + vent_radius:
                res.failures.append(f"picked vent ({vu:.3f}, {vv:.3f}) is inside the pour hole's funnel at ({u:.3f}, {v:.3f})")
    res.notes.append(f"fill disc={inside_count}/{len(disc_pts)} ({inside_count * 100 // len(disc_pts)}%)")

    # Vents check: reply count + actual bore openings sliced at exposed_w + 0.25 (below funnel).
    ran, vents_count = reply.verified("vents", "vent count in the reply", res)
    if ran and vents_count != spec.expected_vents:
        res.failures.append(f"vents={vents_count!r} (expected {spec.expected_vents})")

    manual_vents = params.get("vents_at")
    if isinstance(manual_vents, list) and manual_vents:
        vent_uvs = [(to_local(tuple(float(x) for x in vp), axis, sign)[0], to_local(tuple(float(x) for x in vp), axis, sign)[1]) for vp in manual_vents]
        source_label = "manual vents_at"
    else:
        mesh_replies = run_cli_commands(
            cli,
            [
                {"command": "model.mesh", "params": {"body": "Mold top", "tolerance": 0.1}},
                {"command": "model.mesh", "params": {"body": "Mold bottom", "tolerance": 0.1}},
            ],
            design,
            work_dir,
            f"{spec.name}_mold_mesh",
        )
        comb_pts: list[list[float]] = []
        comb_tris: list[list[int]] = []
        for mr in mesh_replies:
            mp = mr.get("positions")
            mt = mr.get("triangles")
            if isinstance(mp, list) and isinstance(mt, list):
                off = len(comb_pts)
                comb_pts.extend(mp)
                comb_tris.extend([[t[0] + off, t[1] + off, t[2] + off] for t in mt])
        w_slice = min(0.5 * (exposed_w + block_top_w), exposed_w + 0.25)
        spout_hole, vent_holes = find_floor_holes(comb_pts, comb_tris, w_slice, axis, sign, (u, v))
        if spout_hole is None:
            res.failures.append(f"floor slice at w={w_slice:.2f} found no spout hole loop")
            return
        vent_uvs = [h["centroid"] for h in vent_holes]
        source_label = f"sliced floor w={w_slice:.2f}"

    if len(vent_uvs) != spec.expected_vents:
        res.failures.append(f"discovered {len(vent_uvs)} vents from {source_label} (expected {spec.expected_vents}): {vent_uvs}")
    elif vent_uvs:
        vent_probe_pts = [to_world(vu, vv, w_probe, axis, sign) for vu, vv in vent_uvs]
        vent_axis_pts = [to_world(vu, vv, 0.5 * (exposed_w + block_top_w), axis, sign) for vu, vv in vent_uvs]
        v_sil, v_part, v_top, v_bot = classify_batched(
            cli,
            design,
            [("Silicone", vent_probe_pts), (spec.part, vent_probe_pts), ("Mold top", vent_axis_pts), ("Mold bottom", vent_axis_pts)],
            work_dir,
            f"{spec.name}_vents",
        )
        for i, (vu, vv) in enumerate(vent_uvs):
            if v_sil[i] != "inside" or v_part[i] != "outside":
                res.failures.append(
                    f"vent[{i}] ({vu:.3f}, {vv:.3f}) probe plane: Silicone={v_sil[i]}, {spec.part}={v_part[i]}"
                )
            hollow = spec.hollow or spec.hollow_vents
            if hollow is not None:
                res.failures.extend(check_outside_hollow(hollow, [(0.0, 0.0)], (vu, vv), [v_sil[i] == "inside"], f"vent[{i}]"))
            if v_top[i] != "outside" or v_bot[i] != "outside":
                res.failures.append(
                    f"vent[{i}] ({vu:.3f}, {vv:.3f}) mid-floor blocked: top={v_top[i]}, bottom={v_bot[i]}"
                )
        res.notes.append(f"vents verified ({len(vent_uvs)} via {source_label})")


def check_outside_hollow(
    hollow: tuple[float, ...],
    offsets: list[tuple[float, float]],
    at: tuple[float, float],
    in_silicone: list[bool],
    what: str,
) -> list[str]:
    """A hole's middle, and enough of its samples that are in silicone, must be outside the hollow."""
    if len(hollow) == 3:
        outside = [math.hypot(at[0] + du - hollow[0], at[1] + dv - hollow[1]) > hollow[2] for du, dv in offsets]
    else:
        outside = [not (hollow[0] <= at[0] + du <= hollow[2] and hollow[1] <= at[1] + dv <= hollow[3]) for du, dv in offsets]
    if not outside[0]:
        return [f"{what} at ({at[0]:.3f}, {at[1]:.3f}) is in the part's hollow {hollow}"]
    count = sum(1 for out, ok in zip(outside, in_silicone) if out and ok)
    if not open_enough(count, len(offsets)):
        return [f"{what} opens only {count}/{len(offsets)} into the silicone outside the hollow"]
    return []


def check_raised_face(
    spec: CaseSpec,
    cli: str,
    design: Path,
    bodies: dict[str, dict[str, Any]],
    work_dir: Path,
    res: CaseResult,
) -> None:
    ins = bodies.get("Support insert 1")
    if ins is None or ins["bbox_min"] is None or ins["bbox_max"] is None or ins["volume_mm3"] is None:
        res.failures.append("missing Support insert 1 body/bbox/volume")
        return
    assert spec.support_depth is not None and spec.nominal_face_area is not None
    res.failures.extend(check_insert_thickness(ins["bbox_min"], ins["bbox_max"], 2, spec.support_depth))
    if abs(ins["bbox_min"][2] - spec.support_plane_z) > 0.05:
        res.failures.append(f"Support insert 1 z_min={ins['bbox_min'][2]:.4f} (expected {spec.support_plane_z:.4f})")
    res.failures.extend(
        check_insert_volume(ins["volume_mm3"], spec.nominal_face_area, spec.support_depth, spec.insert_min_ratio, spec.insert_max_ratio)
    )

    sil = bodies.get("Silicone")
    if sil is None or sil["volume_mm3"] is None:
        res.failures.append("missing Silicone body")
        return
    sil_shells = sil["shells"]
    res.notes.append(f"Silicone kernel.shells={sil_shells} (2 normal for enclosing cavity)")

    mesh_reply = run_cli_commands(
        cli,
        [{"command": "model.mesh", "params": {"body": "Silicone", "tolerance": 0.1}}],
        design,
        work_dir,
        f"{spec.name}_sil_mesh",
    )[0]
    comps = mesh_components(mesh_reply.get("positions", []), mesh_reply.get("triangles", []))
    res.failures.extend(check_silicone_lumps(comps, expected_split=False))
    mesh_vol = sum(c["volume_mm3"] for c in comps)
    if abs(mesh_vol - sil["volume_mm3"]) / max(sil["volume_mm3"], 1.0) > 0.05:
        res.failures.append(f"Silicone mesh volume {mesh_vol:.1f} diverges from measure {sil['volume_mm3']:.1f}")
    comp_summary = ", ".join(f"{c['volume_mm3']:.1f}" for c in comps[:4])
    res.notes.append(f"Silicone components={len(comps)} ({comp_summary})")

    probes: list[tuple[float, float, float]] = []
    labels: list[str] = []
    if spec.cap_probe is not None:
        probes.append(spec.cap_probe)
        labels.append("boss_cap")
    for i, cp in enumerate(spec.collar_probes):
        probes.append(cp)
        labels.append(f"collar[{i}]")
    if probes:
        c_sil, c_part, c_ins = classify_batched(
            cli,
            design,
            [("Silicone", probes), (spec.part, probes), ("Support insert 1", probes)],
            work_dir,
            f"{spec.name}_boss",
        )
        for i, lbl in enumerate(labels):
            if c_sil[i] != "inside" or c_part[i] != "outside" or c_ins[i] != "outside":
                res.failures.append(f"probe {lbl} {probes[i]}: Silicone={c_sil[i]}, {spec.part}={c_part[i]}, Insert={c_ins[i]}")

    if spec.check_stepped_pour:
        axis_pts = [(30.0, 20.0, 29.75), (30.0, 20.0, 25.0), (30.0, 20.0, 20.5)]
        sil_end = [(30.0, 20.0, 19.25)]
        p_all = axis_pts + sil_end
        p_top, p_bot, p_ins, p_part, p_sil = classify_batched(
            cli,
            design,
            [("Mold top", axis_pts), ("Mold bottom", axis_pts), ("Support insert 1", p_all), (spec.part, p_all), ("Silicone", sil_end)],
            work_dir,
            f"{spec.name}_pour",
        )
        for i, pt in enumerate(axis_pts):
            if p_top[i] != "outside" or p_bot[i] != "outside" or p_ins[i] != "outside" or p_part[i] != "outside":
                res.failures.append(f"pour path {pt} blocked: top={p_top[i]}, bot={p_bot[i]}, ins={p_ins[i]}, part={p_part[i]}")
        if p_sil[0] != "inside" or p_ins[-1] != "outside" or p_part[-1] != "outside":
            res.failures.append(f"pour end {sil_end[0]}: Silicone={p_sil[0]}, ins={p_ins[-1]}, part={p_part[-1]}")


def verify_unchecked_pair(
    spec: CaseSpec,
    cli: str,
    design: Path,
    bodies: dict[str, dict[str, Any]],
    work_dir: Path,
    res: CaseResult,
) -> None:
    ins = bodies["Support insert 1"]
    assert ins["bbox_min"] is not None and ins["bbox_max"] is not None
    samples = sample_bbox_points(ins["bbox_min"], ins["bbox_max"], count=480, seed=20261222, inset=0.05)
    c_ins, c_sil, c_part = classify_batched(
        cli,
        design,
        [("Support insert 1", samples), ("Silicone", samples), (spec.part, samples)],
        work_dir,
        f"{spec.name}_sep",
    )
    ins_interior = 0
    sil_overlap = 0
    part_overlap = 0
    for ci, cs, cp in zip(c_ins, c_sil, c_part):
        if ci == "inside":
            ins_interior += 1
            if cs == "inside":
                sil_overlap += 1
            if cp == "inside":
                part_overlap += 1
    if ins_interior < 50:
        res.failures.append(f"UNCHECKED BY THE HOST: sampling got too few interior insert points: {ins_interior}")
    if sil_overlap or part_overlap:
        res.failures.append(
            f"UNCHECKED BY THE HOST: Silicone <-> Support insert 1 overlap detected: "
            f"silicone={sil_overlap}/{ins_interior}, part={part_overlap}/{ins_interior}"
        )

    # Random points can miss an overlap as thin as a film: look just above and below the contact.
    contacts = [(u, v, spec.support_plane_z) for u, v in spec.face_adjacent_uvs] + list(spec.stepped_contacts)
    if contacts:
        above = [(u, v, z + 0.05) for u, v, z in contacts]
        below = [(u, v, z - 0.05) for u, v, z in contacts]
        a_ins, a_sil = classify_batched(cli, design, [("Support insert 1", above), ("Silicone", above)], work_dir, f"{spec.name}_adj_a")
        b_ins, b_sil = classify_batched(cli, design, [("Support insert 1", below), ("Silicone", below)], work_dir, f"{spec.name}_adj_b")
        for i, (u, v, z) in enumerate(contacts):
            if a_ins[i] != "inside" or a_sil[i] != "outside":
                res.failures.append(f"face-adjacent above ({u},{v},{z + 0.05}): ins={a_ins[i]}, sil={a_sil[i]}")
            if b_ins[i] != "outside" or b_sil[i] != "inside":
                res.failures.append(f"face-adjacent below ({u},{v},{z - 0.05}): ins={b_ins[i]}, sil={b_sil[i]}")
    res.notes.append(
        f"UNCHECKED BY THE HOST: Silicone <-> Support insert 1 verified separated "
        f"({ins_interior} interior samples, 0 overlaps)"
    )


def check_split_silicone(
    spec: CaseSpec,
    cli: str,
    design: Path,
    reply: Reply,
    bodies: dict[str, dict[str, Any]],
    work_dir: Path,
    res: CaseResult,
) -> None:
    pieces, split_ml = None, None
    ran, notes = reply.verified("notes", "split-silicone note", res)
    if ran:
        if not has_split_silicone_note(notes):
            res.failures.append(f"reply notes missing split-silicone report: {notes!r}")
        pieces, split_ml = parse_split_note_values(notes)
        if pieces is None or pieces < 2 or split_ml is None or split_ml <= 0.0:
            res.failures.append(f"split-silicone note missing expected piece count/ml: {notes!r}")

    sil = bodies.get("Silicone")
    if sil is None or sil["shells"] is None:
        res.failures.append("missing Silicone kernel.shells in inspect.measure")
    elif sil["shells"] <= 1:
        res.failures.append(f"Silicone kernel.shells={sil['shells']} (expected > 1 for hollow exposed cup)")
    else:
        said = f" (note: pieces={pieces}, split_ml={split_ml})" if ran else ""
        res.notes.append(f"Silicone kernel.shells={sil['shells']}{said}")

    mesh_reply = run_cli_commands(
        cli,
        [{"command": "model.mesh", "params": {"body": "Silicone", "tolerance": 0.1}}],
        design,
        work_dir,
        f"{spec.name}_sil_mesh",
    )[0]
    comps = mesh_components(mesh_reply.get("positions", []), mesh_reply.get("triangles", []))
    res.failures.extend(check_silicone_lumps(comps, expected_split=True))
    comp_summary = ", ".join(f"{c['volume_mm3']:.1f}" for c in comps[:4])
    res.notes.append(f"Silicone components={len(comps)} ({comp_summary})")


def check_support_keys(
    spec: CaseSpec,
    cli: str,
    design: Path,
    fixture: dict[str, Any],
    reply: Reply,
    bodies: dict[str, dict[str, Any]],
    work_dir: Path,
    res: CaseResult,
) -> None:
    ran, notes = reply.verified("notes", "key-left-out note", res)
    if ran:
        key_notes = [n for n in notes if has_key_left_out_note([n])]
        expected = [spec.expect_key_note] if spec.expect_key_note else []
        if key_notes != expected:
            res.failures.append(f"key-left-out notes={key_notes!r} (expected {expected!r})")
    if spec.expect_host_calls is not None:
        ran, hc = reply.verified("host_calls", "host_calls", res)
        if ran and hc != spec.expect_host_calls:
            res.failures.append(f"host_calls={hc!r} (expected {spec.expect_host_calls})")

    if spec.expect_keys_count is None:
        return
    params = fixture.get("params", {})
    shell = float(params.get("shell_wall", 10.0))
    silicone = float(params.get("silicone_wall", 5.0))
    part = bodies.get(spec.part)
    if part is None or part["bbox_min"] is None or part["bbox_max"] is None:
        res.failures.append(f"missing part bbox for `{spec.part}`")
        return
    pmin, pmax = part["bbox_min"], part["bbox_max"]
    parting = 0.5 * (pmin[2] + pmax[2])
    inner_min = (pmin[0] - silicone, pmin[1] - silicone, pmin[2] - silicone)
    inner_max = (pmax[0] + silicone, pmax[1] + silicone, pmax[2] + silicone)
    cands = key_candidates_world(inner_min, inner_max, shell, parting + 1.0)
    bot_c, top_c, sil_c, part_c = classify_batched(
        cli,
        design,
        [("Mold bottom", cands), ("Mold top", cands), ("Silicone", cands), (spec.part, cands)],
        work_dir,
        f"{spec.name}_keys",
    )
    evals = evaluate_key_probes(cands, bot_c, top_c, sil_c, part_c)
    present = [e for e in evals if e["present"]]
    if len(present) != spec.expect_keys_count:
        res.failures.append(f"present keys={len(present)} (expected {spec.expect_keys_count}): {evals}")
    if spec.require_key_index is not None and not evals[spec.require_key_index]["present"]:
        res.failures.append(f"required key[{spec.require_key_index}] missing: {evals[spec.require_key_index]}")
    if spec.missing_key_index is not None and evals[spec.missing_key_index]["present"]:
        res.failures.append(f"key[{spec.missing_key_index}] should be left out: {evals[spec.missing_key_index]}")
    res.notes.append(f"keys present={len(present)}/4 (indices={[e['index'] for e in present]})")


def measure_source_parts(cli: str, tests_dir: Path, specs: list[CaseSpec], work_dir: Path) -> dict[str, float]:
    seen: dict[str, tuple[str, str]] = {}
    for spec in specs:
        if spec.is_refusal:
            continue
        fixture = json.loads((tests_dir / f"{spec.name}.json").read_text(encoding="utf-8"))
        design_name = fixture_design(fixture, spec.name)
        if design_name is not None and spec.part not in seen:
            seen[spec.part] = (design_name, spec.name)
    out: dict[str, float] = {}
    for part, (design_name, _) in sorted(seen.items()):
        src = tests_dir / design_name
        reply = run_cli_commands(cli, [{"command": "inspect.measure", "params": {"bodies": [part]}}], src, work_dir, f"src_{part}")[0]
        bodies = parse_measure_bodies(reply)
        b = bodies.get(part)
        if b is not None and b["volume_mm3"] is not None:
            out[part] = b["volume_mm3"]
    return out


def check_build_case(
    spec: CaseSpec,
    cli: str,
    design: Path,
    tests_dir: Path,
    outcome: Outcome,
    source_vols: dict[str, float],
    work_dir: Path,
    res: CaseResult,
) -> None:
    """Adds to `res` as it goes, so a probe that raises leaves what was already found."""
    if outcome.verdict == "failed":
        res.failures.append(f"plugin test failed this case, and its reply checks with it: {outcome.message}")
    if not design.is_file():
        res.failures.append(f"saved design missing: {design}")
        return
    fixture = json.loads((tests_dir / f"{spec.name}.json").read_text(encoding="utf-8"))
    expected = fixture.get("expect", {}).get("reply", {}).get("result", {})
    reply = Reply(expected if isinstance(expected, dict) else {}, outcome)
    replies = run_cli_commands(
        cli,
        [
            {"command": "inspect.measure", "params": {}},
            {"command": "inspect.interference", "params": {}},
        ],
        design,
        work_dir,
        f"{spec.name}_base",
    )
    bodies = parse_measure_bodies(replies[0])
    interf = replies[1]

    check_common(spec, fixture, reply, bodies, source_vols.get(spec.part), res)

    allowed = {INSERT_AND_SILICONE} if spec.allow_unchecked else set()
    expected_peg_overlap: tuple[frozenset[str], float] | None = None
    if spec.expected_peg_silicone_layer is not None:
        peg_count = spec.expected_peg_count
        inserts = reply.expected.get("inserts")
        if isinstance(inserts, list) and inserts and isinstance(inserts[0], dict) and isinstance(inserts[0].get("pegs"), int):
            peg_count = inserts[0]["pegs"]
        if peg_count is not None and peg_count > 0:
            exp_vol = analytic_peg_volume_mm3(spec.expected_peg_silicone_layer, peg_count)
            expected_peg_overlap = (INSERT_AND_SILICONE, exp_vol)
    interf_fails, matched_allowed = check_interference(interf, allowed, expected_peg_overlap=expected_peg_overlap)
    res.failures.extend(interf_fails)
    if expected_peg_overlap is not None and not interf_fails:
        exp_pair, exp_vol = expected_peg_overlap
        actual_vol = extract_interference_volume(interf["interferences"][0])
        res.notes.append(
            f"INTENTIONAL-PEG-OVERLAP {' <-> '.join(sorted(exp_pair))}: "
            f"{actual_vol:.3f} mm3 (matches analytic {exp_vol:.3f} mm3 for retention pegs)"
        )

    if spec.group == "capped-pour":
        check_capped_pour(spec, cli, design, fixture, reply, bodies, work_dir, res)
        if spec.expect_split_silicone:
            check_split_silicone(spec, cli, design, reply, bodies, work_dir, res)
    elif spec.group == "raised-face":
        check_raised_face(spec, cli, design, bodies, work_dir, res)
    elif spec.group == "split-silicone":
        check_split_silicone(spec, cli, design, reply, bodies, work_dir, res)
    elif spec.group == "support-keys":
        check_support_keys(spec, cli, design, fixture, reply, bodies, work_dir, res)

    if matched_allowed:
        verify_unchecked_pair(spec, cli, design, bodies, work_dir, res)
    elif spec.allow_unchecked:
        res.notes.append("Silicone <-> Support insert 1 checked cleanly by inspect.interference")


def select_cases(case_filters: list[str], skip_sanity: bool) -> list[CaseSpec]:
    specs = [c for c in CASES if not (skip_sanity and c.is_sanity)]
    if case_filters:
        wanted = set(case_filters)
        unknown = sorted(wanted - {c.name for c in CASES})
        if unknown:
            raise CheckError(f"unknown --case name(s): {', '.join(unknown)}")
        specs = [c for c in specs if c.name in wanted]
    if not specs:
        raise CheckError("no cases selected")
    return specs


def check_refusal_case(spec: CaseSpec, tests_dir: Path, outcome: Outcome) -> CaseResult:
    res = CaseResult(spec.name, spec.group)
    if outcome.verdict == "failed":
        res.failures.append(f"plugin test failed this case: {outcome.message}")
    # `plugin test` passing means a refusal only if the fixture asks for one.
    try:
        fixture = json.loads((tests_dir / f"{spec.name}.json").read_text(encoding="utf-8"))
        if not fixture.get("expect", {}).get("error"):
            res.failures.append("the fixture expects no error, so no refusal is checked")
    except (OSError, ValueError) as exc:
        res.failures.append(f"cannot read the fixture: {one_line(str(exc))}")
    if res.failures:
        return res
    if outcome.verdict == "not run":
        res.not_run = True
        res.skips.append(f"refusal: {outcome.message}")
    else:
        res.notes.append("refusal verified by plugin test")
    return res


def main(argv: list[str] | None = None) -> int:
    repo_root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description="Check the geometry of the silicone mold's saved designs.")
    parser.add_argument("--cli", default="solidcraft-cli", help="Path or command name for solidcraft-cli")
    parser.add_argument("--pkg", default=str(repo_root / "dist" / "solidcraft-mold"), help="Built plugin package dir")
    parser.add_argument("--tests-dir", default=str(repo_root / "tests"), help="Directory containing test JSONs and .sc designs")
    parser.add_argument("--designs-dir", default=None, help="Reuse pre-saved plugin test --out designs instead of re-running plugin test")
    parser.add_argument("--work-dir", default=None, help="Keep staged package and probe scripts in this directory")
    parser.add_argument("--case", action="append", default=[], help="Check only specific case stem (repeatable)")
    parser.add_argument("--skip-sanity", action="store_true", help="Skip the extra sanity pin cases")
    parser.add_argument("--json", action="store_true", help="Emit JSON summary to stdout")
    args = parser.parse_args(argv)

    try:
        specs = select_cases(args.case, args.skip_sanity)
        pkg = Path(args.pkg).resolve()
        tests_dir = Path(args.tests_dir).resolve()
        tmp_ctx = tempfile.TemporaryDirectory(prefix="silicone-mold-check-") if args.work_dir is None else None
        work_dir = Path(args.work_dir).resolve() if args.work_dir is not None else Path(tmp_ctx.name)
        work_dir.mkdir(parents=True, exist_ok=True)
        try:
            results: list[CaseResult] = []
            # What `plugin test` found wrong outside the selected cases: a failure, but not a case.
            suite_failures: list[str] = []
            outcomes: dict[str, Outcome] = {}
            if args.designs_dir is not None:
                out_dir = Path(args.designs_dir).resolve()
            else:
                staged = stage_package(pkg, tests_dir, specs, work_dir)
                out_dir = work_dir / "out"
                for spec in specs:
                    # A kept --work-dir may hold an earlier run's design.
                    (out_dir / f"{spec.name}.sc").unlink(missing_ok=True)
                clean, outcomes = run_plugin_tests(args.cli, staged, out_dir)
                # A selected case's failure is reported under its name; any other one here.
                selected = {spec.name for spec in specs}
                others = [f"{n}: {o.message}" for n, o in outcomes.items() if o.verdict == "failed" and n not in selected]
                if not clean and not others and not any(o.verdict == "failed" for o in outcomes.values()):
                    others = ["plugin test exited non-zero without naming a failed case"]
                suite_failures = others

            source_vols = measure_source_parts(args.cli, tests_dir, specs, work_dir)

            for spec in specs:
                missing = NOT_RUN if args.designs_dir is not None else Outcome("failed", "plugin test reported no result for this case")
                outcome = outcomes.get(spec.name, missing)
                if spec.is_refusal:
                    results.append(check_refusal_case(spec, tests_dir, outcome))
                    continue
                design = out_dir / f"{spec.name}.sc"
                res = CaseResult(spec.name, spec.group)
                try:
                    check_build_case(spec, args.cli, design, tests_dir, outcome, source_vols, work_dir, res)
                except CheckError as exc:
                    res.failures.append(str(exc))
                results.append(res)
        finally:
            if tmp_ctx is not None:
                tmp_ctx.cleanup()
    except CheckError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2

    count = collections.Counter(r.status for r in results)
    skipped_checks = sum(len(r.skips) for r in results if not r.not_run)
    if args.json:
        payload = {
            "ok": not (count["FAIL"] or suite_failures),
            "cli": args.cli,
            "total": len(results),
            "passed": count["PASS"],
            "failed": count["FAIL"],
            "skipped": count["SKIP"],
            "skipped_checks": skipped_checks,
            "suite_failures": suite_failures,
            "results": [
                {"name": r.name, "group": r.group, "status": r.status, "failures": r.failures, "skips": r.skips, "notes": r.notes}
                for r in results
            ],
        }
        print(json.dumps(payload, indent=2))
    else:
        if suite_failures:
            print("[FAIL] plugin-test (suite)")
            for fail in suite_failures:
                print(f"  FAIL: {fail}")
        for r in results:
            print(f"[{r.status}] {r.name} ({r.group})")
            for note in r.notes:
                print(f"  note: {note}")
            for skip in r.skips:
                print(f"  SKIP: {skip}")
            for fail in r.failures:
                print(f"  FAIL: {fail}")
        print(
            f"\nSummary: {len(results)} cases: {count['PASS']} passed, {count['FAIL']} failed, {count['SKIP']} skipped. "
            f"Checks skipped within the other cases: {skipped_checks}."
            + (" The plugin test also failed outside these cases." if suite_failures else "")
        )
    return 1 if count["FAIL"] or suite_failures else 0


if __name__ == "__main__":
    sys.exit(main())
