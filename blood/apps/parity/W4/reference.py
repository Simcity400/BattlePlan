"""The Rust side of this comparison: a program that makes up widgets, writes what they are made of and answers with the crates of the Rust app
(Python 3.11+).

    git worktree add --detach ../blood-W4-reference HEAD
    python blood/apps/parity/W4/reference.py ../blood-W4-reference [--as-it-is|--edges]
    cd ../blood-W4-reference
    python tools/boat.py build --release -p w4-reference --bin w4-reference --out OUT
    OUT/w4-reference.exe OUT [PART ..]

Faults of the Rust app are repaired in the other checkout first (REPAIRED), because they draw what is not there (blood/parity/W4.toml says where
each is): of several lines on the scale of a logarithm only the first was drawn at its height, and the app could end with a panic; a legend kept
its colours and figures while the lines had others; the name of a marker stayed as it was, cut although there was room for it, or the old one
after it had got another; the way back out of a year stayed for one build on a chart without years; while the hours were zoomed a card showed
what had been read of another hour, although the one under the pointer is known; the words of an empty body kept their size when the widget was
zoomed; the stripes of a bar kept the gap for its name that an earlier zoom of the hours had left; while a pointer rests on a chart it was
built after every step, and after inputs that left all that is drawn as it was, which shows all that moves at the beginning of its hour for one
frame; a reading alone in the last step of a stretch of a line was missing until the stretch was drawn anew; the names below bars of months and years
stayed at the height they had when only the room below the plot changed; and the end of a line that stays
level went on through hours that hold no reading and are not drawn as a gap, until the line had another figure. One more is no fault: a stretch
that the edge of the plot cuts was drawn with other heights, by less than half the width of the line, than the same stretch farther in, so that
it had to be drawn anew in every frame of a drag. In Blood a stretch is the same wherever it lies. With --as-it-is all of it stays, to see what
it does; --edges leaves only this last one.

It stands on the files of ../W1: the letters, pictures and drawn numbers are the same. The program writes OUT/PART.given, what was made up, and
OUT/PART.rust, the answers. WIDGETS=n makes up that many, AGAIN=n others.
"""
from pathlib import Path
import re
import shutil
import sys

HERE = Path(__file__).resolve().parent
OPENED = ["widget-core/src/out.rs", "widget-core/src/states.rs", "widget-core/src/states/picker.rs", "widget-core/src/frame.rs", "widget-core/src/list.rs", "widget-core/src/project.rs", "widget-core/src/pose.rs", "scene-marks/src/builder.rs"]
CRATES = ["bytemuck", "scene-marks", "scene-style", "scene-controls", "unheld", "widget-core", "widget-data", "widget-frame", "widget-models", "widget-time-chart", "widget-timeline"]

REPAIRED = [
    ("widget-models/src/time_chart/model.rs", "        let from = out.len();\n", "        let from = 0;\n"),
    ("widget-time-chart/src/layout.rs", "        .filter(|p| !metrics && p.layout.readings.is_empty()", "        .filter(|p| false && !metrics && p.layout.readings.is_empty()"),
    ("widget-time-chart/src/layout.rs", ".and_then(|x| x.label.clone()).filter(|t| t.width <= room)", ".and_then(|x| x.label.clone()).filter(|t| false && t.width <= room)"),
    ("widget-time-chart/src/family.rs", "    fn back(_: Option<&Self::Model>, state: &ChartState) -> Option<widget_core::Drill> {\n", """    fn back(model: Option<&Self::Model>, state: &ChartState) -> Option<widget_core::Drill> {
        let tidy = model.and_then(|model| tidied(model, state));
        let state = tidy.as_ref().unwrap_or(state);
"""),
    ("widget-time-chart/src/family.rs", "match hover.and_then(|x| x.held.as_ref()).filter(|_| Exactly::at(hover.and_then(|x| x.exact.as_ref()), *h).is_none()) {",
     "match hover.and_then(|x| x.held.as_ref().or(x.exact.as_ref())).filter(|e| e.hour != *h && e.read.is_ok() && model.summarised(*h)) {"),
    ("widget-time-chart/src/layout.rs", "Vec::new() }, labels: m.labels, stamps, totals: m.totals });", "Vec::new() }, labels: Stamp::fresh(), stamps, totals: m.totals });"),
    ("widget-core/src/states.rs", "[body.x0, body.y0, body.x1, body.y1].map(f32::to_bits)).hash(&mut content);", "[body.x0, body.y0, body.x1, body.y1, cx.ty(STAMP_ROLE).size].map(f32::to_bits)).hash(&mut content);"),
    ("widget-timeline/src/layout.rs", "pub struct Basis {\n", "pub struct Basis {\n    pub zoom: u64,\n"),
    ("widget-timeline/src/layout.rs", "runs_basis: Basis { bucket: 0,", "runs_basis: Basis { zoom: 0, bucket: 0,"),
    ("widget-timeline/src/layout.rs", "    let basis = Basis {\n", "    let basis = Basis {\n        zoom: crate::window::hours_px(c.window, c.geo.plot).to_bits(),\n"),
    ("widget-core/src/panel.rs", "        self.dirty |= F::rest(model, &laid.layout, &mut self.state, &rest);\n",
     """        let before = self.state.clone();
        if F::rest(model, &laid.layout, &mut self.state, &rest) {
            self.state = F::settle(model, &laid.layout, &self.state);
            self.dirty |= !F::COMPARES && self.state != before;
        }
"""),
    ("widget-core/src/panel.rs", """        self.scrolled |= moved;
        if state != self.state {
            self.state = state;
            self.dirty = true;
        }
""", """        self.scrolled |= moved;
        self.dirty |= !F::COMPARES && state != self.state;
        self.state = state;
"""),
    ("widget-core/src/panel.rs", "        self.dirty || self.env_stale(Self::env_of(cx))\n    }\n", """        self.dirty || self.restated() || self.env_stale(Self::env_of(cx))
    }

    fn restated(&self) -> bool {
        F::COMPARES && self.laid.as_ref().is_some_and(|laid| F::seen(&laid.state) != F::seen(&self.state))
    }
"""),
    ("widget-core/src/panel.rs", "        if !self.dirty && !stale {\n", "        if !self.dirty && !stale && !self.restated() {\n"),
    ("widget-core/src/family.rs", "    fn settle(model: &Self::Model, layout: &Self::Layout, state: &Self::State) -> Self::State {\n", """    const COMPARES: bool = false;

    fn seen(state: &Self::State) -> Self::State {
        state.clone()
    }

    fn settle(model: &Self::Model, layout: &Self::Layout, state: &Self::State) -> Self::State {
"""),
    ("widget-time-chart/src/family.rs", "    fn settle(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState) -> ChartState {\n", """    const COMPARES: bool = true;

    fn seen(state: &ChartState) -> ChartState {
        ChartState { drag: None, focused: false, labels: Vec::new(), ..state.clone() }
    }

    fn settle(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState) -> ChartState {
"""),
    ("widget-time-chart/src/layout.rs", "    let last_gap_end = gap_spans.iter().fold(", "    let last_gap_end = model.dark_spans().iter().fold("),
    ("widget-time-chart/src/facts.rs", "|(_, (b0, b1), head)| (b0 << shift, if b1 < head >> shift { b1 << shift } else { u64::MAX }))", "|_| (0, u64::MAX))"),
    ("widget-time-chart/src/layout.rs", "let sealed = ((c + 1) * chunk) << shift < model.covered();", "let sealed = ((c + 1) * chunk + 1) << shift <= model.covered();"),
    ("widget-time-chart/src/layout.rs", "stamps.chunks.push((c, ((c + 1) * chunk) << shift < model.covered(), fresh(), 0));", "stamps.chunks.push((c, ((c + 1) * chunk + 1) << shift <= model.covered(), fresh(), 0));"),
]

if len(sys.argv) not in (2, 3) or sys.argv[2:] not in ([], ["--as-it-is"], ["--edges"]):
    sys.exit(__doc__)
crates = Path(sys.argv[1]).resolve() / "crates"
own = crates / "w4-reference"
(own / "src").mkdir(parents=True, exist_ok=True)
for source in [*(HERE.parent / "W1").glob("*.rs"), *HERE.glob("*.rs")]:
    if source.parent != HERE and source.name == "reference.rs":
        continue
    shutil.copy(source, own / "src" / ("main.rs" if source.name == "reference.rs" else source.name.removeprefix("reference_")))
package = ["[package]", 'name = "w4-reference"', *(f"{key}.workspace = true" for key in ["version", "edition", "rust-version", "publish", "license"]), "", "[dependencies]"]
(own / "Cargo.toml").write_text("\n".join(package + [f"{name}.workspace = true" for name in CRATES] + ["", "[lints]"]) + "\n", encoding="utf-8", newline="\n")
for name in OPENED:
    path = crates / name
    lines = path.read_text(encoding="utf-8").split("\n")
    opened = [line if re.search(r"\buse\b", line) else re.sub(r"^mod picker;", "pub mod picker;", line.replace("pub(crate) ", "pub ")) for line in lines]
    path.write_text("\n".join(opened), encoding="utf-8", newline="\n")
for name, old, new in {"--as-it-is": [], "--edges": [one for one in REPAIRED if one[0] != "widget-time-chart/src/facts.rs"]}.get(sys.argv[-1], REPAIRED):
    path = crates / name
    text = path.read_text(encoding="utf-8")
    if text.count(old) != 1:
        sys.exit(f"{name} is no longer as it was: {old.strip()}")
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")
