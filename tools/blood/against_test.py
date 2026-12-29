"""What against.py says of a version that is held against an earlier one (python tools/blood/against_test.py)."""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest

import against


def row(case, verdict="pass", passed=3, look=None, owner="", **more):
    return {"case": case, "look": look, "verdict": verdict, "passed": passed, "planned": 3, "error": None if verdict == "pass" else "step 2. not so", "cause": "known" if owner else "", "owner": owner, "program": "p", **more}


def answers(amount, first="air.aces", value="aa", of=285, wrong=None):
    """A table with so many wrong answers, all behind the same number of steps."""
    return row("data/all", "fail", 2, owner="maps", wrong=wrong, error=f'step 3. {amount} of {of} are not what they were, first {first}:\n    was "00"\n    is  "{value}"\n    it says 7')


def pictures(wrong=None, amount=None, folder="C:\\w\\differs"):
    """A look of two pictures whose steps all passed, with what differs in each."""
    amount = sum(how if isinstance(how, int) else 1 for how in wrong.values()) if amount is None else amount
    return row("pages/two", "fail", 3, look="dark@1", owner="maps", wrong=wrong, error=f"Refused: {amount:,} differ, see {folder}")


class Against(unittest.TestCase):
    def held(self, base, now, *words):
        """The exit code and the lines for these rows of both versions."""
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder / "parts").mkdir()
            (folder / "base.json").write_text(json.dumps({"rows": base}), encoding="utf-8")
            for number, one in enumerate(now):
                (folder / "parts" / f"{number}.json").write_text(json.dumps(one), encoding="utf-8")
            said = io.StringIO()
            with contextlib.redirect_stdout(said):
                code = against.main([str(folder / "base.json"), str(folder), *words])
            return code, said.getvalue().splitlines()

    def test_the_same_answers_stand(self):
        rows = [row("a/one"), row("a/two", "fail", 1, owner="maps"), row("a/one", look="dark@1")]
        code, said = self.held(rows, rows)
        self.assertEqual(code, 0)
        self.assertEqual(said[0], "fails as before: a/two 1/3: step 2. not so | known | maps")

    def test_what_passed_and_fails_now_comes_first(self):
        code, said = self.held([row("a/one", "fail", 1, owner="maps"), row("b/two")], [row("a/one", "fail", 1), row("b/two", "fail", 0)])
        self.assertEqual(code, 1)
        self.assertTrue(said[0].startswith("PASSED BEFORE, FAILS NOW: b/two 0/3"))

    def test_a_known_failure_that_ends_earlier_is_worse(self):
        code, said = self.held([row("a/one", "fail", 2, owner="maps")], [row("a/one", "fail", 1)])
        self.assertEqual(code, 1)
        self.assertTrue(said[0].startswith("FAILS EARLIER THAN BEFORE: a/one"))

    def judged(self, was, now):
        """The first words that are said of one part, after the exit code was held against them."""
        code, said = self.held([was], [now])
        words = said[0].partition(":")[0]
        self.assertEqual(code, int(words != "fails as before"), said)
        return words

    def test_more_wrong_at_the_same_step_is_worse(self):
        for was, now in ((answers(5), answers(285)), (pictures(amount=136_106), pictures(amount=22_118_400)),
                         (pictures({"01-a.png": 21, "02-b.png": 900}), pictures({"01-a.png": 921_600, "02-b.png": 900}))):
            self.assertEqual(self.judged(was, now), "MORE IS WRONG THAN BEFORE")
        self.assertIn("| 01-a.png 21 -> 921,600", self.held([was], [now])[1][0])

    def test_another_picture_is_worse_though_fewer_pixels_differ_in_all(self):
        self.assertEqual(self.judged(pictures({"01-a.png": 21, "02-b.png": 900}), pictures({"01-a.png": 40})), "MORE IS WRONG THAN BEFORE")
        self.assertEqual(self.judged(pictures({"01-a.png": 21}), pictures({"01-a.png": "ours is 9x9 with 4 channels, theirs 8x8 with 4"})), "MORE IS WRONG THAN BEFORE")
        self.assertEqual(self.judged(pictures({"01-a.png": 21}), pictures({"02-b.nodes.json": "only theirs"})), "MORE IS WRONG THAN BEFORE")

    def test_another_answer_is_worse_though_as_many_are_wrong(self):
        was = {"air.aces": "aa", "air.wings": "bb"}
        self.assertEqual(self.judged(answers(2, wrong=was), answers(2, wrong={"air.aces": "aa", "navy.ships": "cc"})), "MORE IS WRONG THAN BEFORE")
        self.assertEqual(self.judged(answers(2, wrong=was), answers(2, wrong={"air.aces": "aa", "air.wings": "cc"})), "FAILS OTHERWISE THAN BEFORE")
        self.assertEqual(self.judged(answers(2), answers(1, first="navy.ships")), "FAILS OTHERWISE THAN BEFORE")
        self.assertEqual(self.judged(answers(2), answers(2, value="cc")), "FAILS OTHERWISE THAN BEFORE")
        self.assertEqual(self.judged(answers(2), answers(2, of=300)), "FAILS OTHERWISE THAN BEFORE")

    def test_fewer_of_the_same_stand(self):
        self.assertEqual(self.judged(answers(14), answers(2)), "fails as before")
        self.assertEqual(self.judged(answers(2, wrong={"air.aces": "aa", "air.wings": "bb"}), answers(1, first="air.wings", value="bb", wrong={"air.wings": "bb"})), "fails as before")
        self.assertEqual(self.judged(pictures({"01-a.png": 21, "02-b.png": 900}), pictures({"02-b.png": 870}, folder="/home/w/differs")), "fails as before")

    def test_another_reason_is_not_the_known_one(self):
        was = row("shell/random", "fail", 1, owner="maps", error="step 2. play end: not so: inFlight == 0\n    inFlight is 1")
        for now in ({"error": "step 2. play end: not so: it.drawn == settled.drawn\n    it.drawn is 117\n    settled.drawn is 107"}, {"error": "step 2. play end: not so: inFlight == 0\n    inFlight is 40"},
                    {"passed": 2, "error": "step 3. the run ended with 1, not 0"}):
            code, said = self.held([was], [was | now])
            self.assertEqual((code, said[0].partition(":")[0]), (1, "FAILS OTHERWISE THAN BEFORE"))
            self.assertNotIn("| known |", said[0])
        long = "step 2. not so: " + "x" * 900
        said = self.held([was | {"error": long + " is 1"}], [was | {"error": long + " is 2"}])[1][0]
        self.assertIn(" is 2 | before 1/3: ...", said)
        self.assertTrue(said.endswith(" is 1"))
        self.assertEqual(self.judged(was, pictures({"01-a.png": 1}) | {"case": was["case"], "look": None, "passed": 1}), "FAILS OTHERWISE THAN BEFORE")

    def test_the_folder_of_a_run_and_an_address_are_no_other_reason(self):
        error = "step 2. `dev inspect {}campaign.battleplan`: not so: told == 1\n    told is \"<Picture object at {}>\""
        was = row("a/one", "fail", 1, owner="maps", error=error.format("/home/user/run/run-13-17/w0/temp/asks-m59i2lhj/", "0x7e82282a0f80").replace("\n", " ") + " ")
        self.assertEqual(self.judged(was, was | {"error": error.format("C:\\work\\running\\46\\asks-k454fjdk\\", "0x1F")}), "fails as before")

    def test_a_new_base_keeps_a_cause_only_for_what_it_explains(self):
        base = [row("a/same", "fail", 1, owner="maps"), answers(5, wrong={"air.aces": "aa"}), row("b/late"), row("c/one")]
        now = [row("a/same", "fail", 1), answers(6, wrong={"air.aces": "aa", "navy": "b"}), row("b/late") | {"error": "more than 150 s elapsed"}, row("c/one")]
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "new.json"
            self.held(base, now, "--base", str(file))
            rows = {one["case"]: one for one in json.loads(file.read_text(encoding="utf-8"))["rows"]}
        self.assertEqual({name: (one["verdict"], one["owner"]) for name, one in rows.items()}, {"a/same": ("fail", "maps"), "b/late": ("pass", ""), "c/one": ("pass", ""), "data/all": ("fail", "")})
        self.assertEqual(rows["data/all"]["wrong"], {"air.aces": "aa", "navy": "b"})
        code, said = self.held(list(rows.values()), now)
        self.assertIn("fails as before: a/same 1/3: step 2. not so | known | maps", said)
        self.assertIn("NOBODY", next(line for line in said if "data/all" in line))

    def test_a_look_is_not_its_table(self):
        code, said = self.held([row("a/one"), row("a/one", look="dark@1")], [row("a/one"), row("a/one", "fail", 0, look="dark@1")])
        self.assertEqual((code, said[0][:43]), (1, "PASSED BEFORE, FAILS NOW: a/one::dark@1 0/3"))

    def test_without_a_verdict_nothing_is_mended(self):
        late = row("a/one", "fail", 1) | {"error": "more than 150 s elapsed"}
        for now in ([late], []):
            code, said = self.held([row("a/one", "fail", 1, owner="maps")], now)
            self.assertEqual(code, 1)
            self.assertTrue(said[0].startswith("NO VERDICT: a/one"))

    def test_a_failure_without_an_owner_does_not_stand(self):
        rows = [row("a/one", "fail", 1)]
        code, said = self.held(rows, rows)
        self.assertEqual(code, 1)
        self.assertIn("NOBODY", said[0])

    def test_mended_ones_are_named_and_stand(self):
        code, said = self.held([row("a/one", "fail", 1, owner="maps")], [row("a/one")])
        self.assertEqual((code, said[0]), (0, "mended: a/one"))

    def test_two_programs_in_one_folder_are_refused(self):
        with self.assertRaises(ValueError):
            self.held([row("a/one")], [row("a/one"), row("a/two") | {"program": "q"}])

    def test_two_answers_of_one_part_are_refused(self):
        with self.assertRaisesRegex(ValueError, "two answers of a/one"):
            self.held([row("a/one")], [row("a/one", "fail", 1), row("a/one") | {"program": "q"}])


if __name__ == "__main__":
    unittest.main()
