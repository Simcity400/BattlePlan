"""What a machine has to see before it calls its tests passed."""
import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

import run_tests

FILE = "blood/pkg/example/inline.blood"
TARGET = "windows" if sys.platform == "win32" else "linux"


def ended(end, passed, failed=0, trapped=0, crashed=0):
    return f"tests to {end}: passed {passed}, failed {failed}, trapped {trapped}, crashed {crashed}\n"


class Verdict(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def run_plan(self, names, answer, *, key=None, actions=True, seconds=None, waits=()):
        """The verdict, what the program was asked and everything that was said. `answer` gives a process' exit code, output and errors."""
        plan = dict(target=TARGET, tests=[(FILE, name) for name in names], key=key,
                    places=[f"{FILE}:{at + 1}:1" for at in range(len(names))], seconds=seconds or [0.05] * len(names), waits=[name in waits for name in names])
        (self.root / "tests.json").write_text(json.dumps(plan), encoding="utf-8")
        asked, log = [], io.StringIO()

        def part(command, target, folder, places):
            asked.append(command[1:])
            return subprocess.CompletedProcess(command, *answer(command[1:])), []

        with patch.dict(os.environ, GITHUB_ACTIONS="true" if actions else "false"), patch.object(run_tests, "run_part", side_effect=part), \
                patch.object(run_tests, "files_in_memory", return_value=contextlib.nullcontext({})), \
                contextlib.redirect_stdout(log), contextlib.redirect_stderr(log):
            return run_tests.run_tests(self.root), asked, log.getvalue()

    @staticmethod
    def passing(names):
        """A program that runs what it is asked by place, as the real one does."""
        def answer(command):
            own = [at for at in range(len(names)) if f"{FILE}:{at + 1}:1 " in command[1:]]
            return 0, "".join(f"ok\t{FILE}:{at + 1}:1 {names[at]}\n" for at in own) + ended(len(names), len(own)), ""
        return answer

    def test_a_success_needs_every_result_once_and_a_clean_finish(self):
        passed, end = f"ok\t{FILE}:2:1 Always\n", ended(1, 1)
        for report, code, verdict in ((passed + end, 0, 0), (passed + end, 1, 1), (passed, 0, 1), (end, 0, 1), (passed * 2 + end, 0, 1),
                                      (passed + ended(1, 1, failed=1), 0, 1), (passed + ended(1, 0), 0, 1), (passed.replace("Always", "Another") + end, 0, 1), ("", 3, 1)):
            for actions in (False, True):
                with self.subTest(report=report, code=code, actions=actions):
                    self.assertEqual(self.run_plan(["Always"], lambda command: (code, report, ""), actions=actions)[0], verdict)

    def test_every_test_runs_once_the_slow_ones_alone(self):
        names = [f"T{at}" for at in range(200)]
        seconds = [9.0 if at == 150 else 3.0 if at == 7 else 0.01 for at in range(200)]
        code, asked, _ = self.run_plan(names, self.passing(names), seconds=seconds)
        self.assertEqual(code, 0)
        self.assertEqual(sorted(place for _, *places in asked for place in places), sorted(f"{FILE}:{at + 1}:1 " for at in range(200)))
        self.assertIn(["0/1", f"{FILE}:151:1 "], asked)
        self.assertIn(["0/1", f"{FILE}:8:1 "], asked)
        self.assertEqual([len(each) for each in run_tests.batches(seconds, [False] * 200)[:2]], [1, 1])
        self.assertEqual(run_tests.batches(seconds, [False] * 200)[0], [150], "the longest begins first")
        self.assertLessEqual(max(map(len, run_tests.batches(seconds, [False] * 200))), run_tests.MOST)

    def test_a_test_that_only_waits_takes_no_place_from_the_others_and_counts_all_the_same(self):
        names, passing = ["Waits", "Works"], self.passing(["Waits", "Works"])
        through = threading.Event()

        def answer(command):
            if command[1:] == [f"{FILE}:1:1 "]:
                return passing(command) if through.wait(20) else (1, "", "nobody worked beside it")
            through.set()
            return passing(command)

        with patch.object(os, "cpu_count", return_value=1):
            self.assertEqual(self.run_plan(names, answer, seconds=[9.0, 1.0], waits=["Waits"])[0], 0)
            self.assertEqual(self.run_plan(names, lambda command: (1, "", "") if f"{FILE}:1:1 " in command else passing(command), waits=["Waits"])[0], 1)

    def test_a_process_that_passes_other_tests_than_its_own_fails(self):
        def answer(command):
            return 0, f"ok\t{FILE}:1:1 A\n" + ended(2, 1), ""

        code, _, said = self.run_plan(["A", "B"], answer, seconds=[2.0, 2.0])
        self.assertEqual(code, 1)
        self.assertIn(f"Not passed (1): {FILE} B", said)
        self.assertIn(f"Unexpected (1): {FILE} A", said)

    def test_failed_cases_are_readable_after_output_from_passing_tests(self):
        failed, passed = f"{FILE}:2:1 A", f"{FILE}:3:1 B"
        output = f"ASSERT\t{failed}\nok\t{passed}\n" + ended(2, 1, failed=1)
        errors = f"== {failed}\nassert failed here\n== {passed}\nbackground output\n"
        code, _, text = self.run_plan(["A", "B"], lambda command: (1, output, errors), actions=False)
        self.assertEqual(code, 1)
        for message in ("assert failed here", f"ASSERT\t{failed}", "tests to 2:", "Not passed (1):"):
            self.assertLess(text.index("background output"), text.index(message))
        self.assertNotIn(f"== {passed}", text)

    def test_what_a_test_has_written_down_is_shown_when_one_fails_and_only_then(self):
        said = self.root / run_tests.SAID
        self.assertEqual(run_tests.notes(self.root), [])
        said.mkdir(parents=True)
        (said / "hands.txt").write_text("course 3: [.Go]\n", encoding="utf-8")
        shown = run_tests.notes(self.root)
        self.assertEqual(shown, [f"== {run_tests.SAID}/hands.txt", "course 3: [.Go]"])
        for failed in (0, 1):
            with self.subTest(failed=failed), patch.object(run_tests, "notes", return_value=shown):
                report = f"{'ASSERT' if failed else 'ok'}\t{FILE}:1:1 A\n" + ended(1, 1 - failed, failed=failed)
                code, _, text = self.run_plan(["A"], lambda command: (failed, report, ""))
                self.assertEqual((code, "course 3: [.Go]" in text), (failed, bool(failed)))

    def test_a_filter_uses_the_case_in_the_source_for_the_native_program(self):
        report = f"ok\t{FILE}:2:1 Always\n" + ended(2, 1)
        self.assertEqual(self.run_plan(["Always"], lambda command: (0, report, ""), key="always")[:2], (0, [["0/1", "Always"]]))

    def test_a_real_program_is_heard_to_its_end(self):
        script = self.root / "program.py"
        script.write_text(f"import sys; print('ok\\t{FILE}:2:1 A'); print('tests to 1: passed 1, failed 0, trapped 0, crashed 0'); print('beside', file=sys.stderr); sys.exit(3)", encoding="utf-8")
        done, seconds = run_tests.run_part([Path(sys.executable), str(script)], TARGET, None, {"TMPDIR": str(self.root)})
        self.assertEqual((done.returncode, done.stderr.strip(), len(done.stdout.splitlines())), (3, "beside", 2))
        self.assertEqual([name for _, name in seconds], [f"{FILE}:2:1 A"])


if __name__ == "__main__":
    unittest.main()
