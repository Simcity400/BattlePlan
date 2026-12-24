"""The Rust side of this comparison: a program that draws numbers and answers with the crates of the Rust app (Python 3.11+).

    python tools/blood.py setup
    git worktree add --detach ../blood-W1-reference 4d7c9a61fa
    python blood/apps/parity/W1/reference.py crate ../blood-W1-reference
    cd ../blood-W1-reference
    python tools/boat.py build --release -p w1-reference --bin w1-reference --out OUT
    cd -
    OUT/w1-reference.exe OUT [PART ..]

`crate` lays these files into the other checkout as a crate of its workspace and opens what the comparison has to read there: words `pub(crate)` become
`pub`, nothing else is changed. The program writes OUT/PART.draws, the numbers that make the inputs, and OUT/PART.rust, the answers.
"""
from pathlib import Path
import re
import shutil
import sys

HERE = Path(__file__).resolve().parent
OPENED = ["widget-core/src/out.rs", "widget-core/src/states.rs", "widget-core/src/states/picker.rs", "widget-core/src/frame.rs", "widget-core/src/list.rs", "widget-core/src/project.rs", "widget-core/src/pose.rs", "scene-marks/src/builder.rs"]
CRATES = ["bytemuck", "scene-marks", "scene-style", "scene-controls", "unheld", "widget-core", "widget-data", "widget-frame"]

if len(sys.argv) != 3 or sys.argv[1] != "crate":
    sys.exit(__doc__)
crates = Path(sys.argv[2]).resolve() / "crates"
own = crates / "w1-reference"
(own / "src").mkdir(parents=True, exist_ok=True)
for source in HERE.glob("*.rs"):
    shutil.copy(source, own / "src" / ("main.rs" if source.name == "reference.rs" else source.name))
package = ['[package]', 'name = "w1-reference"', *(f"{key}.workspace = true" for key in ["version", "edition", "rust-version", "publish", "license"]), "", "[dependencies]"]
(own / "Cargo.toml").write_text("\n".join(package + [f"{name}.workspace = true" for name in CRATES] + ["", "[lints]"]) + "\n", encoding="utf-8", newline="\n")
for name in OPENED:
    path = crates / name
    lines = path.read_text(encoding="utf-8").split("\n")
    opened = [line if re.search(r"\buse\b", line) else re.sub(r"^mod picker;", "pub mod picker;", line.replace("pub(crate) ", "pub ")) for line in lines]
    path.write_text("\n".join(opened), encoding="utf-8", newline="\n")
