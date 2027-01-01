"""Test registration, checks and builds across Linux and Windows."""
import contextlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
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
            selected = [(file, name) for file, name, _ in kit.cases(self.root, kit.sources(self.root), ["pkg/example"], target)]
            self.assertEqual(selected, [(self.file, "Always"), (self.file, native)])
        self.assertEqual(list(kit.cases(self.root, kit.sources(self.root), ["pkg/ex"], "linux")), [])

    def test_each_test_has_the_place_under_which_the_program_lists_it(self):
        for target, places in (("linux", ["2:1", "5:22"]), ("windows", ["2:1", "4:1"])):
            self.assertEqual([place for _, _, place in kit.cases(self.root, kit.sources(self.root), [], target)], places)

    def test_a_file_whose_tests_are_all_written_with_more_space_is_not_passed_over(self):
        (self.source.parent / "spaced.blood").write_text('namespace example\ntest  "Spaced" {}\ntest\t"Tabbed" {}\n', encoding="utf-8")
        self.assertEqual([name for _, name, _ in kit.cases(self.root, kit.sources(self.root), ["pkg/example/spaced.blood"], "linux")], ["Spaced", "Tabbed"])

    def test_a_build_says_how_long_the_stages_of_the_compiler_took(self):
        report = self.root / "said"
        self.assertEqual(kit.stages(report), {})
        report.write_text(" 4 threads: read 0.2/0.2  judge 1.7/6.8  | (clock/processor) in all 3.656 s, processor 11.56 s\nmake: 5 asked for\nmake and back 5.353 s, 0\n", encoding="utf-8")
        self.assertEqual(kit.stages(report), {"front": 3.656, "making": 5.353})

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

    def test_a_machine_without_a_checkout_gets_what_the_tests_read(self):
        case = "pkg/example/reads_tests.blood"
        for name, text in ((case, 'test "x" { std.sys.Fs.read("pkg/example/vectors/$name.tsv")?; for folder in ["pkg/example/told"] {} }'), ("pkg/example/vectors/a.tsv", "a"),
                           ("pkg/example/told/one.blood", "x"), ("pkg/example/native/built.a", "x"), (".gitignore", "*.a")):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        for command in (["init", "--quiet"], ["add", "."]):
            subprocess.run(["git", *command], cwd=self.root, check=True, capture_output=True)
        kit.pack_files(self.root, [case], self.root / "files.tar")
        with tarfile.open(self.root / "files.tar") as files:
            self.assertEqual(sorted(files.getnames()), ["pkg/example/told/one.blood", "pkg/example/vectors/a.tsv"])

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
                run.return_value = subprocess.CompletedProcess([], 1, json.dumps({**report, issue: [["steps_missing", "pkg/a.blood:1:2", "a word", "that isn't known"]]}))
                self.assertEqual(lint_warnings.check(["lint"], "base"), 1)
            run.return_value = subprocess.CompletedProcess([], 76, "")
            self.assertEqual(lint_warnings.check(["lint"], "base"), 76)

    def test_a_new_warning_in_a_touched_package_is_told_before_a_push_and_what_others_have_is_not_asked(self):
        import lint_touched

        def report(*rules):
            return 1 if rules else 0, json.dumps(dict(findings=[dict(file="pkg/a/one.blood", line=at, column=1, severity="warning", rule=rule, message="said", suggestion="") for at, rule in enumerate(rules, 1)], refused=[], unseen=[])), ""

        listing = self.root / "warnings.txt"
        for place in ("pkg/a/one.blood", "pkg/b/two.blood"):
            (self.root / place).parent.mkdir(parents=True, exist_ok=True)
            (self.root / place).touch()
        listing.write_text("pkg/a/one.blood known 1\npkg/b/two.blood known 3\n", encoding="utf-8")
        found = {name: lint_touched.graph.Package(name, f"pkg/{name}", frozenset(), False) for name in "ab"}
        known, more = report("known"), report("known", "fresh")
        for windows, expected, words in ((known, 0, ""), (more, 1, "pkg/a/one.blood:2:1: warning fresh: said"), (report(), 1, ""), ((76, "", "no verdict"), 1, "")):
            with self.subTest(windows=windows), patch.object(lint_warnings, "LIST", listing), patch.object(subprocess, "check_output", return_value=b""), \
                    patch.object(lint_touched.graph, "packages", return_value=found), patch.object(lint_touched, "ROOT", self.root), contextlib.redirect_stdout(io.StringIO()) as output, contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(lint_touched.judge({"linux": known, "windows": windows}, ["pkg/a"], "base"), expected)
            self.assertIn(words, output.getvalue())
        (self.root / "pkg/b/two.blood").unlink()
        with patch.object(lint_warnings, "LIST", listing), patch.object(subprocess, "check_output", return_value=b""), patch.object(lint_touched, "ROOT", self.root), \
                patch.object(lint_touched.graph, "packages", return_value=found), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(lint_touched.judge({"linux": known, "windows": known}, ["pkg/a"], "base"), 1)
        self.assertIn("pkg/b/two.blood: known: remove from the list (3)", said.getvalue())


if __name__ == "__main__":
    unittest.main()
