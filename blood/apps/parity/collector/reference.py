"""Lays the Rust side of the comparison into a checkout of blood/Z6-recorder, as the example `recorded` of trace-replay.

    python reference.py TREE
    in TREE: python tools/boat.py build --release -p trace-replay --example recorded --out FOLDER"""
from pathlib import Path
import shutil
import sys

here = Path(__file__).resolve().parent
crate = Path(sys.argv[1]).resolve() / "crates" / "trace-replay"
(crate / "examples").mkdir(exist_ok=True)
shutil.copyfile(here / "recorded.rs", crate / "examples" / "recorded.rs")
manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = ("recording", "replay-frame")
    manifest.write_text(text.replace("[lints]", "[dev-dependencies]\n" + "".join(f"{name}.workspace = true\n" for name in names) + "\n[lints]"), encoding="utf-8", newline="\n")
