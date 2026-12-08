"""Tests for tools/check-widget-literals.py: python tools/check_widget_literals_test.py"""

import contextlib
import importlib.util
import io
import json
import os
import tempfile
import unittest
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_widget_literals", os.path.join(ROOT, "tools", "check-widget-literals.py"))
wl = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(wl)

FIXTURE = """use scene_style::Tokens;

pub fn layout<'a>(tokens: &'a Tokens, rows: &[Row]) -> f32 {
    let pad = 12.0;
    let gap = tokens.space.md * 2;
    let fade = std::time::Duration::from_millis(140);
    let ink = "#e9edf3";
    let wash = format!("rgba({}, 0, 0, 0.5)", 9);
    let first = rows.len().min(1) as f32 + 0.0 + 1.0 + 0_f32 + 0x0;
    let pair = (pad, gap);
    let c = 'x';
    // a comment with 44 and #ffffff
    /* a block with 3 /* nested 7 */ */
    for i in 0..rows.len() {}
    pair.1 + first + 1e3
}

#[cfg(test)]
mod tests {
    #[test]
    fn sized() {
        assert_eq!(super::width(), 36.0);
    }
}
"""


def registry(root):
    (root / "Cargo.toml").write_text('[workspace.metadata.dev-app]\nvisual = ["app-ui", "viewer-tooltip", "demo-ui"]\n', encoding="utf-8")


class Findings(unittest.TestCase):
    def test_pixels_durations_and_colours_are_found_where_zero_one_tests_and_comments_are_not(self):
        found = wl.findings(FIXTURE)
        self.assertEqual(found, [
            (4, "number 12.0"),
            (5, "number 2"),
            (6, "number 140"),
            (7, "colour #e9edf3"),
            (8, "colour rgba("),
            (8, "number 9"),
            (15, "number 1e3"),
        ])

    def test_a_colour_role_path_outside_tests_is_reported_and_a_binding_read_is_not(self):
        source = "fn draw(st: &Style) {\n    let a = st.rank_ink;\n    let b = ColourRole::TextPrimary;\n}\n#[cfg(test)]\nmod tests {\n    const C: ColourRole = ColourRole::Missing;\n}\n"
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "crates" / "widget-demo" / "src" / "lib.rs"
            path.parent.mkdir(parents=True)
            path.write_text(source, encoding="utf-8")
            registry(Path(temp))
            self.assertEqual(wl.colour_roles(Path(temp)), [("crates/widget-demo/src/lib.rs", 3, "ColourRole::TextPrimary")])

    def test_only_the_widget_frame_paints_a_foot(self):
        text = 'fn marks() { out.b.text(Key::of(("bars", "foot-left")), p, &t, ink); out.b.text(Key::of(("tc", "total", n)), p, &t, ink); out.b.text(Key::of(("bars", "caption")), p, &t, ink); }\n#[cfg(test)]\nmod tests { fn t() { Key::of(("bars", "foot")); } }\n'
        found = wl.foot_painters("crates/widget-bars/src/marks.rs", text)
        self.assertEqual([line.split(": ", 1)[1].split(";")[0] for line in found], ["paints a foot 'foot-left'", "paints a foot 'total'"], "a family painting its own foot fails; a top caption and test code do not")
        self.assertEqual(wl.foot_painters(wl.FOOT_OWNER, text), [], "the widget frame owns the foot")

    def test_registered_and_widget_sources_outside_tests_are_checked(self):
        self.assertTrue(wl.checked(Path("crates/widget-table/src/layout.rs"), {"app-ui", "demo-ui"}))
        self.assertTrue(wl.checked(Path("crates/app-ui/src/popovers.rs"), {"app-ui", "demo-ui"}))
        self.assertTrue(wl.checked(Path("crates/demo-ui/src/new_page.rs"), {"app-ui", "demo-ui"}))
        self.assertFalse(wl.checked(Path("crates/app-shell/src/shell.rs"), {"app-ui", "demo-ui"}))
        self.assertFalse(wl.checked(Path("crates/widget-table/src/tests.rs"), {"app-ui", "demo-ui"}))
        self.assertFalse(wl.checked(Path("crates/widget-table/src/layout_tests.rs"), {"app-ui", "demo-ui"}))
        self.assertFalse(wl.checked(Path("crates/widget-table/tests/golden.rs"), {"app-ui", "demo-ui"}))
        self.assertFalse(wl.checked(Path("crates/scene-style/src/generated.rs"), {"app-ui", "demo-ui"}))
        self.assertFalse(wl.checked(Path("crates/widget-table/build.toml"), {"app-ui", "demo-ui"}))


class Ratchet(unittest.TestCase):
    def run_in(self, root, *args):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = wl.main(["--root", str(root), *args])
        return code, out.getvalue()

    def fixture_root(self, temp, ratchet):
        root = Path(temp)
        registry(root)
        source = root / "crates" / "widget-demo" / "src"
        source.mkdir(parents=True)
        (source / "lib.rs").write_text(FIXTURE, encoding="utf-8")
        (root / "tools").mkdir()
        (root / "tools" / "widget-literals-ratchet.json").write_text(json.dumps(ratchet), encoding="utf-8")
        return root

    def test_a_new_literal_fails_and_the_ratchet_only_falls(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.fixture_root(temp, {})
            code, out = self.run_in(root)
            self.assertEqual(code, 1)
            self.assertIn("crates/widget-demo/src/lib.rs:4: number 12.0", out)
            self.assertEqual(self.run_in(root, "--write")[0], 1)
            (root / "tools" / "widget-literals-ratchet.json").write_text(json.dumps({"crates/widget-demo/src/lib.rs": 9}), encoding="utf-8")
            code, out = self.run_in(root)
            self.assertEqual(code, 1)
            self.assertIn("below the ratchet's 9", out)
            self.assertEqual(self.run_in(root, "--write")[0], 0)
            self.assertEqual(json.loads((root / "tools" / "widget-literals-ratchet.json").read_text()), {"crates/widget-demo/src/lib.rs": 7})
            self.assertEqual(self.run_in(root)[0], 0)

    def test_a_non_visual_module_is_left_out_until_it_draws_or_disappears(self):
        name = "crates/widget-data/src/format.rs"
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            registry(root)
            source = root / "crates" / "widget-data" / "src"
            source.mkdir(parents=True)
            (root / "tools").mkdir()
            (root / "tools" / "widget-literals-ratchet.json").write_text("{}", encoding="utf-8")
            for listed in wl.NON_VISUAL:
                (root / listed).parent.mkdir(parents=True, exist_ok=True)
                (root / listed).write_text("pub fn digits() -> u32 { 3 }\n", encoding="utf-8")
            self.assertEqual(self.run_in(root)[0], 0)
            (root / name).write_text("pub fn digits(r: Rect) -> f32 { r.x0 + 3.0 }\n", encoding="utf-8")
            code, out = self.run_in(root)
            self.assertEqual(code, 1)
            self.assertIn(f"{name}:1: names Rect, so it draws and is checked", out)
            self.assertIn(f"{name}: 1 literal(s), the ratchet allows 0", out)
            (root / name).unlink()
            code, out = self.run_in(root)
            self.assertEqual(code, 1)
            self.assertIn(f"{name}: listed in NON_VISUAL but missing", out)

    def test_new_file_in_registered_crate_takes_colour_from_design(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.fixture_root(temp, {"crates/widget-demo/src/lib.rs": 7})
            file = root / "crates/demo-ui/src/new_page.rs"
            file.parent.mkdir(parents=True)
            file.write_text('const COLOUR: &str = "#123456";')
            code, out = self.run_in(root)
            self.assertEqual(code, 1)
            self.assertIn("crates/demo-ui/src/new_page.rs:1: colour #123456", out)
            self.assertIn("design/*.json", out)

    def test_the_repository_passes(self):
        self.assertEqual(self.run_in(Path(ROOT))[0], 0)


CONTROLS = """use egui::Ui;

pub fn row(ui: &mut Ui, m: &mut Menu<'_>, c: &ChromeStyle) {
    let mut on = true;
    ui.checkbox(&mut on, "Auto Record");
    let tall = c.field_height + c.popover_action_size;
    m.hit(id, Look::Segment { selected: true }, sense, style, |_, _| {});
    m.add(style, Kind::Switch { value, live });
    let quoted = "ui.checkbox( and Look::Row";
    // ui.checkbox(&mut on, "in a comment") and c.field_height
    m.hit(id, Look::Bare, sense, style, |_, _| {});
}

#[cfg(test)]
mod tests {
    fn drawn(ui: &mut Ui) {
        ui.checkbox(&mut true, "in a test");
    }
}
"""


class Controls(unittest.TestCase):
    def test_controls_drawn_outside_the_kit_are_found_where_comments_strings_tests_and_bare_hits_are_not(self):
        self.assertEqual(wl.control_findings(CONTROLS), [
            (5, "egui control ui.checkbox"),
            (6, "control size .field_height"),
            (6, "control size .popover_action_size"),
            (7, "control look Look::Segment"),
            (8, "control look Kind::Switch"),
        ])

    def test_the_kit_and_tests_are_left_out_and_every_ui_crate_is_read(self):
        self.assertFalse(wl.control_checked(Path("crates/app-ui/src/menu/controls.rs")))
        self.assertFalse(wl.control_checked(Path("crates/app-ui/src/menu/paint.rs")))
        self.assertFalse(wl.control_checked(Path("crates/app-ui/src/menu/tests.rs")))
        self.assertFalse(wl.control_checked(Path("crates/chrome-controls/src/switch.rs")))
        self.assertFalse(wl.control_checked(Path("crates/scene-style/src/generated.rs")))
        for name in ["crates/app-ui/src/popovers.rs", "crates/recorder-app/src/view.rs", "crates/app-details-ui/src/battle_paint.rs", "crates/app-details/src/details/army.rs", "crates/widget-frame/src/lib.rs"]:
            self.assertTrue(wl.control_checked(Path(name)), name)

    def test_a_new_control_outside_the_kit_fails_and_the_baseline_only_falls(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            registry(root)
            source = root / "crates" / "recorder-app" / "src"
            source.mkdir(parents=True)
            (source / "view.rs").write_text(CONTROLS, encoding="utf-8")
            (root / "tools").mkdir()
            (root / "tools" / "widget-literals-ratchet.json").write_text("{}", encoding="utf-8")
            run = lambda *args: Ratchet.run_in(self, root, *args)
            code, out = run()
            self.assertEqual(code, 1)
            self.assertIn("crates/recorder-app/src/view.rs:5: egui control ui.checkbox", out)
            self.assertIn("5 found, the ratchet allows 0", out)
            self.assertEqual(run("--write")[0], 1, "--write never raises the baseline")
            (root / "tools" / "controls-ratchet.json").write_text(json.dumps({"crates/recorder-app/src/view.rs": 6}), encoding="utf-8")
            code, out = run()
            self.assertEqual(code, 1)
            self.assertIn("below the ratchet's 6", out)
            self.assertEqual(run("--write")[0], 0)
            self.assertEqual(json.loads((root / "tools" / "controls-ratchet.json").read_text()), {"crates/recorder-app/src/view.rs": 5})
            self.assertEqual(run()[0], 0)


if __name__ == "__main__":
    unittest.main()
