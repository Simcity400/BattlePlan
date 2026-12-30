"""Test registration and execution across Linux and Windows."""
import contextlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

import kit
import lint_warnings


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

    def test_unresolved_c_calls_prevent_publishing_a_binary_and_its_import_library(self):
        output = self.root / "out" / "example.dll"
        imports = output.with_suffix(".lib")
        missing = "back: no library has example_missing, its address is 0"
        clean = "0 LEFT\n"

        def compile_one(command, *, env):
            pending = Path(command[command.index("-o") + 1])
            self.assertEqual(pending.name, output.name)
            pending.write_bytes(b"program")
            pending.with_suffix(".lib").write_bytes(b"exports")
            if report is not None:
                (Path(command[command.index("--keep") + 1]) / "said").write_text(report, encoding="utf-8")
            return subprocess.CompletedProcess(command, status)

        for report, status, want in ((None, 76, 76), (None, 0, 1), ("", 0, 1), (missing + "\n" + clean, 0, 1), (clean, 0, 0)):
            with self.subTest(report=report, status=status), patch.object(subprocess, "run", side_effect=compile_one), \
                    contextlib.redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(kit.build_program(["compiler", "example", "--library"], output), want)
                self.assertEqual(output.exists(), want == 0)
                self.assertEqual(imports.exists(), want == 0)
                if report and missing in report:
                    self.assertIn(missing, errors.getvalue())

    def test_check_shows_every_held_back_location_and_preserves_each_verdict(self):
        compiler = self.root / "compiler"
        first = Mock()
        held = "HELD BACK unsure: pkg/example/inline.blood:2:1\nHELD BACK mode_mix: pkg/example/inline.blood:3:1"
        refused = "FIRST ANSWER syntax: pkg/example/inline.blood:4:2: missing name\n    test"
        clean = "first answer: finds nothing, 0.2 s (1 files, silent on 0)"
        for code, report in ((0, clean), (4, clean.replace("on 0", "on 2") + "\n" + held),
                             (1, "first answer: 1 refusals\n" + refused + "\n" + held),
                             (76, "first answer: none, not finished"), (76, ""), (76, clean.replace("1 files", "0 files")),
                             (76, clean.replace("on 0", "on 2")), (76, clean + "\n" + held)):
            with self.subTest(report=report), patch.dict(sys.modules, first=first, build=Mock(lay=shutil.copytree)), \
                    patch.dict(os.environ), contextlib.redirect_stdout(io.StringIO()) as output, \
                    contextlib.redirect_stderr(io.StringIO()) as errors:
                first.answer.side_effect = lambda *args: print(report, file=sys.stderr)
                first.answer.reset_mock()
                self.assertEqual(kit.check(self.root, compiler, "windows", ["pkg/example"]), code)
                first.answer.assert_called_once()
                _, files, paths, front, packages, rules = first.answer.call_args.args
                self.assertIn(self.file, files)
                self.assertEqual(paths, ["pkg/example"])
                self.assertEqual(front, str(compiler / "front"))
                self.assertEqual(packages, str(compiler / "pkgs"))
                self.assertEqual(rules, ["all", "-quote_or_hole", "-not_exhaustive_perhaps"])
                self.assertEqual(os.environ["FIRST_TARGET"], "windows")
                if held in report:
                    self.assertIn(held, errors.getvalue())
                if code == 1:
                    self.assertEqual(output.getvalue(), "syntax\tpkg/example/inline.blood:4:2\tmissing name\n")

    def test_default_check_uses_all_workspace_members_and_not_the_compiler_examples(self):
        (self.root / "workspace.blood").write_text('Workspace { members: ["pkg/*", "apps/parity/*"] }')
        for name in ("pkg/example", "apps/parity/another", "toolchain/faults/invalid", "vendor/bgpu/pkg/separate"):
            folder = self.root / name
            folder.mkdir(parents=True, exist_ok=True)
            (folder / "package.blood").write_text(f'Package {{ name: "{folder.name}" }}')
            (folder / "main.blood").write_text(f"namespace {folder.name}\n")
        with patch("check.ask", return_value=0) as run:
            kit.check(self.root, self.root / "compiler", "linux", [])
            self.assertEqual(run.call_args.args[-1], ["apps/parity/another", "pkg/example"])

    def test_a_workspace_without_members_cannot_fall_back_to_a_directory_scan(self):
        (self.root / "workspace.blood").write_text('Workspace { members: ["apps/*"] }')
        with patch("check.ask") as run, self.assertRaises(SystemExit):
            kit.check(self.root, self.root / "compiler", "linux", [])
        run.assert_not_called()

    def test_an_empty_source_selection_is_rejected_before_checking(self):
        (self.root / "pkg/empty").mkdir()
        with patch("check.ask") as run, self.assertRaises(SystemExit):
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

    def test_ci_parts_cover_the_inventory_once_and_each_part_must_finish(self):
        target = "windows" if sys.platform == "win32" else "linux"
        tests = [(self.file, name) for name in ("A", "B", "C")]
        (self.root / "tests.json").write_text(json.dumps(dict(target=target, tests=tests, key=None)), encoding="utf-8")
        a, b, c = [f"ok\t{self.file}:2:1 {name}\n" for _, name in tests]
        first = a + "tests to 1: passed 1, failed 0, trapped 0, crashed 0\n"
        second = b + c + "tests to 3: passed 2, failed 0, trapped 0, crashed 0\n"
        for report, code, expected in ((second, 0, 0), (second, 1, 1), (b + c, 0, 1),
                                       (second.replace("to 3", "to 2"), 0, 1),
                                       (second.replace("passed 2", "passed 1"), 0, 1),
                                       (second.replace("crashed 0", "crashed 1"), 0, 1),
                                       (second.replace(c, a), 0, 1), (second.replace(b, ""), 0, 1)):
            def execute(command, **kwargs):
                if command[1:] == ["0/2"]:
                    return subprocess.CompletedProcess(command, 0, first, "")
                self.assertEqual(command[1:], ["1/2"])
                return subprocess.CompletedProcess(command, code, report, "== blood/pkg/example/inline.blood:3:1 B\nassertion\n")

            with self.subTest(report=report, code=code), patch.dict(os.environ, GITHUB_ACTIONS="true"), \
                    patch.object(os, "cpu_count", return_value=2), patch.object(subprocess, "run", side_effect=execute) as run, \
                    contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(kit.run_tests(self.root), expected)
                self.assertEqual(run.call_count, 2)
                if code:
                    self.assertIn("assertion", errors.getvalue())

    def test_failed_cases_are_readable_after_output_from_passing_tests(self):
        target = "windows" if sys.platform == "win32" else "linux"
        tests = [(self.file, name) for name in ("A", "B")]
        (self.root / "tests.json").write_text(json.dumps(dict(target=target, tests=tests, key=None)), encoding="utf-8")
        failed = f"{self.file}:2:1 A"
        passed = f"{self.file}:3:1 B"
        output = f"ASSERT\t{failed}\nok\t{passed}\ntests to 2: passed 1, failed 1, trapped 0, crashed 0\n"
        errors = f"== {failed}\nassert failed here\n== {passed}\nbackground output\n"
        done = subprocess.CompletedProcess([], 1, output, errors)
        log = io.StringIO()
        with patch.dict(os.environ, GITHUB_ACTIONS="false"), patch.object(subprocess, "run", return_value=done), \
                contextlib.redirect_stdout(log), contextlib.redirect_stderr(log):
            self.assertEqual(kit.run_tests(self.root), 1)
        text = log.getvalue()
        for message in ("assert failed here", f"ASSERT\t{failed}", "tests to 2:", "Not passed (1):"):
            self.assertLess(text.index("background output"), text.index(message))
        self.assertNotIn(f"== {passed}", text)

    def test_a_filter_uses_the_case_in_the_source_for_the_native_program(self):
        report = f"ok\t{self.file}:2:1 Always\ntests to 2: passed 1, failed 0, trapped 0, crashed 0\n"
        self.assertEqual(self.run_plan(report, key="always"), (0, ["0/1", "Always"]))

    def test_lint_counts_can_only_shrink_for_the_same_file_and_rule(self):
        counts = lint_warnings.counts

        one = counts("pkg/a.blood silent_catch 1")
        two = counts("pkg/a.blood silent_catch 2")
        self.assertEqual(lint_warnings.compare(one, one, two), 0)
        with contextlib.redirect_stderr(io.StringIO()):
            for found, listed, prior in ((two, one, one), (one, two, two), (two, two, one),
                                         (one, one, counts("pkg/b.blood silent_catch 1")),
                                         (one, one, counts("pkg/a.blood unused_local 1"))):
                self.assertEqual(lint_warnings.compare(found, listed, prior), 1)
        for broken in ("x y 0", "x y -1", "x y 1\nx y 1"):
            with self.assertRaises(ValueError):
                counts(broken)

    def test_known_warnings_stay_visible_and_cannot_hide_incomplete_lint(self):
        item = dict(file=self.file, line=15, column=8, severity="warning", rule="unused_local", message="unused", suggestion="")
        report = dict(findings=[item], refused=[], unseen=[])
        listing = self.root / "warnings.txt"
        listing.write_text(f"{self.file} unused_local 1\n", encoding="utf-8")
        with patch.object(lint_warnings, "LIST", listing), patch.object(subprocess, "run") as run, \
                patch.object(subprocess, "check_output", return_value=b""), contextlib.redirect_stdout(io.StringIO()) as output:
            run.return_value = subprocess.CompletedProcess([], 1, json.dumps(report))
            self.assertEqual(lint_warnings.check(["lint"], "base"), 0)
            self.assertIn(f"{self.file}:15:8: warning unused_local: unused", output.getvalue())
            for issue in ("refused", "unseen"):
                run.return_value = subprocess.CompletedProcess([], 1, json.dumps({**report, issue: ["fault"]}))
                self.assertEqual(lint_warnings.check(["lint"], "base"), 1)
            run.return_value = subprocess.CompletedProcess([], 76, "")
            self.assertEqual(lint_warnings.check(["lint"], "base"), 76)


if __name__ == "__main__":
    unittest.main()
