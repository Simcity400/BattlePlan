"""That compare.py says "equal" for nothing that isn't: programs that lie, stop, skip or mix up their answers.

usage: python tools/test-python.py blood/apps/parity/X8/compare_test.py
"""
import contextlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import ask
import compare

PROGRAM = '''
import hashlib, sys
from pathlib import Path

def answer(line):
    options, film = line.split("\\t")[1:]
    sum = hashlib.sha256(options.encode() + Path(film).read_bytes()).hexdigest()
    return "refused: InvalidEncodingConfig" if "quality=200" in options else f"{len(sum)} {sum}" if mode == "answers" else f"4x4 {sum}"

mode, lines, out = sys.argv[1], Path(sys.argv[2]).read_text().splitlines(), Path(sys.argv[3])
threads, code = sys.argv[4:], 0
said = [f"{number}\\t{answer(line)}" for number, line in enumerate(lines)] if mode in ("answers", "planes") else sys.exit(2)
place = next((number for number, line in enumerate(lines) if "third" in line), None)
CHANGE
out.write_text("".join(line + "\\n" for line in said))
sys.exit(code)
'''

RUN = ask.run


class Compare(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.folder = Path(held.name)
        (self.folder / "films").mkdir()
        lines = []
        for name, kind, quality in (("first", "boxes", 75), ("second", "boxes", 60), ("third", "still", 90), ("fourth", "still", 200), ("fifth", "tiny", 75)):
            (self.folder / "films" / f"{name}.film").write_bytes(name.encode())
            lines.append(f"{kind}\tquality={quality}\tfilms/{name}.film\n")
        (self.folder / "cases.tsv").write_text("".join(lines), newline="\n")
        self.program("reference", "")
        for of, name, value in ((ask, "PARTS", 1), (ask, "run", self.run_here), (compare, "explain", lambda *_: None)):
            patch = mock.patch.object(of, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    @staticmethod
    def run_here(command, folder, out, env):
        """Runs the program without a process of its own, which would take most of the time."""
        with contextlib.chdir(folder), mock.patch.object(sys, "argv", command[1:]):
            try:
                exec(compile(Path(command[1]).read_text(encoding="utf-8"), command[1], "exec"), {})
            except SystemExit as ended:
                return ended.code, ""

    def program(self, name, change):
        (self.folder / f"{name}.py").write_text(f"{PROGRAM.replace('CHANGE', change)}# {name}\n", encoding="utf-8")

    def compared(self, change, *words):
        """What compare.py ends with, and what it said, about a Blood side that does this to its answers."""
        self.program("blood", change)
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            ended = compare.main([str(self.folder / "reference.py"), str(self.folder / "blood.py"), str(self.folder), *words])
        return ended, said.getvalue()

    def test_the_same_answers_are_equal_and_counted(self):
        ended, said = self.compared("")
        self.assertIs(ended, False, said)
        self.assertIn("together          5        1       0", said)
        self.assertIn("4 cases: 0 differ", said)

    def test_no_lie_passes(self):
        lies = {
            "another file": 'if place is not None: said[place] = f"{place}\\t64 {0:064}"',
            "a file instead of a refusal": 'said = [line.replace("refused: InvalidEncodingConfig", "12 ab") for line in said]',
            "a case left out": "said = said[:-1]",
            "nothing at all": "said = []",
            "one answer too many": 'said.append(f"{len(said)}\\t1 a")',
            "the numbers of other cases": "said = said[::-1]",
            "a stop in the middle": "if place is not None: said, code = said[:place], 101",
            "a stop after the last answer": "code = 1",
            "another file on more threads": 'if threads == ["4"]: said[0] = "0\\t1 a"',
            "another file after another case": 'if place and "fourth" in lines[place - 1]: said[place] = f"{place}\\t1 a"',
            "other planes": 'if mode == "planes": said[-1] += "0"',
            "planes that stop": 'if mode == "planes": said, code = [], 101',
            "no planes": 'if mode == "planes": sys.exit(2)',
        }
        for what, change in lies.items():
            with self.subTest(what):
                ended, said = self.compared(change)
                self.assertTrue(ended, said)
                self.assertNotIn("everything is equal", said)

    def test_a_stop_hides_no_other_case(self):
        said = self.compared('if place is not None and place < len(lines): said, code = said[:place], 101')[1]
        self.assertIn("together          5        1       1", said)

    def test_a_program_that_stands_still_is_ended(self):
        waiting = 'if place is not None: Path("' + str(self.folder / "waits").replace(os.sep, "/") + '").touch(); import time; time.sleep(60)'
        with mock.patch.object(ask, "run", RUN), mock.patch.object(ask, "MOST_SECONDS_FOR_ONE_CASE", 3):
            ended, said = self.compared(waiting, "still", "--threads", "1", "--without-planes")
        self.assertTrue(ended and (self.folder / "waits").exists(), said)
        self.assertIn("no answer for 3 seconds", said)

    def test_planes_may_be_left_out_only_when_asked(self):
        self.assertIs(self.compared('if mode == "planes": sys.exit(2)', "--without-planes")[0], False)

    def test_what_is_not_there_is_no_success(self):
        self.assertIn("no case is of the kind boxen", self.compared("", "boxes", "boxen")[0])
        (self.folder / "blood.py").write_bytes((self.folder / "reference.py").read_bytes())
        self.assertIn("the same one", compare.main([str(self.folder / "reference.py"), str(self.folder / "blood.py"), str(self.folder)]))

    def test_kept_answers_are_not_used_for_other_films(self):
        self.assertIs(self.compared("")[0], False)
        old = '''said = [line for line in said]
if mode == "answers" and place is not None: said[place] = said[place][:2] + "64 " + hashlib.sha256(b"quality=90third").hexdigest()'''
        self.assertIs(self.compared(old)[0], False)
        (self.folder / "films" / "third.film").write_bytes(b"another film")
        self.assertTrue(self.compared(old)[0])


if __name__ == "__main__":
    unittest.main()
