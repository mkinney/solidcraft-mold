#!/usr/bin/env python3
"""Checks "Check the part first" with real installs of MoldCraft and Moldability (#16).

`solidcraft-cli plugin test` installs only the plugin under test, so the cases in tests/ can only show
MoldCraft without Moldability. This installs both in a scratch folder, with settings of its own, and
runs: missing, not approved, older, ready but no folder, a wrong folder, approved with the issue's
three parts, the same check in the build tools (and that the molds are the same with and without
it), molds whose parting, insert or filled hollow frees what Moldability sees held on the bare part
(and those that really hold, down to a 0.5 mm bead: their halves are opened in steps
and what they share with the part is measured), plates with so many holes that Moldability would run out of the fuel
SolidCraft allows it (it is not asked), a Moldability that fails all the same (a copy with a small limit), Moldability
taken away again, and a folder that no longer works. Each
reply's count of host calls is compared with SolidCraft's own.

    python3 tools/moldability_check.py MOLDABILITY.zip OLDER.zip [solidcraft-cli]

after scripts/build.sh. MOLDABILITY.zip needs the entry `check-part` (0.3.8 or newer); OLDER.zip is a release
without it, such as 0.3.7. Nothing outside the scratch folder is read or changed.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
PACKAGE = os.path.join(ROOT, "dist", "solidcraft-mold")
bad = 0


def expect(what, ok, got=None):
    global bad
    bad += not ok
    print(("ok    " if ok else "WRONG ") + what + ("" if ok else f": {json.dumps(got)[:1500]}"))


class Lab:
    """A plugins folder and a settings folder, thrown away at the end."""

    def __init__(self, cli, top, name, mold, groups=("plugin",)):
        self.cli, self.dir = cli, os.path.join(top, name)
        self.plugins = os.path.join(self.dir, "plugins")
        os.makedirs(self.plugins)
        self.env = dict(os.environ, SOLIDCRAFT_SETTINGS_DIR=os.path.join(self.dir, "settings"))
        self.hash = self.install(mold, {"command_groups": list(groups), "folders": []})

    def exec(self, command, args, design=None, save=None):
        a = [self.cli, "--plugins-dir", self.plugins, "--keep-plugin-approvals", "exec"]
        a += (["--in", design] if design else []) + (["--save", save] if save else [])
        r = subprocess.run(a + [command, json.dumps(args)], capture_output=True, text=True, env=self.env, timeout=900)
        try:
            out = json.loads(r.stdout)
        except ValueError:
            out = None
        return r.returncode, out, r.stderr.strip()

    def install(self, path, approve=None):
        rc, dry, err = self.exec("plugin.install", {"path": path, "dry_run": True})
        assert rc == 0, err
        args = {"path": path, "approval": dry["approval"], "archive": dry["archive"], "replace": True}
        if approve is not None:
            args["approve"] = approve
        rc, _, err = self.exec("plugin.install", args)
        assert rc == 0, err
        return dry["approval"]

    def moldability(self, path):
        """Approved with its memory alone: the check needs no command group and no folder."""
        return self.install(path, {"command_groups": [], "folders": [], "memory_mib": 512})

    def kept(self, **change):
        """What MoldCraft keeps in its user settings, changed first if asked to."""
        path = os.path.join(self.env["SOLIDCRAFT_SETTINGS_DIR"], "plugin-user-data", "solidcraft-mold.json")
        with open(path) as f:
            text = f.read()
        for old, new in change.values():
            text = text.replace(old, new)
        if change:
            with open(path, "w") as f:
                f.write(text)
        return text

    @property
    def folder(self):
        return os.path.join(self.plugins, "moldability")

    def run(self, entry, design, save=None, **params):
        """The entry's reply, or a text with the error that ended the run."""
        path = os.path.join(self.plugins, "solidcraft-mold")
        args = {"path": path, "approval": self.hash, "entry": entry, "params": params, "named": True}
        rc, out, err = self.exec("plugin.run", args, os.path.join(ROOT, "tests", design + ".sc"), save)
        if rc or not out:
            return err
        r = out["result"]
        r["_calls"] = out["usage"]["host_calls"]
        # SolidCraft also counts reading and writing the settings, at most twice in a run.
        if "moldability" in r and not 0 <= r["_calls"] - r.get("host_calls", r["_calls"]) <= 2:
            expect(f"{entry} on {design} counts its host calls as SolidCraft does", False, [r["host_calls"], r["_calls"]])
        return r


class Session:
    """Runs one after another in one session, as in the app: `plugin.last_failure` lasts as long as it."""

    def __init__(self, lab, design):
        self.lab, self.n = lab, 0
        a = [lab.cli, "--plugins-dir", lab.plugins, "--keep-plugin-approvals", "mcp", "--headless"]
        a += ["--in", os.path.join(ROOT, "tests", design + ".sc")]
        self.p = subprocess.Popen(a, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=lab.env)
        info = {"name": "moldability-check", "version": "1"}
        self.ask("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": info})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.p.kill()
        self.p.wait()

    def send(self, message):
        self.p.stdin.write(json.dumps(message) + "\n")
        self.p.stdin.flush()

    def ask(self, method, params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        while True:
            r = json.loads(self.p.stdout.readline())
            if r.get("id") == self.n:
                return r["result"]

    def run(self, entry, **params):
        """As Lab.run, on what the runs before left in the design."""
        path = os.path.join(self.lab.plugins, "solidcraft-mold")
        args = {"path": path, "approval": self.lab.hash, "entry": entry, "params": {"body": ["Body1"], **params}, "named": True}
        r = self.ask("tools/call", {"name": "call_command", "arguments": {"id": "plugin.run", "params": args}})
        text = r["content"][0]["text"]
        return text if r.get("isError") else json.loads(text)["result"]


def zipped(folder, out):
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for root, dirs, files in os.walk(folder):
            if root == folder:
                dirs[:] = [d for d in dirs if d != "tests"]
            for f in files:
                z.write(os.path.join(root, f), os.path.relpath(os.path.join(root, f), folder))
    return out


def tight(path, out, fuel):
    """A copy of a plugin's zip that may use only so much fuel: one that fails on any part."""
    with zipfile.ZipFile(path) as old, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for name in old.namelist():
            data = old.read(name)
            if os.path.basename(name) == "plugin.json":
                manifest = json.loads(data)
                manifest["runtime"]["limits"]["fuel"] = fuel
                data = json.dumps(manifest).encode()
            z.writestr(name, data)
    return out


def holed(cli, top, n, deep=8, hole=6, pitch=10):
    """A plate 6 mm thick with n x n holes, not kept in tests/."""
    size, first = n * pitch, -(n - 1) * pitch / 2
    script = [
        {"command": "solid.box", "params": {"length": size, "width": size, "height": 6, "corner": [-size / 2, -size / 2, 0], "body_name": "Plate"}},
        {"command": "solid.cylinder", "params": {"diameter": hole, "height": deep, "base": [first, first, 7 - deep], "axis": "Z", "operation": "cut", "targets": ["Plate"], "name": "Hole"}},
        {"command": "solid.pattern.rectangular", "params": {"features": ["Hole"], "dir1": [1, 0, 0], "count1": n, "spacing1": pitch, "dir2": [0, 1, 0], "count2": n, "spacing2": pitch}},
    ]
    path = os.path.join(top, f"holed-{n}-{deep}")
    with open(path + ".json", "w") as f:
        json.dump({"commands": script}, f)
    r = subprocess.run([cli, "run", path + ".json", "--save", path + ".sc", "--quiet"], capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return path


def severities(reply):
    return [f["severity"] for f in reply["findings"]] if isinstance(reply, dict) and "findings" in reply else reply


def bodies(cli, design):
    r = subprocess.run([cli, "eval", design], capture_output=True, text=True)
    out = json.loads(r.stdout)
    return [(b["name"], round(b["volume_mm3"], 3)) for b in out["bodies"]]


def shared(cli, design, pull="Z"):
    """The most (mm3) that a half of the mold saved in `design` shares with the rest but the other half and
    the side actions, while it is moved off along the pull in steps up to 45 mm."""
    halves = {"Mold top": 1, "Shell top": 1, "Cavity insert": 1, "Mold bottom": -1, "Shell bottom": -1, "Core insert": -1}
    names = [name for name, _ in bodies(cli, design)]
    rest = [n for n in names if n not in halves and not n.startswith(("Side action", "Lifter"))]
    most = 0
    for half in (n for n in names if n in halves):
        for step in (0.1, 0.3, 0.7, 1.5, 3, 6, 9, 12, 20, 30, 45):
            by = [halves[half] * step if axis == pull else 0 for axis in "XYZ"]
            script = [
                {"command": "solid.move", "params": {"bodies": [half], "translate": by}},
                {"command": "inspect.interference", "params": {"bodies": [half], "against": rest}},
            ]
            path = design + ".json"
            with open(path, "w") as f:
                json.dump({"commands": script}, f)
            r = subprocess.run([cli, "run", path, "--in", design, "--results"], capture_output=True, text=True)
            assert r.returncode == 0, r.stderr
            out = json.loads(r.stdout)
            out = (out if isinstance(out, list) else out["results"])[-1]
            out = out.get("result", out)
            assert not out.get("unchecked"), out
            most = max(most, sum(i.get("volume_mm3", 0) for i in out["interferences"]))
    return most


def undercuts(reply):
    found = reply["moldability"]["findings"] if isinstance(reply, dict) and "moldability" in reply else reply.get("findings", []) if isinstance(reply, dict) else []
    return [f for f in found if f["rule"] in ("MOLD-UNDERCUT", "MOLD-STRIP")]


def main():
    new, old = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    cli = sys.argv[3] if len(sys.argv) > 3 else "solidcraft-cli"
    top = tempfile.mkdtemp(prefix="moldcraft-check-")
    try:
        mold = zipped(PACKAGE, os.path.join(top, "moldcraft.zip"))
        lab = lambda name: Lab(cli, top, name, mold)
        status = lambda r: r.get("status") if isinstance(r, dict) else r
        box, thin, window = "box-straight-walls", "box-thin-walls", "box-side-window"

        a = lab("missing")
        r = a.run("check-part", box)
        expect("missing: a normal reply that says where to get it", status(r) == "missing" and "github.com" in r["summary"], r)

        a = Lab(cli, top, "may-not-run-plugins", mold, groups=())
        a.moldability(new)
        r = a.run("casting-mold", box)
        expect("MoldCraft may not run plugins: the tools work as before", isinstance(r, dict) and "moldability" not in r, r)

        a = lab("not-approved")
        a.install(new)
        r = a.run("check-part", box, moldability_folder=a.folder)
        expect("not approved: a normal reply", status(r) == "not_approved", r)

        a = lab("older")
        a.moldability(old)
        r = a.run("check-part", box, moldability_folder=a.folder)
        expect("older: a normal reply that says to update", status(r) == "older" and "update" in r["summary"], r)

        a = lab("installed")
        a.moldability(new)
        plain = {}
        for entry, design in (("casting-mold", box), ("injection-mold", window), ("injection-mold", thin), ("shell-mold", "block"), ("silicone-mold", box)):
            save = os.path.join(top, f"plain-{entry}-{design}.sc")
            r = a.run(entry, design, save)
            expect(f"{entry} on {design} before the button was used: as without Moldability", isinstance(r, dict) and "moldability" not in r, r)
            plain[entry, design] = (r, bodies(cli, save))
        r = a.run("check-part", box)
        expect("approved, no folder: a normal reply that asks for it", status(r) == "folder_needed", r)
        r = a.run("check-part", box, moldability_folder="/somewhere/else")
        expect("a folder that is not Moldability's: a normal reply", status(r) == "wrong_folder", r)
        r = a.run("check-part", "empty", moldability_folder=a.folder)
        expect("a design without a body: a normal reply", status(r) == "part", r)

        for design, worst, words in ((thin, "will_fail", "thinner than pp fills"), (box, "costly", "without enough draft"), (window, "will_fail", "cannot release")):
            r = a.run("check-part", design, moldability_folder=a.folder)
            ok = isinstance(r, dict) and r["checked"] is True and severities(r)[0] == worst and words in r["notes"][0]
            expect(f"{design}: {worst}, in plain words", ok, r)
            if ok:
                print("        " + r["summary"], *r["notes"], sep="\n        ")
                order = ["unsafe", "will_fail", "costly", "note"]
                expect("  worst first", severities(r) == sorted(severities(r), key=order.index), severities(r))
                expect("  the draft angles are said", r["draft_used"] == {"outside_deg": 0.5, "inside_deg": 1.0} and any("0.5° outside, 1° inside" in n for n in r["notes"]), r)
        r = a.run("check-part", box)
        expect("the folder is needed only once", isinstance(r, dict) and r["checked"] is True, r)

        for (entry, design), (before, made) in plain.items():
            save = os.path.join(top, f"checked-{entry}-{design}.sc")
            r = a.run(entry, design, save)
            ok = isinstance(r, dict) and r["moldability"]["checked"] and r["notes"][0].startswith("Moldability ")
            expect(f"{entry} on {design}: the findings come first in its notes", ok, r)
            if ok:
                print(f"        host calls {before['_calls']} -> {r['_calls']};", " | ".join(r["notes"][:2]))
                expect("  the bodies are the same as without the check", bodies(cli, save) == made, [bodies(cli, save), made])
        r = a.run("injection-mold", window)
        ok = isinstance(r, dict) and bool(r["side_actions"]) and r["undercuts"] == [] and severities(r["moldability"])[0] == "costly"
        expect("a window that a side action frees costs money, and is no failure", ok, r)
        r = a.run("injection-mold", window, side_actions=False)
        ok = isinstance(r, dict) and bool(r["undercuts"]) and severities(r["moldability"])[0] == "will_fail"
        expect("  without side actions it is one", ok, r)
        r = a.run("casting-mold", box, check_first=False)
        expect("the check turned off in a tool", isinstance(r, dict) and "moldability" not in r, r)

        # Moldability finds an undercut on the bare part with a flat parting; these molds have none
        # (each half was moved off its part in steps and shared nothing with it).
        free = [
            ("injection-mold", "knob-on-nut", {"body": ["Knob"], "insert": ["Nut"]}, "the insert fills"),
            ("shell-mold", "hollow-cube", {"keys": False, "bolts": False}, "hollow is filled"),
            ("casting-mold", "pawn", {"pull": "X"}, "disagree"),
            ("shell-mold", "pawn", {"pull": "X"}, "disagree"),
            ("injection-mold", "pawn", {"pull": "X", "parting": "widest"}, "disagree"),
            ("injection-mold", "tube", {}, "follows the outline"),
        ]
        for entry, design, params, why in free:
            r = a.run(entry, design, **params)
            under = undercuts(r)
            ok = bool(under) and all(f["severity"] == "note" and why in f["fix"] for f in under)
            expect(f"{entry} on {design}, which opens: Moldability's undercut is a note that says why", ok, r)
            expect("  its notes name no failure", ok and not any(n.startswith("Will fail") and "release" in n for n in r["notes"]), r)
        # Hooks smaller than MoldCraft's own survey can see: it reports no undercut, and the bottom half
        # shares the whole bead or clip with the part as it opens.
        held = [
            ("injection-mold", "lid-bead-0-8", 36),
            ("injection-mold", "lid-bead-0-5", 22.5),
            ("casting-mold", "lid-bead-0-5", 22.5),
            ("casting-mold", "lid-160-bead-1", 120),
            ("casting-mold", "box-200-clip", 20),
            ("casting-mold", "box-300-clip", 60),
            # (Moldability itself says that PP can be stripped off this one: costly.)
            ("injection-mold", "box-200-clip", 20),
        ]
        for entry, design, volume in held:
            save = os.path.join(top, f"held-{entry}-{design}.sc")
            r = a.run(entry, design, save, shrink=0)
            found = undercuts(r)
            strips = (entry, design) == ("injection-mold", "box-200-clip")
            says = "costly" if strips else "will_fail"
            expect(f"{entry} on {design}, which holds: {says}, as Moldability says", isinstance(r, dict) and r["undercuts"] == [] and bool(found) and all(f["severity"] == f["moldability_severity"] == says for f in found), r)
            most = shared(cli, save)
            expect(f"  measured: {most:.2f} mm3 shared", abs(most - volume) < 0.1, volume)
        for design in ("lid-bead-0-5", "lid-160-bead-1", "box-300-clip"):
            r = a.run("check-part", design)
            expect(f"the button on {design}: a failure", severities(r)[:1] == ["will_fail"], r)
        # Against a parting that follows the outline the inserts themselves are asked: which has the mold
        # round the clip? The core (parted over it), the cavity (under it), and that one laid out.
        for more in ({}, {"walls": "bottom"}, {"walls": "bottom", "lay_out": True}):
            save = os.path.join(top, "asked.sc")
            r = a.run("injection-mold", "box-300-clip", save, shrink=0, **more)
            found = undercuts(r)
            expect(f"injection-mold on box-300-clip {more or ''}: never less than Moldability says", bool(found) and all(f["severity"] == f["moldability_severity"] != "note" for f in found), r)
            if not more.get("lay_out"):
                most = shared(cli, save)
                expect(f"  measured: {most:.2f} mm3 shared (the parting dips round the clip)", most > 10, most)
        # And where the look can't tell, but no insert has mold there: the slides' price is all.
        for case in ("sensor-housing-injection-mold-with-a-slide", "box-three-side-windows-a-slide-each", "leaning-box-side-slot-slide-comes-out"):
            with open(os.path.join(ROOT, "tests", case + ".json")) as f:
                c = json.load(f)
            r = a.run("injection-mold", c["design"][:-3], **c.get("params", {}))
            found = undercuts(r)
            expect(f"{case}: it costs money, and is no failure", bool(found) and all(f["severity"] == "costly" for f in found) and r["undercuts"] == [], r)
        # A slide frees the hole in one wall; the bead inside the other has none.
        r = a.run("injection-mold", "box-side-hole-and-bead", shrink=0)
        found = sorted((round(f["near"][1]) > 0, f["severity"]) for f in undercuts(r))
        expect("a side action for a hole does not play down the bead beside it", isinstance(r, dict) and len(r["side_actions"]) == 1 and found == [(False, "will_fail"), (True, "costly")], r)
        # Two slides share a clip in the middle of a wall, and neither takes all that a column over it would trap.
        save = os.path.join(top, "clip.sc")
        r = a.run("injection-mold", "box-clip-two-slides", save, shrink=0)
        found = undercuts(r)
        expect("a clip that two slides take out costs money", isinstance(r, dict) and len(r["side_actions"]) == 2 and bool(found) and all(f["severity"] == "costly" and "side action" in f["fix"] for f in found), r)
        most = shared(cli, save)
        expect(f"  measured: {most:.2f} mm3 shared", most < 1, most)
        r = a.run("injection-mold", "box-clip-two-slides", side_actions=False)
        found = undercuts(r)
        expect("  without side actions it fails, and the advice is to turn them on", bool(found) and all(f["severity"] == "will_fail" and "turn on Side actions" in f["fix"] and "leave it to" not in f["fix"] for f in found), r)

        # Plates with holes: from 9 x 9 on Moldability would use more fuel than SolidCraft allows it, which ends
        # the run that asks. Each mold is made, and says in one line that the plate was not checked.
        for n, deep in ((9, 8), (10, 8), (12, 8), (12, 4)):
            plate = "plate-81-holes" if n == 9 else holed(cli, top, n, deep)
            for entry in ("casting-mold", "injection-mold", "shell-mold", "silicone-mold"):
                if n > 9 and entry == "silicone-mold":
                    continue
                more = {"part_wall": 1} if entry == "shell-mold" else {}
                off = a.run(entry, plate, check_first=False, **more)
                r = a.run(entry, plate, **more)
                said = status(r["moldability"]) if isinstance(r, dict) and "moldability" in r else r
                ok = said == "too_detailed" and "so detailed a part" in r["notes"][0] and r["moldability"]["findings"] == []
                # (A tool that refuses the part for a reason of its own does so with the check off too.)
                expect(f"{entry} on a plate with {n} x {n} holes{' 3 mm deep' if deep == 4 else ''}: made, and says it was not checked", ok or (isinstance(off, str) and off == r), r)
                if isinstance(off, str):
                    print("        the tool refuses it, with and without the check:", off[:200])
            r = a.run("check-part", plate)
            expect("  the button: a normal reply that says so", status(r) == "too_detailed" and r["checked"] is False and "Check a simpler copy" in r["summary"], r)
        # Parts that this run meshes only with the hollow filled, or with the insert in them.
        for entry, design, more in (("shell-mold", "float-hollow", {}), ("injection-mold", "handle-side-hole-with-a-grip", {"body": ["Grip"], "insert": ["Handle"], "insert_material": "plastic"})):
            r = a.run(entry, design, **more)
            expect(f"{entry} on {design}: made, and says it was not checked", isinstance(r, dict) and status(r["moldability"]) == "too_detailed", r)
        plate = holed(cli, top, 3)
        for entry in ("casting-mold", "injection-mold", "check-part"):
            r = a.run(entry, plate)
            expect(f"{entry} on a plate with 3 x 3 holes: checked", bool(r["checked"] is True if entry == "check-part" else r["moldability"]["checked"]) if isinstance(r, dict) else False, r)

        # Parted at the mark's underside, the top half has 0.6 mm of mold under the whole part.
        r = a.run("shell-mold", "taper-raised-mark", part_wall=0.5, parting="height", parting_height=0)
        ok = isinstance(r, dict) and r["undercuts"] == [] and severities(r["moldability"])[0] == "will_fail"
        expect("a mold that does hold, too shallow for its own survey: still a failure", ok, r)
        # A 1200 mm rod whose own survey finds the undercut: the note never says otherwise.
        r = a.run("shell-mold", "rod-1200-turned", part_wall=0.5, parting="height", parting_height=345)
        ok = isinstance(r, dict) and bool(r["undercuts"]) and severities(r["moldability"])[0] == "will_fail"
        expect("a mold that reports an undercut itself: Moldability's stays a failure", ok, r)
        r = a.run("check-part", "pawn", pull="X")
        expect("the button too: no failure for a part that opens", isinstance(r, dict) and r["checked"] and "will_fail" not in severities(r), r)

        r = a.run("injection-mold", box, parting="middle", shrink=2, pull="Y")
        ok = isinstance(r, dict) and r["moldability"]["pull"] == "+Y" and r["moldability"]["parting"] == [{"part": "Body1", "at": 0.0}]
        expect("the pull and the parting are the mold's, as a coordinate of the part", ok, r["moldability"] if isinstance(r, dict) else r)

        # A folder that does not work ends the run that tries it. The next one in the session knows.
        gone = a.folder.replace("plugins", "gone")
        asked = lambda r: status(r["moldability"]) if isinstance(r, dict) and "moldability" in r else status(r)
        with Session(a, box) as s:
            r = s.run("check-part", moldability_folder=gone)
            expect("a wrong folder typed in the button ends that run", isinstance(r, str) and "plugin.run" in r, r)
            r = s.run("casting-mold")
            expect("  and the next mold still uses the good one", asked(r) == "ready", r)
            s.run("check-part", moldability_folder=gone)
            r = s.run("check-part")
            expect("  and so does the button", isinstance(r, dict) and r["checked"] is True, r)
        for first in ("check-part", "casting-mold"):
            for between in (None, "sand-frames", "silicone-mold"):
                a.run("check-part", box, moldability_folder=a.folder)
                a.kept(folder=(a.folder, gone))
                with Session(a, box) as s:
                    r = s.run(first)
                    expect(f"the kept folder has moved: {first} ends with an error", isinstance(r, str) and "plugin.run" in r, r)
                    if between:
                        r = s.run(between)
                        expect(f"  then {between} works", isinstance(r, dict), r)
                    r = s.run(first)
                    wanted = "folder_needed" if first == "check-part" else None if between else "last_check_failed"
                    expect(f"  then {first} works", isinstance(r, dict) and asked(r) == wanted, r)
                r = a.run("casting-mold", box)
                expect("  and so do molds in a later session", isinstance(r, dict) and "moldability" not in r, r)
        r = a.run("check-part", box, moldability_folder=a.folder)
        expect("the folder given again works", isinstance(r, dict) and r["checked"] is True, r)

        # Moldability itself fails, on a part MoldCraft takes for easy: the folder is fine, and stays.
        small = tight(new, os.path.join(top, "tight.zip"), 50_000_000)
        for between in (None, "sand-frames"):
            a.moldability(new)
            r = a.run("check-part", box, moldability_folder=a.folder)
            expect("a part that was checked before", isinstance(r, dict) and r["checked"] is True, r)
            a.moldability(small)
            with Session(a, box) as s:
                r = s.run("casting-mold")
                expect("Moldability runs out of fuel all the same: that run ends", isinstance(r, str) and "Moldability: " in r and "fuel" in r, r)
                if between:
                    r = s.run(between)
                    expect(f"  then {between} works", isinstance(r, dict), r)
                r = s.run("casting-mold")
                expect("  then the mold is made, and says why the part was not checked", asked(r) == "moldability_stopped" and "folder is fine" in r["notes"][0], r)
            r = a.run("casting-mold", box)
            expect("  and in a later session", asked(r) == "moldability_stopped", r)
            r = a.run("check-part", box)
            expect("  and in the button", asked(r) == "moldability_stopped" and r["checked"] is False, r)
        with Session(a, box) as s:
            r = s.run("check-part", moldability_folder=a.folder)
            expect("  with the folder given again it is asked, and fails again", isinstance(r, str) and "fuel" in r, r)
            r = s.run("check-part")
            expect("  after which the button works, and the folder is still there", asked(r) == "moldability_stopped", r)
        a.moldability(new)
        r = a.run("casting-mold", "block")
        expect("another part is still checked", asked(r) == "ready", r)
        r = a.run("check-part", box, moldability_folder=a.folder)
        expect("a check that works takes the part off the list", isinstance(r, dict) and r["checked"] is True, r)
        r = a.run("casting-mold", box)
        expect("  and the tools ask about it again", asked(r) == "ready", r)

        a.exec("plugin.revoke", {"id": "moldability"})
        r = a.run("casting-mold", box)
        expect("approval taken back: the mold is made, with one line", isinstance(r, dict) and r["moldability"]["status"] == "not_approved", r)
        a.exec("plugin.remove", {"id": "moldability"})
        r = a.run("casting-mold", box)
        expect("Moldability removed: the mold is made, with one line", isinstance(r, dict) and r["moldability"]["status"] == "missing", r)
    finally:
        shutil.rmtree(top, ignore_errors=True)
    print("wrong:", bad)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
