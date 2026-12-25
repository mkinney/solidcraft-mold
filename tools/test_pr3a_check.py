"""Unit and boundary tests for tools/pr3a_check.py (standard library only)."""

from __future__ import annotations

import contextlib
import io
import json
import math
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import pr3a_check as chk


def _make_box_mesh(
    lo: tuple[float, float, float],
    hi: tuple[float, float, float],
    flip: bool = False,
) -> tuple[list[list[float]], list[list[int]]]:
    x0, y0, z0 = lo
    x1, y1, z1 = hi
    pts = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ]
    tris = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ]
    if flip:
        tris = [[a, c, b] for a, b, c in tris]
    return pts, tris


def _merge_meshes(
    *meshes: tuple[list[list[float]], list[list[int]]],
) -> tuple[list[list[float]], list[list[int]]]:
    pts: list[list[float]] = []
    tris: list[list[int]] = []
    for mp, mt in meshes:
        off = len(pts)
        pts.extend(mp)
        tris.extend([[a + off, b + off, c + off] for a, b, c in mt])
    return pts, tris


def _make_prism_hole_mesh(
    outer_lo: tuple[float, float],
    outer_hi: tuple[float, float],
    z0: float,
    z1: float,
    holes: list[tuple[float, float, float]],
    sides: int = 16,
) -> tuple[list[list[float]], list[list[int]]]:
    """Builds vertical wall triangles for a slab with cylindrical holes (enough for z-slicing)."""
    pts: list[list[float]] = []
    tris: list[list[int]] = []

    def add_ring(ring: list[tuple[float, float]]) -> None:
        base = len(pts)
        for u, v in ring:
            pts.append([u, v, z0])
        for u, v in ring:
            pts.append([u, v, z1])
        n = len(ring)
        for i in range(n):
            j = (i + 1) % n
            tris.append([base + i, base + j, base + n + j])
            tris.append([base + i, base + n + j, base + n + i])

    ox0, oy0 = outer_lo
    ox1, oy1 = outer_hi
    add_ring([(ox0, oy0), (ox1, oy0), (ox1, oy1), (ox0, oy1)])
    for cx, cy, r in holes:
        ring = [
            (
                cx + r * math.cos(2.0 * math.pi * k / sides),
                cy + r * math.sin(2.0 * math.pi * k / sides),
            )
            for k in range(sides)
        ]
        add_ring(ring)
    return pts, tris


class DirectionAndFrameTests(unittest.TestCase):
    def test_parse_direction_all_six_and_invalid(self) -> None:
        self.assertEqual(chk.parse_direction("+X"), (0, 1.0))
        self.assertEqual(chk.parse_direction("-X"), (0, -1.0))
        self.assertEqual(chk.parse_direction("+Y"), (1, 1.0))
        self.assertEqual(chk.parse_direction("-Y"), (1, -1.0))
        self.assertEqual(chk.parse_direction("+Z"), (2, 1.0))
        self.assertEqual(chk.parse_direction("-Z"), (2, -1.0))
        with self.assertRaises(ValueError):
            chk.parse_direction("Z")

    def test_local_world_round_trip_and_minus_z(self) -> None:
        for label in ("+X", "-X", "+Y", "-Y", "+Z", "-Z"):
            axis, sign = chk.parse_direction(label)
            p = (14.25, 21.4, -3.0)
            loc = chk.to_local(p, axis, sign)
            back = chk.to_world(loc[0], loc[1], loc[2], axis, sign)
            for a, b in zip(p, back):
                self.assertAlmostEqual(a, b, places=9)

        axis, sign = chk.parse_direction("-Z")
        w_min, w_max = chk.bbox_w_range((0.0, 0.0, 0.0), (30.0, 20.0, 10.0), axis, sign)
        self.assertEqual((w_min, w_max), (-10.0, 0.0))
        pts = chk.build_pour_axis_points(14.25, 21.4, exposed_w=0.0, block_top_w=3.0, axis=axis, sign=sign)
        self.assertEqual(len(pts), 4)
        self.assertAlmostEqual(pts[0][2], -2.75)
        self.assertAlmostEqual(pts[1][2], -1.5)
        self.assertAlmostEqual(pts[2][2], -0.25)
        self.assertAlmostEqual(pts[3][2], 0.25)


class DiscAndThresholdTests(unittest.TestCase):
    def test_disc_offsets_count_and_radius_bounds(self) -> None:
        offs = chk.disc_offsets(5.0)
        self.assertEqual(len(offs), 25)
        self.assertEqual(offs[0], (0.0, 0.0))
        for du, dv in offs:
            self.assertLessEqual(math.hypot(du, dv), 5.0 * 0.9 + 1e-9)
        inner = [math.hypot(du, dv) for du, dv in offs[1:9]]
        outer = [math.hypot(du, dv) for du, dv in offs[9:]]
        self.assertTrue(all(abs(r - 2.5) < 1e-9 for r in inner))
        self.assertTrue(all(abs(r - 4.5) < 1e-9 for r in outer))

    def test_open_enough_integer_boundary(self) -> None:
        self.assertFalse(chk.open_enough(0, 0))
        self.assertFalse(chk.open_enough(6, 25))   # 24%
        self.assertTrue(chk.open_enough(7, 25))    # 28%
        self.assertTrue(chk.open_enough(1, 4))     # exact 25%
        self.assertFalse(chk.open_enough(24, 100))
        self.assertTrue(chk.open_enough(25, 100))


class ParsingTests(unittest.TestCase):
    def test_summary_and_note_parsers(self) -> None:
        s = "Made Mold top and Mold bottom round Block, with a 5 mm silicone layer (11.005 ml, about 14 g to mix), the part's +Z face exposed, with a 3 mm floor."
        self.assertAlmostEqual(chk.parse_silicone_ml_from_summary(s), 11.005)
        self.assertIsNone(chk.parse_silicone_ml_from_summary("no volume here"))

        self.assertTrue(chk.has_speck_note(["1 speck of under 0.01 mm3 left by the cuts removed"]))
        self.assertFalse(chk.has_speck_note(["all clean"]))
        self.assertTrue(chk.has_key_left_out_note(["a key left out where a hole or thin wall leaves no material for it"]))
        self.assertFalse(chk.has_key_left_out_note([]))
        small = "only 20% of the 16 mm pour hole at the picked point opens into the silicone beside the part, so it fills slowly"
        self.assertTrue(chk.has_small_opening_note([small], 20))
        self.assertFalse(chk.has_small_opening_note([small], 24))
        self.assertFalse(chk.has_small_opening_note([], 20))

        cup_note = (
            "the silicone was cut into 2 separate pieces (15.5 ml split off): "
            "the mold as made cannot be poured or released as one piece; "
            "open the enclosed space to the outside or add a core; "
            "the 15.5 ml piece has no pour hole and no vent: to fill every piece, set Pour from to Bottom (-Z)"
        )
        self.assertTrue(chk.has_split_silicone_note([cup_note]))
        self.assertEqual(chk.parse_split_note_values([cup_note]), (2, 15.5))
        generic = "the silicone was cut into separate pieces: open the enclosed space"
        self.assertTrue(chk.has_split_silicone_note([generic]))
        self.assertEqual(chk.parse_split_note_values([generic]), (None, None))
        self.assertFalse(chk.has_split_silicone_note(["2 of 3 vents placed"]))

    def test_parse_cli_results_variants(self) -> None:
        wrapped = '{"results": [{"result": {"count": 0}}, {"reply": {"bodies": []}}]}'
        parsed = chk.parse_cli_results(wrapped)
        self.assertEqual(parsed, [{"count": 0}, {"bodies": []}])

        arr = '[{"bodies": [{"name": "Block"}]}, {"error": "boom"}]'
        with self.assertRaises(chk.CheckError):
            chk.parse_cli_results(arr)

        direct = '[{"bodies": [{"name": "Block"}]}]'
        self.assertEqual(chk.parse_cli_results(direct), [{"bodies": [{"name": "Block"}]}])

        with self.assertRaises(chk.CheckError):
            chk.parse_cli_results("not json at all")

        with self.assertRaises(chk.CheckError):
            chk.parse_cli_results('{"unexpected": 1}')



class NonFiniteTests(unittest.TestCase):
    def test_a_measure_reply_with_a_number_that_is_none_fails(self) -> None:
        body = {"name": "Silicone", "volume_mm3": 10.0, "closed": True, "bbox": {"min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0]}}
        self.assertEqual(chk.parse_measure_bodies({"bodies": [body]})["Silicone"]["volume_mm3"], 10.0)
        for text in ("NaN", "Infinity", "-Infinity", "1e999"):
            bad = json.loads(text)
            for entry in ({**body, "volume_mm3": bad}, {**body, "bbox": {"min": [0.0, bad, 0.0], "max": [1.0, 1.0, 1.0]}}):
                with self.subTest(entry), self.assertRaisesRegex(chk.CheckError, "Silicone.*not a finite number"):
                    chk.parse_measure_bodies({"bodies": [entry]})
            self.assertIsNone(chk.extract_interference_volume({"volume_mm3": bad}))


class ClassifyReplyTests(unittest.TestCase):
    def test_every_point_must_be_answered_with_a_known_class(self) -> None:
        good = [{"class": "inside"}, {"class": "outside"}, {"class": "on", "face": "F1:-x"}]
        self.assertEqual(chk.parse_classify_results({"results": good}, 3), ["inside", "outside", "on"])
        for reply in (
            {"results": good[:2]},  # short
            {"results": [*good, {"class": "inside"}]},  # long
            {"results": [good[0], good[1], {"class": "unknown"}]},
            {"results": [good[0], good[1], {}]},
            {"results": [good[0], good[1], "inside"]},
            {},
        ):
            with self.subTest(reply=reply):
                with self.assertRaises(chk.CheckError):
                    chk.parse_classify_results(reply, 3)

    def test_an_unanswered_overlap_sample_is_not_counted_as_no_overlap(self) -> None:
        spec = chk.CaseSpec("tight", "raised-face", "Stepped", allow_unchecked=True)
        box = {"bbox_min": (0.0, 0.0, 14.0), "bbox_max": (60.0, 40.0, 17.0)}

        def short_silicone(cli, commands, design, work_dir, tag):
            replies = []
            for command in commands:
                count = len(command["params"]["points"])
                if command["params"]["body"] == "Silicone":
                    count = 0
                cls = "inside" if command["params"]["body"] == "Support insert 1" else "outside"
                replies.append({"results": [{"class": cls}] * count})
            return replies

        res = chk.CaseResult(spec.name, spec.group)
        with mock.patch.object(chk, "run_cli_commands", short_silicone):
            with self.assertRaisesRegex(chk.CheckError, "classify"):
                chk.verify_unchecked_pair(spec, "cli", Path("x.sc"), {"Support insert 1": box}, Path("."), res)


class UncheckedPairTests(unittest.TestCase):
    """The lofted layer round a low boss, whose insert and silicone the host may leave unchecked."""

    NAME = "silicone-mold-low-boss-loft-support"
    PAIR = {"a": "Silicone", "b": "Support insert 1", "reason": "the operation failed"}

    def check(self, unchecked: list[dict], film: float = 0.0, count: int = 0) -> tuple[chk.CaseResult, list[str]]:
        """The case on a design whose host reply has these `unchecked` pairs. In the band round the
        boss the silicone reaches `film` mm into the insert. Also gives the tags of the probes run."""
        spec = next(c for c in chk.CASES if c.name == self.NAME)
        tags: list[str] = []

        def classify(body: str, p: list[float]) -> str:
            x, y, z = p
            boss = 20.0 <= x <= 40.0 and 14.0 <= y <= 26.0
            band = 15.7 <= x <= 44.3 and 9.7 <= y <= 30.3
            front = 15.0 if band else 14.0
            if body == "Silicone":
                return "inside" if 10.0 + boss < z < front + (film if band and not boss else 0.0) else "outside"
            if body == "Support insert 1":
                return "inside" if front < z < 15.5 and not boss else "outside"
            return "outside"

        def reply(command: dict) -> dict:
            params = command["params"]
            if command["command"] == "inspect.classify_points":
                return {"results": [{"class": classify(params["body"], p)} for p in params["points"]]}
            if command["command"] == "inspect.interference":
                return {"count": count, "interferences": [], "budget_exceeded": False, "truncated": False, "unchecked": unchecked}
            box = {"min": [0.0, 0.0, 14.0], "max": [60.0, 40.0, 15.5]}
            return {"bodies": [{"name": "Support insert 1", "volume_mm3": 2900.0, "closed": True, "bbox": box}]}

        def run(cli, commands, design, work_dir, tag):
            tags.append(tag)
            return [reply(c) for c in commands]

        res = chk.CaseResult(spec.name, spec.group)
        tests = TOOLS_DIR.parent / "tests"
        with (
            mock.patch.object(chk, "run_cli_commands", run),
            mock.patch.object(chk, "check_common"),
            mock.patch.object(chk, "check_raised_face"),
        ):
            chk.check_build_case(spec, "cli", Path(__file__), tests, chk.Outcome("passed"), {}, Path("."), res)
        return res, tags

    def test_a_pair_the_host_left_unchecked_is_sampled(self) -> None:
        res, tags = self.check([self.PAIR])
        self.assertEqual(res.failures, [])
        self.assertIn(f"{self.NAME}_sep", tags)
        self.assertTrue(any("verified separated" in n for n in res.notes), res.notes)

    def test_a_thin_overlap_in_the_band_round_the_boss_is_found(self) -> None:
        res, _ = self.check([self.PAIR], film=0.06)
        self.assertTrue(any("face-adjacent above" in f and ",15.05)" in f for f in res.failures), res.failures)

    def test_a_pair_the_host_checked_is_the_hosts_to_answer(self) -> None:
        res, tags = self.check([])
        self.assertEqual((res.failures, [t for t in tags if t.endswith("_sep")]), ([], []))
        res, tags = self.check([], count=1)
        self.assertTrue(any("count=1" in f for f in res.failures), res.failures)

    def test_no_other_pair_may_be_left_unchecked(self) -> None:
        res, _ = self.check([self.PAIR, {"a": "Mold top", "b": "Silicone"}])
        self.assertTrue(any("Mold top <-> Silicone" in f for f in res.failures), res.failures)


class InterferenceTests(unittest.TestCase):
    def test_clean_interference_passes(self) -> None:
        reply = {"count": 0, "budget_exceeded": False, "truncated": False, "unchecked": []}
        failures, allowed = chk.check_interference(reply, set())
        self.assertEqual(failures, [])
        self.assertEqual(allowed, [])

    def test_fails_on_count_budget_truncated_or_missing_flags(self) -> None:
        for bad in (
            {"count": 1, "budget_exceeded": False, "truncated": False, "unchecked": []},
            {"count": 0, "budget_exceeded": True, "truncated": False, "unchecked": []},
            {"count": 0, "budget_exceeded": False, "truncated": True, "unchecked": []},
            {"count": 0, "unchecked": []},
        ):
            failures, _ = chk.check_interference(bad, set())
            self.assertTrue(failures, msg=f"expected failure for {bad}")

    def test_unchecked_allowlist_exact_pair_only(self) -> None:
        allow = {frozenset({"Silicone", "Support insert 1"})}
        reply_ok = {
            "count": 0,
            "budget_exceeded": False,
            "truncated": False,
            "unchecked": [{"a": "Support insert 1", "b": "Silicone", "reason": "smlib failed"}],
        }
        failures, matched = chk.check_interference(reply_ok, allow)
        self.assertEqual(failures, [])
        self.assertEqual(matched, [frozenset({"Silicone", "Support insert 1"})])

        reply_other = {
            "count": 0,
            "budget_exceeded": False,
            "truncated": False,
            "unchecked": [{"a": "Mold top", "b": "Silicone"}],
        }
        failures, matched = chk.check_interference(reply_other, allow)
        self.assertEqual(len(failures), 1)
        self.assertIn("Mold top", failures[0])
        self.assertEqual(matched, [])

        reply_bodies_shape = {
            "count": 0,
            "budget_exceeded": False,
            "truncated": False,
            "unchecked": [{"bodies": ["Silicone", "Support insert 1"]}],
        }
        failures, matched = chk.check_interference(reply_bodies_shape, allow)
        self.assertEqual(failures, [])
        self.assertEqual(len(matched), 1)

        reply_unknown_shape = {
            "count": 0,
            "budget_exceeded": False,
            "truncated": False,
            "unchecked": [{"foo": "bar"}],
        }
        failures, _ = chk.check_interference(reply_unknown_shape, allow)
        self.assertEqual(len(failures), 1)

    def test_analytic_peg_volume_matches_measured_sanity_pins(self) -> None:
        self.assertAlmostEqual(chk.analytic_peg_volume_mm3(4.0, 8), 67.570, places=2)
        self.assertAlmostEqual(chk.analytic_peg_volume_mm3(8.0, 4), 270.280, places=2)

    def test_expected_peg_overlap_strict_pair_count_volume(self) -> None:
        exp = (frozenset({"Silicone", "Support insert 1"}), chk.analytic_peg_volume_mm3(4.0, 8))
        reply_ok = {
            "count": 1,
            "budget_exceeded": False,
            "truncated": False,
            "unchecked": [],
            "interferences": [{"a": "Silicone", "b": "Support insert 1", "volume_mm3": 67.570}],
        }
        failures, matched = chk.check_interference(reply_ok, set(), expected_peg_overlap=exp)
        self.assertEqual(failures, [])
        self.assertEqual(matched, [])

        bad_cases = (
            {**reply_ok, "count": 0, "interferences": []},
            {
                **reply_ok,
                "count": 2,
                "interferences": [
                    {"a": "Silicone", "b": "Support insert 1", "volume_mm3": 67.570},
                    {"a": "Mold top", "b": "Silicone", "volume_mm3": 1.0},
                ],
            },
            {**reply_ok, "interferences": [{"a": "Mold top", "b": "Silicone", "volume_mm3": 67.570}]},
            {**reply_ok, "interferences": [{"a": "Silicone", "b": "Support insert 1", "volume_mm3": 120.0}]},
            {**reply_ok, "interferences": [{"a": "Silicone", "b": "Support insert 1"}]},
            {**reply_ok, "unchecked": [{"a": "Silicone", "b": "Support insert 1"}]},
        )
        for bad in bad_cases:
            failures, _ = chk.check_interference(bad, set(), expected_peg_overlap=exp)
            self.assertTrue(failures, msg=f"expected failure for {bad}")


class StagingTests(unittest.TestCase):
    def _staged_files(self, entries: list[str], cases: dict[str, tuple[str, str]], spec_name: str) -> set[str]:
        """Stages a package whose manifest lists `entries` from fixtures `{name: (entry, design)}`."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pkg = root / "pkg_src"
            tests = root / "tests_src"
            work = root / "work"
            for folder in (pkg, tests, work):
                folder.mkdir()
            manifest = {"runtime": {"entries": [{"name": name} for name in entries]}}
            (pkg / "plugin.json").write_text(json.dumps(manifest), encoding="utf-8")
            (pkg / "plugin.wasm").write_bytes(b"wasm")
            for case_name, (entry, design) in cases.items():
                (tests / f"{case_name}.json").write_text(json.dumps({"entry": entry, "design": design}), encoding="utf-8")
                (tests / design).write_bytes(b"sc")
            spec = chk.CaseSpec(spec_name, "split-silicone", "Cup", expect_split_silicone=True)
            staged = chk.stage_package(pkg, tests, [spec], work)
            return {p.name for p in (staged / "tests").iterdir()}

    def test_stage_package_covers_every_manifest_entry(self) -> None:
        cases = {
            "silicone-mold-another": ("silicone-mold", "other.sc"),
            "silicone-mold-cup-exposed-floor": ("silicone-mold", "cup.sc"),
            "block-plain": ("casting-mold", "block.sc"),
            "cup-plain": ("casting-mold", "cup-plain.sc"),
            "pawn-silicone-box": ("silicone-box", "pawn.sc"),
            "new-entry-case": ("new-entry", "new.sc"),
        }
        entries = ["casting-mold", "silicone-box", "silicone-mold", "new-entry"]
        staged = self._staged_files(entries, cases, "silicone-mold-cup-exposed-floor")
        # The selected case covers its own entry; each other entry gets its first fixture and design.
        self.assertEqual(
            staged,
            {
                "silicone-mold-cup-exposed-floor.json", "cup.sc",
                "block-plain.json", "block.sc",
                "pawn-silicone-box.json", "pawn.sc",
                "new-entry-case.json", "new.sc",
            },
        )

    def test_stage_package_refuses_an_entry_without_a_fixture(self) -> None:
        cases = {"silicone-mold-cup-exposed-floor": ("silicone-mold", "cup.sc")}
        with self.assertRaisesRegex(chk.CheckError, "press-mold"):
            self._staged_files(["silicone-mold", "press-mold"], cases, "silicone-mold-cup-exposed-floor")

    def test_a_design_outside_the_tests_folder_is_refused(self) -> None:
        for name in ("../victim.txt", "..\\victim.txt", "sub/part.sc", "/part.sc", "C:part.sc", "..", ".", ""):
            with self.subTest(name), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                pkg, tests, work = root / "pkg", root / "tests", root / "work"
                pkg.mkdir()
                tests.mkdir()
                (root / "victim.txt").write_text("kept", encoding="utf-8")
                (work / "pkg").mkdir(parents=True)
                (work / "pkg" / "victim.txt").write_text("kept", encoding="utf-8")
                (pkg / "plugin.json").write_text(json.dumps({"runtime": {"entries": [{"name": "silicone-mold"}]}}), encoding="utf-8")
                (pkg / "plugin.wasm").write_bytes(b"wasm")
                (tests / "case.json").write_text(json.dumps({"entry": "silicone-mold", "design": name}), encoding="utf-8")
                spec = chk.CaseSpec("case", "any", "Block")
                with self.assertRaisesRegex(chk.CheckError, "bare file name"):
                    chk.stage_package(pkg, tests, [spec], work)
                with self.assertRaisesRegex(chk.CheckError, "bare file name"):
                    chk.measure_source_parts("no-such-cli", tests, [spec], work)
                self.assertEqual((work / "pkg" / "victim.txt").read_text(encoding="utf-8"), "kept")

    def test_the_real_manifest_and_fixtures_cover_every_entry(self) -> None:
        root = Path(__file__).resolve().parent.parent
        manifest = json.loads((root / "plugin.json").read_text(encoding="utf-8"))
        cover = chk.entry_coverage_cases(manifest, root / "tests", ["silicone-mold-cup-exposed-floor"])
        self.assertEqual(len(cover), len(manifest["runtime"]["entries"]) - 1)


class MeshAndGeometryTests(unittest.TestCase):
    def test_enclosing_cavity_has_two_shells_one_positive_lump(self) -> None:
        outer = _make_box_mesh((0, 0, 0), (10, 10, 10))         # +1000
        inner = _make_box_mesh((2, 2, 2), (8, 8, 8), flip=True) # -216
        pts, tris = _merge_meshes(outer, inner)
        comps = chk.mesh_components(pts, tris)
        self.assertEqual(len(comps), 2)
        self.assertAlmostEqual(comps[0]["volume_mm3"], 1000.0)
        self.assertAlmostEqual(comps[1]["volume_mm3"], -216.0)
        self.assertEqual(chk.check_silicone_lumps(comps, expected_split=False), [])

    def test_detached_cap_lump_fails(self) -> None:
        outer = _make_box_mesh((0, 0, 0), (10, 10, 10))
        inner = _make_box_mesh((2, 2, 2), (8, 8, 8), flip=True)
        cap = _make_box_mesh((20, 0, 0), (25, 5, 5))  # +125 detached lump
        pts, tris = _merge_meshes(outer, inner, cap)
        comps = chk.mesh_components(pts, tris)
        self.assertEqual(len(comps), 3)
        failures = chk.check_silicone_lumps(comps, expected_split=False)
        self.assertTrue(any("detached" in f for f in failures))

    def test_cup_split_requires_two_positive_components(self) -> None:
        outer = _make_box_mesh((0, 0, 0), (10, 10, 10))
        lump = _make_box_mesh((30, 0, 0), (35, 5, 5))
        pts, tris = _merge_meshes(outer, lump)
        comps = chk.mesh_components(pts, tris)
        self.assertEqual(chk.check_silicone_lumps(comps, expected_split=True), [])
        single_pts, single_tris = outer
        single_comps = chk.mesh_components(single_pts, single_tris)
        failures = chk.check_silicone_lumps(single_comps, expected_split=True)
        self.assertTrue(failures)

    def test_holes_must_open_outside_the_hollow(self) -> None:
        hollow, disc = (0.0, 0.0, 17.0), chk.disc_offsets(5.0)
        beside = [math.hypot(4.8 + u, 21.2 + v) > 20.0 for u, v in disc]
        self.assertEqual(chk.check_outside_hollow(hollow, disc, (4.8, 21.2), beside, "pour hole"), [])
        inside = [math.hypot(13.7 + u, 1.0 + v) < 17.0 for u, v in disc]
        self.assertIn("is in the part's hollow", chk.check_outside_hollow(hollow, disc, (13.7, 1.0), inside, "pour hole")[0])
        square = (1.5, 1.5, 98.5, 98.5)
        self.assertEqual(chk.check_outside_hollow(square, [(0.0, 0.0)], (-1.75, 52.4), [True], "vent[0]"), [])
        self.assertIn("is in the part's hollow", chk.check_outside_hollow(square, [(0.0, 0.0)], (3.7, 3.7), [True], "vent[0]")[0])
        # Over the rim, with only the hollow's side in silicone.
        rim = [math.hypot(17.5 + u, v) < 17.0 for u, v in disc]
        self.assertIn("opens only 0/25", chk.check_outside_hollow(hollow, disc, (17.5, 0.0), rim, "pour hole")[0])

    def test_floor_slice_with_a_broken_loop_is_taken_again_further_out(self) -> None:
        pts, tris = _make_prism_hole_mesh((-15, -15), (45, 35), 10.0, 13.0, holes=[(3.75, 21.4, 8.0), (17.25, 21.4, 1.5)], sides=16)
        whole = chk.slice_mesh_at_w

        def broken(positions, triangles, w, axis, sign):
            segs = whole(positions, triangles, w, axis, sign)
            near = [s for s in segs if math.hypot(s[0][0] - 17.25, s[0][1] - 21.4) < 2.0]
            return [s for s in segs if s is not near[0]] if w < breaks_below else segs

        for breaks_below, vents_found in ((10.3, 1), (99.0, 0)):
            with mock.patch.object(chk, "slice_mesh_at_w", broken):
                spout, vents = chk.find_floor_holes(pts, tris, w_plane=10.25, axis=2, sign=1.0, spout_uv=(3.75, 21.4))
            self.assertIsNotNone(spout)
            self.assertEqual(len(vents), vents_found)

    def test_floor_slice_finds_spout_and_two_vents(self) -> None:
        pts, tris = _make_prism_hole_mesh(
            (-15, -15),
            (45, 35),
            10.0,
            13.0,
            holes=[(14.25, 21.75, 5.0), (14.25, -1.75, 1.5), (24.75, 21.75, 1.5)],
            sides=16,
        )
        spout, vents = chk.find_floor_holes(pts, tris, w_plane=10.25, axis=2, sign=1.0, spout_uv=(14.25, 21.75))
        self.assertIsNotNone(spout)
        assert spout is not None
        self.assertAlmostEqual(spout["centroid"][0], 14.25, places=2)
        self.assertAlmostEqual(spout["centroid"][1], 21.75, places=2)
        self.assertEqual(len(vents), 2)
        vent_uvs = sorted((round(v["centroid"][0], 2), round(v["centroid"][1], 2)) for v in vents)
        self.assertEqual(vent_uvs, [(14.25, -1.75), (24.75, 21.75)])

    def test_insert_thickness_and_volume_boundaries(self) -> None:
        self.assertEqual(chk.check_insert_thickness((0, 0, 14.0), (60, 40, 15.5), 2, 1.5), [])
        self.assertTrue(chk.check_insert_thickness((0, 0, 14.0), (60, 40, 14.5), 2, 1.5))
        self.assertEqual(chk.check_insert_volume(3092.995, 2300.0, 1.5), [])
        self.assertTrue(chk.check_insert_volume(200.0, 2300.0, 1.5))
        self.assertTrue(chk.check_insert_volume(5000.0, 2300.0, 1.5))

    def test_key_candidates_and_probe_evaluation(self) -> None:
        cands = chk.key_candidates_world((-5, -5, -5), (35, 25, 15), shell=10.0, parting=5.0)
        self.assertEqual(cands, [(-10.0, 10.0, 5.0), (15.0, -10.0, 5.0), (15.0, 30.0, 5.0), (40.0, 10.0, 5.0)])
        evals = chk.evaluate_key_probes(
            cands,
            bot_classes=["inside", "inside", "inside", "outside"],
            top_classes=["outside", "outside", "outside", "inside"],
            sil_classes=["outside", "outside", "outside", "outside"],
            part_classes=["outside", "outside", "outside", "outside"],
        )
        present = [e for e in evals if e["present"]]
        self.assertEqual(len(present), 3)
        self.assertTrue(evals[0]["present"])
        self.assertFalse(evals[3]["present"])

    def test_sample_bbox_points_deterministic_and_chunked(self) -> None:
        a = chk.sample_bbox_points((0, 0, 14), (60, 40, 17), count=400, seed=123, inset=0.05)
        b = chk.sample_bbox_points((0, 0, 14), (60, 40, 17), count=400, seed=123, inset=0.05)
        self.assertEqual(a, b)
        self.assertEqual(len(a), 400)
        for x, y, z in a:
            self.assertTrue(0.05 <= x <= 59.95)
            self.assertTrue(0.05 <= y <= 39.95)
            self.assertTrue(14.05 <= z <= 16.95)
        chunks = chk.chunked(a, 250)
        self.assertEqual([len(c) for c in chunks], [250, 150])


BOSS_SIDE = "silicone-mold-support-offset-keys-boss-side"  # geometry and key notes only
KEYS_BUILD = "silicone-mold-support-offset-keys-build"  # also pins host_calls
REFUSAL = "silicone-mold-support-offset-thin-wall-refused"
POUR = "silicone-mold-block-exposed-top-floor"  # exists for its pour path and vents


class _FakeCli:
    """Answers `plugin test` and `run` as the CLI does, in place of `subprocess.run`."""

    def __init__(
        self, part: str, statuses: dict[str, str], write_designs: bool = True, exit_code: int | None = None, answered: bool = True
    ) -> None:
        self.part = part
        self.statuses = statuses
        self.write_designs = write_designs
        self.exit_code = exit_code
        self.answered = answered  # False: `inspect.classify_points` comes back empty

    def __call__(self, cmd, **kwargs):
        if cmd[1] == "plugin":
            out = Path(cmd[cmd.index("--out") + 1])
            out.mkdir(parents=True, exist_ok=True)
            cases = []
            for name, status in self.statuses.items():
                if self.write_designs:
                    (out / f"{name}.sc").write_bytes(b"sc")
                case = {"name": name, "status": status}
                if status == "failed":
                    case["message"] = "reply.result.vents is 2, and the test expects 3"
                cases.append(case)
            code = 1 if "failed" in self.statuses.values() else 0
            if self.exit_code is not None:
                code = self.exit_code
            return subprocess.CompletedProcess(cmd, code, json.dumps({"cases": cases}), "")
        commands = json.loads(Path(cmd[2]).read_text(encoding="utf-8"))["commands"]
        return subprocess.CompletedProcess(cmd, 0, json.dumps([self.answer(c) for c in commands]), "")

    def answer(self, command):
        if command["command"] == "inspect.measure":
            box = {"min": [0, 0, 0], "max": [30, 20, 10]}
            volumes = {self.part: chk.ANALYTIC_PART_VOLUMES[self.part], "Silicone": 1000.0, "Mold top": 5.0, "Mold bottom": 5.0}
            return {"bodies": [{"name": n, "volume_mm3": v, "closed": True, "bbox": box} for n, v in volumes.items()]}
        if command["command"] == "inspect.interference":
            return {"count": 0, "budget_exceeded": False, "truncated": False, "unchecked": []}
        assert command["command"] == "inspect.classify_points", command
        inside = 3 if command["params"]["body"] == "Mold bottom" else 0
        points = command["params"]["points"] if self.answered else []
        return {"results": [{"class": "inside" if i < inside else "outside"} for i in range(len(points))]}


class RunTests(unittest.TestCase):
    """`main` end to end, with the CLI faked."""

    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.pkg = self.root / "pkg"
        self.tests = self.root / "tests"
        self.pkg.mkdir()
        self.tests.mkdir()
        manifest = {"runtime": {"entries": [{"name": "silicone-mold"}]}}
        (self.pkg / "plugin.json").write_text(json.dumps(manifest), encoding="utf-8")
        (self.pkg / "plugin.wasm").write_bytes(b"wasm")
        (self.tests / "block.sc").write_bytes(b"sc")

    def fixture(self, name: str, result: dict | None = None, model: dict | None = None) -> None:
        part = next(c.part for c in chk.CASES if c.name == name)
        total = chk.ANALYTIC_PART_VOLUMES[part] + 1010.0
        expect = {"error": "invalid_input", "message": "too thin"}
        if result is not None:
            pins = {"body_count": 4, "total": {"volume_mm3": total}} if model is None else model
            expect = {"reply": {"result": result}, "model": pins}
        case = {"entry": "silicone-mold", "design": "block.sc", "params": {}, "expect": expect}
        (self.tests / f"{name}.json").write_text(json.dumps(case), encoding="utf-8")

    def run_main(self, name: str, fake, *extra: str) -> tuple[int, dict]:
        out = io.StringIO()
        argv = ["--cli", "fake", "--pkg", str(self.pkg), "--tests-dir", str(self.tests), "--case", name, "--json", *extra]
        with mock.patch.object(chk.subprocess, "run", fake), contextlib.redirect_stdout(out):
            code = chk.main(argv)
        payload = json.loads(out.getvalue())
        return code, {**payload, "by_name": {r["name"]: r for r in payload["results"]}}

    FULL = {"summary": "a 5 mm silicone layer (1.0 ml, about 1 g to mix).", "notes": []}

    def test_a_case_plugin_test_passed_passes(self) -> None:
        self.fixture(BOSS_SIDE, self.FULL)
        code, payload = self.run_main(BOSS_SIDE, _FakeCli("Stepped", {BOSS_SIDE: "passed"}))
        case = payload["by_name"][BOSS_SIDE]
        self.assertEqual((code, case["status"], case["skips"], case["failures"]), (0, "PASS", [], []))

    def test_a_case_plugin_test_failed_fails_with_its_reply_checks(self) -> None:
        self.fixture(BOSS_SIDE, self.FULL)
        code, payload = self.run_main(BOSS_SIDE, _FakeCli("Stepped", {BOSS_SIDE: "failed"}))
        case = payload["by_name"][BOSS_SIDE]
        self.assertEqual((code, case["status"], payload["passed"]), (1, "FAIL", 0))
        self.assertIn("reply.result.vents is 2", " ".join(case["failures"]))

    def test_a_case_missing_from_the_report_fails(self) -> None:
        self.fixture(BOSS_SIDE, self.FULL)
        code, payload = self.run_main(BOSS_SIDE, _FakeCli("Stepped", {}))
        self.assertEqual((code, payload["by_name"][BOSS_SIDE]["status"]), (1, "FAIL"))

    def test_what_the_fixture_does_not_expect_is_skipped(self) -> None:
        self.fixture(BOSS_SIDE, {"summary": self.FULL["summary"]})
        _, payload = self.run_main(BOSS_SIDE, _FakeCli("Stepped", {BOSS_SIDE: "passed"}))
        skips = " | ".join(payload["by_name"][BOSS_SIDE]["skips"])
        self.assertIn("speck note", skips)
        self.assertIn("key-left-out note", skips)
        self.assertEqual(payload["skipped_checks"], 2)

    def test_host_calls_are_checked_on_a_verified_fixture(self) -> None:
        self.fixture(KEYS_BUILD, {**self.FULL, "host_calls": 49})
        code, payload = self.run_main(KEYS_BUILD, _FakeCli("Block", {KEYS_BUILD: "passed"}))
        self.assertEqual(code, 1)
        self.assertIn("host_calls=49", " ".join(payload["by_name"][KEYS_BUILD]["failures"]))

    def test_a_design_left_by_an_earlier_run_is_not_checked_again(self) -> None:
        self.fixture(BOSS_SIDE, self.FULL)
        work = self.root / "work"
        (work / "out").mkdir(parents=True)
        (work / "out" / f"{BOSS_SIDE}.sc").write_bytes(b"old")
        fake = _FakeCli("Stepped", {BOSS_SIDE: "failed"}, write_designs=False)
        _, payload = self.run_main(BOSS_SIDE, fake, "--work-dir", str(work))
        self.assertIn("saved design missing", " ".join(payload["by_name"][BOSS_SIDE]["failures"]))

    def test_designs_dir_does_not_pass_a_refusal_it_did_not_run(self) -> None:
        self.fixture(REFUSAL)
        code, payload = self.run_main(REFUSAL, _FakeCli("Block", {}), "--designs-dir", str(self.root))
        self.assertEqual(payload["by_name"][REFUSAL]["status"], "SKIP")
        self.assertEqual((code, payload["passed"], payload["failed"], payload["skipped"]), (0, 0, 0, 1))

    def test_designs_dir_skips_the_reply_checks(self) -> None:
        self.fixture(KEYS_BUILD, {**self.FULL, "host_calls": 49})
        (self.root / f"{KEYS_BUILD}.sc").write_bytes(b"sc")
        _, payload = self.run_main(KEYS_BUILD, _FakeCli("Block", {}), "--designs-dir", str(self.root))
        case = payload["by_name"][KEYS_BUILD]
        self.assertEqual(case["failures"], [])
        skips = " | ".join(case["skips"])
        for check in ("speck note", "silicone volume", "key-left-out note", "host_calls"):
            self.assertIn(check, skips)

    def test_a_fixture_without_the_pour_hole_fails(self) -> None:
        for result in (self.FULL, {**self.FULL, "pour_hole": {"diameter": 10.0}}):
            self.fixture(POUR, result)
            (self.root / f"{POUR}.sc").write_bytes(b"sc")
            for extra in ((), ("--designs-dir", str(self.root))):
                with self.subTest(result=result, extra=extra[:1]):
                    code, payload = self.run_main(POUR, _FakeCli("Block", {POUR: "passed"}), *extra)
                    case = payload["by_name"][POUR]
                    self.assertEqual((code, case["status"]), (1, "FAIL"))
                    self.assertIn("must pin pour_hole.at", " ".join(case["failures"]))

    def test_a_refusal_follows_plugin_test(self) -> None:
        self.fixture(REFUSAL)
        for verdict, expected in (("passed", (0, "PASS", 1)), ("failed", (1, "FAIL", 0))):
            with self.subTest(verdict=verdict):
                code, payload = self.run_main(REFUSAL, _FakeCli("Block", {REFUSAL: verdict}))
                self.assertEqual((code, payload["by_name"][REFUSAL]["status"], payload["passed"]), expected)

    def test_a_refusal_whose_fixture_expects_no_error_fails(self) -> None:
        self.fixture(REFUSAL, self.FULL)  # plugin test passes it when the input is accepted
        for extra in ((), ("--designs-dir", str(self.root))):
            with self.subTest(extra=extra[:1]):
                code, payload = self.run_main(REFUSAL, _FakeCli("Block", {REFUSAL: "passed"}), *extra)
                case = payload["by_name"][REFUSAL]
                self.assertEqual((code, case["status"]), (1, "FAIL"))
                self.assertIn("expects no error", " ".join(case["failures"]))

    def test_a_model_value_the_fixture_does_not_pin_is_skipped(self) -> None:
        total = chk.ANALYTIC_PART_VOLUMES["Stepped"] + 1010.0
        for model, missing in (
            ({"total": {"volume_mm3": total}}, ["body_count"]),
            ({"body_count": 4}, ["total volume"]),
            ({}, ["body_count", "total volume"]),
        ):
            with self.subTest(model=model):
                self.fixture(BOSS_SIDE, self.FULL, model)
                _, payload = self.run_main(BOSS_SIDE, _FakeCli("Stepped", {BOSS_SIDE: "passed"}))
                skips = payload["by_name"][BOSS_SIDE]["skips"]
                self.assertEqual([s.split(":")[0] for s in skips], missing)

    def test_a_probe_that_fails_keeps_what_the_case_already_had(self) -> None:
        self.fixture(KEYS_BUILD, {"summary": self.FULL["summary"], "host_calls": 48})
        for verdict, skipped in (("passed", 2), ("failed", 0)):
            with self.subTest(verdict=verdict):
                fake = _FakeCli("Block", {KEYS_BUILD: verdict}, answered=False)
                _, payload = self.run_main(KEYS_BUILD, fake)
                case = payload["by_name"][KEYS_BUILD]
                failures = " | ".join(case["failures"])
                self.assertIn("classify_points", failures)
                self.assertEqual("reply.result.vents is 2" in failures, verdict == "failed")
                self.assertEqual((len(case["skips"]), payload["skipped_checks"]), (skipped, skipped))

    def test_a_failure_outside_the_selected_cases_is_not_counted_as_a_case(self) -> None:
        self.fixture(BOSS_SIDE, self.FULL)
        for fake, said in (
            (_FakeCli("Stepped", {BOSS_SIDE: "passed", "other (defaults)": "failed"}), "other (defaults)"),
            (_FakeCli("Stepped", {BOSS_SIDE: "passed"}, exit_code=1), "without naming a failed case"),
        ):
            with self.subTest(said=said):
                code, payload = self.run_main(BOSS_SIDE, fake)
                counts = tuple(payload[k] for k in ("total", "passed", "failed", "skipped"))
                self.assertEqual((code, payload["ok"], counts), (1, False, (1, 1, 0, 0)))
                self.assertIn(said, " ".join(payload["suite_failures"]))
                out = io.StringIO()
                argv = ["--cli", "fake", "--pkg", str(self.pkg), "--tests-dir", str(self.tests), "--case", BOSS_SIDE]
                with mock.patch.object(chk.subprocess, "run", fake), contextlib.redirect_stdout(out):
                    self.assertEqual(chk.main(argv), 1)
                text = out.getvalue()
                self.assertIn("[FAIL] plugin-test (suite)", text)
                self.assertIn(said, text)
                summary = text.strip().splitlines()[-1]
                self.assertIn("1 cases: 1 passed, 0 failed", summary)
                self.assertIn("plugin test also failed outside these cases", summary)


class SplitSiliconeNoteTests(unittest.TestCase):
    def test_a_skipped_note_check_reports_no_values(self) -> None:
        spec = chk.CaseSpec("cup", "split-silicone", "Cup", expect_split_silicone=True)
        res = chk.CaseResult(spec.name, spec.group)
        mesh = [{"positions": [], "triangles": []}]
        with mock.patch.object(chk, "run_cli_commands", lambda *a: mesh):
            chk.check_split_silicone(spec, "cli", Path("x.sc"), chk.Reply({}, chk.NOT_RUN), {"Silicone": {"shells": 2}}, Path("."), res)
        notes = " | ".join(res.notes)
        self.assertIn("kernel.shells=2", notes)
        self.assertNotIn("None", notes)


class CliFailureTests(unittest.TestCase):
    def run_main(self, *argv: str) -> tuple[int, str]:
        err = io.StringIO()
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
            code = chk.main(list(argv))
        return code, err.getvalue()

    def one_error_line(self, *argv: str) -> str:
        code, err = self.run_main(*argv)
        self.assertNotEqual(code, 0)
        self.assertEqual(len(err.strip().splitlines()), 1, err)
        self.assertTrue(err.startswith("ERROR: "), err)
        return err

    def test_a_missing_cli_is_one_line(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            # --designs-dir goes straight to `run`; without it the first call is `plugin test`.
            err = self.one_error_line("--cli", "no-such-solidcraft-cli", "--designs-dir", tmp, "--case", BOSS_SIDE)
        self.assertIn("no-such-solidcraft-cli", err)

    def test_a_cli_that_fails_is_one_line(self) -> None:
        def fail(cmd, **kwargs):
            return subprocess.CompletedProcess(cmd, 3, "", "error: something broke\nusage:\n  many lines\n")

        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(chk.subprocess, "run", fail):
            pkg = Path(tmp)
            (pkg / "plugin.json").write_text((TOOLS_DIR.parent / "plugin.json").read_text(encoding="utf-8"), encoding="utf-8")
            (pkg / "plugin.wasm").write_bytes(b"wasm")
            for extra in (["--pkg", tmp], ["--designs-dir", tmp]):
                with self.subTest(extra=extra[0]):
                    self.assertIn("something broke", self.one_error_line("--cli", "bad", "--case", BOSS_SIDE, *extra))


if __name__ == "__main__":
    unittest.main()
