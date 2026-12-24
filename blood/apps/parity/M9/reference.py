"""Builds the programs of the folder reference beside the Rust app's own crates on Boat.

    python blood/apps/parity/M9/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit (branch blood-reference). It gets the folder as the example m9 of
viewer-playback and what reference/access.py adds. OUT gets m9.exe and the DLLs beside it."""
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
shutil.copytree(Path(__file__).with_name("reference"), examples / "m9", ignore=shutil.ignore_patterns("*.py", "__pycache__"))
manifest = tree / "crates/viewer-playback/Cargo.toml"
text = manifest.read_text(encoding="utf-8").split("\n[dev-dependencies]\n")[0]
names = ("content-reader-mesh", "viewer-scene-base", "engine-heap")
manifest.write_text(text + "\n[dev-dependencies]\nbytemuck = { workspace = true, features = [\"derive\"] }\n" + "".join(f'{name} = {{ path = "../{name}" }}\n' for name in names), encoding="utf-8", newline="\n")
sys.exit(subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-playback", "--example", "m9", "--out", str(out)], cwd=tree).returncode)
