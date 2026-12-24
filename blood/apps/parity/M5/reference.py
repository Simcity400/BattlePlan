"""Builds the programs of the folder reference beside the Rust app's own crates on Boat.

    python blood/apps/parity/M5/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit (branch blood-reference). It gets the folder as the example m5 of
viewer-playback and what reference/access.py adds. OUT gets m5.exe and the DLLs beside it."""
from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).with_name("reference")))
import access

tree, out = map(Path, sys.argv[1:3])
access.open_up(tree / "crates")
examples = tree / "crates/viewer-playback/examples"
shutil.rmtree(examples, ignore_errors=True)
shutil.copytree(Path(__file__).with_name("reference"), examples / "m5", ignore=shutil.ignore_patterns("*.py", "__pycache__"))
manifest = tree / "crates/viewer-playback/Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = "content-reader-mesh replay viewer-scene-base"
    extra = "bytemuck = { workspace = true, features = [\"derive\"] }\nsha2.workspace = true\n"
    manifest.write_text(text + "\n[dev-dependencies]\n" + extra + "".join(f'{name} = {{ path = "../{name}" }}\n' for name in names.split()), encoding="utf-8", newline="\n")
sys.exit(subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-playback", "--example", "m5", "--out", str(out)], cwd=tree).returncode)
