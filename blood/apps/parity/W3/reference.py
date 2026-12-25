"""The Rust side of this comparison: a program that makes up widgets, writes what they are made of and answers with the crates of the Rust app
(Python 3.11+).

    git worktree add --detach ../blood-W3-reference HEAD
    python blood/apps/parity/W3/reference.py ../blood-W3-reference
    cd ../blood-W3-reference
    python tools/boat.py build --release -p w3-reference --bin w3-reference --out OUT
    OUT/w3-reference.exe OUT [PART ..]

The widgets of a recording come from a second program, w3-models, built in the same way:

    OUT/w3-models.exe OUT RECORDING GAME USER CACHE [VIEW ..]

It puts each of the 60 views of these families on a page, reads the recording at six hours through the app's own page, and drives what
it got there like the made-up widgets, in three sizes and both colour schemes. `list` instead of views names them.

Faults of the Rust app are repaired in the other checkout first (REPAIRED), because they draw what is not there. With the line below a row
taken out, the head of a row of net or paired bars still counts it: after a change of figures the old bar stays behind the new one, and a row with
few marks ends the app with a panic. The line between ranked rows and a followed one stays where it was when only the line moves. And while something
that fades out lies under the pointer the widget is built after every step, which shows all that moves at its goal for one frame. A click on a
row of bars or a node of a flow that fades out opens it, though it is not there any more. Meters go on with the number of places that suited the
figures of their first hour, and so do the rows of a card that are taken over. An empty body keeps the size of its letters when only the zoom changes. Where shares have a second line the headings between them are drawn
into the row above. And when a part of a bar is opened or closed again, what comes from where hangs on the order in which a table of hashes is
walked, which is another one from run to run: the repair walks the parts by their keys.

It stands on the files of ../W1: the letters, pictures and drawn numbers are the same. The program writes OUT/PART.given, what was made up, and
OUT/PART.rust, the answers.
"""
from pathlib import Path
import re
import shutil
import sys

HERE = Path(__file__).resolve().parent
OPENED = ["widget-core/src/out.rs", "widget-core/src/states.rs", "widget-core/src/states/picker.rs", "widget-core/src/frame.rs", "widget-core/src/list.rs", "widget-core/src/project.rs", "widget-core/src/pose.rs", "scene-marks/src/builder.rs"]
CRATES = ["bytemuck", "scene-marks", "scene-style", "scene-controls", "unheld", "widget-core", "widget-data", "widget-frame", "widget-models", "widget-bars", "widget-card", "widget-flow"]

MODELS = ["app-runtime", "catalogue", "catalogue-native", "content-reader-layers", "dashboard-engine", "dashboard-widgets", "dataset", "recorder-forms", "replay", "replay-combat", "views"]
GONE = "            if matches!(&e, ListEvent::Activate(t) if widget_core::Rows::position(&layout.rows(model), t).is_none()) {\n                continue;\n            }\n"
REPAIRED = [
    ("widget-bars/src/family.rs", "        for e in events {\n", "        for e in events {\n" + GONE),
    ("widget-bars/src/layout.rs", "    let old: Vec<(&Arc<str>, Span0)> = all.iter().copied().filter(|(_, s)| !s.gone).collect();", "    let mut all = all;\n    all.sort_by(|a, b| a.0.cmp(b.0));\n    let old: Vec<(&Arc<str>, Span0)> = all.iter().copied().filter(|(_, s)| !s.gone).collect();"),
    ("widget-bars/src/layout.rs", "    let main_h = if g.share_detail { (", "    let main_h = if g.share_detail && !is_section(t, cols, i) { ("),
    ("widget-bars/src/layout.rs", "        placed.marks.retain(|m| !matches!(m, Mark::Rule { role, .. } if *role == gap));\n",
     """        let is_line = |m: &Mark| matches!(m, Mark::Rule { role, .. } if *role == gap);
        let lines: Vec<Mark> = placed.marks.iter().filter(|m| is_line(m)).cloned().collect();
        placed.head -= placed.marks[..placed.head].iter().filter(|m| is_line(m)).count();
        placed.marks.retain(|m| !is_line(m));
"""),
    ("widget-bars/src/layout.rs", "        visible.push(placed);\n",
     """        if lines != placed.marks.iter().filter(|m| is_line(m)).cloned().collect::<Vec<_>>() {
            placed.stamp = Stamp::fresh();
        }
        visible.push(placed);
"""),
    ("widget-core/src/panel.rs", "        self.dirty |= F::rest(model, &laid.layout, &mut self.state, &rest);\n",
     """        let before = self.state.clone();
        if F::rest(model, &laid.layout, &mut self.state, &rest) {
            if F::settle(model, &laid.layout, &self.state) == before { self.state = before } else { self.dirty = true }
        }
"""),
    ("widget-flow/src/family.rs", "        for e in events {\n", "        for e in events {\n" + GONE),
    ("widget-card/src/meter/layout.rs", "|p| p.cols.clone());", "|p| Cols { form: Cols::of(t).form, ..p.cols.clone() });"),
    ("widget-card/src/layout.rs", "p.model.meters.spec == model.meters.spec)\n", "p.model.meters.spec == model.meters.spec && crate::meter::Cols::of(&p.model.meters.rows).form == crate::meter::Cols::of(&model.meters.rows).form)\n"),
    ("widget-core/src/states.rs", "[body.x0, body.y0, body.x1, body.y1].map(f32::to_bits)).hash", "[body.x0, body.y0, body.x1, body.y1, cx.ty(TypeRole::Title).size].map(f32::to_bits)).hash"),
]

if len(sys.argv) != 2:
    sys.exit(__doc__)
crates = Path(sys.argv[1]).resolve() / "crates"


def lay(name, main, needs):
    own = crates / name
    shutil.rmtree(own, ignore_errors=True)
    (own / "src").mkdir(parents=True)
    for source in [*(HERE.parent / "W1").glob("*.rs"), *HERE.glob("*.rs")]:
        if source.name not in ("reference.rs", "models.rs"):
            shutil.copy(source, own / "src" / source.name.removeprefix("reference_"))
    shutil.copy(HERE / main, own / "src/main.rs")
    package = ["[package]", f'name = "{name}"', *(f"{key}.workspace = true" for key in ["version", "edition", "rust-version", "publish", "license"]), "", "[dependencies]"]
    (own / "Cargo.toml").write_text("\n".join(package + [f"{need}.workspace = true" for need in needs] + ["", "[lints]"]) + "\n", encoding="utf-8", newline="\n")


lay("w3-reference", "reference.rs", CRATES)
lay("w3-models", "models.rs", CRATES + MODELS)
for name in OPENED:
    path = crates / name
    lines = path.read_text(encoding="utf-8").split("\n")
    opened = [line if re.search(r"\buse\b", line) else re.sub(r"^mod picker;", "pub mod picker;", line.replace("pub(crate) ", "pub ")) for line in lines]
    path.write_text("\n".join(opened), encoding="utf-8", newline="\n")
for name, old, new in REPAIRED:
    path = crates / name
    text = path.read_text(encoding="utf-8")
    if text.count(old) != 1:
        sys.exit(f"{name} is no longer as it was: {old.strip()}")
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")
