"""What a step between two builds is to touched.py (python tools/blood/touched_test.py)."""
from collections import defaultdict
from pathlib import Path
import struct
import tempfile
import unittest
from unittest import mock

import touched


class Made(touched.Image):
    """A program of a few functions and texts, each at a place of its own."""

    def __init__(self, **parts):
        self.sections, self.data, self.ends = [], b"", {}
        self.names, self.functions = defaultdict(set), {}
        for name, (place, body) in parts.items():
            if len(self.data) < place + len(body):
                self.data = self.data.ljust(place + len(body), b"\xcc")
            self.data = self.data[:place] + body + self.data[place + len(body):]
            if not name.startswith("nameless"):
                self.names[place].add(name)
            if name.startswith("f"):
                self.functions[name], self.ends[place] = place, place + len(body)
        self.sections = [(b".text", len(self.data), 0, len(self.data), 0)]
        self.places = sorted(self.names)


def call(at, place, to, before=b"\x90" * 8):
    return before + b"\xe8" + struct.pack("<i", to - (at + len(before) + 5)) + b"\xc3"


def step(old, new):
    return touched.difference(old, old.functions["f"], new, new.functions["f"])


class Touched(unittest.TestCase):
    def test_the_names_beside_a_program_are_read_by_place(self):
        program = Path(self.enterContext(tempfile.TemporaryDirectory())) / "battleplan.exe"
        beside = Path(f"{program}.names")
        beside.write_text("8192 blood$two of them\n4096 main\n", encoding="utf-8")
        self.assertEqual(touched.symbols(program), [(4096, "main"), (8192, "blood$two of them")])
        beside.write_text("4096 main\n", encoding="utf-8")
        with self.assertRaises(OSError):
            touched.symbols(program)

    def test_a_call_of_the_same_function_at_another_place_is_no_change(self):
        old, new = (Made(f=(64, call(64, 0, to)), g=(to, b"\xc3" * 40), h=(to + 40, b"\xc3" * 40)) for to in (512, 900))
        self.assertIsNone(step(old, new))

    def test_a_call_of_another_function_is_one(self):
        old = Made(f=(64, call(64, 0, 512)), g=(512, b"\x01" * 40), h=(552, b"\x02" * 40))
        new = Made(f=(64, call(64, 0, 552)), g=(512, b"\x01" * 40), h=(552, b"\x02" * 40))
        self.assertEqual(step(old, new), "code")

    def test_a_nameless_text_counts_by_what_it_says(self):
        def made(text, at):
            return Made(f=(64, call(64, 0, at)), k=(400, b"k" * 8), nameless=(at, text.ljust(32, b".")))

        self.assertIsNone(step(made(b"Light Guns", 512), made(b"Light Guns", 700)))
        self.assertEqual(step(made(b"Light Guns", 512), made(b"damage_dealt_light", 700)), "code")

    def test_another_field_is_a_layout_until_its_source_changed(self):
        old, new = (Made(f=(64, b"\x90" * 8 + b"\x48\x8d\x8f" + struct.pack("<i", field) + b"\xc3")) for field in (0x12C80, 0x12C70))
        self.assertEqual(step(old, new), "layout")

    def test_a_part_is_reached_by_what_it_ran_by_another_script_and_by_another_program_beside(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for build in ("old", "new"):
            (folder / build).mkdir()
            for name in ("battleplan-cli.exe", "battleplan-recorder.exe", "collector.dll", "SDL3.dll"):
                (folder / build / name).write_bytes(b"same")
        ran = {"one": ({"a", "shared"}, "s"), "two": ({"b", "shared"}, "s"), "three": ({"b"}, "s"), "cli": ({"b"}, "s"), "edited": ({"b"}, "older")}
        known = {title: {"functions": functions, "programs": ["battleplan.exe", *(["battleplan-cli.exe"] if title == "cli" else [])], "asked": asked} for title, (functions, asked) in ran.items()}
        plan = dict.fromkeys([*ran, "never"], "s")

        def why(changed):
            with mock.patch.object(touched, "changed", lambda *_: dict.fromkeys(changed, "code")), mock.patch.object(touched, "noted", lambda _: known):
                return {title: reason.split(":")[0].split(",")[0] for title, reason in touched.reached(folder / "old/battleplan.exe", folder / "new/battleplan.exe", folder, plan)[0].items()}

        always = {"never": "never watched", "edited": "its script or its inputs are others"}
        self.assertEqual(why([]), always)
        self.assertEqual(why(["a"]), {**always, "one": "own"})
        self.assertEqual(why(["b"]), {**always, "two": "shared", "three": "shared", "cli": "shared"})
        (folder / "new/battleplan-cli.exe").write_bytes(b"other")
        self.assertEqual(why([]), {**always, "cli": "it starts battleplan-cli.exe"})
        (folder / "new/SDL3.dll").write_bytes(b"other")
        self.assertEqual(set(why([])), set(plan))

    def test_a_surface_that_only_shared_functions_reach_sends_one_part(self):
        why = {"map/a": "own: 1", "map/b": "shared: 2", "pages/a": "shared: 2", "pages/b": "shared: 2", "shell/a": "never watched"}
        chosen, others = touched.choose(why)
        self.assertEqual((sorted(chosen), sorted(others)), (["map/a", "pages/b", "shell/a"], ["map/b", "pages/a"]))

    def test_another_length_is_a_change(self):
        self.assertEqual(step(Made(f=(64, b"\x90" * 8)), Made(f=(64, b"\x90" * 9))), "code")

    def test_a_symbol_is_the_name_in_the_source(self):
        self.assertEqual(touched.plain("blood$app_app.turn.App.hover_now$87e80222bc0ce6b177316ddc"), "app.turn.App.hover_now")
        self.assertEqual(touched.plain("blood$map_map.view.View.fit_0cefa407b6ab99a97f7d316b239bfb0d81b3cbc776$4a9acf32"), "map.view.View.fit")


if __name__ == "__main__":
    unittest.main()
