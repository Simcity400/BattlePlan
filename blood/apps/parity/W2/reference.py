"""The Rust side of this comparison: a program that makes tables up, drives them through the Rust app's own widget and says what
it saw (Python 3.11+).

    python tools/blood.py setup
    git worktree add --detach ../blood-W2-reference 4d7c9a61fa
    python blood/apps/parity/W2/reference.py crate ../blood-W2-reference
    cd ../blood-W2-reference
    python tools/boat.py build --release -p w2-reference --bin w2-reference --out OUT
    cd -
    OUT/w2-reference.exe OUT [PART ..]

`crate` lays these files into the other checkout as a crate of its workspace and opens what the comparison has to read there:
words `pub(crate)` become `pub`, and so do the parts of a table's builder and the rail that a panel drags; nothing else is changed. The program writes
OUT/PART.draws, all that is done to the tables, and OUT/PART.rust, what came of it. COUNT=n makes n tables for each part.
"""
from pathlib import Path
import re
import shutil
import sys

HERE = Path(__file__).resolve().parent
OPENED = ["widget-core/src/out.rs", "widget-core/src/panel.rs", "widget-core/src/ctx.rs", "widget-core/src/lib.rs", "widget-models/src/table/build.rs", "widget-models/src/table/choices.rs", "widget-models/src/table/mod.rs"]
CRATES = ["bytemuck", "scene-marks", "scene-style", "unheld", "widget-core", "widget-data", "widget-frame", "widget-models", "widget-table"]

if len(sys.argv) != 3 or sys.argv[1] != "crate":
    sys.exit(__doc__)
crates = Path(sys.argv[2]).resolve() / "crates"
own = crates / "w2-reference"
shutil.rmtree(own, ignore_errors=True)
(own / "src").mkdir(parents=True)
shutil.copy(HERE.parent / "W1/p.rs", own / "src/p.rs")
for source in HERE.glob("reference*.rs"):
    shutil.copy(source, own / "src" / ("main.rs" if source.name == "reference.rs" else source.name.removeprefix("reference_")))
package = ['[package]', 'name = "w2-reference"', *(f"{key}.workspace = true" for key in ["version", "edition", "rust-version", "publish", "license"]), "", "[dependencies]"]
(own / "Cargo.toml").write_text("\n".join(package + [f"{name}.workspace = true" for name in CRATES] + ["", "[lints]"]) + "\n", encoding="utf-8", newline="\n")
for name in OPENED:
    path = crates / name
    lines = path.read_text(encoding="utf-8").split("\n")
    text = "\n".join(line if re.search(r"\buse\b", line) else line.replace("pub(crate) ", "pub ") for line in lines)
    if name.endswith("panel.rs"):
        text = text.replace("\n    rail_drag:", "\n    pub rail_drag:")
    if name.endswith("table/build.rs"):
        text = text.replace("\nstruct Pending", "\npub struct Pending")
        text = re.sub(r"(pub struct (?:TableBuilder|Pending) \{\n)((?:    .*\n)+)", lambda found: found[1] + re.sub(r"^    (?!pub )", "    pub ", found[2], flags=re.M), text)
    path.write_text(text, encoding="utf-8", newline="\n")
