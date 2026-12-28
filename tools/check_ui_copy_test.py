"""Tests for tools/check-ui-copy.py: python tools/check_ui_copy_test.py"""

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("check_ui_copy", Path(__file__).with_name("check-ui-copy.py"))
uc = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(uc)

LABELS = """fn notices(mut m: Menu, why: str, d: Digest) {
    m.wrapped("Couldn\\u{2019}t save your settings: $why", .Body)
    m.label("${row.names.len()} couldn\\u{2019}t be read: ${own.error}", .Body)
    m.note("Saved to ${job.path}")
    m.note("Gaps: ${std.text.join(gaps, ", ")}")
    m.note("TODO wording")
    m.status(KEY, ui.controls.Status { tone: .Error, title: own.why.clone(), reason: .Some(why) }, false)
    m.text(why, .Label)
    let shown = Status { title: NOT_SAVED, reason: .Some(why), details: "$why at $path" }
    m.text("$title \\u{00b7} ${lines.len()}", .Label)
    m.wrapped(std.text.join(shown_names(names, 3), ", "), .Body)
    m.text(title_of(why), .Label)
    d.text(why)
}
test "a menu" { m.label("$why", .Body) }
"""
REASONS = """const ABSENT: str = "AirLossTotals holds no air losses for this country"
const KEPT: str = "Air losses were not recorded for this country"
const COLUMNS: [Column; 1] = [Column { key: "taken", meaning: "Own losses read from AirLossTotals" }]
fn f() { assert ready, "The AirLossTotals are there" }
fn g() -> str { "${name} waits for holder_slot" }
fn h() { fail Refused { why: "AirLossTotals slots are not dense" } }
fn i() { taken_column("taken", "Losses from AirLossTotals") }
const OURS: str = "Open BattlePlan first"
"""


class Copy(unittest.TestCase):
    def root(self, **files):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        for name, text in {"workspace__blood": "", **files}.items():
            path = root / name.replace("__", "." if name == "workspace__blood" else "/")
            path = path if path.suffix else path.with_suffix(".blood")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        return root

    def test_causes_paths_lists_and_placeholders_at_labels_are_refused_and_reasons_details_and_tests_are_not(self):
        self.assertEqual(uc.refusals(LABELS), [(2, "wrapped", "the cause 'why'"), (3, "label", "the cause 'error'"), (4, "note", "the path 'path'"), (5, "note", "an unbounded joined list"),
                                               (6, "note", "the placeholder 'TODO wording'"), (7, "Status", "the cause 'why'"), (8, "text", "the cause 'why'")])
        lines = uc.scan(self.root(pkg__app__menus__notices=LABELS, pkg__facts__notices=LABELS))
        self.assertEqual(len(lines), 7)
        self.assertTrue(lines[0].startswith("pkg/app/menus/notices.blood:2: wrapped is handed the cause 'why'"), lines[0])

    def test_a_reason_that_names_an_identifier_is_refused_and_documentation_is_not(self):
        lines = uc.reason_scan(self.root(pkg__facts__air__losses=REASONS, pkg__facts__all__air=REASONS, pkg__app__start=REASONS))
        self.assertEqual([line.split(";")[0] for line in lines], ["pkg/facts/air/losses.blood:1: a reason names 'AirLossTotals'", "pkg/facts/air/losses.blood:5: a reason names 'holder_slot'"])

    def test_the_recordings_own_words_are_refused_unless_they_are_listed(self):
        said = 'const A: str = "Nobody recorded this stretch"\nconst B: str = "Only partly read"\nconst C: str = "No strategic bombing"\n'
        root = self.root(pkg__views__air__air=said)
        self.assertEqual([line.split(",")[0] for line in uc.vocabulary_scan(root)], ["pkg/views/air/air.blood:1: user text says 'stretch'", "pkg/views/air/air.blood:2: user text says 'only partly read'"])
        (root / "tools").mkdir()
        (root / uc.ALLOW).write_text("pkg/views/air/air.blood stretch\npkg/views/air/air.blood read\npkg/views/gone.blood dataset\n", encoding="utf-8")
        self.assertEqual(uc.vocabulary_scan(root), ["tools/ui-copy.allow: stale entry pkg/views/gone.blood dataset matches no sentence"])

    def test_a_widget_never_says_what_is_missing(self):
        text = 'const A: str = "Parts Not Recorded"\nconst B: str = "\u2014"\nconst C: str = "The month was not recorded"\nconst D: str = "At Least Two"\nconst E: str = "at least 3"\n'
        self.assertEqual(uc.disclaimers(text), ([(1, "Parts Not Recorded"), (2, "a dash as a missing value")], 3))
        root = self.root(pkg__widget__bars__bars='const C: str = "The month was not recorded"\n', pkg__facts__a='const C: str = "The month was not recorded"\n')
        self.assertEqual(len(uc.disclaimer_scan(root, {})), 1)
        self.assertEqual(uc.disclaimer_scan(root, {"pkg/widget/bars/bars.blood": 1}), [])
        (root / "tools").mkdir()
        self.assertEqual(uc.main(["--root", str(root)]), 1)
        self.assertEqual(uc.main(["--root", str(root), "--write-baseline"]), 0)
        self.assertEqual(json.loads((root / uc.BASELINE).read_text(encoding="utf-8")), {"pkg/widget/bars/bars.blood": 1})
        self.assertEqual(uc.main(["--root", str(root)]), 0)


if __name__ == "__main__":
    unittest.main()
