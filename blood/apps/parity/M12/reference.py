"""Builds the programs of the folder reference beside the Rust app's own crates on Boat.

    python blood/apps/parity/M12/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit (branch blood-reference); it gets the folder as the example m12 of
viewer-window-host. OUT gets m12.exe and the DLLs beside it.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
examples = tree / "crates/viewer-window-host/examples"
shutil.rmtree(examples, ignore_errors=True)
shutil.copytree(Path(__file__).with_name("reference"), examples / "m12")
manifest = tree / "crates/viewer-window-host/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
names = "engine-executable viewer-counter-kit viewer-runtime viewer-tooltip"
if "viewer-counter-kit" not in text:
    manifest.write_text(text.split("\n[dev-dependencies]")[0] + "\n[dev-dependencies]\n" + "".join(f'{name} = {{ path = "../{name}" }}\n' for name in names.split()), encoding="utf-8", newline="\n")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-window-host", "--example", "m12", "--out", str(out)], cwd=tree, check=True)
