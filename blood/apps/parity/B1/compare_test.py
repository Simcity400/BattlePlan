"""That compare.py fails when it compared nothing, too little or something old.

usage: python tools/test-python.py blood/apps/parity/B1/compare_test.py
"""
import contextlib
import io
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

import compare


class Compare(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.folder = Path(held.name)
        for part in compare.PARTS:
            self.write(part, "draws", "")
            self.write(part, "rust", "a 1\nb 2\n")

    def write(self, part, kind, text):
        (self.folder / f"{part}.{kind}").write_text(text, encoding="utf-8", newline="\n")

    def run_it(self, *parts, answers="a 1\nb 2\n", left_out=(), code=0, folder=None):
        """What compare.py ends with, and what it said, beside a Blood side that gives these answers."""
        def blood(command):
            for part in command[command.index(str(self.folder.resolve())) + 1:]:
                if part not in left_out and not code:
                    self.write(part, "blood", answers)
            return SimpleNamespace(returncode=code)
        said = io.StringIO()
        with mock.patch.object(compare.subprocess, "run", blood), contextlib.redirect_stdout(said):
            try:
                ended = compare.main([str(folder or self.folder), *parts])
            except SystemExit as stop:
                ended = stop.code
        return ended, said.getvalue()

    def test_equal_sides_pass_and_say_how_much_was_compared(self):
        ended, said = self.run_it()
        self.assertFalse(ended)
        self.assertEqual(len(compare.PARTS), 11)
        self.assertIn("11 of 11 parts, 22 lines, 0 differ", said)
        self.assertIn("1 of 11 parts, 2 lines, 0 differ", self.run_it("wars")[1])

    def test_another_line_fails(self):
        ended, said = self.run_it("wars", answers="a 1\nb 3\n")
        self.assertIs(ended, True)
        self.assertIn("wars: 2 lines, 1 differ", said)
        self.assertIs(self.run_it("wars", answers="a 1\n")[0], True)
        self.assertIs(self.run_it("wars", answers="a 1\nb 2\nc 3\n")[0], True)

    def test_a_folder_that_is_not_there_fails(self):
        self.assertIn("nothing from the Rust side", self.run_it(folder=self.folder / "gone")[0])

    def test_a_misspelled_part_fails(self):
        self.assertIn("No part of B1: wrs", self.run_it("wrs")[0])
        self.assertIn("No part of B1: wrs", self.run_it("wars", "wrs")[0])

    def test_a_part_without_the_rust_side_fails(self):
        (self.folder / "wars.rust").unlink()
        self.assertIn("nothing from the Rust side for wars", self.run_it()[0])

    def test_old_answers_are_not_compared(self):
        self.run_it()
        self.assertIn("ended with 1", self.run_it(code=1)[0])
        self.assertEqual(list(self.folder.glob("*.blood")), [])
        self.run_it()
        self.assertIn("wrote nothing for wars", self.run_it(left_out=["wars"])[0])

    def test_two_empty_sides_are_not_equal(self):
        self.write("wars", "rust", "")
        self.assertIn("Not a line for wars", self.run_it("wars", answers="")[0])

    def test_source_code_is_never_taken_for_old_answers(self):
        here = Path(compare.__file__).parent
        self.assertIn("is source code", self.run_it(folder=here)[0])
        self.assertTrue((here / "wars.blood").is_file())


if __name__ == "__main__":
    unittest.main()
