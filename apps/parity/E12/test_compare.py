"""Exercise the E12 judge through its saved-output entry point."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class OpinionRows(unittest.TestCase):
    def judge(self, rust, blood, hour="hour 1\nopinion 1 2 5\nopinion 1 3 7\n"):
        with tempfile.TemporaryDirectory() as out:
            for side, seed in (("rust", rust), ("blood", blood)):
                Path(out, f"production.{side}").write_bytes((hour + seed).encode())
            return subprocess.run(
                [sys.executable, Path(__file__).with_name("compare.py"), out, "-", "-", "1", "--only", "judge"],
                capture_output=True, text=True, check=False,
            )

    def test_hidden_opinion_replaced_by_duplicate(self):
        # Both old writers elide the two known opinions. Only the summary sees the substitution.
        common = "new 1\nnew 2\nnew 3\n"
        rust = "seed 1\ndetails 42 !a\n" + common + "lines 7 7592474566537948076\n"
        blood = "seed 1\ndetails 42 !b\n" + common + "lines 7 4767706012035710394\n"
        self.assertEqual(self.judge(rust, blood).returncode, 1)
        self.assertEqual(self.judge(rust, blood.replace("lines 7", "lines 6")).returncode, 1)

    def test_known_rows_keep_their_position_and_multiplicity(self):
        rust = "seed 1\ndetails 42 !a\nsame 1 2\nlines 4\n"
        blood = rust.replace("!a", "!b")
        self.assertEqual(self.judge(rust, blood).returncode, 0)
        self.assertEqual(self.judge(rust, blood.replace("same 1 2", "opinion 1 2 5\nopinion 1 3 7")).returncode, 0)
        self.assertEqual(self.judge(rust, blood.replace("same 1 2", "same 1 1\nsame 1 1")).returncode, 1)
        self.assertEqual(self.judge(rust, blood.replace("lines 4", "lines 3")).returncode, 1)
        self.assertEqual(self.judge(rust.replace("details", "offered"), blood.replace("details", "offered")).returncode, 1)

    def test_undamaged_sections_never_excuse_refusal_reasons(self):
        self.assertEqual(self.judge("details 42 !a\n", "details 42 !b\n", hour="hour 1\n").returncode, 1)
        rust = "plant numbers 0\ndetails 42 !a\nsame 1 2\nlines 4\n"
        blood = rust.replace("!a", "!b")
        self.assertEqual(self.judge(rust, blood).returncode, 1)

    def test_unpaired_opinion_beside_second_difference_reports_both(self):
        # An unpaired opinion beside another difference must fail and report BOTH places.
        common = "new 1\nnew 2\nnew 3\n"
        rust = "seed 1\ndetails 42 10\n" + common + "same 1 2\nlines 7\n"
        blood = "seed 1\ndetails 42 11\n" + common + "same 1 1\nlines 6\n"
        done = self.judge(rust, blood)
        self.assertEqual(done.returncode, 1)
        self.assertIn("changed: details", done.stdout)
        self.assertIn("changed: opinion", done.stdout)
        self.assertIn("Places that differ: 2", done.stdout)

        # Even when the second difference is only a refusal reason, the unpaired opinion still fails and both are reported.
        rust_reason = "seed 1\ndetails 42 !a\n" + common + "same 1 2\nlines 7\n"
        blood_reason = "seed 1\ndetails 42 !b\n" + common + "same 1 1\nlines 6\n"
        done_reason = self.judge(rust_reason, blood_reason)
        self.assertEqual(done_reason.returncode, 1)
        self.assertIn("another reason: details", done_reason.stdout)
        self.assertIn("changed: opinion", done_reason.stdout)
        self.assertIn("Places that differ: 1; refused by both, with another reason: 1", done_reason.stdout)

    def test_missing_final_newline_still_judges_last_line(self):
        self.assertEqual(self.judge("cost 1 100", "cost 1 999").returncode, 1)
        self.assertEqual(self.judge("cost 1 100", "cost 1 100").returncode, 0)

    def test_equal_impossible_runs_still_fail_expansion(self):
        bad_same = "seed 1\nsame 999 5\nlines 99\n"
        self.assertEqual(self.judge(bad_same, bad_same).returncode, 1)
        old_lossy = "seed 1\ndetails 42 !a\nlines 7 7592474566537948076\n"
        self.assertEqual(self.judge(old_lossy, old_lossy).returncode, 1)
        bad_count = "seed 1\nsame 1 2\nlines 99\n"
        self.assertEqual(self.judge(bad_count, bad_count).returncode, 1)

    def test_unpacked_damaged_seed_without_lines_trailer_matches_runner(self):
        self.assertEqual(self.judge("seed 1\norigin 1 !alpha\n", "seed 1\norigin 1 !beta\n", hour="hour 1\norigin 1 10\n").returncode, 0)
        self.assertEqual(self.judge("seed 1\norigin 1 !alpha\nlines 2\n", "seed 1\norigin 1 !alpha\n", hour="hour 1\norigin 1 10\n").returncode, 1)


if __name__ == "__main__":
    unittest.main()
