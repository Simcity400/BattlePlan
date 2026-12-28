"""What against.py says of a version that is held against an earlier one (python tools/blood/against_test.py)."""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest

import against


def row(case, verdict="pass", passed=3, look=None, owner=""):
    return {"case": case, "look": look, "verdict": verdict, "passed": passed, "planned": 3, "error": None if verdict == "pass" else "step 2. not so", "cause": "known" if owner else "", "owner": owner, "program": "p"}


class Against(unittest.TestCase):
    def held(self, base, now):
        """The exit code and the lines for these rows of both versions."""
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder / "parts").mkdir()
            (folder / "base.json").write_text(json.dumps({"rows": base}), encoding="utf-8")
            for number, one in enumerate(now):
                (folder / "parts" / f"{number}.json").write_text(json.dumps(one), encoding="utf-8")
            said = io.StringIO()
            with contextlib.redirect_stdout(said):
                code = against.main([str(folder / "base.json"), str(folder)])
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


if __name__ == "__main__":
    unittest.main()
