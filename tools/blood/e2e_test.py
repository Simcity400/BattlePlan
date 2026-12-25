"""A picture that does not show what its name says is not kept, and a changed one judges nobody (python tools/blood/e2e_test.py)."""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import numpy

import alike
import e2e
import blood
import inputs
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
            (self.alone / f"{at}-a{at}.png").write_bytes(alike.png_of(water))
        for left, top, wide, high, colour in drawn:
            water[top:top + high, left:left + wide] = colour
        (self.seen / f"{at}-a{at}.png").write_bytes(alike.png_of(water))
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
        (self.seen / whole["picture"]).write_bytes(alike.png_of(water))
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

    def test_a_hover_before_the_first_picture_of_a_script_a_page_or_the_map_is_refused(self):
        self.take(["open", "show", "hover"], (60, 60, 20, 12, 250), pointer=[55, 55])
        self.assertIn("1-a1.png follows a hover that has no picture right before it", self.wrong()[0])
        self.notes.clear()
        self.take(["open", "show"])
        self.take(["show", "hover"], pointer=[55, 55], on_map=False)
        self.take(["show", "hover"], pointer=[55, 55])
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["2-a2.png", "3-a3.png"])

    def test_a_click_at_a_place_needs_a_picture_of_the_same_view(self):
        self.take(["open", "show", "click at"], (60, 60, 20, 12, 250))
        self.take(["move", "click at"], (90, 90, 20, 12, 250))
        self.take(["click at"], (20, 20, 20, 12, 250))
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["1-a1.png", "2-a2.png"])
        self.notes.clear()
        self.take(["open", "show", "click"])
        self.assertEqual(self.wrong(), [])
        self.take(["click", "settings", "settings", "move"], (90, 90, 20, 12, 250))
        self.take(["click"], (20, 20, 20, 12, 250))
        told = e2e.shown(self.notes, self.seen, self.alone)[0]
        self.assertIn("look whether click before it did something", told["1-a1.png"])
        self.assertIn("look whether click, settings before it did something", told["2-a2.png"])
        self.assertNotIn("look whether", told["3-a3.png"])

    def test_a_map_mode_without_effect_is_no_new_view(self):
        self.take(["map"])
        self.take(["map"])
        self.take(["map"], (5, 5, 200, 150, 0), against="a1")
        self.take(["map"], (5, 5, 200, 150, 40), against="a1")
        self.take(["map"], against="a1")
        self.assertEqual([one.split(" ")[0] for one in self.wrong()], ["2-a2.png", "5-a5.png"])

    def test_the_map_is_left_alone_once_more_after_everything_but_a_new_view(self):
        for step, times in (("map", 1), ("click", 1), ("move", 0), ("open", 0)):
            notes = [{"map": True, "clock": clock, "steps": steps} for clock, steps in ((1, []), (3, [step]))]
            with mock.patch.object(e2e, "play") as play, mock.patch.object(e2e, "shown", lambda *_: ({}, [])):
                e2e.measured({}, None, "dark@1", self.seen, notes, False)
            self.assertEqual(play.call_count, times, step)

    def test_what_a_step_is_called(self):
        steps = {"app map --mode raids --report": "map", "app map --move 1,2,3": "move", "app map --frame province:3": "move", "app click at:1,2": "click at",
                 "app click map:1,2": "click at", "app click --double at:5,5": "click at", "app click Search --double": "click", "app hover at:1,2": "hover"}
        self.assertEqual({words: e2e.called(words.split(" ")) for words in steps}, steps)
        self.assertEqual(e2e.called(["app", "click", "at:1,2"], named=True), "click")


class Judged(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.folder = Path(held.name) / "kept"
        self.folder.mkdir()
        self.grey = numpy.full((40, 30, 3), 100, numpy.uint8)
        (self.folder / "01-a.png").write_bytes(alike.png_of(self.grey))
        (self.folder / "01-a.state.json").write_text("{}\n", encoding="utf-8")
        named = {"stack": {"one": {"bytes": {"game": "1"}}}, "recording": {"day": {"sha256": "2"}}}
        patch = mock.patch.object(inputs, "named", lambda: named)
        patch.start()
        self.addCleanup(patch.stop)
        self.script = {"stack": "one", "recording": "day", "steps": [["app", "show", "map"], {"keep": "a"}]}
        self.was = e2e.recorded(self.script, "p" * 10, "dark@1", {"adapter": "card"}, e2e.digest(self.folder), {})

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
        (self.folder / "01-a.png").write_bytes(alike.png_of(self.grey))
        with self.assertRaisesRegex(Refused, "does not hold what the record .* names: 01-a.png"):
            e2e.judge(self.script, self.was, self.folder, "dark@1")

    def test_a_version_that_chance_does_not_explain_judges_nobody(self):
        self.grey[3:9, 4:9] = 0
        (self.folder / "01-a.png.or1").write_bytes(alike.png_of(self.grey))
        was = {**self.was, "files": e2e.digest(self.folder)}
        with self.assertRaisesRegex(Refused, "chance does not explain: 01-a.png.or1"):
            e2e.judge(self.script, was, self.folder, "dark@1")
        e2e.judge({**self.script, "chance": {"why": "it is said", "dark@1": {"*": [[4, 3, 9, 9]]}}}, was, self.folder, "dark@1")

    def test_our_program_is_built_before_it_is_judged_and_named(self):
        old = self.folder / "build" / "release" / f"battleplan{inputs.EXE}"
        old.parent.mkdir(parents=True)
        old.write_bytes(b"built last week")
        built = []

        def build(words):
            built.append(words)
            old.write_bytes(b"built now")
            return 0
        judged = io.StringIO()
        with mock.patch.object(blood, "TREE", self.folder), mock.patch.object(inputs, "home", lambda: self.folder), \
             mock.patch.object(inputs, "named", lambda: {"pictures": {"kept": "k"}}), mock.patch.object(e2e, "scripts", lambda names: []), mock.patch.object(blood, "ticket", lambda *_: contextlib.nullcontext()):
            with mock.patch.object(blood, "build", build), contextlib.redirect_stdout(judged):
                self.assertEqual(e2e.main(["pages"]), 0)
            self.assertEqual(built, [["battleplan"], ["cli"]])
            self.assertIn(f"{blood.sha256(old)[:16]}, built now from {e2e.git('rev-parse', '--short=10', 'HEAD')}", judged.getvalue())
            with mock.patch.object(blood, "build", lambda words: 1), self.assertRaisesRegex(Refused, "does not build"):
                e2e.main(["pages"])

    def test_what_a_hover_says_of_its_card_is_left_out_and_nothing_else(self):
        words = ["app", "hover", "at:1,2"]
        app = object.__new__(e2e.App)
        app.stand_ins = ()

        def kept(tooltip, warnings, settled=True, code=0):
            app.write(self.folder / "replies.json", [e2e.kept_reply(words, code, {"ok": True, "result": {"settled": settled, "tooltip": tooltip}, **({"warnings": warnings} if warnings else {})})])
            return (self.folder / "replies.json").read_bytes()
        cut, other = {"code": "map.cardPartial"}, {"code": "map.layerRefused"}
        self.assertEqual(len({kept(None, []), kept({"title": "A ship"}, []), kept({"title": "A"}, [cut])}), 1)
        self.assertEqual(kept(None, [other]), kept({"title": "A"}, [cut, other]))
        self.assertEqual(len({kept(None, []), kept(None, [other]), kept(None, [], settled=False), kept(None, [], code=1)}), 4)

    def test_a_script_without_a_stack_is_refused(self):
        path = self.folder / "one.json"
        path.write_text(json.dumps({"steps": []}), encoding="utf-8")
        with self.assertRaisesRegex(Refused, "names no stack"):
            e2e.script_of(path)

    def test_a_text_of_the_game_is_filled_in_before_a_script_is_judged(self):
        path = self.folder / "one.json"
        path.write_text(json.dumps({"stack": "one", "steps": [["app", "click", "{text:A.t}"], {"row": "{text:A.t}", "in": "{recording}"}]}), encoding="utf-8")
        with mock.patch.object(inputs, "game_text", lambda stack, key: f"{stack} {key}"):
            script = e2e.script_of(path)
        self.assertEqual(script["steps"], [["app", "click", "one A.t"], {"row": "one A.t", "in": "{recording}"}])
        self.assertEqual(e2e.made_from(script, "dark@1"), e2e.made_from({"stack": "one", "steps": [["app", "click", "one A.t"], {"row": "one A.t", "in": "{recording}"}]}, "dark@1"))


if __name__ == "__main__":
    unittest.main()
