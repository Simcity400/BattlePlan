"""A picture that does not show what its name says is not kept, and a changed one judges nobody (python tools/blood/e2e_test.py)."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import numpy

import agree
import e2e
import reference
from tickets import Refused

WIDE, HIGH = 300, 190


class Shown(unittest.TestCase):
    """A made-up map: grey water whose waves wander with the clock, windows and cards drawn over it."""

    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.seen, self.alone = Path(held.name) / "seen", Path(held.name) / "alone"
        for folder in (self.seen, self.alone):
            folder.mkdir()
        self.notes = []
        for patch in (mock.patch.object(e2e, "SIZE", (WIDE, HIGH)), mock.patch.object(e2e, "AT_POINTER", 20), mock.patch.object(e2e, "CARD", 60), mock.patch.object(e2e, "LEAST", 20)):
            patch.start()
            self.addCleanup(patch.stop)

    def take(self, steps, *drawn, pointer=None, same=False, on_map=True, clock=None, against=None, said=None):
        at = len(self.notes) + 1
        clock = clock or at
        water = numpy.random.default_rng(clock if on_map else 0).integers(100, 110, (HIGH, WIDE, 3), numpy.uint8)
        if clock == at:
            (self.alone / f"{at}-a{at}.png").write_bytes(agree.png_of(water))
        for left, top, wide, high, colour in drawn:
            water[top:top + high, left:left + wide] = colour
        (self.seen / f"{at}-a{at}.png").write_bytes(agree.png_of(water))
        self.notes.append({"picture": f"{at}-a{at}.png", "map": on_map, "clock": clock, "camera": None, "steps": steps, "pointer": pointer, "said": said, "same": same, "against": against})

    def wrong(self):
        return e2e.shown(self.notes, self.seen, self.alone)[1]

    def test_a_card_at_the_pointer_shows_something(self):
        self.take([])
        self.take(["hover"], (60, 60, 20, 12, 250), pointer=[55, 55])
        self.assertEqual(self.wrong(), [])

    def test_a_card_away_from_the_pointer_counts_when_the_app_names_it(self):
        self.take([])
        self.take(["hover"], (200, 100, 20, 12, 250), pointer=[55, 55], said="A ship")
        self.take(["hover"], pointer=[62, 62], said="A ship")
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["3-a3.png"])

    def test_a_hover_beside_its_target_is_found_though_the_water_moved(self):
        self.take([])
        self.take(["hover"], pointer=[55, 55])
        self.take(["hover"], (200, 100, 20, 12, 250), pointer=[55, 55])
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["2-a2.png", "3-a3.png"])

    def test_a_card_that_goes_away_is_nothing_new(self):
        for on_map in (True, False):
            self.notes.clear()
            self.take([], on_map=on_map)
            self.take(["hover"], (60, 60, 20, 12, 250), pointer=[55, 55], on_map=on_map)
            self.take(["hover"], pointer=[62, 62], on_map=on_map)
            self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["3-a3.png"])

    def test_a_card_over_a_window_is_measured_against_the_window(self):
        window = (20, 20, 120, 90, 30)
        self.take([])
        self.take(["click"], window)
        self.take(["hover"], window, pointer=[55, 55])
        self.take(["hover"], window, (60, 60, 20, 12, 250), pointer=[55, 55])
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["3-a3.png"])

    def test_a_click_or_a_switch_without_effect_is_found_after_a_wait_too(self):
        self.take([])
        self.take(["click"])
        self.take(["settings", "settings"], (5, 5, 10, 10, 0))
        self.take(["settings", "settings"])
        self.take(["settings"])
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["2-a2.png", "5-a5.png"])

    def test_a_switch_is_measured_against_the_picture_of_the_same_second(self):
        self.take([])
        self.take(["settings"], (5, 5, 10, 10, 0), clock=1)
        self.take(["settings", "settings"], (50, 5, 10, 10, 0), clock=1)
        self.take(["settings", "settings"], (50, 5, 10, 10, 0), clock=1)
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["4-a4.png"])

    def test_after_the_whole_map_has_changed_moving_water_is_not_taken_for_an_effect(self):
        self.take([])
        self.take(["click"], (0, 0, 40, 40, 0))
        whole = self.notes[1]
        water = numpy.random.default_rng(99).integers(20, 60, (HIGH, WIDE, 3), numpy.uint8)
        (self.seen / whole["picture"]).write_bytes(agree.png_of(water))
        self.take(["click"])
        self.assertEqual(len(self.wrong()), 1)
        self.assertIn("3-a3.png can't be measured", self.wrong()[0])

    def test_a_switch_that_only_undoes_the_one_before_shows_nothing(self):
        self.take([])
        self.take(["settings"], (5, 5, 10, 10, 0), clock=1, against="a1")
        self.take(["settings", "settings"], clock=1, against="a1")
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["3-a3.png"])

    def test_a_picture_says_the_truth_about_showing_the_same(self):
        self.take([], on_map=False)
        self.take(["hover"], pointer=[55, 55], same=True, on_map=False)
        self.take(["click"], (60, 60, 20, 12, 250), same=True, on_map=False)
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["3-a3.png"])

    def test_a_hover_needs_a_picture_right_before_it(self):
        self.take([])
        self.take(["click", "hover"], (60, 60, 20, 12, 250), pointer=[55, 55])
        self.assertIn("no picture right before", self.wrong()[0])


class Judged(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.folder = Path(held.name) / "kept"
        self.folder.mkdir()
        self.grey = numpy.full((40, 30, 3), 100, numpy.uint8)
        (self.folder / "01-a.png").write_bytes(agree.png_of(self.grey))
        (self.folder / "01-a.state.json").write_text("{}\n", encoding="utf-8")
        named = {"stack": {"one": {"bytes": {"game": "1"}}}, "recording": {"day": {"sha256": "2"}}, "reference": {"pictures": "p" * 10}}
        patch = mock.patch.object(reference, "named", lambda: named)
        patch.start()
        self.addCleanup(patch.stop)
        self.script = {"stack": "one", "recording": "day", "steps": [["app", "show", "map"], {"keep": "a"}]}
        self.was = e2e.recorded(self.script, "dark@1", {"adapter": "card"}, e2e.digest(self.folder), {})

    def test_what_is_kept_judges_only_as_it_was_kept(self):
        e2e.judge(self.script, self.was, self.folder, "dark@1")
        with self.assertRaisesRegex(Refused, "script or its inputs have changed"):
            e2e.judge({**self.script, "steps": self.script["steps"][1:]}, self.was, self.folder, "dark@1")
        elsewhere = {**self.script, "steps": [{"hover": [1, 2], "light@1.5": [3, 4]}]}
        there = {**self.was, "script": e2e.made_from(elsewhere, "dark@1")}
        e2e.judge({**self.script, "steps": [{"hover": [1, 2], "light@1.5": [5, 6]}]}, there, self.folder, "dark@1")
        with self.assertRaisesRegex(Refused, "script or its inputs have changed"):
            e2e.judge({**self.script, "steps": [{"hover": [1, 9], "light@1.5": [3, 4]}]}, there, self.folder, "dark@1")
        with self.assertRaisesRegex(Refused, "nothing is kept"):
            e2e.judge(self.script, None, self.folder, "dark@1")
        self.grey[3, 4] = 101
        (self.folder / "01-a.png").write_bytes(agree.png_of(self.grey))
        with self.assertRaisesRegex(Refused, "does not hold what the record .* names: 01-a.png"):
            e2e.judge(self.script, self.was, self.folder, "dark@1")

    def test_a_version_that_chance_does_not_explain_judges_nobody(self):
        self.grey[3:9, 4:9] = 0
        (self.folder / "01-a.png.or1").write_bytes(agree.png_of(self.grey))
        was = {**self.was, "files": e2e.digest(self.folder)}
        with self.assertRaisesRegex(Refused, "chance does not explain: 01-a.png.or1"):
            e2e.judge(self.script, was, self.folder, "dark@1")
        e2e.judge({**self.script, "chance": {"why": "it is said", "dark@1": {"*": [[4, 3, 9, 9]]}}}, was, self.folder, "dark@1")

    def test_a_script_without_a_stack_is_refused(self):
        path = self.folder / "one.json"
        path.write_text(json.dumps({"steps": []}), encoding="utf-8")
        with self.assertRaisesRegex(Refused, "names no stack"):
            e2e.script_of(path)


if __name__ == "__main__":
    unittest.main()
