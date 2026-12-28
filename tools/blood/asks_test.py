"""Harness regressions for tools/blood/asks.py (python tools/blood/asks_test.py)."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import numpy

import asks


class TableTests(unittest.TestCase):
    def test_numpy_reductions_work_in_table_value(self):
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            env = asks.private_environment(folder, folder / "battleplan.exe")
            table = asks.Table({"steps": []}, folder / "battleplan.exe", folder, env, lambda *_: None, defer_schema=True)
            table.names["a"] = numpy.full((4, 4, 3), 200, numpy.uint8)
            self.assertEqual(table.value("int((a[:, :, 0] > 180).sum())"), 16)

    def test_private_environment_keeps_shader_cache_under_private(self):
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            env = asks.private_environment(folder, folder / "battleplan.exe")
            cache = Path(env["BATTLEPLAN_TEST_SHADER_CACHE"])
            self.assertEqual(cache.parent, folder / "private")

    def kept(self, said, decided=None, ours=True):
        """What a table with these answers says beside Rust's {"one": 1, "two": 2} and what was decided otherwise."""
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            env = asks.private_environment(folder, folder / "battleplan.exe")
            table = asks.Table({"steps": []}, folder / "battleplan.exe", folder, env, lambda *_: None, defer_schema=True)
            table.place, table.names["said"] = "surface", said
            kept = folder / "surface" / "asks" / "kept"
            kept.mkdir(parents=True)
            (kept / "all.json").write_text('{"one": 1, "two": 2}', encoding="utf-8")
            if decided:
                (kept / "all.decided.json").write_text(json.dumps(decided), encoding="utf-8")
            with mock.patch.object(asks, "SCRIPTS", folder), mock.patch.object(asks, "OURS_DECIDES", ours):
                table.do_kept({"kept": "all", "is": "$(said)"})

    def test_an_answer_decided_otherwise_is_asked_for_and_nothing_else(self):
        decided = {"two": {"is": 3, "allowed": "surface.toml: two"}}
        self.kept({"one": 1, "two": 3}, decided)
        for said in ({"one": 1, "two": 2}, {"one": 1, "two": 4}, {"one": 0, "two": 3}):
            with self.assertRaisesRegex(asks.Wrong, "1 of 2 are not what they were"):
                self.kept(said, decided)

    def test_rust_is_held_to_its_own_answer(self):
        self.kept({"one": 1, "two": 2}, {"two": {"is": 3, "allowed": "surface.toml: two"}}, ours=False)

    def test_what_is_decided_names_its_entry_and_a_real_difference(self):
        for entry in ({"two": {"is": 3, "allowed": ""}}, {"two": {"is": 2, "allowed": "surface.toml: two"}}, {"three": {"is": 3, "allowed": "surface.toml: three"}}):
            with self.assertRaises(asks.inputs.Refused):
                self.kept({"one": 1, "two": 3}, entry)


if __name__ == "__main__":
    unittest.main()
