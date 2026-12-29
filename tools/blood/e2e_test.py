"""A picture that does not show what its name says is not kept, and a changed one judges nobody (python tools/blood/e2e_test.py)."""
import contextlib
import hashlib
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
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

    def test_a_page_after_the_map_needs_no_idle_map_picture(self):
        app = object.__new__(e2e.App)
        app.camera = {"x": 2900, "z": 1500, "height": 600}
        app.clock = 10
        app.undisturbed({"map": False, "camera": None, "clock": 11, "picture": "03-page.png"}, self.alone)
        self.assertEqual(app.clock, 10)
        self.assertEqual(list(self.alone.iterdir()), [])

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
        self.grey[2:8, 1:6] = 180
        (self.folder / "01-a.png").write_bytes(alike.png_of(self.grey))
        (self.folder / "01-a.state.json").write_text("{}\n", encoding="utf-8")
        named = {"stack": {"one": {"bytes": {"game": "1"}}}, "recording": {"day": {"sha256": "2"}}}
        patch = mock.patch.object(inputs, "named", lambda: named)
        patch.start()
        self.addCleanup(patch.stop)
        self.script = {"stack": "one", "recording": "day", "steps": [["app", "show", "map"], {"keep": "a"}]}
        self.was = e2e.recorded(self.script, "p" * 10, "dark@1", {"adapter": "card"}, e2e.digest(self.folder), {})

    def test_only_the_outer_versions_of_the_pinned_replies_can_change(self):
        def replies(version, inner=3):
            reply = {"schemaVersion": version, "result": {"schemaVersion": inner}}
            return alike.printed([{"reply": reply}, {"reply": reply}]).encode()

        name = "replies.json"
        original = replies(3)
        (self.folder / name).write_bytes(original)
        trial = self.folder.parent / "trial"
        trial.mkdir()
        for file in self.folder.iterdir():
            (trial / file.name).write_bytes(file.read_bytes())
        (trial / name).write_bytes(replies(4))
        files = e2e.digest(self.folder)
        decisions = self.folder.parent / "pictures.toml"
        decisions.write_text("""
[reasons.schema-4]
why = "version change"
evidence = "the decision"
[[group]]
look = "dark@1"
cases = ["one/two"]
[[group.part]]
name = "schema-4"
""", encoding="utf-8")
        with mock.patch.object(e2e, "DECISIONS", decisions):
            rules = e2e.approved("one/two", "dark@1", files)
            self.assertFalse(e2e.approved("another/case", "dark@1", files))
        found = alike.folders(trial, self.folder, approved=rules)
        self.assertEqual((found.differ, found.compared["approved reply versions"]), (0, 2))
        self.assertTrue(alike.folders(trial, self.folder).differ)
        for other in (replies(5), replies(4, 4), replies(4) + b" ", replies(4).replace(b": 4", b": 3", 1)):
            (trial / name).write_bytes(other)
            self.assertEqual(set(alike.folders(trial, self.folder, approved=rules).parts), {name})
        (self.folder / name).write_bytes(replies(3, 9))
        (trial / name).write_bytes(replies(4, 9))
        self.assertEqual(set(alike.folders(trial, self.folder, approved=rules).parts), {name})

    def test_spoken_order_is_paired_in_full_and_only_counts_with_a_matching_picture(self):
        nodes = "01-a.nodes.json"
        ours = b'[{"name":"header"},{"name":"body"}]'
        theirs = b'[{"name":"body"},{"name":"header"}]'
        (self.folder / nodes).write_bytes(theirs)
        trial = self.folder.parent / "trial"
        trial.mkdir()
        (trial / nodes).write_bytes(ours)
        (trial / "01-a.png").write_bytes(alike.png_of(self.grey))
        (trial / "01-a.state.json").write_bytes((self.folder / "01-a.state.json").read_bytes())
        decisions = self.folder.parent / "pictures.toml"
        decisions.write_text(f"""
[reasons.reading]
why = "the header is read first"
evidence = "the ruling on line 1"
[[group]]
look = "dark@1"
cases = ["one/two"]
[[group.part]]
name = "reading"
[group.part.nodes]
"{nodes}" = ["{hashlib.sha256(ours).hexdigest()}", "{hashlib.sha256(theirs).hexdigest()}"]
""", encoding="utf-8")
        with mock.patch.object(e2e, "DECISIONS", decisions):
            rules = e2e.approved("one/two", "dark@1", e2e.digest(self.folder))
        def changed():
            return set(alike.folders(trial, self.folder, approved=rules).parts)
        self.assertEqual(changed(), set())
        for folder, original in ((trial, ours), (self.folder, theirs)):
            (folder / nodes).write_bytes(original.replace(b"header", b"leader"))
            self.assertEqual(changed(), {nodes})
            (folder / nodes).write_bytes(original)
        (trial / "01-a.state.json").write_bytes(b"[]")
        self.assertEqual(changed(), {"01-a.state.json"})
        self.grey[0, 0] = 99
        (trial / "01-a.png").write_bytes(alike.png_of(self.grey))
        self.assertEqual(changed(), {nodes, "01-a.png", "01-a.state.json"})

    def test_only_the_named_picture_and_both_exact_rectangles_are_approved(self):
        other = self.grey.copy()
        other[4, 3] = 12
        other[5, 3] = 13
        def digest(image):
            return hashlib.sha256(image[4:6, 3:5].tobytes()).hexdigest()

        decisions = self.folder.parent / "pictures.toml"
        decisions.write_text(f"""
[reasons.icon]
why = "different ends of the lines"
evidence = "the decision on line 1"
[[group]]
look = "dark@1"
cases = ["one/two"]
[[group.part]]
name = "icon"
shot = "01-a.png"
box = [3, 4, 5, 6]
ours = "{digest(other)}"
reference = "{digest(self.grey)}"
""", encoding="utf-8")

        def play(script, program, look, out, marks, **_):
            out.mkdir(parents=True)
            (out / "01-a.png").write_bytes(alike.png_of(other))
            (out / "01-a.state.json").write_text("{}\n", encoding="utf-8")
            return self.was["card"], []

        def judge(case="one/two", program="blood"):
            options = SimpleNamespace(confirm=False, marks=False, program=program)
            e2e.against(self.script, None, None, "dark@1", self.folder, self.folder.parent / "trial",
                        options, self.was, case=case, say=lambda line: None)

        with mock.patch.object(e2e, "play", play), mock.patch.object(e2e, "DECISIONS", decisions), mock.patch.object(inputs, "keeper", return_value="rust"):
            judge()
            with self.assertRaisesRegex(Refused, "2 differ"):
                judge("another/case")
            with self.assertRaisesRegex(Refused, "2 differ"):
                judge(program="rust")
            for x, count in ((3, 2), (4, 3), (5, 1)):
                other[4, x, 0] ^= 1
                with self.assertRaisesRegex(Refused, f"{count} differ"):
                    judge()
                other[4, x, 0] ^= 1
            decisions.write_text(decisions.read_text().replace(digest(self.grey), digest(other)))
            with self.assertRaisesRegex(Refused, "2 differ"):
                judge()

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

    def test_a_refusal_names_each_picture_that_differs_and_by_how_much(self):
        other = self.grey.copy()
        other[3, 4:7] = 7

        def play(script, program, look, out, marks, **_):
            out.mkdir(parents=True)
            (out / "01-a.png").write_bytes(alike.png_of(other))
            (out / "01-a.state.json").write_text("{}\n", encoding="utf-8")
            (out / "02-b.png").write_bytes(alike.png_of(self.grey))
            return self.was["card"], []

        with tempfile.TemporaryDirectory() as held, mock.patch.object(e2e, "play", play), self.assertRaisesRegex(Refused, "4 differ") as refused:
            e2e.against(self.script, None, None, "dark@1", self.folder, Path(held), SimpleNamespace(confirm=False, marks=False, program="blood"), self.was, say=lambda line: None)
        self.assertEqual(refused.exception.wrong, {"01-a.png": 3, "02-b.png": "only ours"})

    def test_the_first_picture_must_show_something_even_if_both_runs_are_blank(self):
        for image in (numpy.full_like(self.grey, 100), numpy.zeros_like(self.grey)):
            (self.folder / "01-a.png").write_bytes(alike.png_of(image))
            with self.assertRaisesRegex(Refused, "blank"):
                e2e.judge(self.script, {**self.was, "files": e2e.digest(self.folder)}, self.folder, "dark@1")

    def test_a_missing_picture_fails_even_with_a_matching_digest(self):
        (self.folder / "01-a.png").unlink()
        with self.assertRaisesRegex(Refused, "01-a.png"):
            e2e.judge(self.script, {**self.was, "files": e2e.digest(self.folder)}, self.folder, "dark@1")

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

    def test_the_server_that_stays_answers_all_but_what_has_to_be_refused(self):
        app = object.__new__(e2e.App)
        app.session, app.replies, app.app, app.data, app.environment, app.deadline = True, [], "app", "data", {}, None
        asked = []

        def called(name, given, words):
            asked.append((name, given))
            return {"ok": True, "result": {"settled": True}} if name == "app_show" else {"ok": False, "error": {"code": "a.b"}}

        def run(command, *_, **__):
            asked.append(command[1])
            return mock.Mock(stdout=b'{"ok": false, "error": {"code": "map.modeUnavailable"}}', stderr=b"", returncode=2)

        app.called, app.programs = called, mock.Mock(run=run)
        self.assertTrue(app.ask(["app", "show", "map"], more=("--timeout", "300"))["ok"])
        self.assertFalse(app.ask(["app", "key", "Escape"])["ok"])
        self.assertFalse(app.ask(["app", "map", "--mode", "supply"], refused=True)["ok"])
        self.assertEqual(asked, [("app_show", {"place": "map", "timeout": 300}), ("app_key", {"combo": ["Escape"]}), "app"])
        self.assertEqual([(kept["words"], kept["exit"]) for kept in app.replies], [(["app", "show", "map"], 0), (["app", "map", "--mode", "supply"], 2)])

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

    def test_user_folder_copies_read_only_settings_into_a_writable_profile(self):
        source = self.folder / "ro-user"
        source.mkdir()
        settings = source / "settings.txt"
        settings.write_text("multi_sampling=0\ndraw_sky=no\nhigh_gfx_shaders=no\n", encoding="utf-8")
        settings.chmod(0o444)
        self.addCleanup(lambda: settings.chmod(0o644) if settings.exists() else None)
        copied = e2e.user_folder(source, self.folder / "rw-user")
        text = (copied / "settings.txt").read_text(encoding="utf-8")
        self.assertIn("multi_sampling=4", text)
        self.assertIn("draw_sky=yes", text)
        self.assertIn("high_gfx_shaders=yes", text)

    def test_pictures_reference_pin_names_5cab099c3a_programs(self):
        rust = inputs.rust()
        self.assertIsNotNone(rust)
        self.assertEqual(rust.commit("pictures"), "5cab099c3a")
        pinned = rust.named()["program"]["5cab099c3a"]
        self.assertIn("battleplan.exe", pinned)
        self.assertIn("battleplan-cli.exe", pinned)

    def test_no_script_creates_a_page_named_like_a_built_in_page(self):
        built_ins = {"overview", "country-overview", "campaign overview", "country overview", "world", "economy", "research", "army", "air", "navy", "politics", "diplomacy", "occupation", "intelligence", "wars"}
        for path in sorted(inputs.SCRIPTS.glob("*/*.json")):
            if path.name.endswith(".kept.json"):
                continue
            script = json.loads(path.read_text(encoding="utf-8"))
            for step in script.get("steps", []):
                if isinstance(step, list) and len(step) >= 4 and step[:3] == ["app", "page", "--new"]:
                    self.assertNotIn(step[3].lower(), built_ins, f"{path}: page --new {step[3]!r} collides with a built-in page")

    def test_no_script_sets_default_on_settings_without_default_choice(self):
        allows_default = {"map.map_scale", "map.frame_limit", "map.overlay", "sidebar_icons", "widget_icons", "backdrops", "windows.designs"}
        prefixes_allowing_default = ("windows.battle.folds.", "windows.battle.choices.", "keys.")
        for path in sorted(inputs.SCRIPTS.glob("*/*.json")):
            if path.name.endswith(".kept.json"):
                continue
            script = json.loads(path.read_text(encoding="utf-8"))
            for step in script.get("steps", []):
                if isinstance(step, list) and len(step) >= 4 and step[:3] == ["app", "settings", "--set"] and step[3].endswith("=default"):
                    key = step[3].split("=", 1)[0]
                    ok = key in allows_default or key.startswith(prefixes_allowing_default)
                    self.assertTrue(ok, f"{path}: setting {key!r} does not accept 'default'")

    def test_no_script_settles_on_an_empty_new_page(self):
        for path in sorted(inputs.SCRIPTS.glob("*/*.json")):
            if path.name.endswith(".kept.json"):
                continue
            script = json.loads(path.read_text(encoding="utf-8"))
            empty_page = None
            for step in script.get("steps", []):
                if not isinstance(step, list) or len(step) < 2 or step[0] != "app":
                    continue
                if step[:3] == ["app", "page", "--new"] and len(step) >= 4:
                    empty_page = step[3]
                    continue
                if empty_page is None:
                    continue
                if step[:2] == ["app", "show"]:
                    empty_page = None
                elif step[:2] == ["app", "page"] and len(step) >= 3:
                    if "--add" in step:
                        empty_page = None
                    elif step[2] != empty_page:
                        empty_page = None
                    elif "--no-settle" not in step:
                        self.fail(f"{path}: settles empty new page {empty_page!r} via {step}")
                elif "--no-settle" not in step and step[1] not in ("wait", "state", "ui"):
                    self.fail(f"{path}: settles {step} while sitting on empty new page {empty_page!r}")

    def test_no_script_restores_battleplan_theme_without_switching_away(self):
        for path in sorted(inputs.SCRIPTS.glob("*/*.json")):
            if path.name.endswith(".kept.json"):
                continue
            script = json.loads(path.read_text(encoding="utf-8"))
            switched_away = False
            for step in script.get("steps", []):
                if isinstance(step, list) and len(step) >= 4 and step[:3] == ["app", "settings", "--set"]:
                    if step[3] == "appearance.theme=battleplan":
                        self.assertTrue(switched_away, f"{path}: sets appearance.theme=battleplan without first activating another theme")
                        switched_away = False
                    elif step[3].startswith("appearance.theme="):
                        switched_away = True
                elif isinstance(step, list) and len(step) >= 3 and step[:2] == ["app", "click"] and step[2].startswith("Theme: ") and step[2] != "Theme: BattlePlan":
                    switched_away = True

    def test_drills_script_targets_named_nodes_for_flow_and_bars(self):
        path = inputs.SCRIPTS / "widgets-menus" / "drills.json"
        script = json.loads(path.read_text(encoding="utf-8"))
        steps = script.get("steps", [])
        for keep_name, widget_title in (("trade-flows-flow-drilled", "Trade Flows"), ("fuel-branches-bars-drilled", "Fuel By Branch")):
            idx = next(i for i, s in enumerate(steps) if isinstance(s, dict) and s.get("keep") == keep_name)
            prev = steps[idx - 1]
            self.assertIsInstance(prev, dict, f"{path}: step before {keep_name} should be a named click dict, not blind coordinates {prev!r}")
            self.assertEqual(prev.get("in"), widget_title, f"{path}: step before {keep_name} must target {widget_title!r}")
            self.assertIsInstance(prev.get("click"), str, f"{path}: step before {keep_name} must name a clickable node")

    def test_add_widgets_search_uses_find_a_widget(self):
        path = inputs.SCRIPTS / "pages" / "add-widgets.json"
        script = json.loads(path.read_text(encoding="utf-8"))
        steps = script.get("steps", [])
        self.assertNotIn(["app", "click", "Search"], steps, f"{path}: Add Widgets search box is named 'Find A Widget', not 'Search'")
        self.assertIn(["app", "click", "Find A Widget"], steps, f"{path}: Add Widgets search step must click 'Find A Widget'")


if __name__ == "__main__":
    unittest.main()
