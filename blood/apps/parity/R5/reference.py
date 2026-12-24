"""Builds columnar.rs beside the Rust app's own crates on Boat.

    python blood/apps/parity/R5/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit (branch blood-reference); it gets the file as an example of replay-live.
OUT gets columnar.exe. Made-up cases: columnar.exe writer|store|damage|records|branches|journals|given SEED COUNT FOLDER. Others:
columnar.exe grown ROWS SETS FOLDER, where ROWS holds the rows that unit R1 grew, and columnar.exe kept RECORDING HOURS FOLDER.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
examples = tree / "crates/replay-live/examples"
examples.mkdir(exist_ok=True)
shutil.copyfile(Path(__file__).with_name("columnar.rs"), examples / "columnar.rs")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "replay-live", "--example", "columnar", "--out", str(out)], cwd=tree, check=True)
