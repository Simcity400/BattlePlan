"""The Rust side of this comparison: a program that makes up widgets, writes what they are made of and answers with the crates of the Rust app
(Python 3.11+).

    git worktree add --detach ../blood-W5-reference HEAD
    python blood/apps/parity/W5/reference.py ../blood-W5-reference
    cd ../blood-W5-reference
    python tools/boat.py build --release -p w5-reference --bin w5-reference --out OUT
    OUT/w5-reference.exe OUT [PART ..]

Three faults of the Rust app are repaired in the other checkout first (REPAIRED), because they draw what is not there. When a part that is opened is
gone at the next hour, the header names it for one more build while the body shows what is above it. The words of a body that has nothing to show keep their size when the widget is zoomed. And while something that fades out lies under
the pointer the widget is built after every step, which shows all that moves at its goal for one frame; repaired it is built once, as ours is.

It stands on the files of ../W1: the letters, pictures and drawn numbers are the same. The program writes OUT/PART.given, what was made up, and
OUT/PART.rust, the answers.
"""
from pathlib import Path
import re
import shutil
import sys

HERE = Path(__file__).resolve().parent
OPENED = ["widget-core/src/out.rs", "widget-core/src/states.rs", "widget-core/src/states/picker.rs", "widget-core/src/frame.rs", "widget-core/src/list.rs", "widget-core/src/project.rs", "widget-core/src/pose.rs", "scene-marks/src/builder.rs"]
CRATES = ["bytemuck", "scene-marks", "scene-style", "scene-controls", "unheld", "widget-core", "widget-data", "widget-frame", "widget-models", "widget-heat"]

REPAIRED = [
    ("widget-core/src/family.rs", "    fn settle(model: &Self::Model,",
     """    fn follow(model: &Self::Model, state: &Self::State) -> Self::State {
        let _ = model;
        state.clone()
    }

    fn hovered(state: &Self::State) -> Option<Self::Target> {
        Self::list(&mut state.clone()).and_then(|list| list.hover.clone())
    }

    fn settle(model: &Self::Model,"""),
    ("widget-heat/src/matrix/family.rs", "    fn rest(_: &MatrixModel,",
     """    fn hovered(state: &MatrixState) -> Option<MatrixTarget> {
        if state.drill.is_some() { state.parts.list.hover.clone().map(MatrixTarget::Part) } else { state.list.hover.clone() }
    }

    fn rest(_: &MatrixModel,"""),
    ("widget-core/src/panel.rs", "    rested: Option<Rested>,\n", "    rested: Option<Rested>,\n    stranger: Option<F::Target>,\n"),
    ("widget-core/src/panel.rs", "            rested: None,\n", "            rested: None,\n            stranger: None,\n"),
    ("widget-core/src/panel.rs", "        let settled = F::settle(model, &layout, &self.state);\n",
     """        let settled = F::settle(model, &layout, &self.state);
        self.stranger = F::hovered(&self.state).filter(|_| F::hovered(&settled).is_none());
"""),
    ("widget-core/src/panel.rs", "        self.dirty = false;\n        self.rested = None;\n",
     """        self.dirty = false;
        self.rested = None;
        if let Some(model) = self.model.as_deref() { self.state = F::follow(model, &self.state) }
"""),
    ("widget-heat/src/breakdown/family.rs", "    fn settle(model: &BreakdownModel,",
     """    fn follow(model: &BreakdownModel, state: &BreakdownState) -> BreakdownState {
        let mut s = state.clone();
        let floor = s.root.max(s.held);
        if s.seen.as_ref().is_some_and(|seen| seen.hierarchy != model.spec.0.hierarchy) { s.path.truncate(floor) }
        let depth = level::resolve(model, &Tree::of(&model.rows), &s.path).depth;
        s.path.truncate(depth.max(floor));
        if s.path != state.path { s.list = widget_core::ListState::default() }
        s
    }

    fn settle(model: &BreakdownModel,"""),
    ("widget-core/src/states.rs", "[body.x0, body.y0, body.x1, body.y1].map(f32::to_bits)).hash(&mut content);", "[body.x0, body.y0, body.x1, body.y1, cx.ty(TypeRole::Body).size, cx.ty(STAMP_ROLE).size].map(f32::to_bits)).hash(&mut content);"),
    ("widget-core/src/panel.rs", "        self.dirty |= F::rest(model, &laid.layout, &mut self.state, &rest);\n",
     """        let before = self.state.clone();
        if F::rest(model, &laid.layout, &mut self.state, &rest) {
            let over = F::hovered(&self.state);
            if over.is_some() && over == self.stranger { self.state = before } else { self.dirty = true }
        }
"""),
]

if len(sys.argv) != 2:
    sys.exit(__doc__)
crates = Path(sys.argv[1]).resolve() / "crates"
own = crates / "w5-reference"
(own / "src").mkdir(parents=True, exist_ok=True)
for source in [*(HERE.parent / "W1").glob("*.rs"), *HERE.glob("*.rs")]:
    if source.parent != HERE and source.name == "reference.rs":
        continue
    shutil.copy(source, own / "src" / ("main.rs" if source.name == "reference.rs" else source.name.removeprefix("reference_")))
package = ["[package]", 'name = "w5-reference"', *(f"{key}.workspace = true" for key in ["version", "edition", "rust-version", "publish", "license"]), "", "[dependencies]"]
(own / "Cargo.toml").write_text("\n".join(package + [f"{name}.workspace = true" for name in CRATES] + ["", "[lints]"]) + "\n", encoding="utf-8", newline="\n")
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
