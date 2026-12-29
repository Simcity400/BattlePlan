"""Test registration and execution across Linux and Windows."""
import contextlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import kit


class TestProgram(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.source = self.root / "pkg" / "example" / "inline.blood"
        self.source.parent.mkdir(parents=True)
        self.source.write_text('namespace example\ntest "Always" {}\n@target(os: "windows")\ntest "Win" {}\n'
                               '@target(os: "linux") test "Linux" {}\n', encoding="utf-8")
        self.file = "blood/pkg/example/inline.blood"

    def test_inline_tests_are_selected_by_target_and_path(self):
        for target, native in (("linux", "Linux"), ("windows", "Win")):
            selected = list(kit.inventory(self.root, kit.sources(self.root), ["pkg/example"], target))
            self.assertEqual(selected, [(self.file, "Always"), (self.file, native)])
        self.assertEqual(list(kit.inventory(self.root, kit.sources(self.root), ["pkg/ex"], "linux")), [])

    def test_a_mistyped_target_or_path_never_runs_a_different_suite(self):
        with self.assertRaises(SystemExit):
            kit.target_name("windwos")
        with self.assertRaises(SystemExit):
            kit.selected_paths(self.root, ["pkg/example", "pkg/missing"])
        self.assertEqual(kit.selected_paths(self.root / "pkg" / "..", ["./pkg/example/"]), ["pkg/example"])

    def test_check_passes_the_target_and_keeps_the_complete_verdict(self):
        compiler = self.root / "compiler"
        for code in (0, 1, 4, 76):
            with self.subTest(code=code), patch.object(kit.subprocess, "run") as run:
                run.return_value.returncode = code
                self.assertEqual(kit.check(self.root, compiler, "windows", ["pkg/example"]), code)
                run.assert_called_once_with([sys.executable, "-B", compiler / "check.py", "--target", "windows",
                                             "--workspace", self.root, "pkg/example"])

    def test_an_empty_source_selection_is_rejected_before_checking(self):
        (self.root / "pkg/empty").mkdir()
        with patch.object(kit.subprocess, "run") as run, self.assertRaises(SystemExit):
            kit.check(self.root, self.root / "compiler", "linux", ["pkg/empty"])
        run.assert_not_called()

    def run_plan(self, report, *, key=None, code=0):
        target = "windows" if sys.platform == "win32" else "linux"
        plan = dict(target=target, tests=[(self.file, "Always")], key=key)
        (self.root / "tests.json").write_text(json.dumps(plan), encoding="utf-8")
        done = subprocess.CompletedProcess([], code, report, "")
        with patch.object(kit.subprocess, "run", return_value=done) as run, contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            return kit.run_tests(self.root), run.call_args.args[0][1:]

    def test_a_success_needs_every_result_once_and_a_clean_finish(self):
        passed = f"ok\t{self.file}:2:1 Always\n"
        end = "tests to 1: passed 1, failed 0, trapped 0, crashed 0\n"
        self.assertEqual(self.run_plan(passed + end), (0, []))
        for report in (passed, end, passed * 2 + end, passed + end.replace("failed 0", "failed 1"),
                       passed + end.replace("passed 1", "passed 0"), passed.replace("Always", "Another") + end):
            with self.subTest(report=report):
                self.assertEqual(self.run_plan(report)[0], 1)
        self.assertEqual(self.run_plan(passed + end, code=1)[0], 1)

    def test_a_filter_uses_the_case_in_the_source_for_the_native_program(self):
        report = f"ok\t{self.file}:2:1 Always\ntests to 2: passed 1, failed 0, trapped 0, crashed 0\n"
        self.assertEqual(self.run_plan(report, key="always"), (0, ["0/1", "Always"]))


if __name__ == "__main__":
    unittest.main()
