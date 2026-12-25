"""The Rust side of this comparison: a program that makes tables up, drives them through the Rust app's own widget and says what
it saw (Python 3.11+).

    python tools/blood.py setup
    git worktree add --detach ../blood-W2-reference 4d7c9a61fa
    python blood/apps/parity/W2/reference.py crate ../blood-W2-reference
    cd ../blood-W2-reference
    python tools/boat.py build --release -p w2-reference --bin w2-reference --out OUT
    cd -
    OUT/w2-reference.exe OUT [PART ..]

The tables of a recording come from a second program, w2-models, built in the same way:

    OUT/w2-models.exe OUT RECORDING GAME USER CACHE [VIEW ..]

It puts each of the 60 views with a table on a page, reads the recording at six hours through the app's own page, and drives the
table and the one of the next hour like the made-up ones. `list` instead of views names them.

`crate` lays these files into the other checkout as a crate of its workspace and opens what the comparison has to read there:
words `pub(crate)` become `pub`, and so do the parts of a table's builder and the rail that a panel drags. One fault of the Rust app is repaired (REPAIRED): a
list of events or cards with an event that has no hour of its own shows the table's hour there, and went on showing the old one when only the hour changed. The program writes
OUT/PART.draws, all that is done to the tables, and OUT/PART.rust, what came of it. COUNT=n makes n tables for each part.

    OUT/w2-reference.exe OUT keep

writes tables alone into OUT/keep-0.draws to keep-7.draws, for `parity.w2.main -- OUT keep-0`: there kept tables are held against tables built from nothing.

    ROWS=ranking-256,log-5000 STEPS=20 OUT/w2-reference.exe OUT bench

takes the times of the Rust side (OUT/bench-ranking-256.rust: what of, nanoseconds, 0) and writes the same steps for `parity.w2.main -- OUT bench-ranking-256`.
"""
from pathlib import Path
import re
import shutil
import sys

HERE = Path(__file__).resolve().parent
OPENED = ["widget-core/src/out.rs", "widget-core/src/panel.rs", "widget-core/src/ctx.rs", "widget-core/src/lib.rs", "widget-models/src/table/build.rs", "widget-models/src/table/choices.rs", "widget-models/src/table/mod.rs"]
CRATES = ["bytemuck", "scene-marks", "scene-style", "unheld", "widget-core", "widget-data", "widget-frame", "widget-models", "widget-table"]

REPAIRED = [
    ("widget-table/src/family.rs", "        let still = model.spec().gaps", "        let undated = model.spec().log.as_ref().is_some_and(|log| log.feed.is_some()) && (0..model.len()).any(|at| model.rows().info(at).hour.is_none());\n        let still = !undated && model.spec().gaps"),
]

if len(sys.argv) != 3 or sys.argv[1] != "crate":
    sys.exit(__doc__)
crates = Path(sys.argv[2]).resolve() / "crates"
MODELS = ["app-runtime", "catalogue", "catalogue-native", "content-reader-layers", "dashboard-engine", "dashboard-widgets", "dataset", "recorder-forms", "replay", "replay-combat", "views"]


def lay(name, main, needs):
    own = crates / name
    shutil.rmtree(own, ignore_errors=True)
    (own / "src").mkdir(parents=True)
    shutil.copy(HERE.parent / "W1/p.rs", own / "src/p.rs")
    for source in HERE.glob("reference_*.rs"):
        if source.name not in ("reference_models.rs", main):
            shutil.copy(source, own / "src" / source.name.removeprefix("reference_"))
    shutil.copy(HERE / main, own / "src/main.rs")
    package = ['[package]', f'name = "{name}"', *(f"{key}.workspace = true" for key in ["version", "edition", "rust-version", "publish", "license"]), "", "[dependencies]"]
    (own / "Cargo.toml").write_text("\n".join(package + [f"{need}.workspace = true" for need in needs] + ["", "[lints]"]) + "\n", encoding="utf-8", newline="\n")


lay("w2-reference", "reference.rs", CRATES)
lay("w2-models", "reference_models.rs", CRATES + MODELS)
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
for name, was, now in REPAIRED:
    path = crates / name
    text = path.read_text(encoding="utf-8")
    if text.count(was) != 1:
        sys.exit(f"{name} is another than the one that was repaired: {was}")
    path.write_text(text.replace(was, now), encoding="utf-8", newline="\n")
