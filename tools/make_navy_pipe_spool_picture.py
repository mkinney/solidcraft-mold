#!/usr/bin/env python3
"""Draws docs/navy-pipe-spool.png from tests/navy-pipe-spool.sc: the mold opened, every body
labelled, and the warning under it. Needs solidcraft-cli on the PATH and Pillow."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

sys.dont_write_bytecode = True  # no __pycache__ beside the tools
import make_navy_pipe_spool as spool

ROOT = Path(__file__).resolve().parent.parent
CAPTION = [
    "NOT READY TO POUR: no sprue, runner, gates, risers or vents.",
    "For learning the parts of a sand mold.",
]


def main():
    out = ROOT / "docs/navy-pipe-spool.png"
    camera = {"target": [0, -60, 0], "yaw": 0, "pitch": 1.05, "distance": 1900}
    # For the picture only: the cope is turned over and set down beside the drag.
    open_up = spool.command(
        "solid.move",
        bodies=["Cope sand", "Cope flask"],
        axis=[1, 0, 0],
        angle="180 deg",
        origin=[0, 0, 0],
        translate=[spool.mm(-19), 0, 0],
    )
    with tempfile.TemporaryDirectory() as tmp:
        script = Path(tmp) / "open.json"
        script.write_text(json.dumps({"commands": [open_up]}))
        args = ["solidcraft-cli", "snapshot", str(script), "--in", str(ROOT / "tests/navy-pipe-spool.sc")]
        args += ["--out", str(out), "--camera", json.dumps(camera), "--labels", "bodies"]
        args += ["--no-grid", "--no-axes", "--width", "1600", "--height", "1100"]
        subprocess.run(args, check=True, stdout=subprocess.DEVNULL)
    shot = Image.open(out).convert("RGB").crop((260, 300, 1290, 830))
    picture = Image.new("RGB", (shot.width, shot.height + 100), "white")
    picture.paste(shot, (0, 0))
    draw = ImageDraw.Draw(picture)
    font = ImageFont.load_default(size=30)
    for i, line in enumerate(CAPTION):
        draw.text((shot.width / 2, shot.height + 30 + 40 * i), line, fill="black", anchor="mm", font=font)
    picture.save(out, optimize=True)


if __name__ == "__main__":
    main()
