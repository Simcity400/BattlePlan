"""How the sweep plays its parts, with workers that only say what they were told to (python tools/blood/sweep_test.py)."""
import contextlib
import json
import os
from pathlib import Path
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest import mock

import inputs
import judge
import sweep
import tickets

PLAN = {index: case for index, case in enumerate(judge.cases(), 1) if not case[2] and "stack" not in judge.read(case[1])}
PARTS = list(PLAN)[:6]
RIGHT = {"passed": 1, "planned": 1, "error": None, "seconds": 1.0}


class Said:
    """A worker that takes no time. `script` gives what becomes of a part: a receipt, a list of them in turn, or None for one that never answers."""
    script, begun, ended = {}, [], []

    def __init__(self, *_):
        self.part, self.began, self.until = None, 0, 0

    def give(self, part, seconds, ticket):
        self.part, self.began = part, time.monotonic()
        Said.begun.append(part)

    def answer(self):
        row = Said.script.get(self.part, RIGHT)
        row = row.pop(0) if isinstance(row, list) else row
        return row and {"part": self.part, "sha256": "now", **row}

    def end(self):
        Said.ended.append(self.part)


@contextlib.contextmanager
def a_ticket(kinds, why):
    os.environ[tickets.HELD] = ",".join(kinds)
    yield
    del os.environ[tickets.HELD]


class Sweeps(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        (self.folder / "battleplan.exe").write_bytes(b"one")
        Said.script, Said.begun, Said.ended = {}, [], []
        for target, name, value in ((sweep, "Worker", Said), (sweep, "LOOK_AGAIN", 0), (sweep.blood, "ticket", a_ticket), (sweep.blood, "played", lambda: False), (sweep.blood, "quiet_file", lambda: self.folder / "QUIET"),
                                    (judge, "fingerprint", lambda path, look: "now"), (judge, "collection_info", lambda: {"made": "for this test"}), (sweep.started, "promised", lambda: 1 << 40), (sweep.shutil, "disk_usage", lambda path: SimpleNamespace(free=1 << 40))):
            patch = mock.patch.object(target, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def sweep(self, **more):
        args = SimpleNamespace(**{"out": self.folder / "out", "freeze": False, "touch": False, "closed": self.folder / "closed", "beside": 3, "seconds": 9, **more})
        return sweep.Sweep(args, PLAN, self.folder / "battleplan.exe")

    def test_every_part_is_played_once_and_known_the_next_time(self):
        one = self.sweep()
        one.run(PARTS)
        self.assertEqual(sorted(Said.begun), sorted(PARTS))
        self.assertTrue(all(self.sweep().known(index) for index in PARTS))
        (self.folder / "battleplan.exe").write_bytes(b"two")
        self.assertFalse(any(self.sweep().known(index) for index in PARTS))

    def test_what_fails_beside_others_is_asked_once_more_and_says_so(self):
        wrong = {**RIGHT, "error": "step 3. not so"}
        Said.script = {PARTS[0]: [wrong, RIGHT], PARTS[1]: [wrong, wrong]}
        one = self.sweep()
        one.run(PARTS)
        self.assertEqual((one.shaky, one.known(PARTS[0])["first"]), ([PARTS[0]], "step 3. not so"))
        self.assertEqual(sweep.verdict(one.known(PARTS[1])), "fail")

    def test_it_gives_way_and_plays_later_what_did_not_end(self):
        closed = self.folder / "closed"
        Said.script = {PARTS[2]: [None] * 40 + [RIGHT] * 9}
        looks = []

        def in_the_way(self, held=0):
            looks.append(held)
            return "closed" if len(Said.begun) >= 3 and not Said.ended else None

        with mock.patch.object(sweep.Sweep, "in_the_way", in_the_way), mock.patch.object(sweep, "GRACE", -1), mock.patch.object(sweep.time, "sleep", lambda seconds: None):
            clock = iter(range(0, 10 ** 6, 3))
            with mock.patch.object(sweep.time, "monotonic", lambda: next(clock)):
                one = self.sweep(closed=closed)
                Said.script = {PARTS[2]: [None] * 40 + [RIGHT] * 9}
                one.run(PARTS)
        self.assertTrue(Said.ended)
        self.assertEqual({index: sweep.verdict(row) for index, row in one.rows.items()}, dict.fromkeys(PARTS, "pass"))

    def test_the_closed_file_holds_it_still(self):
        one = self.sweep()
        one.playing = False
        self.assertIsNone(one.in_the_way())
        (self.folder / "closed").write_text("a flight")
        self.assertIn("a flight", one.in_the_way())

    def test_the_sweep_opens_the_same_private_desktop_as_the_judge(self):
        args = [str(self.folder / "battleplan.exe"), "--out", str(self.folder / "out")]
        with mock.patch.dict(os.environ, {"BATTLEPLAN_JUDGE_DESKTOP": "", tickets.HELD: ""}), \
                mock.patch.object(judge.subprocess, "call", return_value=0) as launch:
            self.assertEqual(sweep.main(args), 0)
        command = launch.call_args.args[0]
        self.assertTrue(Path(command[2]).is_file(), command[2])
        self.assertEqual(command[5:], [sweep.__file__, *args])

    def test_it_refuses_a_ticket_that_it_cannot_give_away(self):
        with mock.patch.dict(os.environ, {tickets.HELD: "card"}), self.assertRaisesRegex(inputs.Refused, "without `ticket`"):
            sweep.main([str(self.folder / "battleplan.exe"), "--out", str(self.folder / "out")])

    def test_a_part_without_a_verdict_is_no_failure(self):
        for error, wanted in ((None, "pass"), ("step 2. not so", "fail"), ("more than 90 s elapsed", "refused"), ("Refused: requires linux", "refused"), ("MemoryError: Windows job hit its limit of 8 GiB memory", "refused")):
            self.assertEqual(sweep.verdict({"error": error}), wanted)

    def test_names_mean_parts_and_an_unknown_one_is_refused(self):
        case = PLAN[PARTS[0]]
        self.assertEqual(set(sweep.chosen(PLAN, [case[0]])), {PARTS[0]})
        with self.assertRaises(inputs.Refused):
            sweep.chosen(PLAN, ["nobody/here"])


if __name__ == "__main__":
    unittest.main()
