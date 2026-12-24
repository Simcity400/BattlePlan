"""Builds the program of the folder reference beside the Rust app's own crates on Boat.

    python blood/apps/parity/M11/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets the folder as the example m11 of viewer-window-host,
and two functions that only the crate itself calls become public.
OUT gets m11.exe and the DLLs beside it.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
examples = tree / "crates/viewer-window-host/examples"
shutil.rmtree(examples, ignore_errors=True)
shutil.copytree(Path(__file__).with_name("reference"), examples / "m11")
manifest = tree / "crates/viewer-window-host/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = "engine-executable viewer-runtime"
    manifest.write_text(text + "\n[dev-dependencies]\n" + "".join(f'{name} = {{ path = "../{name}" }}\n' for name in names.split()), encoding="utf-8", newline="\n")
lifecycle = tree / "crates/viewer-native-gui/src/native_gui/lifecycle.rs"
text = lifecycle.read_text(encoding="utf-8")
for name in ("construct_in", "initial_for_build"):
    text = text.replace(f"pub(crate) fn {name}(", f"pub fn {name}(")
lifecycle.write_text(text, encoding="utf-8", newline="\n")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-window-host", "--example", "m11", "--out", str(out)], cwd=tree, check=True)
