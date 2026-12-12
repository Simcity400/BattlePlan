"""Tests for tools/check-ui-copy.py: python tools/check_ui_copy_test.py"""

import importlib.util
import os
import tempfile
import unittest
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_ui_copy", os.path.join(ROOT, "tools", "check-ui-copy.py"))
uc = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(uc)

FIXTURE = """fn notices(m: &mut Menu, why: &str, path: &Path, names: &[String]) {
    m.wrapped(&format!("Couldn’t save your settings: {why}"), TypeRole::Body, ink);
    m.label(&format!("{:?}", scope), TypeRole::Body, ink, false);
    ui.colored_label(warn, format!("{} couldn’t be read: {}", name, error));
    lines.push(LibLine::Note(format!("Saved to {}", path.display())));
    hud.show_pill(names.join(", "), false, now);
    m.note("TODO wording");
    let shown = Status::failed(SETTINGS_NOT_SAVED).reason(why).details(&format!("{why} at {}", path.display()));
    m.text(&format!("{title} · {}", lines.len()), TypeRole::Label, ink);
    m.wrapped(&crate::chrome::shown_names(names, 3).join(", "), TypeRole::Body, ink);
    m.wrapped(why, TypeRole::Label, c.negative_ink);
}
#[cfg(test)]
mod tests {
    fn t(m: &mut Menu) { m.label(&format!("{why}"), TypeRole::Body, ink, false); }
}
"""


class Refusals(unittest.TestCase):
    def test_causes_debug_paths_lists_and_placeholders_at_label_sinks_are_refused_and_reasons_details_and_tests_are_not(self):
        found = [(line, sink, problem) for line, sink, problem in uc.refusals(FIXTURE)]
        self.assertEqual(found, [
            (2, "wrapped", "the cause 'why'"),
            (3, "label", "Debug formatting"),
            (4, "colored_label", "the cause 'error'"),
            (5, "Note", "a path"),
            (6, "show_pill", "an unbounded joined list"),
            (7, "note", "the placeholder 'TODO wording'"),
            (11, "wrapped", "the cause 'why'"),
        ])

    def test_a_refusal_names_file_line_and_sink(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            source = root / "crates" / "app-ui" / "src" / "notices.rs"
            source.parent.mkdir(parents=True)
            source.write_text(FIXTURE, encoding="utf-8")
            lines = uc.scan(root)
        self.assertEqual(len(lines), 7)
        self.assertTrue(lines[0].startswith("crates/app-ui/src/notices.rs:2: wrapped is handed the cause 'why'"), lines[0])


REASONS = """pub const ABSENT: &str = "AirLossTotals holds no air losses for this country at this hour";
pub const KEPT: &str = "Air losses were not recorded for this country at this hour";
pub const COLUMN: ColumnSpec = ColumnSpec::new("taken", CellKind::Value, "Own losses read from AirLossTotals");
pub static LOSSES: Descriptor = Descriptor { name: "air.losses", missing: "The hour is refused while TagHolders is not complete" };
fn read(table: &In<'_>) -> Value {
    let trait_type = reason("The trait's definition gives no trait_type");
    let ok = reason(&format!("Air losses for {country} were not recorded"));
    debug_assert!(table.complete(), "TagHolders must be complete here");
    Value::NotRecorded(reason(&format!("{name} has no row in CountryLinks")))
}
#[cfg(test)]
mod tests {
    const PINNED: &str = "ArmyTotals holds no row for this slot at this hour";
}
"""


class Reasons(unittest.TestCase):
    def test_a_sentence_naming_an_identifier_is_refused_and_documentation_panics_placeholders_and_tests_are_not(self):
        found = [(line, word) for line, word, _ in uc.reason_refusals(REASONS)]
        self.assertEqual(found, [(1, "AirLossTotals"), (6, "trait_type"), (9, "CountryLinks")])

    def test_a_reason_crate_is_scanned_by_name(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            source = root / "crates" / "native-air" / "src" / "losses.rs"
            source.parent.mkdir(parents=True)
            source.write_text(REASONS, encoding="utf-8")
            lines = uc.reason_scan(root)
        self.assertEqual(len(lines), 3)
        self.assertTrue(lines[0].startswith("crates/native-air/src/losses.rs:1: a reason names 'AirLossTotals'"), lines[0])


if __name__ == "__main__":
    unittest.main()
