"""Builds the Rust side of this comparison from the crates of this checkout and runs it (Python 3.11+).

It writes for each part OUT/PART.draws, the numbers that make the inputs, and OUT/PART.rust, the answers; those of an
earlier run are deleted first. The keys go in the order in which pkg/game/values/key.blood lists them; the Rust side stops
when that is not egui's whole list.

    python tools/cargo.py --local build --release -p game-model -p game-air -p game-land -p game-fuel -p map-keys \
        -p weather-period -p timeline -p playback-clock -p unheld -p platform -p engine-reference-values
    python blood/apps/parity/B1/reference.py OUT
"""
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

import compare
import constants

here = Path(__file__).resolve().parent
root = here.parents[3]
out = compare.emptied(sys.argv[1], "draws", "rust", "blood")
build = root / "target" / "release" / "build"
out.mkdir(parents=True, exist_ok=True)
arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]


def newest(crate):
    name = crate.replace("-", "_")
    found = [*build.glob(f"{crate}/*/out/lib{name}-*.rlib")]
    if not found:
        sys.exit(f"{crate} is not built: see the head of this file")
    return max(found, key=lambda path: path.stat().st_mtime).as_posix()


for crate in ["game-base", "game-values", "game-model", "game-air", "game-land", "game-fuel", "map-keys", "weather-period", "timeline", "playback-clock", "unheld", "platform", "engine-reference-values", "egui"]:
    arguments += ["--extern", f"{crate.replace('-', '_')}={newest(crate)}"]
keys = re.search(r"pub enum Key \{(.*?)\}", (root / "blood/pkg/game/values/key.blood").read_text(encoding="utf-8"), re.S).group(1)
(out / "keys.txt").write_text("\n".join(re.findall(r"\w+", keys)), encoding="utf-8")
(out / "constants.rs").write_text("{\n" + constants.rust_lines() + "}\n", encoding="utf-8")
(out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
program = out / ("reference.exe" if os.name == "nt" else "reference")
linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(here / "reference.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True, env={**os.environ, "EGUI_KEYS": str(out / "keys.txt"), "CONSTANTS": str(out / "constants.rs")})
subprocess.run([str(program), str(out)], check=True)
