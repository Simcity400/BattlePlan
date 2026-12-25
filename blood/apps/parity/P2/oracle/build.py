"""Builds looks.rs, which asks the Rust app's own functions for the map's looks at every hour, inside a checkout of the app at the reference commit, and leaves
the checkout as it was.

    python build.py CHECKOUT FOLDER_FOR_THE_PROGRAM
"""
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
checkout, out = (Path(word).resolve() for word in sys.argv[1:3])
crate, lock = checkout / "crates" / "viewer-counter-kit", checkout / "Cargo.lock"
if subprocess.run(["git", "status", "--porcelain", "--", "crates", "Cargo.lock"], cwd=checkout, capture_output=True, text=True, check=True).stdout.strip():
    sys.exit(f"{checkout} has changes of its own in crates")
manifest = crate / "Cargo.toml"
held = {path: path.read_bytes() for path in (manifest, lock)}
needs = '[dev-dependencies]\nplayback-frames = { path = "../playback-frames" }\nrecording.workspace = true\nengagement-fold.workspace = true\n\n'
try:
    manifest.write_bytes(held[manifest].replace(b"[lints]", needs.encode() + b"[lints]"))
    (crate / "examples").mkdir()
    shutil.copyfile(HERE / "looks.rs", crate / "examples" / "looks.rs")
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "viewer-counter-kit", "--example", "looks", "--out", str(out)], cwd=checkout, check=True)
finally:
    shutil.rmtree(crate / "examples", ignore_errors=True)
    for path, bytes in held.items():
        path.write_bytes(bytes)
