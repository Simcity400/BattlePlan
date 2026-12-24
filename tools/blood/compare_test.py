"""What must not pass as equal does not (python tools/blood/compare_test.py)."""
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import compare
import reference
from tickets import Refused

ALLOWED = {"case": "one", "line": "made by .*", "lines": 2, "reason": "each names itself", "agreed": "2026-12-24"}


class Compare(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.home = Path(held.name)
        self.named = {"reference": {"app": "a" * 10, "exporter": "e" * 10, "unchanged": {"answers": {"since": "b" * 10, "with": ["--only"]}}}, "recording": {}, "stack": {}}
        for patch in (mock.patch.object(reference, "PARITY", self.home), mock.patch.object(reference, "home", lambda: self.home), mock.patch.object(reference, "named", lambda: self.named)):
            patch.start()
            self.addCleanup(patch.stop)

    def unit(self, allowed=(), **case):
        lines = ["[[case]]", *(f"{name} = {json.dumps(held)}" for name, held in {"name": "one", "kind": "answers", "rust": ["reference", "answers"], "blood": ["answers"], **case}.items())]
        for entry in allowed:
            lines += ["[[allowed]]", *(f"{name} = {json.dumps(held)}" for name, held in entry.items())]
        (self.home / "T1.toml").write_text("\n".join(lines), encoding="utf-8")
        return compare.Unit("T1")

    def judged(self, unit, ours, theirs):
        """Compares two answers, given as files, the way a run does."""
        kept = unit.place("one")
        for name, held in theirs.items():
            (kept / name).parent.mkdir(parents=True, exist_ok=True)
            (kept / name).write_bytes(held)

        def answered(program, words, folder, who, case):
            (folder / "answer").mkdir()
            for name, held in ours.items():
                (folder / "answer" / name).write_bytes(held)
        with mock.patch.object(compare, "answer", answered):
            return compare.compare(unit, unit.cases["one"], None, self.home / "differs")[0]

    def test_a_difference_passes_only_with_the_day_of_the_yes(self):
        for agreed in ("2026-12-24", "the lead, 2026-12-24, 15:09"):
            self.assertTrue(self.unit([{**ALLOWED, "agreed": agreed}]))
        for wrong in ({"agreed": "waits for the lead"}, {"agreed": "no"}, {"agreed": "waits since 2026-12-24"}, {"approved": False}, {"agreed": ""}):
            with self.assertRaisesRegex(Refused, "has not agreed"):
                self.unit([{**ALLOWED, **wrong}])
        for missing in ("lines", "reason", "line"):
            with self.assertRaisesRegex(Refused, "names a case, its line, how many"):
                self.unit([{name: held for name, held in ALLOWED.items() if name != missing}])

    def test_an_allowed_line_covers_what_was_agreed_and_no_more(self):
        unit = self.unit([ALLOWED])
        self.assertEqual(self.judged(unit, {"a.txt": b"1\nmade by us\n"}, {"a.txt": b"1\nmade by them\n"}).differ, 0)
        found = self.judged(unit, {"a.txt": b"1\nmade by us\nmade by nobody\n"}, {"a.txt": b"1\nmade by them\n"})
        self.assertIn("left out 3 lines, but it was agreed for 2", found.first)
        self.assertTrue(self.judged(unit, {"a.txt": b"1\n"}, {"a.txt": b"1\n"}).differ)

    def test_a_pattern_that_names_no_file_is_refused(self):
        with self.assertRaisesRegex(Refused, r"called A\.\*"):
            self.judged(self.unit(files=["*.txt", "A.*"]), {"a.txt": b"1\n"}, {"a.txt": b"1\n"})
        unit = self.unit(files=["*.txt", "ships/*.typo"])
        with self.assertRaisesRegex(Refused, r"called ships/\*.typo"):
            self.judged(unit, {"a.txt": b"1\n"}, {"a.txt": b"1\n"})

    def test_what_nobody_kept_judges_nothing(self):
        unit = self.unit()
        with mock.patch.object(compare.Unit, "make", side_effect=AssertionError("asked")), self.assertRaisesRegex(Refused, "nobody kept"):
            unit.again("one")

    def test_a_kept_answer_with_another_byte_is_refused(self):
        def made(unit, name, staged):
            (staged / "answer").mkdir()
            (staged / "answer" / "a.txt").write_bytes(b"1\n")
        program = self.home / "programs" / "e" / "reference.exe"
        program.parent.mkdir(parents=True)
        program.write_bytes(b"")
        unit = self.unit()
        with mock.patch.object(compare.Unit, "make", made), mock.patch.object(reference, "program", lambda name: program):
            kept = unit.rust("one")
            self.assertEqual(unit.rust("one"), kept)
            self.assertIn("e on ", compare.maker(kept))
            (kept / "a.txt").write_bytes(b"2\n")
            os.utime(kept / "a.txt", (2e9, 2e9))
            with self.assertRaisesRegex(Refused, "not as it was made"):
                unit.rust("one")

    def test_two_runs_that_differ_judge_nothing(self):
        runs = iter(range(9))

        def made(unit, name, staged):
            (staged / "answer").mkdir()
            (staged / "answer" / "clock.txt").write_text(str(next(runs)), encoding="utf-8")
            (staged / "answer" / "a.txt").write_text("1", encoding="utf-8")
        with mock.patch.object(compare.Unit, "make", made), mock.patch.object(compare.Unit, "made_by", lambda *_: []):
            with self.assertRaisesRegex(Refused, "two runs of the Rust side differ"):
                self.unit(runs=2).rust("one")
            self.assertTrue(self.unit(runs=2, files=["a.*"]).rust("one").is_dir())

    def test_an_answer_with_a_new_option_has_the_name_of_its_exporter(self):
        def keys():
            return {way: self.unit(rust=["reference", "answers", "--only", "x", *way]).key("one") for way in ((), ("--every-hour", "on"))}
        before = keys()
        self.named["reference"]["exporter"] = "f" * 10
        after = keys()
        self.assertEqual(before[()], after[()])
        self.assertNotEqual(before[("--every-hour", "on")], after[("--every-hour", "on")])

    def test_a_side_that_hangs_is_stopped(self):
        with self.assertRaisesRegex(Refused, "ours had not ended after 0.03 minutes"):
            compare.ran(Path(sys.executable), ["-c", "import time; time.sleep(60)"], None, {"minutes": 0.03}, "ours")

    def test_the_command_line_of_the_app_never_runs_without_a_data_folder(self):
        asked = []
        with mock.patch.object(compare, "ran", lambda program, words, *_: asked.append(words) or mock.Mock(returncode=1, stderr=b"no", stdout=b"")), self.assertRaises(Refused):
            compare.answer(self.home / "battleplan-cli.exe", ["dev", "widgets"], self.home / "run", "Rust", {"kind": "pictures"})
        self.assertEqual(asked[0][2:4], ["--data", str(self.home / "run" / "data")])


if __name__ == "__main__":
    unittest.main()
