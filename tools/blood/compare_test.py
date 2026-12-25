"""What must not pass as equal does not (python tools/blood/compare_test.py)."""
import contextlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import compare
import inputs
import reference
from tickets import Refused

ALLOWED = {"case": "one", "line": "made by .*", "lines": 2, "reason": "each names itself", "agreed": "2026-12-24"}


class Compare(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.home = Path(held.name)
        self.named = {"reference": {"app": "a" * 10, "exporter": "e" * 10, "unchanged": {"answers": {"since": "b" * 10, "with": ["--only"]}}}, "recording": {}, "stack": {}}
        for patch in (mock.patch.object(reference, "PARITY", self.home), mock.patch.object(inputs, "home", lambda: self.home), mock.patch.object(reference, "named", lambda: self.named)):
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
            with self.assertRaisesRegex(Refused, "names a case, its line or its place, how many"):
                self.unit([{name: held for name, held in ALLOWED.items() if name != missing}])

    def opened(self):
        """What `compare --open` prints and returns."""
        with contextlib.redirect_stdout(io.StringIO()) as said:
            code = compare.undecided()
        return code, said.getvalue()

    def test_every_unit_writes_its_entries_in_one_form(self):
        own = [{"kind": "rows", "part": "damage, refusals"}, {"kind": "extra"}]
        shown = {**ALLOWED, "case": "extra", "lines": 0, "shown": "pkg/a_tests.blood: a name keeps its letters"}
        (self.home / "pkg").mkdir()
        (self.home / "pkg" / "a_tests.blood").write_text('test "a name keeps its letters" {\n', encoding="utf-8")
        with mock.patch.object(compare.blood, "TREE", self.home):
            for right in ({**ALLOWED, "case": "damage"}, {**ALLOWED, "case": "extra, refusals"}, {**ALLOWED, "case": "damage, refusals", "approved": True}, shown):
                self.assertIsNone(compare.lacks(right, own), right)
            for wrong, why in (({"case": "rows"}, "names a case"), ({"case": "extra, nobody"}, "names a case"), ({"lines": True}, "names a case"), ({"lines": "2"}, "names a case"), ({"where": "in the pack"}, "called where"),
                               ({"why": "", "part": "extra"}, "called part or why"), ({"lines": 0}, "names nothing"), ({"lines": 0, "shown": "pkg/a_tests.blood"}, "names nothing"),
                               ({"lines": 0, "shown": "pkg/a_tests.blood: a name loses its letters"}, "does not hold these words"), ({"lines": 0, "shown": "pkg/b_tests.blood: a name keeps its letters"}, "does not hold these words")):
                self.assertIn(why, compare.lacks({**ALLOWED, "case": "extra", **wrong}, own) or "", wrong)

    def test_open_names_what_nobody_agreed_to_and_what_lacks_a_part(self):
        def unit(name, **more):
            entry = {**ALLOWED, "case": "extra", **more}
            lines = ["[[case]]", 'kind = "extra"', "[[allowed]]", *(f"{name} = {json.dumps(held)}" for name, held in entry.items() if held is not None)]
            (self.home / f"{name}.toml").write_text("\n".join(lines), encoding="utf-8")
        unit("A1")
        self.assertEqual(self.opened(), (0, "0 allowed differences without a yes of the lead, 0 that lack a part of the form\n"))
        unit("A2", approved=False, agreed=None)
        unit("A3", lines=None)
        code, said = self.opened()
        self.assertEqual((code, said.count("A1.toml"), said.count("A2.toml: waits for the lead"), said.count("A3.toml: an allowed difference names")), (1, 0, 1, 1))
        self.assertIn("1 allowed differences without a yes of the lead, 1 that lack a part of the form", said)

    def test_a_unit_with_a_script_of_its_own_is_not_compared_here(self):
        for case in ('kind = "times"\nname = "pairs"', 'kind = "trace"\nrust = "trace-replay OUT"\nblood = "parity_e4 OUT"'):
            (self.home / "T1.toml").write_text(f"[[case]]\n{case}\n", encoding="utf-8")
            with self.assertRaisesRegex(Refused, "T1 compares with a script of its own"):
                compare.Unit("T1")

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

    def test_an_agreed_value_of_a_reply_lets_no_other_pass(self):
        entry = {**{name: held for name, held in ALLOWED.items() if name != "line"}, "at": "result.gaps"}
        words = ["battleplan-cli", "data", "read"]
        theirs = b'{"result":{"branch":"b1","from":60759371,"instance":{"country":81},"dataset":"politics.feed","rows":[{"hour":1,"kind":"war"},{"hour":2,"kind":"peace"}],"gaps":0}}\n'
        judged = lambda ours, **more: self.judged(self.unit([{**entry, **more}], kind="replies", rust=words), {"reply.json": ours, "exit.txt": b"0\n"}, {"reply.json": theirs, "exit.txt": b"0\n"})
        ours = theirs.replace(b'"gaps":0', b'"gaps":1')
        self.assertEqual(judged(ours).differ, 0)
        self.assertIn("at 'result.gaps' left out 2 lines, but it was agreed for 4", judged(ours, lines=4).first)
        for old, new in ((b'"b1"', b"null"), (b"60759371", b"null"), (b'{"country":81}', b"null"), (b'{"hour":1,"kind":"war"},', b""), (b'"peace"', b'"war"'), (b'"politics.feed"', b"[1]")):
            self.assertIn(old, ours)
            self.assertTrue(judged(ours.replace(old, new)).differ, new)
        whole = {**ALLOWED, "line": '.*"(gaps|dataset)":.*'}
        found = self.judged(self.unit([whole], kind="replies", rust=words), {"reply.json": ours, "exit.txt": b"0\n"}, {"reply.json": theirs, "exit.txt": b"0\n"})
        self.assertIn("result.gaps", found.first)
        self.assertEqual(found.differ, 2)
        for wrong in ({"side": "both"}, {"side": "ours", "at": "", "line": "x"}):
            with self.assertRaisesRegex(Refused, "goes with the place"):
                judged(ours, **wrong)

    def said(self, run, text, built=1_766_600_000, beside=""):
        """What compare keeps of a reply by a program that was built at that second and works in the folder `run`."""
        folder = self.home / run
        folder.mkdir()
        app = folder / f"battleplan{inputs.EXE}"
        app.write_bytes(b"")
        os.utime(app, (built, built))
        text, beside = (one.replace("FOLDER", json.dumps(str(folder))[1:-1]).replace("BUILT", str(built)) for one in (text, beside))
        with mock.patch.object(compare, "ran", lambda *_: mock.Mock(returncode=0, stdout=text.encode(), stderr=beside.encode())):
            compare.reply(folder / f"battleplan-cli{inputs.EXE}", [], folder, "ours", {"kind": "replies"})
        return {path.name: path.read_bytes() for path in (folder / "answer").iterdir()}

    def test_a_reply_differs_only_in_its_folders_and_in_when_it_was_built(self):
        right = '{"build":"0.1.1+BUILT","result":{"game":{"build":"1.20.2.1 (d4f1)"},"sessions":[{"build":"1.20.2.1 (d4f1)"}],"folder":"FOLDER\\\\data"}}\n'
        theirs = self.said("theirs", right)
        self.assertEqual(self.said("later", right, 1_766_700_123), theirs)
        self.assertIn(b"(run)", theirs["reply.json"])
        self.assertEqual(sorted(theirs), ["beside.txt", "exit.txt", "reply.json"])
        for at, (old, new) in enumerate({'{"build":"1.20.2.1 (d4f1)"}]': '{"build":""}]', '"game":{"build":"1.20.2.1': '"game":{"build":"1.20.2.2', "0.1.1+": "+", '"result":': '"result": ',
                                         "\n": "", "1.20.2.1 (d4f1)": "0.1.1+BUILT", "0.1.1+BUILT": "0.1.1+1766600001"}.items()):
            self.assertIn(old, right)
            self.assertNotEqual(self.said(f"wrong{at}", right.replace(old, new, 1)), theirs, new)

    def test_what_a_program_says_beside_its_reply_is_compared(self):
        right = '{"done":1,"of":3} FOLDER +BUILT\n'
        theirs = self.said("theirs", "{}\n", beside=right)
        self.assertEqual(self.said("later", "{}\n", 1_766_700_123, right), theirs)
        for at, wrong in enumerate(("", right.replace("1", "2", 1), right + "thread main panicked at the wrong place\n")):
            self.assertNotEqual(self.said(f"wrong{at}", "{}\n", beside=wrong), theirs)

    def test_the_content_a_reply_finds_is_named_in_its_key_and_its_settings(self):
        self.named["stack"] = {name: {"game": f"game of {name}", "mods": [], "bytes": {}} for name in ("one", "two")}
        words = ["battleplan-cli", "data", "read"]
        keys = {self.unit(kind="replies", rust=words, **more).key("one") for more in ({}, {"stack": "one"}, {"stack": "two"})}
        self.assertEqual(len(keys), 3)
        with self.assertRaisesRegex(Refused, "only replies take a `stack`"):
            self.unit(stack="one")
        folder = self.home / "run"
        folder.mkdir()
        with mock.patch.object(inputs, "stack", lambda name: {"game": Path("/games") / name, "user": Path("/users") / name}), mock.patch.object(compare, "ran", lambda *_: mock.Mock(returncode=0, stdout=b"{}", stderr=b"")):
            compare.reply(folder / "battleplan-cli", words, folder, "ours", {"kind": "replies", "stack": "two"})
        held = [json.loads((folder / "data" / inputs.APP_FOLDER / name).read_text(encoding="utf-8")) for name in ("settings.json", "folders.json")]
        self.assertEqual((held[0]["document"]["folders"]["game"], held[1]["user"]), (str(Path("/games/two")), str(Path("/users/two"))))

    def test_silence_is_no_reply(self):
        with self.assertRaisesRegex(Refused, "gave no reply: it broke"):
            self.said("silent", "", beside="it broke")

    def test_replies_kept_with_less_judge_nobody(self):
        words = ["battleplan-cli", "recording", "info"]
        unit = self.unit(kind="replies", rust=words)
        self.assertNotIn(unit.key("one"), (unit.asked(words), unit.asked(words, more=["byte for byte"])))

    def test_a_result_says_who_made_the_answer_it_is_judged_by(self):
        unit = self.unit()
        kept = unit.place("one")
        kept.mkdir(parents=True)
        (kept / "a.txt").write_bytes(b"1\n")

        def answered(program, words, folder, who, case):
            (folder / "answer").mkdir()
            (folder / "answer" / "a.txt").write_bytes(b"1\n")
        with mock.patch.object(compare, "answer", answered):
            self.assertIn("by a program it does not name", compare.compare(unit, unit.cases["one"], None, self.home / "differs")[1])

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
