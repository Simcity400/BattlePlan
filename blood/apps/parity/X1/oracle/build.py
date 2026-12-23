"""Builds the Rust side of unit X1 inside a checkout of the app at the reference commit, and leaves the checkout as it was.

    python build.py CHECKOUT FOLDER_FOR_THE_PROGRAM
"""
import os
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
checkout, out = (Path(word).resolve() for word in sys.argv[1:3])
crate, contract = checkout / "crates" / "x1-oracle", checkout / "crates" / "viewer-gpu" / "src" / "gpu_contract.rs"
if subprocess.run(["git", "status", "--porcelain", "--", "crates", "Cargo.lock"], cwd=checkout, capture_output=True, text=True, check=True).stdout.strip():
    sys.exit(f"{checkout} has changes of its own in crates")
kept, lock = contract.read_bytes(), (checkout / "Cargo.lock").read_bytes()
try:
    shutil.copytree(HERE, crate, ignore=shutil.ignore_patterns("build.py"))
    # The rule for choosing a card is the app's own secret; only its door is opened here.
    opened = kept
    for name in (b"struct AdapterCandidate", b"fn choose_adapter"):
        assert opened.count(b"pub(crate) " + name) == 1
        opened = opened.replace(b"pub(crate) " + name, b"pub " + name)
    contract.write_bytes(opened)
    subprocess.run([sys.executable, "tools/cargo.py", "--local", "build", "--release", "-p", "x1-oracle"], cwd=checkout,
                   env={**os.environ, "CARGO_INCREMENTAL": "0"}, check=True)
    out.mkdir(parents=True, exist_ok=True)
    program = "x1-oracle.exe" if os.name == "nt" else "x1-oracle"
    shutil.copy2(checkout / "target" / "release" / program, out / program)
finally:
    shutil.rmtree(crate, ignore_errors=True)
    contract.write_bytes(kept)
    (checkout / "Cargo.lock").write_bytes(lock)
