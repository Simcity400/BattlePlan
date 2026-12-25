"""An input whose bytes have changed is not the input any more (python tools/blood/reference_test.py)."""
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import reference
from tickets import Refused


class Reference(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.home = Path(held.name)
        self.game, self.user, self.mod = (self.home / name for name in ("game", "user", "mod"))
        for path, text in ((self.game / "common" / "buildings.txt", "cost = 150"), (self.game / "console_history.txt", "help"), (self.mod / "a.txt", "1"),
                           (self.user / "dlc_load.json", json.dumps({"enabled_mods": ["mod/one.mod"]})), (self.user / "mod" / "one.mod", f'name="One"\npath="{self.mod.as_posix()}"\n'),
                           (self.home / "inputs" / "day.battleplan", "hours")):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        (self.home / "stacks.json").write_text(json.dumps({"one": {"game": str(self.game), "user": str(self.user)}}), encoding="utf-8")
        self.named = {"reference": {"app": "a" * 10, "exporter": "e" * 10, "unchanged": {"answers": {"since": "b" * 10, "with": ["--hours", "--only"]}}},
                      "recording": {"day": {"bytes": 5, "sha256": hashlib.sha256(b"hours").hexdigest()}}, "stack": {"one": {"bytes": {}}}}
        for patch in (mock.patch.dict(os.environ, {"BATTLEPLAN_BLOOD_REFERENCE": str(self.home)}), mock.patch.object(reference, "named", lambda: self.named)):
            patch.start()
            self.addCleanup(patch.stop)
        self.named["stack"]["one"]["bytes"] = reference.stack_bytes("one")

    def test_a_changed_byte_of_the_same_length_is_named(self):
        self.assertEqual(reference.sure("one")["game"], self.game)
        for path, text, part in ((self.game / "common" / "buildings.txt", "cost = 950", "game"), (self.mod / "a.txt", "2", "one.mod"), (self.mod / "new.txt", "", "one.mod")):
            before = path.read_text(encoding="utf-8") if path.is_file() else None
            path.write_text(text, encoding="utf-8")
            os.utime(path, (2e9, 2e9))
            with self.assertRaisesRegex(Refused, f"Other bytes: {part} .*{path.name}"):
                reference.sure("one")
            path.write_text(before, encoding="utf-8") if before else path.unlink()
        self.assertTrue(reference.sure("one"))

    def test_what_the_game_writes_itself_and_where_a_mod_lies_do_not_count(self):
        (self.game / "console_history.txt").write_text("help me", encoding="utf-8")
        moved = self.mod.rename(self.home / "elsewhere")
        (self.user / "mod" / "one.mod").write_text(f'name="One"\npath="{moved.as_posix()}"\n', encoding="utf-8")
        self.assertTrue(reference.sure("one"))
        (self.user / "dlc_load.json").write_text(json.dumps({"enabled_mods": []}), encoding="utf-8")
        with self.assertRaisesRegex(Refused, "one.mod None"):
            reference.sure("one")

    def test_a_change_that_keeps_size_and_time_is_found_when_all_is_read_again(self):
        path = self.game / "common" / "buildings.txt"
        times = (path.stat().st_atime_ns, path.stat().st_mtime_ns)
        path.write_text("cost = 950", encoding="utf-8")
        os.utime(path, ns=times)
        self.assertTrue(reference.sure("one"))
        with self.assertRaises(Refused):
            reference.sure("one", again=True)

    def test_a_recording_of_the_right_size_with_other_bytes_is_refused(self):
        self.assertTrue(reference.recording("day").is_file())
        path = self.home / "inputs" / "day.battleplan"
        path.write_text("hourz", encoding="utf-8")
        os.utime(path, (2e9, 2e9))
        with self.assertRaisesRegex(Refused, "does not hold the bytes"):
            reference.recording("day")

    def test_a_program_is_known_by_its_bytes_too(self):
        path = self.home / "programs" / "eeeeeeeeee" / f"reference{reference.EXE}"
        path.parent.mkdir(parents=True)
        path.write_bytes(b"one")
        with self.assertRaisesRegex(Refused, "does not name the bytes"):
            reference.program("reference")
        self.named["program"] = {"eeeeeeeeee": {path.name: hashlib.sha256(b"one").hexdigest()}}
        self.assertEqual(reference.program("reference"), path)
        path.write_bytes(b"two!")
        with self.assertRaisesRegex(Refused, "is not the program"):
            reference.program("reference")

    def test_the_simulator_is_known_by_the_bytes_of_its_program(self):
        """`navy` is laid into a commit of somebody else, so the commit stays the same when the program changes."""
        self.named["reference"]["simulator"] = "5" * 10
        path = self.home / "programs" / ("5" * 10) / f"navy{reference.EXE}"
        with self.assertRaisesRegex(Refused, "is missing: blood/parity/NS1/run.py builds it"):
            reference.program("navy")
        path.parent.mkdir(parents=True)
        keys = set()
        for held in (b"one", b"another"):
            path.write_bytes(held)
            self.named["program"] = {"5" * 10: {path.name: hashlib.sha256(held).hexdigest()}}
            self.assertEqual(reference.program("navy"), path)
            keys.add(reference.since(["navy", "hours", "--seeds", "0..3"]))
        self.assertEqual(len(keys), 2)
        self.assertNotIn("e" * 10, keys)
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            reference.main(["build", "simulator", str(self.home)])

    def test_an_option_nobody_compared_names_the_present_exporter(self):
        self.assertEqual(reference.since(["answers", "x", "--hours", "h", "--only", "a"]), "b" * 10)
        self.assertEqual(reference.since(["answers", "x", "--hours", "h", "--every-hour", "on"]), "e" * 10)
        self.assertEqual(reference.since(["draw"]), "e" * 10)


if __name__ == "__main__":
    unittest.main()
