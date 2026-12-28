"""Asks a BattlePlan program for a picture of the map and one of a page through its command line, and holds two answers against each other.

usage: python stills.py draw PROGRAM OUT [--game GAME] [--user USER] [--recording FILE] [--hour DATE]
       python stills.py compare RUST OURS

`draw` writes OUT/map.png and OUT/page.png, with a data folder of its own (OUT/data) that holds the settings of a fresh profile, so nothing of the user's is read or written. Run it under a ticket
for the card, once with the Rust app's program and once with ours. `compare` says of each picture how many bytes differ and by how much, and writes OURS/NAME-difference.png. It ends with 0 only
when no channel of any pixel is more than 2 of 255 off, and with 1 also when a picture is missing.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[3]
PICTURES = {"map": ["--target", "map", "--camera", "2900,1500,600", "--size", "1280x720"], "page": ["--target", "page:overview", "--size", "1280x720"]}


def draw(given):
    out = given.out.resolve()
    folder = out / "data" / "BattlePlan"
    folder.mkdir(parents=True, exist_ok=True)
    fresh = json.loads((ROOT / "e2e/defaults.json").read_text(encoding="utf-8"))
    settings = fresh["settings"]
    settings["folders"].update(game=str(Path(given.game)), user=str(Path(given.user)))
    (folder / "settings.json").write_text(json.dumps({"version": 2, "document": settings}), encoding="utf-8")
    wrong = 0
    for name, words in PICTURES.items():
        began = time.monotonic()
        told = subprocess.run([str(given.program.resolve()), "render", str(given.recording), "--hour", given.hour, "--data", str(out / "data"), "--out", str(out / f"{name}.png"), "--overwrite", *words], capture_output=True, timeout=590)
        print(f"{name}: exit {told.returncode} after {time.monotonic() - began:.1f} s, {told.stdout.decode('utf-8', 'replace').strip()[:600]} {told.stderr.decode('utf-8', 'replace').strip()[:600]}")
        wrong += told.returncode != 0
    return 1 if wrong else 0


def compare(given):
    wrong = 0
    for name in PICTURES:
        files = [folder / f"{name}.png" for folder in (given.rust, given.ours)]
        if not all(file.is_file() for file in files):
            print(f"{name}: a picture is missing")
            wrong += 1
            continue
        rust, ours = (np.asarray(Image.open(file).convert("RGB")).astype(np.int16) for file in files)
        if rust.shape != ours.shape:
            print(f"{name}: {rust.shape} and {ours.shape}")
            wrong += 1
            continue
        apart = np.abs(rust - ours)
        pixels = apart.max(-1)
        print(f"{name}: {np.count_nonzero(pixels)} of {pixels.size} pixels differ, {np.count_nonzero(pixels > 2)} by more than 2, {np.count_nonzero(pixels > 16)} by more than 16, at most {pixels.max()}, {apart.mean():.4f} on average")
        Image.fromarray(np.clip(apart * 8, 0, 255).astype(np.uint8)).save(given.ours / f"{name}-difference.png")
        wrong += bool((pixels > 2).any())
    return 1 if wrong else 0


ask = argparse.ArgumentParser()
parts = ask.add_subparsers(required=True)
one = parts.add_parser("draw")
one.add_argument("program", type=Path)
one.add_argument("out", type=Path)
data = Path(os.environ.get("BATTLEPLAN_PARITY_DATA", "."))
one.add_argument("--game", default=str(data / "game"))
one.add_argument("--user", default=str(data / "stacks/campaign"))
one.add_argument("--recording", type=Path, default=data / "reference/inputs/long8.battleplan")
one.add_argument("--hour", default="1942.12.3.17")
one.set_defaults(run=draw)
two = parts.add_parser("compare")
two.add_argument("rust", type=Path)
two.add_argument("ours", type=Path)
two.set_defaults(run=compare)
if __name__ == "__main__":
    words = ask.parse_args()
    sys.exit(words.run(words))
