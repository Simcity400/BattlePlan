"""Tests for tools/check-label-case.py: python tools/check_label_case_test.py"""

import importlib.util
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_label_case", os.path.join(ROOT, "tools", "check-label-case.py"))
lc = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lc)

FIXTURE = """const LOOK: &str = "Army size";
const CHOICES: &[(&str, &str)] = &[("lines", "Lines over time"), ("race", "Race")];
pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: "Rank by", kind: OptionKind::Choice { choices: &[("men", "Fielded manpower"), ("ic", "IC")], default: "men" } };
pub const SHOWN: OptionSpec = OptionSpec { name: "shown", label: "Lines Shown", kind: OptionKind::Choice { choices: CHOICES, default: "lines" }.shown_when(When::on("x")) };
pub static VIEW: View = View { kind: "army-size", view: "race", title: LOOK, group: "army", label: "Share of the World", program: Program::Bars(race) };
pub const MEN: ColumnSpec = ColumnSpec::new("men", CellKind::Value, "the meaning is a sentence").label("Manpower").unit("people").decimals(2);
pub const PP: ColumnSpec = ColumnSpec::new("pp", CellKind::Value, "points").label("Resistance Speed").unit("pp per Day");
const PRESETS: &[StaticPreset] = &[StaticPreset { id: "a", kind: "k", view: "v", title: "Factories: By type", category: "Economy", choices: &[("values", "recorded")] }];
static ROWS: Choices = Choices { dataset: &D, key: "", label: "name", choose: "Choose a region", find: "Find a region", unset: Unset::Every };
pub const FLOW: OptionSpec = between(&[("in", "Imports in"), ("out", "Exports Out")]);
// label: "Not read"
#[cfg(test)]
mod tests {
    const T: OptionSpec = OptionSpec { name: "t", label: "test label", kind: OptionKind::Toggle { default: false } };
}
struct ColumnDef { key: &'static str, label: &'static str, hint: &'static str }
const COLUMNS: [ColumnDef; 2] = [ColumnDef { key: "men", label: "Fielded manpower", hint: "a sentence" }, ColumnDef { key: "ic", label: "Factories", hint: "a sentence" }];
const fn figure(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec { ColumnSpec::new(key, CellKind::Value, meaning).label(label) }
pub const WON: ColumnSpec = figure("won", "Battles won", "a sentence");
fn row(label: &str) -> Row { Row { label } }
const SAID: Row = row("Look around");
"""


class Refusals(unittest.TestCase):
    def test_each_title_case_site_is_read_and_sentences_keys_comments_and_tests_are_not(self):
        found = [(line, site, label) for line, site, label, _ in lc.refusals(FIXTURE)]
        self.assertEqual(found, [
            (1, "View title", "Army size"),
            (2, "choice label", "Lines over time"),
            (3, "OptionSpec label", "Rank by"),
            (3, "choice label", "Fielded manpower"),
            (6, "ColumnSpec unit", "people"),
            (8, "StaticPreset title", "Factories: By type"),
            (10, "choice label", "Imports in"),
            (17, "ColumnDef label", "Fielded manpower"),
            (19, "figure label", "Battles won"),
        ])

    def test_small_words_pass_only_between_the_first_and_last_word_and_known_units_pass(self):
        self.assertIsNone(lc.lowercase_word("Share of the World"))
        self.assertIsNone(lc.lowercase_word("pp per Day"))
        self.assertIsNone(lc.lowercase_word("eAPM"))
        self.assertIsNone(lc.lowercase_word("Day/Night Cycle (HP)"))
        self.assertEqual(lc.lowercase_word("Of the World"), None)
        self.assertEqual(lc.lowercase_word("of the World"), "of")
        self.assertEqual(lc.lowercase_word("Taken by"), "by")
        self.assertEqual(lc.lowercase_word("Losses (ours)"), "(ours)")
        self.assertEqual(lc.lowercase_word("Kills/losses"), "losses")


class Scan(unittest.TestCase):
    def test_a_refusal_names_file_line_and_label_and_test_files_are_skipped(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "crates" / "native-demo" / "src"
            source.mkdir(parents=True)
            (source / "view.rs").write_text('\npub const A: OptionSpec = OptionSpec { name: "a", label: "Area fill", kind: K };\n', encoding="utf-8")
            (source / "view_tests.rs").write_text('const B: OptionSpec = OptionSpec { name: "b", label: "lower", kind: K };\n', encoding="utf-8")
            lines = [line for line in lc.scan(root) if "PENDING" not in line]
        self.assertEqual(lines, ["crates/native-demo/src/view.rs:2: OptionSpec label 'Area fill': 'fill' starts in lowercase; write it in Title Case"])

    def test_a_pending_file_is_skipped_while_it_refuses_and_fails_once_it_does_not(self):
        name = "crates/native-demo/src/rebuilt.rs"
        with mock.patch.dict(lc.PENDING, {name: "rebuilt elsewhere"}), tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            path = root / name
            path.parent.mkdir(parents=True)
            path.write_text('const A: OptionSpec = OptionSpec { name: "a", label: "Area fill", kind: K };\n', encoding="utf-8")
            pending = [line for line in lc.scan(root) if line.startswith(name)]
            self.assertEqual(pending, [])
            path.write_text('const A: OptionSpec = OptionSpec { name: "a", label: "Area Fill", kind: K };\n', encoding="utf-8")
            pending = [line for line in lc.scan(root) if line.startswith(name)]
        self.assertEqual(pending, [f"{name}: listed in PENDING but every label is in Title Case; remove it from the list"])


if __name__ == "__main__":
    unittest.main()
