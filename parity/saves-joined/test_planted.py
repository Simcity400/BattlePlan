"""No game and no recording: what planted.py makes of the source and of the answers of a program."""
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest.mock import patch

import planted


class Check(unittest.TestCase):
    def test_every_recount_is_demanded_of_a_dated_save_and_planted_in(self):
        import dated

        tables, named, counted = planted.checks()
        self.assertEqual(sorted(counted), sorted(dated.RECOUNTS))
        held = planted.held_before()
        for table in counted:
            self.assertEqual(named[table][0], f"recount:{table}")
            # A dictionary has only a text column. Its witness is a different row's bytes.
            if table in ("TagNames", "TagHolders", "AirForceWingSignatures"):
                self.assertIn("next row", held[table][3], table)
            else:
                self.assertTrue(held[table][1], table)
                if table not in ("ThreatTotals", "CountryNukeTotals", "CountryGameScores", "AirForceWingKinds",
                                 "AirRegionWings", "NavalLossTotals", "AirLossTotals", "BombingTotals"):
                    self.assertTrue(held[table][3], table)
        self.assertIn("start", held["Campaign"][1])
        self.assertGreater(len(planted.plan_of(named, counted, held, True)), 350)
        # The three faults that passed the whole check of 26 December.
        self.assertIn("owner_divisions", held["ArmyTotals"][1])
        self.assertIn("progress_raw", held["ResearchInputs"][1])
        self.assertIn("next row", held["ResearchInputs"][3])

    def test_save_inventory_names_the_source_or_the_missing_evidence(self):
        tables, named, counted = planted.checks()
        rows = (planted.HERE / "save-fields.tsv").read_text(encoding="utf-8").splitlines()[1:]
        self.assertEqual(len(rows), 69)
        self.assertEqual(len({row.split("\t")[0] for row in rows}), len(rows))
        for row in rows:
            table, status, source, rule = row.split("\t")
            self.assertIn(table, tables)
            self.assertIn(status, ("save", "partial", "recount", "absent"))
            self.assertIn("::", source)
            self.assertTrue(rule, table)
            if status == "recount":
                self.assertIn(table, counted)
            if status in ("save", "partial"):
                self.assertTrue(named[table], table)

    def test_a_check_that_no_longer_sees_a_fault_is_named(self):
        _, named, counted = planted.checks()
        held = planted.held_before()
        plan = planted.plan_of(named, counted, held, False)
        # market.blood defines both of these checks after an inline test.
        self.assertIn("economy", named["MarketContractTerms"])
        self.assertIn("economy", named["LendLeaseAgreements"])
        with tempfile.TemporaryDirectory() as folder:
            work = Path(folder)
            (work / "planted").mkdir()
            lines = ["clean\tcore\t0 differences\t0 refusals\t1 ms"]
            for line in plan:
                table, column, *_ = line.split(" ")
                for name in held[table][1] if column == "*" else [column]:
                    lines.append(f"{table}\tby one\t{name}\tcore")
                lines += [f"{table}\t{fault}\t*\tcore" for fault in held[table][3]]

            def judged(text):
                (work / "planted/run1936_01-0.out").write_text(text + "\ndone\n", encoding="utf-8")
                with patch.object(sys, "argv", ["planted.py", folder, "run1936_01", "--told", "--threads", "1"]), self.assertRaises(SystemExit) as end:
                    planted.main()
                return end.exception.code
            whole = "\n".join(lines)
            self.assertFalse(judged(whole))
            # States has a known save comparison, but isn't one of the recounts.
            self.assertNotIn("States", counted)
            self.assertIn("owner", held["States"][1])
            without_states = "\n".join(line for line in lines if not line.startswith("States\t"))
            self.assertTrue(judged(without_states))
            self.assertTrue(judged(without_states + "\nStates\tno rows"))
            # A surviving row swap cannot stand in for the missing owner check, or vice versa.
            for move in ("by one", "other country"):
                incomplete = "\n".join(line for line in lines if not line.startswith(f"States\t{move}\t"))
                self.assertTrue(judged(incomplete))
            self.assertTrue(judged(whole.replace("0 refusals", "1 refusals")))
            self.assertTrue(judged(whole.replace("TagNames\tnext row\t*\tcore", "TagNames\tno rows")))
            for fault in ("ArmyTotals\tby one\towner_divisions\t", "ResearchInputs\tnext row\t*\t", "States\tother country\t*\t"):
                self.assertEqual(whole.count(fault), 1)
                self.assertTrue(judged(re.sub(re.escape(fault) + r"\w+", fault.replace("\\", "") + "UNSEEN", whole)))


if __name__ == "__main__":
    unittest.main()
