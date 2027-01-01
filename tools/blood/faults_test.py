"""What the compiler takes without a word is found: python tools/blood/faults_test.py"""
import contextlib
import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path[:0] = [str(Path(__file__).resolve().parent)]

import faults


class Faults(unittest.TestCase):
    def kinds(self, text, name="pkg/a/a.blood"):
        return [(line, kind) for line, kind, _ in faults.faults(name, text)]

    def test_an_answer_that_nobody_looks_at(self):
        self.assertEqual(self.kinds("fn f() {\n    try save()\n    ch.try_send(2)\n    done()\n}\n"), [(2, "dropped"), (3, "dropped")])
        for text in ("fn f() -> R {\n    try save()\n}\n", "fn f() {\n    let _ = try save()\n    try save() catch { _ => {} }\n    done()\n}\n", "fn f() {\n    try { save()? } catch { _ => {} }\n    done()\n}\n",
                     "let (a, b) = all {\n    try one()\n    try two()\n    try three()\n}\n", "fn f() {\n    if ch.try_send(2) { done() }\n    done()\n}\n", "fn f() {\n    // try save()\n    done()\n}\n",
                     "fn f() {\n    let a = both(\n        try one(),\n        try two()\n    )\n    done()\n}\n", "fn f() {\n    let a =\n        ch.try_send(2)\n            && b\n    done()\n}\n"):
            with self.subTest(text=text):
                self.assertEqual(self.kinds(text), [])

    def test_a_copy_that_may_be_cut(self):
        cut = "fn f() {\n    let _ = std.slice.copy_from(mut to, from)\n    target.copy_from(from)\n    let n = map.read_le(100, 8)\n}\n"
        self.assertEqual(self.kinds(cut), [(2, "cut"), (3, "cut"), (4, "cut")])
        self.assertEqual(self.kinds("fn f() -> u64 {\n    let n = target.copy_from(from)\n    if shown.copy_from(hour) { due() }\n    copy_from(a)\n    target.copy_from(b)\n}\n"), [], "somebody gets the answer")
        self.assertEqual(self.kinds(cut, faults.HOME), [])

    def test_a_number_that_is_rounded_twice(self):
        self.assertEqual(self.kinds("let a: f32 = 7.038531e-26\n"), [(1, "rounded")])
        self.assertEqual(self.kinds("let a = 7.038531e-26f32\nlet b = 0.1\nlet c = 16_777_217.0\nlet d = 1e300\n// 7.038531e-26\n"), [])

    def test_a_test_that_ends_the_process(self):
        text = 'test "it ends" {\n    std.os.exit(0)\n    first.abort()\n}\n'
        self.assertEqual(self.kinds(text), [(2, "ends")])
        self.assertEqual(self.kinds("fn stop() {\n    std.os.exit(0)\n}\n"), [])
        self.assertEqual(self.kinds("fn stop() {\n    std.os.exit(0)\n}\n", "pkg/a/a_tests.blood"), [(2, "ends")])

    def test_a_file_of_ours_in_a_folder_called_build_is_looked_at(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(faults, "TREE", Path(folder)):
            for name in ("pkg/exe/build/build.blood", "pkg/exe/.blood-fresh/left.blood"):
                path = Path(folder, name)
                path.parent.mkdir(parents=True)
                path.write_text("fn f() {\n    try save()\n    done()\n}\n", encoding="utf-8")
            for asked in ([], ["pkg/exe/build/build.blood"]):
                with contextlib.redirect_stderr(io.StringIO()) as said:
                    self.assertEqual(faults.main(asked or ["pkg"]), 1)
                self.assertEqual(said.getvalue().strip(), "pkg/exe/build/build.blood:2: dropped: try save()")

    def test_the_command_says_which_file_and_line(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(faults, "TREE", Path(folder)):
            path = Path(folder, "pkg", "a", "a.blood")
            path.parent.mkdir(parents=True)
            path.write_text("fn f() {\n    try save()\n    done()\n}\n", encoding="utf-8")
            with contextlib.redirect_stderr(io.StringIO()) as said:
                self.assertEqual(faults.main(["pkg/a"]), 1)
                self.assertEqual(faults.main(["pkg/none"]), 1)
            self.assertEqual(said.getvalue(), "pkg/a/a.blood:2: dropped: try save()\nno file of Blood there\n")


if __name__ == "__main__":
    unittest.main()
