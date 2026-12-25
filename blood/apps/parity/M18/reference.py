"""Builds the Rust app's viewer with `--cards ASKS OUT` on Boat: every card of an hour in place of the picture.

    python blood/apps/parity/M18/reference.py TREE OUT

TREE: a worktree of the Rust app at c8bd4612a6 (branch blood-reference). It gets reference/cards.rs, which asks the app's own functions,
and what reference/access.patch opens to it. OUT gets viewer.exe and the DLLs beside it."""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
own = Path(__file__).resolve().with_name("reference")
subprocess.run(["git", "checkout", "-q", "--", "crates"], cwd=tree, check=True)
subprocess.run(["git", "apply", "--whitespace=nowarn", str(own / "access.patch")], cwd=tree, check=True)
shutil.copy(own / "cards.rs", tree / "crates/viewer/src/cards.rs")
sys.exit(subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-app", "--out", str(out)], cwd=tree).returncode)
