"""That times.py claims nothing the pairs don't show.

usage: python tools/test-python.py blood/apps/parity/X8/times_test.py
"""
import contextlib
import io
from math import comb
import unittest

import times


def printed(ours, again=(1.0,) * 9, threads=1, elsewhere=1.0, cycles=1):
    """What X8 prints for a film whose rounds have these ratios of ours to C, and of C to itself. Without cycles it prints 0 for them."""
    lines = ["start\t16\t0", "film\tpage\t75\t8\t0\t1000\t480x270"]
    for turn, (ratio, control) in enumerate(zip(ours, again)):
        sides = {"library": 1.0, "rival": 1.0, "ours": ratio, ("library again" if threads == 1 else "rival again"): control}
        for side, cost in sides.items():
            spent = round(1e9 * cost)
            count = 0 if side == "library" and threads > 1 else threads
            lines.append(f"run\tpage\t75\t{turn}\t{count}\t{side}\t{spent}\t{spent * cycles}\t{round(spent * (elsewhere if side == 'ours' else 1)) * cycles}\t90")
    return times.Runs("\n".join(lines))


def judged(*words, **more):
    with contextlib.redirect_stdout(io.StringIO()):
        return set(times.judge(printed(*words, **more)))


class Times(unittest.TestCase):
    def test_the_interval_is_the_narrowest_that_holds_95_percent(self):
        for count in range(6, 60):
            low, high = times.interval(list(range(count)))
            self.assertEqual(low, count - 1 - high)
            outside = [2 * sum(comb(count, k) for k in range(cut + 1)) / 2 ** count for cut in (low, low + 1)]
            self.assertLessEqual(outside[0], 0.05)
            self.assertGreater(outside[1], 0.05)
        self.assertIsNone(times.interval([0.5] * 5))

    def test_a_row_says_what_its_whole_interval_says(self):
        self.assertEqual(judged([0.9, 0.95, 0.8, 0.99, 0.7, 0.9]), {"faster"})
        self.assertEqual(judged([0.9, 0.95, 0.8, 1.01, 0.7, 0.9]), {"not shown"})
        self.assertEqual(judged([1.03, 1.02, 1.04, 1.01, 1.03, 1.02]), {"slower"})
        self.assertEqual(times.verdict([0.5] * 5, [1.0] * 9), "too few pairs")
        self.assertEqual(times.verdict([0.5] * 9, [1.0] * 5), "too few pairs")

    def test_a_row_must_leave_its_control_behind_too(self):
        for threads in (1, 4):
            self.assertEqual(judged([0.5] * 9, [1.01] * 9, threads=threads), {"faster"})
            self.assertEqual(judged([0.85] * 9, [0.8, 0.9, 0.83] * 3, threads=threads), {"not shown"})
            self.assertEqual(judged([0.7] * 9, [0.8, 0.9, 0.83] * 3, threads=threads), {"faster"})
            self.assertEqual(judged([1.03] * 9, [1.0, 1.05, 1.02] * 3, threads=threads), {"not shown"})
            self.assertEqual(judged([1.03] * 9, [0.8, 0.9, 0.83] * 3, threads=threads), {"slower"})

    def test_where_no_cycles_are_counted_the_clock_is_asked(self):
        for threads in (1, 4):
            self.assertEqual(judged([0.5] * 9, threads=threads, cycles=0), {"faster"})
            self.assertEqual(judged([1.5] * 9, threads=threads, cycles=0), {"slower"})

    def test_help_from_other_threads_is_no_gain_on_one(self):
        self.assertEqual(judged([0.5] * 9, elsewhere=2.0), {"nothing: other threads worked for it too"})


if __name__ == "__main__":
    unittest.main()
