"""How compare.py judges what is to be seen in a window: python blood/apps/parity/X1/compare_test.py"""
import contextlib
import io
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest import mock

import compare

RIGHT = "seen cc0000, half a second later cc0000, and then 00cc00\n"
WRONG = "seen cc0000, half a second later 0000cc, and then 00cc00\n"
NOTHING = f"{compare.NOTHING_SEEN}\n"
ASK = SimpleNamespace(oracle=Path("rust"), program=Path("ours"))


class Seen(unittest.TestCase):
    def judged(self, rust, ours, system="nt"):
        """Who was asked, which checks failed and what was said, where the two see this."""
        asked = []

        def run(program, *words, **more):
            asked.append(program.stem)
            told = rust if program == ASK.oracle else ours
            mark = "" if program == ASK.oracle else f"{'PASS' if told == RIGHT else 'FAIL'} 20 of 20 blue pictures failed\n"
            return SimpleNamespace(stdout=told + mark, stderr="", returncode=0 if told == RIGHT or program == ASK.oracle else 1)

        with mock.patch.object(compare, "run", run), mock.patch.object(compare.os, "name", system), mock.patch.object(compare, "FAILED", []) as failed, contextlib.redirect_stdout(io.StringIO()) as said:
            compare.seen_in_window(ASK, "a card", {})
        return asked, len(failed), said.getvalue()

    def test_rust_is_asked_first_and_both_are_compared(self):
        asked, failed, _ = self.judged(RIGHT, RIGHT)
        self.assertEqual((asked, failed), (["rust", "ours"], 0))
        self.assertEqual(self.judged(RIGHT, WRONG)[1], 2)

    def test_where_rust_sees_nothing_either_it_is_said_and_not_failed(self):
        _, failed, said = self.judged(NOTHING, NOTHING)
        self.assertEqual(failed, 0)
        self.assertIn("NOTE a card: Windows shows nothing of a window here", said)

    def test_ours_alone_that_sees_nothing_fails(self):
        self.assertEqual(self.judged(RIGHT, NOTHING)[1], 2)

    def test_what_ours_sees_is_judged_also_where_rust_sees_nothing(self):
        self.assertEqual(self.judged(NOTHING, RIGHT)[1], 0)
        self.assertEqual(self.judged(NOTHING, WRONG)[1], 1)

    def test_on_linux_ours_is_judged_alone(self):
        asked, failed, _ = self.judged(RIGHT, RIGHT, system="posix")
        self.assertEqual((asked, failed), (["ours"], 0))
        self.assertGreater(self.judged(RIGHT, NOTHING, system="posix")[1], 0)


if __name__ == "__main__":
    unittest.main()
