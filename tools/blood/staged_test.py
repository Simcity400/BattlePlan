"""The collector's core builds without the units: the sources of Z4's test game and of the DLL with few hooks, and what the test's
recorder writes for them: python tools/blood/staged_test.py"""
from pathlib import Path
import re
import sys
import tempfile
import unittest

BLOOD = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(BLOOD / "parity" / "Z4"), str(BLOOD / "tools"), str(BLOOD / "tools" / "blood")]
import run


def fields(text, struct):
    """The fields of a struct, and those of them that a decoder must have."""
    body = re.search(rf"^(?:pub |priv )?struct {struct} \{{\n(.*?)^\}}", text, re.M | re.S)[1]
    found = re.findall(r"^    (?:pub )?(\w+): (.+)$", body, re.M)
    return {name for name, _ in found}, {name for name, kind in found if " = " not in kind}


class Staged(unittest.TestCase):
    def test_what_a_build_keeps_names_nothing_that_it_leaves_out(self):
        for flavour in ("game", "written"):
            with self.subTest(flavour), tempfile.TemporaryDirectory() as folder:
                to = Path(folder)
                run.stage(flavour, to)
                kept = to / "pkg" / "collector" / "core" / "session.blood"
                kept.write_text(kept.read_text(encoding="utf-8") + "\n/// Not `collector.world.states`.\npriv fn asked(maps: collector.world.states.Tables) {}\n", encoding="utf-8")
                with self.assertRaisesRegex(SystemExit, r"core/session\.blood:\d+: names collector\.world\.states, which the build " + flavour):
                    run.names_nothing_left_out(to, flavour)

    def test_the_builds_with_every_unit_leave_nothing_out(self):
        for flavour in ("whole", "ship-few"):
            with self.subTest(flavour), tempfile.TemporaryDirectory() as folder:
                run.stage(flavour, Path(folder))

    def test_the_recorder_of_the_test_game_writes_what_the_core_reads(self):
        session = (BLOOD / "pkg" / "collector" / "core" / "session.blood").read_text(encoding="utf-8")
        written = set(re.findall(r'\\"(\w+)\\":', (BLOOD / "parity" / "Z4" / "host" / "recorder.cpp").read_text(encoding="utf-8")))
        (config, needs), (maps, asks), (fault, _) = (fields(session, name) for name in ("Config", "ScriptedMaps", "Fault"))
        self.assertGreater(len(needs), 5)
        self.assertEqual(needs | asks, (needs | asks) & written)
        self.assertEqual(written & (config | maps | fault | {"mod", "dlc"}), written)


if __name__ == "__main__":
    unittest.main()
