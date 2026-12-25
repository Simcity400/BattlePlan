"""The Rust side of this comparison: a program that makes up widgets, writes what they are made of and answers with the crates of the Rust app
(Python 3.11+).

    git worktree add --detach ../blood-W5-reference HEAD
    python blood/apps/parity/W5/reference.py ../blood-W5-reference
    cd ../blood-W5-reference
    python tools/boat.py build --release -p w5-reference --bin w5-reference --out OUT
    OUT/w5-reference.exe OUT [PART ..]

AGAIN=n makes up others than those that W5.done counts.

The widgets of a recording come from a second program, w5-models, built in the same way:

    OUT/w5-models.exe OUT RECORDING GAME USER CACHE [VIEW ..]

It puts each of the 44 views of these families on a page, reads the recording at six hours through the app's own page, and drives what it got
there like the made-up widgets, in three sizes and both colour schemes. `list` instead of views names them.

Faults of the Rust app are repaired in the other checkout first (REPAIRED), because they draw what is not there or draw it for nothing. When
a part that is opened is gone at the next hour, the header names it for one more build while the body shows what is above it. The words of a
body that has nothing to show keep their size when the widget is zoomed. While something that fades out lies under the pointer the widget is
built after every step: so it is after every click that opens a cell of a matrix, as the cell itself fades under the pointer. Repaired it is
built once, as ours is. Lanes are built after every move of the pointer over them; repaired only when it is on another hour. Both only cost
time, but a widget that is built again is also stepped again, so that a haste after a jump in time ends sooner. And what is lit under the pointer fades at the pace of other things once the widget is built again, as it stands in a group that is
kept. A row that is held can be put down where a matrix has become too small to show all of its rows, though it could not be taken there.
And scripts are told of the rows of a matrix without columns, which shows none. While a cell is opened the keyboard stops at the entries of
the matrix's own legend, which are not there. A row that is put down goes among the rows as they were given, not as they are shown, where
some have the same rank. And a row that is new when an order of rows ends for it stands there at once, where others slide in. A lane that is
taken with the mouse or let go keeps the cut that it had, so that it is seen beyond the lanes or cut off where it is held; the others keep
theirs when another number of lanes is seen whole. A button in a body that has nothing to show does not light up under the pointer, and stays
lit where the widget changed its size in that moment; repaired it is never lit, like ours. And the legend of a matrix is drawn anew while a
row is held and whenever columns change places, so that a digit which rolls in it jumps to its end. And where a ring
has both the pointer and the keyboard, the hover card of the keyboard's part says what a click on the other one does.

Each frame goes as in the app (dashboard-engine/src/page.rs, Task::run): what somebody did, a build where one is due, the step, and only then
is it looked at. Between the build and the step what eases still stands in its old place in both apps, and nobody sees it. After a step that
found everything at rest a widget is not asked when it wants to be woken, nor for its list while that is dragged: the Rust app would say "at
once" after a jump in time, and the same time for ever after a wheel (both agreed for W1, see W1.toml).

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

MODELS = ["app-runtime", "catalogue", "catalogue-native", "content-reader-layers", "dashboard-engine", "dashboard-widgets", "dataset", "recorder-forms", "replay", "replay-combat", "views"]
REPAIRED = [
    ("widget-core/src/family.rs", "    fn settle(model: &Self::Model,",
     """    fn follow(model: &Self::Model, state: &Self::State) -> Self::State {
        let _ = model;
        state.clone()
    }

    fn hovered(state: &Self::State) -> Option<Self::Target> {
        Self::list(&mut state.clone()).and_then(|list| list.hover.clone())
    }

    fn is_other(model: &Self::Model, layout: &Self::Layout, before: &Self::State, after: &Self::State) -> bool {
        let _ = (model, layout);
        before != after
    }

    fn settle(model: &Self::Model,"""),
    ("widget-core/src/panel.rs", "            intents\n        };\n        if let Some(due) = scroll_due {\n", "            intents\n        };\n        let is_other = F::is_other(model, layout, &self.state, &state);\n        if let Some(due) = scroll_due {\n"),
    ("widget-core/src/panel.rs", "        if state != self.state {\n            self.state = state;\n            self.dirty = true;\n        }\n        for drill in drills {\n",
     "        self.dirty |= is_other;\n        self.state = state;\n        for drill in drills {\n"),
    ("widget-core/src/panel.rs", "    pub fn waited_long(&self) -> bool {\n",
     """    pub fn wakes(&self) -> Option<f32> {
        let pose = self.pose.due().filter(|_| self.rested.is_none());
        pose.into_iter().chain(self.scroll_due.filter(|_| self.rail_drag.is_none())).reduce(f32::min)
    }

    pub fn waited_long(&self) -> bool {
"""),
    ("widget-heat/src/lanes/layout.rs", "fn hover_hour(", "pub(super) fn hover_hour("),
    ("widget-heat/src/lanes/family.rs", "    fn drillable(model: &LanesModel)",
     """    fn is_other(model: &LanesModel, layout: &LanesLayout, before: &LanesState, after: &LanesState) -> bool {
        let is_held = |s: &LanesState| s.drag.as_ref().is_some_and(|d| d.moved);
        before.list != after.list || before.order != after.order || before.legend_open != after.legend_open
            || (is_held(before) || is_held(after)) && before.drag != after.drag || layout::hover_hour(model, &layout.geo, after) != layout.hover
    }

    fn drillable(model: &LanesModel)"""),
    ("widget-core/src/states.rs", "        marks(&state, &text, body, cx, out);\n    });\n", "        let lit = out.lit.take();\n        marks(&state, &text, body, cx, out);\n        out.lit = lit;\n    });\n"),
    ("widget-heat/src/lanes/layout.rs", "let same_ctx = pl.geo == geo &&", "let same_ctx = pl.geo == geo && pl.whole == whole &&"),
    ("widget-heat/src/lanes/layout.rs", "(head == p.done_stamp && unclamped &&", "(p.lifted == (lifted == Some(i)) && head == p.done_stamp && unclamped &&"),
    ("widget-core/src/panel.rs", "Tooltip { click: self.click.or(tip.click), inside, ..tip }", "Tooltip { click: self.click.filter(|_| F::hovered(&self.state).as_ref() == Some(&target)).or(tip.click), inside, ..tip }"),
    ("widget-heat/src/lanes/marks.rs", "    out.group(Key::of((\"heat-lanes\", \"under\")), l.overlay, |out| under(model, l, state, cx, out));\n", "    under(model, l, state, cx, out);\n"),
    ("widget-heat/src/matrix/family.rs", "        for p in &layout.visible {\n            let subject: Arc<str> = p.key.0.clone();\n", "        for p in layout.visible.iter().filter(|_| !marks::says_nothing(model, layout)) {\n            let subject: Arc<str> = p.key.0.clone();\n"),
    ("widget-heat/src/matrix/family.rs", "        layout.legend_marks.hits.iter().map(", "        layout.legend_marks.hits.iter().filter(|_| layout.drilled.is_none()).map("),
    ("widget-heat/src/matrix/family.rs", "&MatrixState { drag: Some(d), ..state.clone() }", "&MatrixState { drag: Some(d), order: state.order.clone().filter(|k| k.len() == model.rows.len() && k.iter().all(|key| model.rows.position(key).is_some())).or_else(|| Some(layout.shown_keys().to_vec())), ..state.clone() }"),
    ("widget-heat/src/matrix/family.rs", "s.drag.take().filter(|d| d.drag.moved) {", "s.drag.take().filter(|d| d.drag.moved && layout.squared.is_none()) {"),
    ("widget-heat/src/matrix/layout.rs", "    if let Some(p) = previous.filter(|_| reuse || squared_reuse) {\n",
     """    if let Some(pl) = previous.as_ref().map(|p| &p.layout) {
        let places = |g: &Geo| (g.body, g.grid, g.top, g.margin);
        if places(&pl.geo) == places(&geo) && pl.drilled.is_none() && pl.legend == legend && pl.margin_head == margin_head && pl.rest_head == rest_head && pl.axes == axes && pl.legend_marks == legend_marks { stamps.0 = pl.chrome; }
    }
    if let Some(p) = previous.filter(|_| reuse || squared_reuse) {
"""),
    ("widget-heat/src/matrix/layout.rs", "            stamps.0 = pl.chrome;\n            stamps.1 = pl.heads;\n", "            stamps.1 = pl.heads;\n"),
    ("widget-heat/src/matrix/marks.rs", "    out.group(Key::of((\"heat-matrix\", \"under\")), l.overlay, |out| under(model, l, state, &c, cx, out));\n", "    under(model, l, state, &c, cx, out);\n"),
    ("widget-heat/src/matrix/marks.rs", "    out.group(Key::of((\"heat-matrix\", \"over\")), l.overlay, |out| over(model, l, state, &c, cx, out));\n", "    over(model, l, state, &c, cx, out);\n"),
    ("widget-heat/src/matrix/family.rs", "    fn rest(_: &MatrixModel,",
     """    fn hovered(state: &MatrixState) -> Option<MatrixTarget> {
        if state.drill.is_some() { state.parts.list.hover.clone().map(MatrixTarget::Part) } else { state.list.hover.clone() }
    }

    fn follow(model: &MatrixModel, state: &MatrixState) -> MatrixState {
        let is_there = |keys: &Vec<RowKey>| keys.len() == model.rows.len() && keys.iter().all(|k| model.rows.position(k).is_some());
        MatrixState { order: state.order.clone().filter(is_there), ..state.clone() }
    }

    fn is_other(_: &MatrixModel, _: &MatrixLayout, before: &MatrixState, after: &MatrixState) -> bool {
        let seen = |s: &MatrixState| MatrixState { drag: s.drag.clone().filter(|d| d.drag.moved), ..s.clone() };
        seen(before) != seen(after)
    }

    fn rest(_: &MatrixModel,"""),
    ("widget-core/src/panel.rs", "    rested: Option<Rested>,\n", "    rested: Option<Rested>,\n    stranger: Option<F::Target>,\n    unknown: Option<F::Target>,\n"),
    ("widget-core/src/panel.rs", "            rested: None,\n", "            rested: None,\n            stranger: None,\n            unknown: None,\n"),
    ("widget-core/src/panel.rs", "        let settled = F::settle(model, &layout, &self.state);\n",
     """        let settled = F::settle(model, &layout, &self.state);
        let unknown = self.unknown.take();
        self.stranger = F::hovered(&self.state).or(unknown).filter(|_| F::hovered(&settled).is_none());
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
            let own = F::hovered(&self.state);
            let unknown = rest.over.as_ref().map(|hit| hit.target.clone()).filter(|_| own.is_none());
            let over = own.or_else(|| unknown.clone());
            if over.is_some() && over == self.stranger { self.state = before } else { (self.unknown, self.dirty) = (unknown, true) }
        }
"""),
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


lay("w5-reference", "reference.rs", CRATES)
lay("w5-models", "models.rs", CRATES + MODELS)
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
