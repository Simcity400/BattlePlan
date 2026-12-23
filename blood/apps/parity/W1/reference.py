"""Builds the Rust side of this comparison from the crates of this checkout and runs it (Python 3.11+).

It writes for each part OUT/PART.draws, the numbers that make the inputs, and OUT/PART.rust, the answers.

    python tools/cargo.py --local build --release -p widget-data -p widget-core -p widget-frame
    python blood/apps/parity/W1/reference.py OUT [PART ..]
"""
import os
from pathlib import Path
import subprocess
import sys
import tomllib

here = Path(__file__).resolve().parent
root = here.parents[3]
out = Path(sys.argv[1]).resolve()
build = root / "target" / "release" / "build"
out.mkdir(parents=True, exist_ok=True)
arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]


def newest(crate):
    name = crate.replace("-", "_")
    found = [*build.glob(f"{crate}/*/out/lib{name}-*.rlib")]
    if not found:
        sys.exit(f"{crate} is not built: see the head of this file")
    return max(found, key=lambda path: path.stat().st_mtime).as_posix()


for crate in ["widget-data", "widget-core", "widget-frame", "scene-marks", "scene-style", "scene-controls", "unheld"]:
    arguments += ["--extern", f"{crate.replace('-', '_')}={newest(crate)}"]
(out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
program = out / ("reference.exe" if os.name == "nt" else "reference")
linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(here / "reference.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
subprocess.run([str(program), str(out), *sys.argv[2:]], check=True)
