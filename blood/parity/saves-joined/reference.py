"""Builds the program that writes changed copies of a recording with the Rust app's own reader and writer, on Boat.

    python blood/parity/saves-joined/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets blood/parity/R4/script.rs and change.rs as one example of recording-writer.
OUT gets saves_change.exe; its commands stand above `main` in change.rs.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
here = Path(__file__).resolve().parent
example = tree / "crates/recording-writer/examples/saves_change"
example.mkdir(parents=True, exist_ok=True)
script = (here.parent / "R4/script.rs").read_text(encoding="utf-8")
(example / "main.rs").write_text("#![allow(dead_code)]\n" + script.replace("\nfn main() ->", "\nfn script_main() ->") + "\n" + (here / "change.rs").read_text(encoding="utf-8"), encoding="utf-8", newline="\n")
shutil.copyfile(here.parent / "R4/hours.rs", example / "hours.rs")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "recording-writer", "--example", "saves_change", "--out", str(out)], cwd=tree, check=True)
