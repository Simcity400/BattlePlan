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


VOCABULARY = """pub const READ_IN_PART: &str = "Read In Part";
pub const SINCE: &str = "Since The Stretch Began";
pub const BETWEEN: &str = "Between reads";
pub const PART: &str = "Part Not Recorded";
pub const REASON: &str = "Air losses were read only in part at this hour";
pub const OLD: &str = "Scores were only partly read";
pub const NOW: &str = "Air losses were only partly recorded at this hour";
pub static D: Descriptor = Descriptor { name: "air.losses", missing: "The dataset holds no row while the stretch is open" };
#[cfg(test)]
mod tests {
    const SAID: &str = "Read In Part 4 Times";
}
"""

WIDGET = """fn tip(m: &Model, anchor: Rect) -> Tooltip {
    let why = "Bombing in hours the recording missed is not counted";
    Tooltip::new("Damage", None, Vec::new(), anchor).note(Some(why.to_owned()))
}
fn foot(b: &mut Builder) {
    b.empty_because("No Bombing", "Nothing was read");
    let key = "Part Not Recorded";
    let fine = "No Bombing Damage";
    panic!("the table was not recorded");
}
#[cfg(test)]
mod tests {
    const SAID: &str = "Counted Since 14 Aug 1939";
}
"""


class Vocabulary(unittest.TestCase):
    def test_the_recording_s_own_words_are_refused_in_user_text_and_its_documentation_and_tests_are_not(self):
        found = [(line, word) for line, word, _ in uc.vocabulary_refusals(VOCABULARY)]
        self.assertEqual(found, [(1, "read in part"), (2, "stretch"), (3, "between reads"), (5, "read only in part"), (6, "only partly read")], "the app's own words, partly recorded, pass")

    def test_a_listed_sentence_passes_and_a_listed_sentence_that_is_gone_is_stale(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            source = root / "crates" / "widget-data" / "src" / "missing.rs"
            source.parent.mkdir(parents=True)
            source.write_text(VOCABULARY, encoding="utf-8")
            (root / "tools").mkdir()
            (root / uc.ALLOW).write_text("# a comment\ncrates/widget-data/src/missing.rs stretch\ncrates/widget-data/src/gone.rs dataset\n", encoding="utf-8")
            lines = uc.vocabulary_scan(root)
        self.assertEqual(len(lines), 5, lines)
        self.assertTrue(lines[0].startswith("crates/widget-data/src/missing.rs:1: user text says 'read in part'"), lines[0])
        self.assertTrue(lines[1].startswith("crates/widget-data/src/missing.rs:3: user text says 'between reads'"), lines[1])
        self.assertTrue(lines[2].startswith("crates/widget-data/src/missing.rs:5: user text says 'read only in part'"), lines[2])
        self.assertTrue(lines[3].startswith("crates/widget-data/src/missing.rs:6: user text says 'only partly read'"), lines[3])
        self.assertEqual(lines[4], "tools/ui-copy.allow: stale entry crates/widget-data/src/gone.rs dataset matches no sentence")

class Disclaimers(unittest.TestCase):
    def test_a_mechanism_or_label_that_says_what_is_missing_is_refused_and_other_disclaimer_strings_are_counted(self):
        banned, counted = uc.disclaimers(WIDGET)
        self.assertEqual(banned, [(3, "Tooltip::new(\"Damage\", None, Vec::new(), anchor).note("), (6, "empty_because"), (7, "Part Not Recorded")])
        self.assertEqual(counted, 1, "the reason is counted, the panic and the test are not")

    def test_a_bare_dash_as_a_missing_value_is_refused(self):
        banned, _ = uc.disclaimers(r'const MISSING: &str = "\u{2014}";' + '\nconst SEP: &str = " \u2014 ";\nfn f() -> String { "\u2014".to_owned() }\nconst OK: &str = "A \u2014 B";\n')
        self.assertEqual([line for line, _ in banned], [1, 3], "a dash on its own is refused; a dash between words is a separator")

    def test_a_widget_file_may_hold_no_more_disclaimer_strings_than_its_allowance(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            source = root / "crates" / "widget-bars" / "src" / "facts.rs"
            source.parent.mkdir(parents=True)
            source.write_text('const A: &str = "This figure was not recorded";\nconst B: &str = "Read only in part at this hour";\n', encoding="utf-8")
            over = uc.disclaimer_scan(root, {"crates/widget-bars/src/facts.rs": 1})
            within = uc.disclaimer_scan(root, {"crates/widget-bars/src/facts.rs": 2})
        self.assertEqual(len(over), 1)
        self.assertTrue(over[0].startswith("crates/widget-bars/src/facts.rs: 2 string(s)"), over[0])
        self.assertEqual(within, [])


if __name__ == "__main__":
    unittest.main()
