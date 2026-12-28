"""What a step between two builds is to touched.py (python tools/blood/touched_test.py)."""
from collections import defaultdict
import struct
import unittest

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

    def test_another_length_is_a_change(self):
        self.assertEqual(step(Made(f=(64, b"\x90" * 8)), Made(f=(64, b"\x90" * 9))), "code")

    def test_a_symbol_is_the_name_in_the_source(self):
        self.assertEqual(touched.plain("blood$app_app.turn.App.hover_now$87e80222bc0ce6b177316ddc"), "app.turn.App.hover_now")
        self.assertEqual(touched.plain("blood$map_map.view.View.fit_0cefa407b6ab99a97f7d316b239bfb0d81b3cbc776$4a9acf32"), "map.view.View.fit")


if __name__ == "__main__":
    unittest.main()
