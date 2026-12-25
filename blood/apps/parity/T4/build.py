"""Builds the Rust app that `perf/gate.py` times, on Boat, as it is released (profile release-lto).

    python blood/apps/parity/T4/build.py CHECKOUT FOLDER_FOR_THE_PROGRAM

CHECKOUT is a worktree of the branch blood/T4-reference: the reference commit 19f46a0997 and, beside what the app does, `dev pace`
(crates/app-runtime/src/pace.rs), the waits and the work aside that it tells the harness of (crates/pace-clock), and nothing else. Both apps
have to hold the same clock, so the harness is laid in anew from blood/pkg/pace/native; what is different then belongs on that branch.
"""
from pathlib import Path
import shutil
import subprocess
import sys

NATIVE = Path(__file__).resolve().parents[3] / "pkg" / "pace" / "native"

if len(sys.argv) != 3:
    sys.exit(__doc__)
checkout, out = (Path(word).resolve() for word in sys.argv[1:])
crate = checkout / "crates" / "pace-clock"
if not crate.is_dir():
    sys.exit(f"{checkout} is no worktree of the branch blood/T4-reference")
for name in ("pace.c", "pace.h"):
    shutil.copyfile(NATIVE / name, crate / "native" / name)
out.mkdir(parents=True, exist_ok=True)
subprocess.run([sys.executable, "tools/boat.py", "build", "--profile", "release-lto", "-p", "app-shell", "--bin", "battleplan", "--out", str(out)], cwd=checkout, check=True)
changed = subprocess.run(["git", "status", "--porcelain", "--", "crates/pace-clock/native"], cwd=checkout, capture_output=True, text=True, check=True).stdout.strip()
if changed:
    print(f"the harness on the branch is an older one, commit it there:\n{changed}")
