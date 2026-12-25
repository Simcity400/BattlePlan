"""An input whose bytes have changed is not the input any more (python tools/blood/inputs_test.py)."""
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import inputs
from tickets import Refused


class Inputs(unittest.TestCase):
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
        self.named = {"recording": {"day": {"bytes": 5, "sha256": hashlib.sha256(b"hours").hexdigest()}}, "stack": {"one": {"bytes": {}}}}
        for patch in (mock.patch.dict(os.environ, {"BATTLEPLAN_BLOOD_REFERENCE": str(self.home)}), mock.patch.object(inputs, "named", lambda: self.named)):
            patch.start()
            self.addCleanup(patch.stop)
        self.named["stack"]["one"]["bytes"] = inputs.stack_bytes("one")

    def test_a_changed_byte_of_the_same_length_is_named(self):
        self.assertEqual(inputs.sure("one")["game"], self.game)
        for path, text, part in ((self.game / "common" / "buildings.txt", "cost = 950", "game"), (self.mod / "a.txt", "2", "one.mod"), (self.mod / "new.txt", "", "one.mod")):
            before = path.read_text(encoding="utf-8") if path.is_file() else None
            path.write_text(text, encoding="utf-8")
            os.utime(path, (2e9, 2e9))
            with self.assertRaisesRegex(Refused, f"Other bytes: {part} .*{path.name}"):
                inputs.sure("one")
            path.write_text(before, encoding="utf-8") if before else path.unlink()
        self.assertTrue(inputs.sure("one"))

    def test_what_the_game_writes_itself_and_where_a_mod_lies_do_not_count(self):
        (self.game / "console_history.txt").write_text("help me", encoding="utf-8")
        moved = self.mod.rename(self.home / "elsewhere")
        (self.user / "mod" / "one.mod").write_text(f'name="One"\npath="{moved.as_posix()}"\n', encoding="utf-8")
        self.assertTrue(inputs.sure("one"))
        (self.user / "dlc_load.json").write_text(json.dumps({"enabled_mods": []}), encoding="utf-8")
        with self.assertRaisesRegex(Refused, "one.mod None"):
            inputs.sure("one")

    def test_a_change_that_keeps_size_and_time_is_found_when_all_is_read_again(self):
        path = self.game / "common" / "buildings.txt"
        times = (path.stat().st_atime_ns, path.stat().st_mtime_ns)
        path.write_text("cost = 950", encoding="utf-8")
        os.utime(path, ns=times)
        self.assertTrue(inputs.sure("one"))
        with self.assertRaises(Refused):
            inputs.sure("one", again=True)

    def test_a_recording_of_the_right_size_with_other_bytes_is_refused(self):
        self.assertTrue(inputs.recording("day").is_file())
        path = self.home / "inputs" / "day.battleplan"
        path.write_text("hourz", encoding="utf-8")
        os.utime(path, (2e9, 2e9))
        with self.assertRaisesRegex(Refused, "does not hold the bytes"):
            inputs.recording("day")

    def test_a_text_of_the_game_is_read_where_the_last_mod_has_it(self):
        inputs.game_text.cache_clear()
        for folder, text in ((self.game, 'l_english:\n DAY:0 "A day."\n NIGHT: "A night, \\"dark\\"" # said\n WHO:0 "[Root.GetName]"\n'), (self.mod, 'l_english:\n DAY:1 "Another day."\n')):
            path = folder / "localisation" / "english" / "days_l_english.yml"
            path.parent.mkdir(parents=True)
            path.write_text(text, encoding="utf-8-sig")
        self.assertEqual(inputs.game_text("one", "DAY"), "Another day.")
        for key, why in (("WHO", "put together by the game"), ("AY", "no English text AY"), ("NIGHT", "put together")):
            with self.assertRaisesRegex(Refused, why):
                inputs.game_text("one", key)

    def test_our_program_keeps_what_the_tests_are_held_against_once_the_rust_programs_are_gone(self):
        self.assertEqual(inputs.keeper(), "rust")
        with mock.patch.dict(sys.modules, {"reference": None}):
            self.assertRaises(ModuleNotFoundError, __import__, "reference")
            self.assertEqual((inputs.rust(), inputs.keeper()), (None, "blood"))


if __name__ == "__main__":
    unittest.main()
