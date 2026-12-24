"""Builds the programs of the folder reference beside the Rust app's own crates on Boat.

    python blood/apps/parity/M1/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit (branch blood-reference); it gets the folder as the example m1 of
viewer-playback, and its pictures may be copied back from the card. OUT gets m1.exe and the DLLs beside it.
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
gpu = tree / "crates/shader-pipeline/src/gpu.rs"
text = gpu.read_text(encoding="utf-8")
if "usage: usage | wgpu::TextureUsages::COPY_SRC" not in text:
    begin = text.index("pub fn texture_2d(")
    changed = text[begin:].replace("        usage,\n", "        usage: usage | wgpu::TextureUsages::COPY_SRC,\n", 1)
    assert changed != text[begin:], "texture_2d looks different: is TREE at the reference commit?"
    gpu.write_text(text[:begin] + changed, encoding="utf-8", newline="\n")
examples = tree / "crates/viewer-playback/examples"
shutil.rmtree(examples, ignore_errors=True)
shutil.copytree(Path(__file__).with_name("reference"), examples / "m1")
manifest = tree / "crates/viewer-playback/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = "content-reader-key-names content-reader-mesh dashboard-tables replay replay-derive viewer-runtime"
    manifest.write_text(text + "\n[dev-dependencies]\n" + "".join(f'{name} = {{ path = "../{name}" }}\n' for name in names.split()), encoding="utf-8", newline="\n")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-playback", "--example", "m1", "--out", str(out)], cwd=tree, check=True)
