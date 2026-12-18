"""Tests for tools/check-unit-tests.py: python tools/check_unit_tests_test.py"""

import importlib.util
import os
import tempfile
import unittest
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_unit_tests", os.path.join(ROOT, "tools", "check-unit-tests.py"))
cut = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cut)

QUIET = '[package]\nname = "x"\n[lib]\ntest = false\nbench = false\n'


def crate(root, name, manifest=QUIET, files=None):
    folder = Path(root) / "crates" / name
    (folder / "src").mkdir(parents=True)
    (folder / "Cargo.toml").write_text(manifest, encoding="utf-8")
    for relative, text in (files or {"src/lib.rs": "pub fn f() {}\n"}).items():
        path = folder / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")


class Sources(unittest.TestCase):

    def test_each_way_of_writing_a_test_is_found(self):
        for line in ("#[test]", "#[cfg(test)]", "#[cfg(any(test, feature = \"x\"))]", "#[cfg_attr(test, derive(Debug))]", "if cfg!(test) {", "#[tokio::test]", "#[bench]", "proptest! {"):
            self.assertEqual(len(cut.source_findings("a.rs", line + "\n")), 1, line)

    def test_an_attribute_spread_over_lines_is_found_at_its_first_line(self):
        found = cut.source_findings("a.rs", "fn f() {}\n#[cfg(all(\n    any(test, feature = \"test-support\"),\n    windows,\n))]\nfn g() {}\n")
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("a.rs:2:"))

    def test_ordinary_code_that_mentions_tests_passes(self):
        for line in ("fn latest(a: u8) {}", "let contest = 1;", "#[cfg(feature = \"capture\")]", "#[cfg(windows)]", "struct Attest;", "#[cfg(feature = \"test-support\")]", "#[cfg(any(feature = \"capture\", feature = \"test-support\"))]"):
            self.assertEqual(cut.source_findings("a.rs", line + "\n"), [], line)


class Tree(unittest.TestCase):

    def found(self, build):
        with tempfile.TemporaryDirectory() as root:
            build(root)
            return cut.findings(Path(root))

    def test_a_quiet_crate_passes(self):
        self.assertEqual(self.found(lambda root: crate(root, "widget-x")), [])

    def test_a_test_in_an_ordinary_crate_fails_with_its_line(self):
        found = self.found(lambda root: crate(root, "widget-x", files={"src/lib.rs": "pub fn f() {}\n#[cfg(test)]\nmod tests {}\n"}))
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("crates/widget-x/src/lib.rs:2:"))

    def test_the_collector_engine_and_recording_format_crates_keep_their_tests(self):
        loud = '[package]\nname = "x"\n[dev-dependencies]\nserde = "1"\n'
        files = {"src/lib.rs": "#[cfg(test)]\nmod tests { #[test] fn a() {} }\n", "tests/it.rs": "#[test] fn b() {}\n"}
        kept = ("collector-air", "engine-native", "recording-format", "replay-rows-land", "replay-journal", "replay-data")
        self.assertEqual(self.found(lambda root: [crate(root, name, loud, files) for name in kept]), [])
        self.assertEqual(len(self.found(lambda root: crate(root, "replay-frame", loud, files))), 5)
        self.assertEqual(len(self.found(lambda root: crate(root, "recording-writer-ui", loud, files))), 5)

    def test_the_end_to_end_folder_is_the_one_tests_folder_allowed(self):
        loud = '[package]\nname = "app-shell"\n[dev-dependencies]\nserde = "1"\n'
        self.assertEqual(self.found(lambda root: crate(root, "app-shell", loud, {"src/lib.rs": "pub fn f() {}\n", "tests/integration/main.rs": "#[test] fn a() {}\n"})), [])
        found = self.found(lambda root: crate(root, "app-shell", loud, {"src/lib.rs": "#[test] fn a() {}\n"}))
        self.assertEqual(len(found), 1)

    def test_a_tests_folder_dev_dependencies_and_a_testable_library_each_fail(self):
        self.assertEqual(len(self.found(lambda root: crate(root, "viewer-x", files={"src/lib.rs": "pub fn f() {}\n", "tests/it.rs": "fn a() {}\n"}))), 1)
        self.assertEqual(len(self.found(lambda root: crate(root, "viewer-x", QUIET + '[dev-dependencies]\nserde = "1"\n'))), 1)
        self.assertEqual(len(self.found(lambda root: crate(root, "viewer-x", '[package]\nname = "x"\n'))), 1)
        self.assertEqual(len(self.found(lambda root: crate(root, "viewer-x", '[package]\nname = "x"\n[lib]\ntest = false\n'))), 1)
        self.assertEqual(len(self.found(lambda root: crate(root, "viewer-x", QUIET + '[[test]]\nname = "smoke"\npath = "src/smoke.rs"\nharness = false\n'))), 1)

    def test_a_crate_with_only_a_binary_needs_no_library_lines(self):
        self.assertEqual(self.found(lambda root: crate(root, "viewer-app", '[package]\nname = "x"\n', {"src/main.rs": "fn main() {}\n"})), [])


if __name__ == "__main__":
    unittest.main()
