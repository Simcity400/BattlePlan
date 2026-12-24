"""Builds the Rust side of the timing harness inside a checkout of the app at the reference commit, on Boat, and leaves the
checkout as it was. The harness itself is the file that the Blood side has: blood/pkg/pace/native/pace.c.

    python build.py CHECKOUT FOLDER_FOR_THE_PROGRAM
"""
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parents[3] / "pkg" / "pace" / "native"
checkout, out = (Path(word).resolve() for word in sys.argv[1:3])
crate, lock = checkout / "crates" / "z8-oracle", checkout / "Cargo.lock"
if subprocess.run(["git", "status", "--porcelain", "--", "crates", "Cargo.lock"], cwd=checkout, capture_output=True, text=True, check=True).stdout.strip():
    sys.exit(f"{checkout} has changes of its own in crates")
held = lock.read_bytes()
try:
    shutil.copytree(HERE, crate, ignore=shutil.ignore_patterns("build.py"))
    shutil.copytree(NATIVE, crate / "native")
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "z8-oracle", "--bin", "z8-oracle", "--out", str(out)], cwd=checkout, check=True)
finally:
    shutil.rmtree(crate, ignore_errors=True)
    lock.write_bytes(held)
