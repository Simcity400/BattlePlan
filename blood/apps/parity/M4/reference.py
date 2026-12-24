"""Builds the programs of the folder reference beside the Rust app's own crates on Boat.

    python blood/apps/parity/M4/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets the folder as the example m4 of viewer-playback. OUT gets m4.exe.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
examples = tree / "crates/viewer-playback/examples"
shutil.rmtree(examples, ignore_errors=True)
shutil.copytree(Path(__file__).with_name("reference"), examples / "m4")
manifest = tree / "crates/viewer-playback/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = "content-reader-key-names replay-combat content-reader-unit-path dashboard-tables replay replay-derive viewer-runtime viewer-unit-reads viewer-unit-history"
    manifest.write_text(text + "\n[dev-dependencies]\n" + "".join(f'{name} = {{ path = "../{name}" }}\n' for name in names.split()), encoding="utf-8", newline="\n")
sys.exit(subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-playback", "--example", "m4", "--out", str(out)], cwd=tree).returncode)
