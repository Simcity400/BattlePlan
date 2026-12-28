"""Tests for tools/check-widget-literals.py: python tools/check_widget_literals_test.py"""

import importlib.util
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("check_widget_literals", Path(__file__).with_name("check-widget-literals.py"))
wl = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(wl)


class Literals(unittest.TestCase):
    def scan(self, **files):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for name in (wl.FOOT_HOME, *wl.KEY_HOMES):
                files.setdefault(name.removesuffix(".blood").replace("/", "__"), "")
            for name, text in {"workspace": "", **files}.items():
                path = root / (name.replace("__", "/") + ".blood")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return [": ".join(line.split(": ")[:2]) for line in wl.scan(root)]

    def test_looks_are_refused_and_arithmetic_is_not(self):
        for text, what in (("let gap = 8.0", "number 8.0"), ("f(6.5f32)", "number 6.5f32"), ("let y = at + 2.0", "number 2.0"), ("g(x - 12.0)", "number 12.0"),
                           ("let c = \"#ff0000\"", "colour #ff0000"), ("let c = \"rgba(0, 0, 0, 0.5)\"", "colour rgba("), ("let c = draw.marks.Rgba.of(192, 222, 255, 255)", "colour Rgba.of(192, 222, 255)")):
            with self.subTest(text=text):
                self.assertEqual(wl.literals(text), [(1, what)])
        for text in ("let half = width / 2.0", "let y = (at + 0.5).floor()", "let v = pair.1", "let n = 8", "let a = [0.0f32; 4]", "let t = 1.0 - x", "let white = Rgba.of(255, 255, 255, 40)",
                     "// 8.0 and #ff0000", "let day = 24.0 * every", "let lines = if a { 2.0 } else { 1.0 }", "let r = -1.5707964f32", 'test "gap" { assert gap() == 8.0 }', "let id = \"#12\"", "let near = x * 0.000001"):
            with self.subTest(text=text):
                self.assertEqual(wl.literals(text), [])

    def test_only_widgets_have_no_looks_of_their_own(self):
        text = "fn f() -> f32 { 8.0 }"
        self.assertEqual(self.scan(pkg__widget__bars__bars=text, pkg__draw__style__made=text, pkg__widget__bars__bars_tests=text), ["pkg/widget/bars/bars.blood:1: number 8.0"])

    def test_the_foot_belongs_to_the_frame(self):
        text = 'fn f() { out.words(draw.marks.Key.of(("bars", "total", 1)), line); out.words(Key.of(("bars", "total width")), l); out.words(Key.of(("bars", "totals")), l) }'
        self.assertEqual(self.scan(pkg__widget__bars__draw=text, pkg__widget__core__foot=text), ["pkg/widget/bars/draw.blood:1: paints a foot 'total'", "pkg/widget/bars/draw.blood:1: paints a foot 'total width'"])

    def test_controls_and_keys_have_one_home(self):
        text = "fn f() { row(c.field_height); if key is .F5 { go() } }"
        self.assertEqual(self.scan(pkg__app__pages__page=text, pkg__ui__controls__kit=text, pkg__settings__keys__actions=text, pkg__app__base__routing=text),
                         ["pkg/app/base/routing.blood:1: control size .field_height", "pkg/app/pages/page.blood:1: control size .field_height", "pkg/app/pages/page.blood:1: .F5", "pkg/ui/controls/kit.blood:1: .F5"])
        self.assertEqual(self.scan(pkg__app__pages__page="fn f() { if key is .F10 && mods.shift { menu() } } // .F5"), [], "a key that nobody can bind")

    def test_a_home_that_is_gone_is_named(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "workspace.blood").write_text("", encoding="utf-8")
            (Path(folder) / "pkg" / "widget" / "core").mkdir(parents=True)
            self.assertEqual([line.split(":")[0] for line in wl.scan(Path(folder))], [wl.FOOT_HOME])


if __name__ == "__main__":
    unittest.main()
