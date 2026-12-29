"""What tools/blood/journey.py reckons from what was seen: each case fails when the rule that it is about is left out."""
import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import types
import unittest
from unittest import mock

import numpy

sys.path[:0] = [str(Path(__file__).resolve().parent)]

import journey


class Marks(unittest.TestCase):
    TEXT = "\n".join((
        "battleplan: something else", "mark 1000000000 1004000000 12000000 7 turn drew 100 100 -", "mark 1010000000 1012000000 6000000 7 turn drew 101 100 layers",
        "mark 1020000000 1023000000 9000000 7 turn drew 102 101 -", "mark 1025000000 1026000000 100 7 turn rests 102 101 -", "mark 900000000 1500000000 30000000 9 make a sweep of 5 hours", "mark 1 2 3"))

    def test_cycles_become_milliseconds_of_the_thread(self):
        marks = journey.marks_of(self.TEXT)
        self.assertEqual(len(marks), 5)
        self.assertAlmostEqual(marks[0][2], 4.0, places=3)
        self.assertAlmostEqual(marks[4][2], 10.0, places=3)

    def test_only_pictures_count_and_only_in_their_time(self):
        marks = journey.marks_of(self.TEXT)
        self.assertEqual([turn[2:] for turn in journey.turns_of(marks, 1.0, 1.03)], [(100, 100, ""), (101, 100, "layers"), (102, 101, "")])
        self.assertEqual(len(journey.turns_of(marks, 1.005, 1.03)), 2)

    def test_pictures_behind_the_asked_hour(self):
        self.assertEqual(journey.behind([(0, 0, 100, 100, ""), (0, 0, 101, 100, ""), (0, 0, 102, 100, ""), (0, 0, 103, 103, "")]), [0, 1, 2, 0])
        # Playing skips hours: the map's hour lies between two that were asked for.
        self.assertEqual(journey.behind([(0, 0, 100, 100, ""), (0, 0, 124, 124, ""), (0, 0, 148, 130, ""), (0, 0, 172, 130, "")]), [0, 0, 1, 2])
        self.assertEqual(journey.behind([(0, 0, 100, 100, ""), (0, 0, 124, 50, "")]), [0, 2])

    def test_a_picture_that_lacks_something_is_counted(self):
        told = journey.pictures_told(journey.turns_of(journey.marks_of(self.TEXT), 1.0, 1.03))
        self.assertEqual((told["count"], told["missing"], told["behind"][2]), (3, 1, 1))
        self.assertAlmostEqual(told["own"][2], 4.0, places=3)

    @staticmethod
    def picture(at, lacks="-", why="content", place=None, visit=0, by="click", number=0, heard=0.0, took=.001):
        """A turn that made a picture at so many ms behind 1 s, and what it says of its page."""
        begin, end = 1_000_000_000 + round(at * 1e6), 1_000_000_000 + round((at + took * 1000) * 1e6)
        own = [f"mark {begin} {end} 9 7 turn drew 100 0 {lacks} {why}"]
        return own + ([f"mark {begin} {end + 900} 0 7 shows visit {visit} by {by} {number} heard {1_000_000_000 + round(heard * 1e6)} {place}"] if place else [])

    def answer(self, *pictures, page="Economy", by="click", until=1.5):
        return journey.answer_of(journey.marks_of("\n".join(line for one in pictures for line in one)), 1.0, until, page, by)

    def test_an_outstanding_picture_of_the_page_before_is_not_the_answer(self):
        left = [self.picture(at, place="page Country", visit=4, number=8, heard=-900) for at in (1, 4)]
        told = self.answer(*left, self.picture(15, place="page Economy", visit=5, number=10, heard=12), self.picture(19, place="page Economy", visit=5, number=10, heard=12))
        self.assertAlmostEqual(told["whole"], .016, places=6)
        self.assertAlmostEqual(told["content"], .020, places=6)
        self.assertEqual(told["rule"], "named")
        for pictures in (left, [], [self.picture(15, place="map", visit=5, number=10, heard=12)], [self.picture(15, place="page Army", visit=5, number=10, heard=12)]):
            told = self.answer(*(pictures or [self.picture(-300, place="page Country", visit=4)]))
            self.assertIn("no", told)
            self.assertNotIn("whole", told)

    def test_a_page_that_lacks_something_is_whole_with_the_first_picture_behind_the_last_that_does(self):
        own = {"place": "page Economy", "visit": 5, "number": 10, "heard": 2}
        told = self.answer(self.picture(3, **own), self.picture(10, "widget2,art", **own), self.picture(20, "widget2", "motion:menus", **own), self.picture(35, **own), self.picture(60, why="motion:bars.plate", **own))
        self.assertAlmostEqual(told["whole"], .036, places=6)
        self.assertAlmostEqual(told["first"], .004, places=6)
        stood = [self.picture(3, "widget2", **own), self.picture(10, **own)]
        for again, whole in ((("same", "same"), .011), (("motion:bars.plate", "same"), .011), (("same", "content"), .031), (("content", "same"), .031)):
            told = self.answer(*stood, self.picture(20, "widget5", again[0], **own), self.picture(30, "-", again[1], **own))
            self.assertAlmostEqual(told["whole"], whole, places=6)
        for first, then in (("same", "same"), ("same", "motion:widgets"), ("motion:menus", "same"), ("content", "same"), ("same", "content")):
            self.assertAlmostEqual(self.answer(self.picture(3, "widget2", first, **own), self.picture(350, "-", then, **own))["whole"], .351, places=6)
        self.assertIn("lacked widget5", self.answer(*stood, self.picture(20, "widget5", "same", **own))["no"])
        told = self.answer(self.picture(3, **own), self.picture(10, "widget2", **own))
        self.assertIsNone(told["whole"])
        self.assertIn("lacked widget2", told["no"])

    def test_a_second_quick_click_has_no_answer_in_the_picture_of_the_first(self):
        first, second = {"place": "page Economy", "visit": 5, "number": 10, "heard": -30}, {"place": "page Economy", "visit": 7, "number": 14, "heard": 8}
        army = {"place": "page Army", "visit": 6, "number": 12, "heard": -10}
        told = self.answer(self.picture(1, **first), self.picture(5, **army), self.picture(9, "widget1", **second), self.picture(30, **second))
        self.assertAlmostEqual(told["whole"], .031, places=6)
        self.assertIn("no", self.answer(self.picture(1, **first), self.picture(5, **army)))
        self.assertIn("2 visits", self.answer(self.picture(1, **{**first, "heard": .5}), self.picture(30, **second))["no"])
        self.assertIn("no", self.answer(self.picture(30, **second), until=1.005))

    def test_a_refused_switch_and_one_that_somebody_else_made_are_no_measurement(self):
        self.assertIn("no visit", self.answer(self.picture(4, place="page Economy", visit=4, number=8, heard=-900))["no"])
        own = {"place": "page Economy", "visit": 5, "number": 9, "heard": 2}
        self.assertIn("by command 9", self.answer(self.picture(4, by="command", **own))["no"])
        self.assertAlmostEqual(self.answer(self.picture(4, by="command", **own), by="command")["whole"], .005, places=6)
        self.assertIn("no", self.answer(self.picture(4, by="itself", **{**own, "number": 0, "heard": -1000})))

    def test_the_map_and_back_is_another_visit_of_the_same_page(self):
        before, back = {"place": "page Economy", "visit": 5, "number": 9, "heard": -800}, {"place": "page Economy", "visit": 7, "number": 13, "heard": 3}
        told = self.answer(self.picture(1, place="map", visit=6, number=11, heard=-400), self.picture(6, **back))
        self.assertAlmostEqual(told["whole"], .007, places=6)
        self.assertIn("no", self.answer(self.picture(1, **before)))

    def test_a_program_without_names_is_told_by_its_command_or_at_the_earliest(self):
        loop = lambda at: [f"mark {1_000_000_000 + round(at * 1e6)} {1_000_000_001 + round(at * 1e6)} 0 7 {name}" for name in ("room", "take")]
        course = [loop(-50), self.picture(-49.9), loop(.9), self.picture(1, took=.0005), self.picture(4, "widget1"), loop(9), self.picture(9.1)]
        told = self.answer(*course, by="command")
        self.assertEqual(told["rule"], "command")
        self.assertAlmostEqual(told["first"], .005, places=6)
        self.assertAlmostEqual(told["whole"], .0101, places=6)
        self.assertIn("no", self.answer(*course[:4], by="command"))
        told = self.answer(*course)
        self.assertEqual(told["rule"], "earliest")
        self.assertAlmostEqual(told["whole"], .0015, places=6)
        self.assertIn("no", self.answer(loop(1), self.picture(2, why="same"), loop(3), self.picture(4, why="motion:menus")))

    def test_a_row_that_asks_for_a_page_has_the_time_of_that_page_or_none(self):
        rows = [{"step": f"first look: {page}", "of": "first look", "do": "pages", "since": since, "word": .4, "picture": .2, "first": .1, "asked": {"page": page, "by": "click"}} for page, since in (("Economy", 1.0), ("Army", 2.0))]
        text = "\n".join(self.picture(4, place="page Economy", visit=5, number=9, heard=2) + self.picture(1002, place="page Economy", visit=5, number=9, heard=2))
        first, second = journey.with_marks(rows, journey.marks_of(text))
        self.assertAlmostEqual(journey.whole(first), .005, places=6)
        self.assertIsNone(journey.whole(second))
        self.assertIn("no measurement", journey.cell(second))
        self.assertTrue(any("no measurement" in line for line in journey.misses({"steps": [{"name": "first look", "goal": .1}], "moves": {}}, [first, second])))
        self.assertIsNone(journey.whole(journey.with_marks([{**rows[0]}], [])[0]))

    def test_a_plate_that_glides_behind_the_page_is_told_apart_from_it(self):
        text = "\n".join((
            "mark 1001000000 1009000000 9 7 turn drew 100 0 widget4 content", "mark 1010000000 1012000000 9 7 turn drew 100 0 - content", "mark 1020000000 1021000000 9 7 turn drew 100 0 - motion:bars.plate,menus",
            "mark 1160000000 1161000000 9 7 turn drew 100 0 - motion:bars.plate", "mark 1165000000 1166000000 9 7 turn drew 100 0 - same", "mark 1170000000 1170000100 9 7 turn rests 100 0 - -"))
        content, motion, names = journey.ends_of(journey.marks_of(text), 1.0, 1.2)
        self.assertAlmostEqual(content, 0.012, places=6)
        self.assertAlmostEqual(motion, 0.161, places=6)
        self.assertEqual(names, ["bars.plate", "menus"])
        self.assertEqual([turn[4] for turn in journey.turns_of(journey.marks_of(text), 1.0, 1.2)], ["widget4", "", "", "", ""])
        self.assertEqual(journey.whole({"word": 0.03, "picture": 0.2, "first": 0.014, "content": content}), 0.014)
        self.assertEqual(journey.whole({"word": 0.03, "picture": 0.2, "content": content, "moves": True}), 0.2)
        # A program that doesn't say it is measured as before.
        self.assertEqual(journey.ends_of(journey.marks_of(self.TEXT), 1.0, 1.03)[0], None)

    def test_a_page_that_fills_up_is_told_from_one_that_is_there(self):
        seen = lambda *all_: [types.SimpleNamespace(at=at, changed=changed, aside=aside) for at, changed, aside in all_]
        there = journey.behind_click(seen((0.99, 500, 0), (1.01, 40, 40), (1.02, 9000, 60), (1.03, 50, 50), (1.2, 30, 30)), 1.0)
        self.assertEqual({key: round(value, 6) for key, value in there.items()}, {"page": 0.02, "stood": 0.02, "patched": 0})
        late = journey.behind_click(seen((1.02, 9000, 60), (1.05, 700, 0), (1.21, 5, 2)), 1.0)
        self.assertEqual({key: round(value, 6) for key, value in late.items()}, {"page": 0.02, "stood": 0.21, "patched": 703})
        self.assertEqual(journey.behind_click(seen((1.01, 40, 40)), 1.0), {})

    def test_a_page_that_is_clicked_while_time_plays_is_whole_with_the_first_picture_that_lacks_no_widget(self):
        turn = "mark {0} {1} 9 7 turn drew {2} {2} {3} clock"
        lines = [turn.format(int(at * 1e9), int(at * 1e9) + 4_000_000, 100 + n, lacks) for n, (at, lacks) in enumerate(((0.99, "-"), (1.002, "-"), (1.01, "widget4,widget9"), (1.02, "layers,widget9"), (1.03, "layers"), (1.04, "widget4")))]
        self.assertEqual(journey.whole_in_play(journey.marks_of("\n".join(lines)), 1.0, 2.0), (None, None))
        marks = journey.marks_of("\n".join([*lines[:3], "mark 1014000100 1014000200 9 7 shows navy visit 4", *lines[3:]]))
        seconds, lacking = journey.whole_in_play(marks, 1.0, 2.0)
        self.assertEqual((round(seconds, 6), lacking), (0.034, 2))
        self.assertEqual(journey.whole_in_play(marks, 1.0, 1.025), (None, 2))
        rows = journey.with_marks([{"step": "tabs: Navy", "of": "tabs", "do": "pages", "plays": True, "since": 1.0, "until": 2.0, "word": None, "picture": None}], marks)
        self.assertIn("34 ms; 2 pictures behind the click lacked a widget", journey.cell(rows[0]))
        script = {"moves": {"filled": 0.95}, "steps": [{"name": "tabs", "do": "pages", "goal": 0.05}]}
        self.assertIn("2 pictures behind the click lacked a widget", " ".join(journey.misses(script, rows)))

    def test_the_waterfall_adds_up_what_lies_in_the_time(self):
        falls = journey.waterfall(journey.marks_of(self.TEXT), 1.0, 1.1)
        self.assertEqual(falls[0][4], "make a sweep of 5 hours")
        self.assertAlmostEqual(falls[0][0], 0.1, places=6)
        self.assertEqual((falls[1][4], falls[1][3]), ("turn", 4))


class Whole(unittest.TestCase):
    def test_a_layer_that_fades_in_after_the_map_is_ready_counts_until_it_stands(self):
        for start in (0.6, 1.0, 1.5):
            seen = film(3, 0.2)
            for at, blocks in seen:
                fraction = min(1, max(0, (at - start) / 0.3))
                # The previous layer finishes first, in these same blocks.
                blocks[18:24, 32:42] = 20 if at < 0.2 else 90 + round(40 * fraction)
            when, came = journey.settled(seen, 0, 3)
            self.assertAlmostEqual(when, start + 0.3, delta=0.02, msg=start)
            self.assertEqual(came["blocks"], 60)

    def test_the_last_part_of_a_fade_can_fall_in_a_gap_between_pictures(self):
        seen = []
        for at, colour in [(0, 90), (0.5, 90), (0.7, 103), (0.8, 117), (1.4, 130)]:
            blocks = numpy.full((36, 64, 3), 90, dtype=numpy.uint8)
            blocks[18:24, 32:42] = colour
            seen.append((at, blocks))
        when, came = journey.settled(seen, 0, 3)
        self.assertEqual(when, 1.4)
        self.assertEqual(came["blocks"], 60)

    def test_the_later_of_both_ends_counts(self):
        self.assertEqual(journey.whole({"word": 0.2, "picture": 0.5}), 0.5)
        self.assertEqual(journey.whole({"word": 0.7, "picture": 0.5}), 0.7)
        self.assertIsNone(journey.whole({"word": None, "picture": 0.5}))

    def test_the_end_of_a_moving_map_does_not_grow_with_the_film(self):
        for come in (0.0, 0.03, 1.2, 2.9):
            whole = [journey.settled(film(seconds, come), 0.0, seconds)[0] for seconds in (come + 2, come + 3, come + 4, come + 8)]
            for one in whole:
                self.assertAlmostEqual(one, come, delta=0.02, msg=f"{come}: {whole}")

    def test_a_cloud_that_goes_on_after_a_hitch_has_not_come(self):
        clouds = [one for one in film(6, 0.5, speed=3) if not 3.0 < one[0] < 3.25]
        self.assertAlmostEqual(journey.settled(clouds, 0.0, 6)[0], 0.5, delta=0.02)

    def test_a_cloud_that_jumps_because_the_program_stood_still_has_not_come(self):
        for speed in (0.3, 0.6, 1.5):
            clouds = [one for one in film(8, 0.5, speed=speed) if not any(gone < one[0] < gone + 0.5 for gone in (3.0, 5.0))]   # pictures without a change aren't in a film
            self.assertAlmostEqual(journey.settled(clouds, 0.0, 8)[0], 0.5, delta=0.02, msg=speed)

    def test_figures_that_walk_until_the_end_do_not_decide(self):
        """Each goes a square farther each half of a second: of six four at the same time, two at times of their own."""
        def walked(figures, icon=99, layer=99):
            seen = []
            for at in range(6 * 95):
                now, blocks = at / 95, numpy.full((36, 64, 3), 90, dtype=numpy.uint8)
                if now >= 1.5:
                    blocks[10:13, 20:24] = 200
                if now >= icon:
                    blocks[5, 60] = 230
                if now >= layer:
                    blocks[0:3, 40:44] = 220
                for one, later in enumerate(figures):
                    blocks[18 + 3 * one, 2 + int(now * 2 + later)] = 160
                seen.append((now, blocks))
            return journey.settled(seen, 1.0, 6)[0]
        for figures in ((0,), (0, 0, 0, 0, 0.4, 0.8)):
            self.assertAlmostEqual(walked(figures), 0.5, delta=0.02, msg=figures)
            self.assertAlmostEqual(walked(figures, icon=3.2), 2.2, delta=0.02, msg=figures)
            self.assertAlmostEqual(walked(figures, layer=5.4), 4.4, delta=0.02, msg=figures)

    def test_what_comes_last_stands_there_without_another_picture(self):
        still = numpy.full((36, 64, 3), 90, dtype=numpy.uint8)
        flag = still.copy()
        flag[5:7, 5:7] = 200
        self.assertAlmostEqual(journey.settled([(0.0, still), (0.01, still), (1.4, flag)], 0.0, 4)[0], 1.4, places=6)

    def test_what_comes_last_is_told_with_its_place(self):
        _, came = journey.settled(film(4, 1.2), 0.0, 4)
        self.assertEqual(came["blocks"], 12)
        self.assertEqual(came["box"], [0.312, 0.278, 0.375, 0.361])

    def test_one_flag_is_seen_where_the_water_moves(self):
        self.assertAlmostEqual(journey.settled(film(5, 1.5, flag=(slice(20, 22), slice(40, 41))), 0.0, 5)[0], 1.5, delta=0.02)

    def test_a_single_icon_and_some_that_come_one_by_one_are_seen(self):
        for many in (1, 6):
            seen = film(5, 0.5, speed=0.5)
            for at, blocks in seen:
                for one in range(many):
                    if at >= 2 + 0.12 * one:
                        blocks[4 + 5 * one, 50] = 230
            self.assertAlmostEqual(journey.settled(seen, 0.0, 5)[0], 2 + 0.12 * (many - 1), delta=0.02, msg=many)

    def clicked(self, *things, seconds=5, about=None):
        """A window that a click at 0 opens, and what comes besides: (when, where)."""
        seen = film(seconds, 99, speed=0.5)
        for at, blocks in seen:
            for one, (come, place) in enumerate(things):
                if at >= come:
                    blocks[place] = 230 - 60 * (one % 2)
        return journey.opened(seen, 0.0, seconds, about)

    def test_what_the_map_does_by_itself_is_no_part_of_a_click(self):
        window, counter = (0.3, (slice(8, 20), slice(5, 20))), (2.5, (slice(25, 27), slice(40, 42)))
        self.assertAlmostEqual(self.clicked(window, counter)[0], 0.3, delta=0.02)

    def test_a_window_that_comes_late_is_seen(self):
        window, other = (slice(8, 20), slice(5, 20)), (slice(8, 14), slice(30, 40))
        self.assertAlmostEqual(self.clicked((2.0, window))[0], 2.0, delta=0.02)
        self.assertAlmostEqual(self.clicked((0.1, window), (2.0, other))[0], 2.0, delta=0.02)
        self.assertAlmostEqual(self.clicked((0.1, window), (2.0, (slice(10, 11), slice(12, 13))))[0], 2.0, delta=0.02, msg="a flag in it")
        self.assertIsNone(self.clicked((2.5, (slice(25, 27), slice(40, 42)))))

    def test_what_comes_late_at_the_clicked_unit_counts_however_small(self):
        paled, way = (0.1, (slice(2, 34), slice(20, 60))), (2.0, (slice(23, 24), slice(8, 9)))
        self.assertAlmostEqual(self.clicked(paled, way)[0], 0.1, delta=0.02)
        self.assertAlmostEqual(self.clicked(paled, way, about=[0.1, 0.6, 0.16, 0.7])[0], 2.0, delta=0.02)

    def test_a_window_that_glides_is_there_from_its_first_picture_on(self):
        steps = [(0.2 + one / 95, (slice(8, 20), slice(5, 9 + 2 * one))) for one in range(20)]
        begins, _, glides = self.clicked(*steps)
        self.assertAlmostEqual(begins, 0.2, delta=0.03)
        self.assertAlmostEqual(glides, 0.4, delta=0.03)

    def test_a_sign_that_turns_for_ever_is_not_the_end_of_a_window(self):
        def picture(at):
            blocks = numpy.full((36, 64, 3), 20, dtype=numpy.uint8)
            if at >= 5:
                blocks[10:25, 10:40] = 200
            blocks[30, 20 + at % 4] = 255
            return blocks

        seen = [(at / 10, 50, picture(at)) for at in range(65)]
        self.assertAlmostEqual(journey.last_change(seen, 0.0, False)[0], 6.4, places=6)
        self.assertAlmostEqual(journey.last_change(seen, 0.0, True)[0], 0.5, places=6)


def film(seconds, come, flag=(slice(10, 13), slice(20, 24)), speed=1.5):
    """A map with clouds that drift and water that glitters, and one thing that comes: a picture each turn of a screen with 95 Hz."""
    down, right = numpy.mgrid[0:36, 0:64]
    chance, out = numpy.random.default_rng(1), []
    for at in range(int(seconds * 95)):
        now = at / 95
        clouds = 90 + 45 * numpy.sin((right + now * speed) / 3) * numpy.cos((down - now) / 4)
        blocks = numpy.repeat((clouds + chance.integers(-2, 3, clouds.shape))[:, :, None], 3, axis=2).astype(numpy.uint8)
        if now >= come:
            blocks[flag] = 230
        out.append((now, blocks))
    return out


class Dropped(unittest.TestCase):
    def test_a_turn_is_the_screens_own(self):
        times = [0.0]
        for at in range(190):
            times.append(times[-1] + (0.0211 if at % 19 == 7 else 0.01053))
        self.assertEqual(journey.dropped(times, 1 / 95), 10)
        self.assertEqual(journey.dropped([at / 95 for at in range(50)], 1 / 95), 0)
        self.assertEqual(journey.dropped([0, 0.1], 0.01), 9)

    def test_a_picture_that_this_tool_took_too_late_was_shown(self):
        self.assertEqual(journey.dropped([0, 0.01, 0.05], 0.01, [1, 1, 4]), 0)
        self.assertEqual(journey.dropped([0, 0.01, 0.05], 0.01, [1, 1, 3]), 1)
        # What was laid together before the first picture belongs to no gap.
        self.assertEqual(journey.dropped([0, 0.02], 0.01, [9, 1]), 1)

    def test_several_pictures_in_one_beat_cannot_fill_the_pause_beside_it(self):
        # Ends of twelve consecutive 'turn drew' marks in microseconds around the longest pause in each play.
        # The first two ran in front. In the third, the driver held the program to the screen's beat.
        front29 = [0, 7496.8, 10847.4, 12795.7, 15030.3, 17286, 46172.9, 51196.7, 55165.6, 57952.3, 62145.3, 66303.8]
        front30 = [0, 3126.8, 6687.7, 8936, 12143, 15319.8, 44313.5, 50444.2, 54083.5, 56469, 60191.9, 62670.3]
        held31 = [0, 10517.1, 21011.2, 31638.3, 42077.7, 52721.7, 89833, 103366, 108427, 112023, 115993, 126333.3]
        for ends, expected in ((front29, 2), (front30, 2), (held31, 0)):
            with self.subTest(ends=ends):
                beat = 0.010527423939362039
                marks = [(at / 1e6, at / 1e6, 0, 7, "turn drew 1 1 -") for at in ends]
                # Model a capture so late that the desktop count alone would cover the pause.
                lost = journey.dropped([0, 3 * beat], beat, [1, 3])
                row = dict(do="play", since=1, began=0, ended=marks[-1][1], turn=beat * 1000, dropped=lost, together=2)
                self.assertEqual(journey.with_marks([row], marks)[0]["dropped"], expected)

    def test_kept_fast_play_counts_whole_beats_after_adding_the_parts(self):
        # Two gaps of 1.4 beats each. Each alone rounds down. The desktop has laid pictures together.
        row = dict(step="play", do="play", began=0, ended=0.04, since=0.04, turn=10, dropped=0, together=7, of_turns=4, a_second=150, gap=14)
        lines = [f"mark {ms * 1000000} {ms * 1000000} 0 7 turn drew 1 1 -" for ms in (0, 2, 16, 18, 32, 34, 36, 38)]
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder)
            (path / "program.log").write_text("\n".join(lines))
            (path / "rows.json").write_text(json.dumps([row]))
            [again] = journey.again(path)
            self.assertEqual(again["dropped"], 1)
            self.assertIn("dropped about 1 of 4", journey.cell(again))
            (path / "rows.json").write_text(json.dumps([again]))
            self.assertEqual(journey.again(path), [again])
            # Whatever the program made, the screen can show less.
            (path / "rows.json").write_text(json.dumps([{**row, "dropped": 2}]))
            self.assertEqual(journey.again(path)[0]["dropped"], 2)


class Clicked(unittest.TestCase):
    WINDOW, MARK = {"window": [0.17, 0.25, 0.47, 1.0]}, {"mark": [-0.03, -0.04, 0.03, 0.04]}

    @staticmethod
    def after(*changed):
        """The film of three seconds behind a click that has changed these blocks."""
        out = [(at, blocks.copy()) for at, blocks in film(3, 9)]
        for at, blocks in out[60:]:
            for part in changed:
                blocks[part] = 220
        return out

    def test_moving_water_opens_nothing(self):
        for expects in (self.WINDOW, self.MARK):
            self.assertIsNotNone(journey.unanswered(expects, set(), self.after(), (0.6, 0.6)))

    def test_only_what_is_meant_counts(self):
        state, marked = (slice(9, 36), slice(11, 30)), (slice(20, 23), slice(37, 40))
        self.assertIsNone(journey.unanswered(self.WINDOW, set(), self.after(state), (0.6, 0.6)))
        self.assertIsNone(journey.unanswered(self.MARK, set(), self.after(marked), (0.6, 0.6)))
        # Rust's click on a division opened the window of the state that it stood in.
        self.assertIsNotNone(journey.unanswered(self.MARK, set(), self.after(state), (0.6, 0.6)))
        self.assertIsNotNone(journey.unanswered(self.WINDOW, set(), self.after(marked), (0.6, 0.6)))

    def test_the_quickest_answer_counts_too(self):
        marked = (slice(20, 23), slice(37, 40))
        for come in (0.02, 0.05, 0.1, 0.3):
            seen, before = film(3, 9), film(1, 9)[0][1]
            for at, blocks in seen:
                if at >= come:
                    blocks[marked] = before[marked] + 45   # a pale frame, no more than that
            self.assertIsNone(journey.unanswered(self.MARK, set(), journey.with_before(before, seen, 0.0), (0.6, 0.6)), come)
        self.assertIsNotNone(journey.unanswered(self.MARK, set(), journey.with_before(film(1, 9)[0][1], film(3, 9), 0.0), (0.6, 0.6)))

    def test_a_pale_mark_counts_when_the_pictures_come_slowly(self):
        marked = (slice(20, 23), slice(37, 40))
        slow = [one for at, one in enumerate(film(3, 9)) if at % 12 == 1]   # some eight pictures a second, as beside a game
        before = film(1, 9)[0][1]
        self.assertIsNotNone(journey.unanswered(self.MARK, set(), journey.with_before(before, slow, 0.0), (0.6, 0.6)))
        for at, blocks in slow:
            if at >= 0.1:
                blocks[marked] = before[marked] + 16
        self.assertIsNone(journey.unanswered(self.MARK, set(), journey.with_before(before, slow, 0.0), (0.6, 0.6)))

    def test_a_cloud_does_not_stay(self):
        for speed in (0.5, 1, 1.5):   # blocks a second; much faster ones can pass for it, but none of the kept films has such
            clouds = [one for one in film(5, 9, speed=speed) if not 2.0 < one[0] < 2.3]   # it jumps behind a hitch, and goes on
            self.assertEqual(int(journey.stayed(clouds).sum()), 0, speed)

    def test_a_window_of_the_page_has_a_name(self):
        self.assertIsNone(journey.unanswered({"names": "dialog Land Battle"}, {"dialog Land Battle", "row x"}, None, (0, 0)))
        self.assertIsNotNone(journey.unanswered({"names": "dialog Land Battle"}, {"row x"}, None, (0, 0)))


class LetGo(unittest.TestCase):
    def test_what_stays_open_is_seen(self):
        before = numpy.full((36, 64, 3), 90, dtype=numpy.uint8)
        window = before.copy()
        window[9:36, 11:30] = 20
        self.assertTrue(journey.still_open(Clicked.WINDOW, set(), before, window, (0.6, 0.6)))
        self.assertFalse(journey.still_open(Clicked.WINDOW, set(), before, before + 5, (0.6, 0.6)))
        self.assertTrue(journey.still_open({"names": "dialog Land"}, {"dialog Land Battle"}, before, before, (0, 0)))
        self.assertFalse(journey.still_open({"names": "dialog Land"}, {"row x"}, before, before, (0, 0)))


class Asked(unittest.TestCase):
    """`Flight.ready` with a program that is made up: it has something to do for `answers` questions."""

    @staticmethod
    def flight(answers, lacks=(None,), reports=(), bodies=(), pictures=()):
        asked, left, states, reports, bodies = [], list(answers), list(lacks), list(reports), list(bodies)

        class Agent:
            def send(self, name, **given):
                asked.append((name, given))

            def take(self, _, limit=200):
                said = left.pop(0) if left else None
                return time.perf_counter(), {"ok": True} if said is None else {"ok": False, "error": {"details": {"waiting": said if isinstance(said, list) else [{"title": "Map", "reason": said}]}}}

            def ask(self, name, **given):
                asked.append((name, given))
                return {"location": "map", "page": {"widgets": [{"body": bodies.pop(0) if bodies else "picture"}]}}

        one = object.__new__(journey.Flight)
        one.agent, one.patience, one.behind, one.began, one.named, one.is_behind, one.alone, one.works, one.at_once = Agent(), 5, 0, time.perf_counter(), None, False, None, False, False
        one.screen = types.SimpleNamespace(pictures=list(pictures), quiet=lambda *_: True)
        one.rows, one.begin, one.note = [], lambda **_: None, lambda step, **row: one.rows.append(row)
        one.map_lacks, one.opens = lambda: reports.pop(0) if reports else None, lambda: states.pop(0) if len(states) > 1 else states[0]
        return one, asked

    def test_no_question_stays_open(self):
        # A question that waits holds up the round of the map that it waits for.
        one, asked = self.flight(["flags"] * 5)
        self.assertLess(one.ready(time.perf_counter(), False, heard=False)["word"], 1)
        self.assertEqual({given["timeout"] for name, given in asked if name == "app_wait"}, {0})
        self.assertLess(journey.PAUSE, 0.05)

    def test_a_brief_start_cannot_prove_when_the_map_is_whole(self):
        one, _ = self.flight([])
        row = one.ready(time.perf_counter(), True, heard=False, behind=journey.BRIEF)
        self.assertIsNotNone(row["word"])
        self.assertIsNone(journey.whole(row))
        self.assertIn("incomplete", journey.doubt({**row, "lacks": "same"}))
        self.assertIn("incomplete", journey.cell({**row, "do": "start", "window": 0.1}))

    def test_more_is_asked_only_when_the_reason_is_new(self):
        one, asked = self.flight(["flags"] * 9 + ["layers"] * 9, reports=["loaded False"] * 2)
        waited = one.ready(time.perf_counter(), False, heard=False)["waited"]
        self.assertEqual([why for _, why in waited], ["Map: flags [loaded False]", "Map: layers [loaded False]"])
        self.assertLessEqual(sum(name == "app_state" for name, _ in asked), 4)

    def test_the_report_confirms_the_word_and_does_not_move_it(self):
        # In our app it is the question for the report that makes the layers late once more, behind the first yes.
        one, _ = self.flight(["flags"], reports=["loaded False"] + ["the layers are late"] * 20)
        row = one.ready(time.perf_counter(), False, heard=False)
        self.assertLess(row["word"], 0.2)
        self.assertGreater(row["sure"], row["word"] + journey.STEADY + 10 * journey.PAUSE)

    def test_a_yes_between_two_noes_is_none(self):
        one, _ = self.flight(["flags", None, None, "portraits"])
        row = one.ready(time.perf_counter(), False, heard=False)
        self.assertEqual(len(row["waited"]), 2)
        self.assertGreater(row["word"], row["waited"][1][0])

    def test_a_yes_of_an_empty_window_is_none(self):
        one, _ = self.flight([], ["no recording yet", "no recording yet", None])
        row = one.ready(time.perf_counter(), False, heard=False)
        self.assertEqual([why for _, why in row["waited"]], ["no recording yet"])
        self.assertGreater(row["word"], journey.PAUSE)


class Background(unittest.TestCase):
    """Rust's app says `the map` and `the analytics in the background` in one answer; ours says nothing of the latter."""
    WORKS = {"title": "Analytics", "reason": "BattlePlan is bringing this recording's analytics up to date in the background."}
    MAP = {"title": "Map", "reason": "the map is still loading"}

    def test_the_start_ends_when_the_map_stands(self):
        one, _ = Asked.flight([[self.MAP, self.WORKS]] * 3 + [[self.WORKS]] * 60)
        row = one.ready(time.perf_counter(), True, heard=False)
        self.assertEqual([why for _, why in row["waited"]], ["Map: the map is still loading [None]"])
        self.assertLess(row["word"] - row["waited"][0][0], 10 * journey.PAUSE)
        # The work goes on, and its own row says until when, from the start of the program on.
        one.background({"name": "work"})
        self.assertTrue(one.rows[0]["named"])
        self.assertGreater(one.rows[0]["word"], row["word"] + journey.STEADY)

    def test_a_widget_that_shows_only_that_work_does_not_stand(self):
        one, _ = Asked.flight([[self.WORKS]] * 30, bodies=[journey.UPDATING] * 5)
        row = one.ready(time.perf_counter(), False, heard=False)
        self.assertEqual(len(row["waited"]), 1)
        self.assertGreater(row["word"], 4 * journey.PAUSE)

    def test_a_program_that_names_no_such_work_is_told_so(self):
        one, _ = Asked.flight([])
        one.background({"name": "work"})
        self.assertEqual((one.rows[0]["named"], one.rows[0]["word"]), (False, None))
        row = {"step": "work", "do": "background", **one.rows[0]}
        self.assertEqual(journey.cell(row), "the program names none")
        self.assertIn("ended at 26.3 s: make a sweep", journey.cell({**row, "under_way": (26.3, "make a sweep")}))

    def test_what_a_widget_waits_for_is_no_work_behind_the_start(self):
        # Ours names the analytics beside the widget that waits for them, and alone only while a page turns: 0.02 to 0.09 s in the flights of the eighth and the ninth.
        one, _ = Asked.flight([[{"title": "Stability"}, self.WORKS]] * 5 + [[self.WORKS]] * 3, bodies=[journey.UPDATING] * 5)
        self.assertGreater(one.ready(time.perf_counter(), False, heard=False)["word"], 4 * journey.PAUSE)
        one.background({"name": "work"})
        self.assertEqual((one.rows[0]["named"], one.rows[0]["word"]), (False, None))

    def test_work_that_never_ends_is_told_so(self):
        one, _ = Asked.flight([[self.WORKS]] * 400)
        one.patience = 0.5
        one.background({"name": "work"})
        self.assertIsNone(one.rows[0]["word"])
        self.assertIn("not done after", journey.cell({"step": "work", "do": "background", **one.rows[0]}))

    def test_the_counter_in_the_side_bar_is_no_part_of_a_step(self):
        still = numpy.full((36, 64, 3), 90, dtype=numpy.uint8)
        now = time.perf_counter()
        def picture(at, part, value):
            blocks = still.copy()
            blocks[part] = value
            much = int((blocks != still).any(axis=2).sum()) * 144
            return types.SimpleNamespace(at=now + at, changed=much, aside=much if part[1].stop <= 10 else 0, blocks=blocks)
        flag, counter = (slice(5, 8), slice(30, 33)), (slice(33, 34), slice(1, 9))
        seen = [picture(0.01, flag, 90), picture(0.1, flag, 200)]
        for at in range(1, 30):   # the flag stays, the counter goes on
            seen.append(picture(0.1 + 0.05 * at, counter, 100 + 5 * at))
            seen[-1].blocks[flag] = 200
        for on_map in (True, False):
            one, _ = Asked.flight([[self.WORKS]] * 60, pictures=seen)
            one.behind = 1.8
            row = one.ready(now, on_map, heard=False)
            self.assertTrue(row["aside"])
            self.assertAlmostEqual(row["picture"], 0.1, delta=0.02, msg=on_map)

    def test_what_ran_when_the_map_stood_comes_from_the_marks(self):
        marks = [(10.0, 60.0, 1.0, 7, "job campaign"), (12.0, 36.0, 1.0, 7, "make a sweep"), (12.0, 15.0, 1.0, 7, "flags"), (17.0, 50.0, 1.0, 7, "make another"), (15.9, 40.0, 1.0, 7, "turn drew 1 1 -")]
        self.assertEqual(journey.under_way(marks, 16.0, 16.5, 10.0), (26.0, "make a sweep"))
        self.assertEqual(journey.under_way(marks, 16.0, 18.0, 10.0), (40.0, "make another"))   # begun behind the map, and nobody had clicked
        self.assertIsNone(journey.under_way(marks[:1] + marks[2:3], 16.0, 18.0, 10.0))
        rows = [{"step": "s", "of": "s", "do": "start", "since": 10.0, "word": 6.0, "picture": 5.0}, {"step": "w", "of": "w", "do": "background", "since": 10.0, "word": None, "named": False}, {"step": "p", "of": "p", "do": "pages", "since": 16.5, "word": 1.0}]
        self.assertEqual(journey.with_marks(rows, marks)[1]["under_way"], (26.0, "make a sweep"))
        self.assertEqual(journey.with_marks(rows[:2], marks)[1]["under_way"], (40.0, "make another"))

    def test_start_and_first_looks_are_one_sum(self):
        start, work, look = {"do": "start", "of": "s", "word": 2.0, "picture": 1.0}, {"do": "background", "of": "w", "word": 44.0, "named": True}, {"do": "pages", "of": "first look", "word": 3.0, "picture": 3.5}
        self.assertEqual(journey.in_all([start, work, look, look]), 51.0)   # the first click waited for the work
        self.assertEqual(journey.in_all([start, {**work, "named": False, "word": None}, look, look]), 9.0)
        self.assertEqual(journey.in_all([start, look, look, work]), 9.0)
        self.assertIsNone(journey.in_all([start, {**look, "word": None}]))
        self.assertIsNone(journey.in_all([start, {**look, "fault": "no button"}]))
        self.assertIsNone(journey.in_all([start]))

    def test_at_once_the_pages_come_before_the_wait(self):
        steps = json.loads(journey.SCRIPT.read_text(encoding="utf-8"))["steps"]
        self.assertEqual([step["do"] for step in journey.ordered(steps, False)][:3], ["start", "background", "pages"])
        self.assertEqual([step["name"] for step in journey.ordered(steps, True)][:4], ["start until the whole map stands", "first look", "work behind the start", "second look"])
        self.assertEqual(len(journey.ordered(steps, True)), len(steps))


class Cameras(unittest.TestCase):
    @staticmethod
    def flight(camera):
        one = object.__new__(journey.Flight)
        one.camera = lambda: camera
        return one

    def test_a_wheel_that_lost_notches_is_a_fault(self):
        step, high = {"ends": [0, 200]}, {"x": 1, "z": 1, "height": 3000}
        self.assertNotIn("fault", self.flight({"x": 2, "z": 1, "height": 150}).moved(high, "the wheel", step))
        self.assertIn("height 900", self.flight({"x": 2, "z": 1, "height": 900}).moved(high, "the wheel", step)["fault"])
        self.assertIn("did not move", self.flight(high).moved(high, "the wheel", step)["fault"])


class Recordings(unittest.TestCase):
    SCRIPT = {"recordings": {"uk8": {"stack": "uk"}, "grown": {"captured": "one/recording", "stack": "plain", "grows": True, "only": ["start", "close"]}, "old": {"captured": "old.battleplan", "stack": "uk"}}}

    def test_each_name_has_its_file_and_its_content(self):
        home = Path("home")
        self.assertEqual(journey.recording_of("uk8", self.SCRIPT, home, home), (home / "inputs" / "uk8.battleplan", "uk", ()))
        self.assertEqual(journey.recording_of("a/b.battleplan", self.SCRIPT, home, home, "navy"), (Path("a/b.battleplan"), "navy", ()))

    def test_one_that_grows_is_flown_from_a_copy(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.dict(os.environ, {"BATTLEPLAN_CAPTURES": folder}):
            there = Path(folder) / "one" / "recording"
            there.mkdir(parents=True)
            with self.assertRaises(journey.Refused):
                journey.recording_of("grown", self.SCRIPT, Path(folder) / "out", Path("home"))
            (there / "Campaign.battleplan").write_bytes(b"held")
            path, stack, only = journey.recording_of("grown", self.SCRIPT, Path(folder) / "out", Path("home"))
            self.assertEqual((path.read_bytes(), stack, only), (b"held", "plain", ("start", "close")))
            self.assertNotIn(there, path.parents)
            self.assertEqual(journey.recording_of("old", self.SCRIPT, Path(folder) / "out", Path("home"))[0], Path(folder) / "old.battleplan")

            def written(path, to):
                path.write_bytes(path.read_bytes() + b"more")
                Path(to).write_bytes(b"torn")
            with mock.patch("shutil.copyfile", written), self.assertRaises(journey.Refused):
                journey.recording_of("grown", self.SCRIPT, Path(folder) / "out", Path("home"))


class Ends(unittest.TestCase):
    def test_a_short_kept_start_is_incomplete_when_judged_again(self):
        with tempfile.TemporaryDirectory() as folder:
            self.kept(folder, "start", film(1, 0.1), 1)
            row = {"step": "start", "do": "start", "moves": True, "word": 0.5}
            (Path(folder) / "rows.json").write_text(json.dumps([row]))
            [again] = journey.again(Path(folder))
            self.assertIsNone(journey.whole(again))
            self.assertIn("incomplete", journey.doubt(again))

    def test_a_stalled_pan_is_seen_from_the_start_through_the_last_picture(self):
        with tempfile.TemporaryDirectory() as folder:
            seen = film(6, 0.5)
            for at, blocks in seen:
                if at >= 3.5:
                    blocks[10:14, 30:34] = 230
                if at >= 5:
                    blocks[20:24, 40:44] = 230
            self.kept(folder, "pan", seen, 6)
            (Path(folder) / "rows.json").write_text(json.dumps([{"step": "pan", "word": None}]))
            [(name, found, holds, _)] = journey.ends(Path(folder), lengths=(2, 3))
            self.assertEqual(name, "pan")
            self.assertAlmostEqual(found[2], 0.5, delta=0.02)
            self.assertAlmostEqual(found[6], 5, delta=0.02)
            self.assertIsNone(holds)

    @staticmethod
    def kept(folder, name, seen, end):
        numpy.savez_compressed(Path(folder) / f"{name}.npz", since=0.0, end=end, times=[at for at, _ in seen], blocks=numpy.stack([blocks for _, blocks in seen]))

    def test_an_end_that_moves_with_the_film_is_told(self):
        with tempfile.TemporaryDirectory() as folder:
            self.kept(folder, "still", film(6, 0.5), 6)
            late = film(6, 0.5)
            for at, blocks in late:
                if at >= 4:
                    blocks[20:24, 40:44] = 230
            self.kept(folder, "late", late, 6)
            self.kept(folder, "short", film(2, 0.5), 2)
            self.assertEqual([(name, holds) for name, _, holds, _ in journey.ends(Path(folder))], [("late", False), ("still", True)])
            # What comes before the program's word is still awaited, so it is no end that moves.
            (Path(folder) / "rows.json").write_text(json.dumps([{"step": "late", "word": 2.5}]))
            self.assertEqual([(name, holds) for name, _, holds, _ in journey.ends(Path(folder))], [("late", True), ("still", True)])


class Beside(unittest.TestCase):
    def test_a_thin_route_marks_every_cell_it_crosses_including_the_edge(self):
        from PIL import Image
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            ours, other = root / "ours", root / "other"
            size = journey.CELL
            picture = numpy.zeros((2 * size + 1, 5 * size + 1, 3), dtype=numpy.uint8)
            for path in (ours, other):
                path.mkdir()
                (path / "rows.json").write_text(json.dumps([{"step": "route", "do": "press"}]))
                Image.fromarray(picture).save(path / "route.png")
                picture[size + 1, :, 1] = 80
            [row] = journey.beside(ours, other, {})
            self.assertEqual(row["beside"]["blocks"], 6)
            self.assertEqual(len(row["beside"]["places"]), 6)
            self.assertIn("not looked at", journey.doubt(row))
            with Image.open(ours / "beside" / "route.png") as sheet:
                for column in range(6):
                    self.assertEqual(sheet.getpixel((column * size, size))[:3], (255, 60, 60))

    def test_every_icon_that_never_comes_is_told_with_its_place(self):
        ours = film(1, 9)[0][1]
        for many in (1, 2, 3, 9):   # one sea icon over the world is a block or two, all of them are nine
            rust = ours.copy()
            for at in range(many):
                rust[3 * at + 1, 6 * at + 2] = 240
            row = {"beside": journey.apart(ours, rust)}
            self.assertEqual(row["beside"]["blocks"], many)
            self.assertIn(f"{many} block", journey.doubt(row))
            self.assertEqual("at 0.039 0.042" in journey.doubt(row), many <= 3)
        self.assertIsNone(journey.doubt({"beside": journey.apart(ours, ours)}))

    def test_an_icon_is_found_wherever_it_lies(self):
        ours = numpy.full((432, 768, 4), (60, 80, 130, 255), dtype=numpy.uint8)
        for aside in range(journey.CELL):   # a round sea icon is some 12 of the looked-at pixels wide, on no grid
            rust = ours.copy()
            down, right = numpy.ogrid[:12, :12]
            rust[200 + aside:212 + aside, 300 + aside:312 + aside][(down - 5.5) ** 2 + (right - 5.5) ** 2 < 36] = (200, 60, 50, 255)
            self.assertGreater(journey.apart(journey.cells(ours), journey.cells(rust))["blocks"], 0, aside)

    def test_what_was_not_flown_there_was_not_held(self):
        camera = {"camera": {"x": 1, "z": 1, "height": 150}}
        self.assertIsNone(journey.ends_elsewhere(camera, {"camera": {"x": 9, "z": 1, "height": 160}}))
        self.assertIsNone(journey.ends_elsewhere({}, {}))
        for other, says in ((None, "no such step"), ({"fault": "no window came"}, "no window came"), ({"camera": {"x": 1, "z": 1, "height": 900}}, "height 150, there at 900")):
            self.assertIn(says, journey.ends_elsewhere(camera, other))
            self.assertIn(says, journey.doubt({"beside": {"blocks": None, "why": journey.ends_elsewhere(camera, other)}}))

    def test_what_lacks_something_is_not_whole(self):
        row = {"step": "look: Navy", "of": "look", "do": "pages", "word": 0.01, "picture": 0.012}
        for more, says in (({}, "12 ms"), ({"beside": {"blocks": 40}}, "not looked at"), ({"beside": {"blocks": 40}, "lacks": "same"}, "12 ms"), ({"beside": {"blocks": 1}}, "not looked at"), ({"beside": {"blocks": 2}, "lacks": "ten sea icons"}, "NOT WHOLE: ten sea icons")):
            self.assertTrue(journey.cell({**row, **more}).startswith(says), more)
            self.assertEqual(len(journey.misses(Judge.SCRIPT, [{**row, "beside": {"blocks": 0}, **more}])), 0 if says == "12 ms" else 1, more)


class Judge(unittest.TestCase):
    SCRIPT = {"moves": {"longest": 8, "most": 4, "dropped": 0, "behind": 0, "missing": 0, "filled": 0.95}, "steps": [{"name": "look", "goal": 0.016}, {"name": "zoom", "goal": 0.3}, {"name": "end", "goal": 0.1}]}

    def rows(self, **zoom):
        turns = {"count": 9, "own": [1, 3.9, 7.9], "passed": [1, 2, 3], "behind": [0, 0, 0], "missing": 0}
        return [{"step": "look: Navy", "of": "look", "do": "pages", "since": 1.0, "word": 0.01, "picture": 0.012, "beside": {"blocks": 0}}, {"step": "zoom", "of": "zoom", "do": "wheel", "since": 2.0, "word": 0.1, "picture": 0.2, "a_second": 60, "gap": 20, "dropped": 0, "turns": turns, **zoom},
                {"step": "end", "of": "end", "do": "close", "seconds": 0.05}]

    def test_everything_kept(self):
        self.assertEqual(journey.misses(self.SCRIPT, self.rows()), [])

    def test_a_page_that_is_patched_behind_its_first_picture_is_not_kept(self):
        rows = self.rows()
        rows[0].update(page=0.011, stood=0.011, patched=0)
        self.assertEqual(journey.misses(self.SCRIPT, rows), [])
        rows[0].update(stood=0.04, patched=703)
        self.assertIn("703 pixels became others until 40 ms", journey.misses(self.SCRIPT, rows)[0])

    def test_what_was_never_looked_at_is_not_kept(self):
        self.assertIn("no picture marks", journey.misses(self.SCRIPT, self.rows(turns=None))[0])
        self.assertIn("beside", journey.misses(self.SCRIPT, self.rows()[1:])[0])
        self.assertIn("too late for 9 of 300 turns", journey.misses(self.SCRIPT, self.rows(together=9, of_turns=300))[0])

    def test_a_fast_program_can_fill_every_beat_even_when_the_tool_is_late(self):
        marks = [(ms / 1000, ms / 1000, 1, 7, "turn drew 1 1 -") for ms in range(0, 41, 2)]
        for captured, late in (([0, 1, 10, 20, 30, 40], 0), ([0, 1, 2, 3, 4, 40], 3)):
            with self.subTest(captured=captured):
                flight = mock.Mock()
                flight.machine.system_times.return_value = [0]
                flight.programs.worked.return_value = 0
                flight.ready.return_value = {"since": 0.04}
                flight.screen.turn = 0.01
                flight.screen.pictures = [types.SimpleNamespace(at=ms / 1000, changed=1, pictures=10 if ms == 40 else 1) for ms in captured]
                with mock.patch.object(time, "perf_counter", side_effect=[0, 0.04, 0.04]):
                    journey.Flight.moving(flight, {}, lambda: None)
                rows = self.rows(**flight.note.call_args.kwargs)
                journey.with_marks([rows[1]], marks)
                self.assertEqual(rows[1]["dropped"], 0)
                missed = journey.misses(self.SCRIPT, rows)
                if late:
                    self.assertIn("about 3 of 4 turns", missed[0])
                else:
                    self.assertEqual(missed, [])

    def test_marks_of_another_clock_are_refused(self):
        row = {"step": "zoom", "do": "pages", "since": 100.0, "word": 1.0}
        self.assertEqual(journey.with_marks([dict(row)], [(100.2, 100.7, 1.0, 7, "read")])[0]["waterfall"][0][4], "read")
        with self.assertRaises(journey.Refused):
            journey.with_marks([dict(row)], [(1.7e9, 1.7e9 + 5, 1.0, 7, "read")])

    def test_each_goal_can_be_missed(self):
        turns = self.rows()[1]["turns"]
        for given in ({"word": None}, {"picture": 0.31}, {"dropped": 1}, {"turns": {**turns, "own": [1, 3, 8.1]}}, {"turns": {**turns, "own": [1, 4.1, 7]}}, {"turns": {**turns, "behind": [0, 0, 1]}},
                      {"turns": {**turns, "missing": 1}}, {"fault": "the camera did not move by the wheel"}):
            self.assertEqual(len(journey.misses(self.SCRIPT, self.rows(**given))), 1, given)

    def test_a_send_of_another_thread_that_holds_up_the_hand_over_is_told(self):
        beat, usual = 0.0105, [(at * 0.0105, at * 0.0105 + 0.0095, 0.2, 7, "hand-over") for at in range(20)]
        self.assertEqual(journey.handed_over(usual, 0, 1, beat)[0], 0)
        held = [*usual, (0.3, 0.348, 0.2, 7, "hand-over"), (2.0, 2.1, 0.2, 7, "hand-over")]
        self.assertEqual([round(one, 3) for one in journey.handed_over(held, 0, 1, beat)], [1, 48])
        self.assertIsNone(journey.handed_over([(0, 1, 1, 7, "turn drew 1 1 -")], 0, 1, beat))
        row = {"step": "play", "do": "play", "since": 0.9, "began": 0.0, "ended": 0.9, "turn": 10.5}
        self.assertEqual(journey.with_marks([row], held)[0]["handed"][0], 1)
        self.assertIn("48 ms", journey.misses(self.SCRIPT, self.rows(handed=[1, 48.0]))[0])
        self.assertEqual(journey.misses(self.SCRIPT, self.rows(handed=[0, 10.0])), [])

    def test_a_picture_is_judged_by_the_clock_without_the_wait_for_the_screen(self):
        lines = []
        for at in range(1, 41):
            lines += [f"mark {at * 11_000_000 - 800_000} {at * 11_000_000 - 300_000} 2350000 7 behind it", f"mark {at * 11_000_000} {at * 11_000_000 + 10_000_000} {3 * 4_700_000} 7 turn drew 5 5 - clock", f"mark {at * 11_000_000 + 5_000_000} {at * 11_000_000 + 10_000_000} 4700000 7 hand-over"]
        marks = journey.marks_of("\n".join(lines))
        made = journey.made_by_clock(marks, 0, 1)
        self.assertEqual((len(made), round(min(made), 3), round(max(made), 3)), (40, 6.0, 6.0))
        told = journey.pictures_told(journey.turns_of(marks, 0, 1), made)
        self.assertEqual((round(told["made"][1], 3), round(told["own"][1], 3)), (6.0, 3.0))
        said = [one for one in journey.misses(self.SCRIPT, self.rows(turns=told)) if "by the clock" in one]
        self.assertEqual(len(said), 1)
        self.assertIn("6.0 ms", said[0])
        self.assertIsNone(journey.made_by_clock(journey.marks_of(lines[1]), 0, 1))

    def test_a_picture_is_told_by_part(self):
        # 4,700 cycles are a microsecond here: a turn that runs for all of its time says so.
        lines = [f"mark {at * 10_000_000} {at * 10_000_000 + 2_000_000} {9_400_000} 7 turn drew 5 5 - clock" for at in range(100)]
        lines += [f"mark {at * 10_000_000} {at * 10_000_000} 0 7 parts hour {4_700_000 if at != 7 else 47_000_000} lines 2350000" for at in range(100)]
        marks = journey.marks_of("\n".join(lines))
        told = journey.parts_told(journey.parts_of(marks, 0, 1))
        self.assertEqual([round(one, 2) for one in told["all"]], [1.5, 1.5, 10.5])
        self.assertEqual([(row[0], round(row[2], 2), round(row[5], 2)) for row in told["parts"]], [("hour", 1.0, 2.8), ("lines", 0.5, 0.5)])
        self.assertEqual((round(told["dearest"][0][0], 1), told["dearest"][0][1][0][1]), (10.5, "hour"))
        self.assertIsNone(journey.parts_told(journey.parts_of(journey.marks_of(lines[0]), 0, 1)))

    def test_a_program_that_sleeps_while_something_moves_is_told(self):
        def flown(*pictures):
            """A mark list of pictures: (how long the program slept before it, how long it took), in ms."""
            now, out = 0.0, []
            for slept, took in pictures:
                now += slept / 1000
                out += [(now, now, 0.0, 7, "room"), (now, now + took / 1000, took, 7, "turn drew 5 5 - content")]
                now += took / 1000
            return out
        # As version 30 flew with its window in front: three quick ones in a beat, then a whole beat asleep, and the next one is ready only behind the beat after.
        late = flown((0, 3), (0, 3.4), (11.3, 5), (0, 6))
        self.assertEqual([round(one, 1) for one in journey.slept_away(late, 0, 1, 0.0105)], [1, 11.3])
        # A sleep that leaves its beat enough costs nothing, a picture that is late by its own work is no sleep's, and neither is a round of the map that begins there.
        self.assertEqual(journey.slept_away(flown((0, 3), (7, 3), (3, 16), (0, 3)), 0, 1, 0.0105), [0, 0])
        self.assertEqual(journey.slept_away([*late, (0.007, 0.05, 1.0, 9, "round")], 0, 1, 0.0105), [0, 0])
        busy = [*late, (0.0064, 0.0177, 11.3, 7, "behind it")]
        self.assertEqual(journey.slept_away(busy, 0, 1, 0.0105), [0, 0])
        partial = [*late, (0.0064, 0.0094, 3.0, 7, "behind it")]
        self.assertEqual([round(one, 1) for one in journey.slept_away(partial, 0, 1, 0.0105)], [1, 8.3])
        self.assertIsNone(journey.slept_away([(0, 1, 1, 7, "turn drew 1 1 -")], 0, 1, 0.0105))
        row = {"step": "play", "do": "play", "since": 0.9, "began": 0.0, "ended": 0.9, "turn": 10.5}
        self.assertEqual(journey.with_marks([row], late)[0]["slept"][0], 1)
        self.assertIn("slept", "".join(journey.misses(self.SCRIPT, self.rows(slept=[2, 11.3], dropped=1))))
        self.assertNotIn("slept", "".join(journey.misses(self.SCRIPT, self.rows(slept=[1, 11.3], dropped=1))))
        self.assertEqual(journey.misses(self.SCRIPT, self.rows(slept=[2, 11.3])), [])

    def test_what_is_lost_in_a_jump_of_the_tool_is_told_apart(self):
        beat = 0.01
        times = [at * beat for at in range(100) if at not in (31, 32, 70)]
        self.assertEqual(journey.dropped(times, beat), 3)
        self.assertEqual(journey.dropped_behind([0.301], times, beat), 2)
        self.assertEqual(journey.dropped_behind([0.301, 0.65], times, beat), 3)
        self.assertEqual(journey.dropped_behind([0.05], times, beat), 0)

    def test_a_thread_of_the_driver_that_stands_low_is_told(self):
        low = journey.misses(self.SCRIPT, self.rows(drivers=[("nvoglv64.dll", 0), ("nvoglv64.dll", 2), ("nvwgf2umx.dll", -1)]))
        self.assertEqual(len(low), 1)
        self.assertIn("2 of 3 threads", low[0])
        self.assertEqual(journey.misses(self.SCRIPT, self.rows(drivers=[("nvoglv64.dll", 2), ("amdihk64.dll", 15)])), [])
        modules = [(0x1000, r"C:\app\battleplan.exe"), (0x9000, r"C:\Windows\System32\DriverStore\FileRepository\nv\nvoglv64.dll"), (0xF000, r"C:\Windows\System32\ntdll.dll")]
        self.assertEqual([journey.drivers.of_driver(journey.drivers.begun_in(at, modules)) for at in (0x500, 0x1500, 0x9500, 0xF100)], [False, False, True, False])

    def test_what_moves_behind_a_click_has_to_fill_the_beats(self):
        beat = 0.01
        drew = lambda *ends: [(end - 0.002, end, 1.0, 1, "turn drew 5 5 - motion:bars.plate") for end in ends]
        whole_ = [at * beat for at in range(1, 18)]
        self.assertEqual(journey.filled(drew(*whole_), 0, beat), 1)
        # Two of the eleven beats between 60 and 170 ms had none, and one that comes three ms late within its beat is none less.
        self.assertAlmostEqual(journey.filled(drew(*(at for at in whole_ if at not in (0.09, 0.12))), 0, beat), 1 - 2 / 11, places=1)
        self.assertEqual(journey.filled(drew(*(at + (0.003 if at == 0.1 else 0) for at in whole_)), 0, beat), 1)
        # Nothing moved, or it was over at once.
        self.assertIsNone(journey.filled(drew(0.02), 0, beat))
        missed = journey.misses(self.SCRIPT, [{**self.rows()[0], "filled": 0.7}])
        self.assertEqual(len(missed), 1)
        self.assertIn("70 %", missed[0])

    def test_the_script_names_only_steps_that_can_be_flown(self):
        script = json.loads(journey.SCRIPT.read_text(encoding="utf-8"))
        self.assertEqual([step["do"] for step in script["steps"] if not callable(getattr(journey.Flight, step["do"], None))], [])
        self.assertEqual(len({step["name"] for step in script["steps"]}), len(script["steps"]))
        self.assertTrue(all(step["goal"] > 0 for step in script["steps"] if step["do"] != "background"))
        kinds = {step["do"] for step in script["steps"]}
        self.assertTrue(all(kinds >= set(one.get("only", ())) and one["stack"] for one in script["recordings"].values()))
        # Whoever clicks on something says what has to come of it.
        self.assertEqual([step["name"] for step in script["steps"] if step["do"] in ("ground", "division", "row") and "expects" not in step], [])

    def test_the_table_has_a_column_for_each_flight(self):
        lines = journey.table([("ours", self.rows()), ("Rust", self.rows()[:1])]).splitlines()
        self.assertEqual(lines[0], "| step | ours | Rust |")
        self.assertEqual(lines[2], "| look: Navy | 12 ms | 12 ms |")
        self.assertTrue(lines[4].endswith("| - |"))
        self.assertEqual(len(lines), 5)
        self.assertIn("Rust", journey.table([("ours", self.rows()), ("Rust", self.rows()[1:])]).splitlines()[-1])

    def test_the_table_tells_the_memory_behind_each_step(self):
        rows = self.rows()
        rows[0]["private"] = 2_256_400_000
        lines = journey.table([("ours", rows), ("Rust", self.rows()[:1])]).splitlines()
        self.assertIn("| private bytes behind the step, MB | ours | Rust |", lines)
        self.assertEqual([line for line in lines if "2,256" in line], ["| look: Navy | 2,256 | - |"])

    @unittest.skipUnless(os.name == "nt", "flights are flown on Windows")
    def test_the_memory_is_that_of_the_program_alone(self):
        import started
        held = []
        with started.Programs() as programs:
            for much in (0, 200_000_000):
                program = programs.start([sys.executable, "-c", f"import sys; kept = bytearray({much}); print(flush=True); sys.stdin.read()"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
                program.stdout.readline()
                held.append(journey.private_bytes(program))
                program.communicate()
                self.assertIsNone(journey.private_bytes(program))
        self.assertAlmostEqual(held[1] - held[0], 200_000_000, delta=10_000_000)

    def test_flights_with_other_numbers_of_threads_are_not_held_against_each_other(self):
        of = lambda count: [{**row, "threads": count} for row in self.rows()]
        self.assertEqual(journey.table([("ours", of(16)), ("old", self.rows())]).splitlines()[0], "| step | ours (16 threads) | old |")
        with self.assertRaises(journey.Refused):
            journey.table([("ours", of(4)), ("Rust", of(16))])

    def test_a_program_flies_with_all_threads_whatever_the_shell_says(self):
        shell = {"BLOOD_THREADS": "4", "BLOOD_JOBS": "4", "PATH": "p"}
        self.assertEqual(journey.threads_of(shell, 0), ({"PATH": "p"}, os.cpu_count()))
        self.assertEqual(journey.threads_of(shell, 8), ({"PATH": "p", "BLOOD_THREADS": "8"}, 8))

    def test_a_flight_of_another_card_than_the_one_asked_for_is_refused(self):
        large, small = "NVIDIA GeForce RTX 5090 (Vulkan, DiscreteGpu)", "AMD Radeon(TM) Graphics (Vulkan, IntegratedGpu)"
        self.assertEqual(journey.card_of([(0, 1, 0, 1, "take"), (1, 1, 0, 2, f"drawn by: {small}")]), small)
        self.assertIsNone(journey.card_of([(0, 1, 0, 1, "take")]))
        self.assertIsNone(journey.other_card(large, {}))
        self.assertIsNone(journey.other_card(None, {"WGPU_POWER_PREF": "high"}))
        self.assertIsNone(journey.other_card(small, {"WGPU_POWER_PREF": "low"}))
        self.assertIsNone(journey.other_card(small, {"WGPU_ADAPTER_NAME": "radeon"}))
        self.assertIn(large, journey.other_card(large, {"WGPU_POWER_PREF": "LOW"}))
        self.assertIn(large, journey.other_card(large, {"WGPU_ADAPTER_NAME": "Radeon", "WGPU_POWER_PREF": "low"}))
        self.assertIn("doesn't say", journey.other_card(None, {"WGPU_POWER_PREF": "low"}))

    def test_drag_previous_hour_and_lagging_layer_are_identified_by_frame_and_layer(self):
        script = {"moves": {"longest": 8, "most": 4, "dropped": 0, "behind": 0, "missing": 0}, "steps": [{"name": "drag", "goal": 10.0}]}
        # Clean 188-frame continuous drag with explicit matching layer hours passes.
        clean = [f"mark {(1000 + i * 10) * 1000000} {(1000 + i * 10 + 2) * 1000000} 2000000 1 turn drew {100 + i} {100 + i} borders={100 + i},counters={100 + i}" for i in range(188)]
        row_ok = {"step": "drag", "of": "drag", "do": "line", "word": 1.0, "picture": 1.0, "dropped": 0, "turns": journey.pictures_told(journey.turns_of(journey.marks_of("\n".join(clean)), 0.0, 10.0))}
        self.assertEqual(journey.misses(script, [row_ok]), [])

        # Plant frame 32 drawn for previous hour 131 on layer counters.
        stale = list(clean)
        stale[32] = f"mark {(1000 + 32 * 10) * 1000000} {(1000 + 32 * 10 + 2) * 1000000} 2000000 1 turn drew 132 131 borders=132,counters=131"
        row_stale = {"step": "drag", "of": "drag", "do": "line", "word": 1.0, "picture": 1.0, "dropped": 0, "turns": journey.pictures_told(journey.turns_of(journey.marks_of("\n".join(stale)), 0.0, 10.0))}
        missed = journey.misses(script, [row_stale])
        self.assertEqual(len(missed), 2, missed)
        for line in missed:
            self.assertIn("frame 32", line)
            self.assertIn("asked 132", line)
            self.assertIn("shown 131", line)
            self.assertIn("counters=131", line)

        # Even if shown equals asked, a single lagging layer fails and names frame and layer.
        layer_lag = list(clean)
        layer_lag[40] = f"mark {(1000 + 40 * 10) * 1000000} {(1000 + 40 * 10 + 2) * 1000000} 2000000 1 turn drew 140 140 borders=140,counters=139"
        row_layer = {"step": "drag", "of": "drag", "do": "line", "word": 1.0, "picture": 1.0, "dropped": 0, "turns": journey.pictures_told(journey.turns_of(journey.marks_of("\n".join(layer_lag)), 0.0, 10.0))}
        missed_layer = journey.misses(script, [row_layer])
        self.assertEqual(len(missed_layer), 2, missed_layer)
        self.assertTrue(all("frame 40" in line and "counters=139" in line for line in missed_layer), missed_layer)

        # A frame showing hour 0 while an hour was asked is never excused as 0 behind.
        blank = list(clean)
        blank[32] = f"mark {(1000 + 32 * 10) * 1000000} {(1000 + 32 * 10 + 2) * 1000000} 2000000 1 turn drew 132 0 -"
        row_blank = {"step": "drag", "of": "drag", "do": "line", "word": 1.0, "picture": 1.0, "dropped": 0, "turns": journey.pictures_told(journey.turns_of(journey.marks_of("\n".join(blank)), 0.0, 10.0))}
        missed_blank = journey.misses(script, [row_blank])
        self.assertGreaterEqual(len(missed_blank), 1, missed_blank)
        self.assertTrue(any("frame 32" in line and "shown 0" in line for line in missed_blank), missed_blank)

        # An absent layer on one frame fails naming that frame and missing layer.
        absent = list(clean)
        absent[15] = f"mark {(1000 + 15 * 10) * 1000000} {(1000 + 15 * 10 + 2) * 1000000} 2000000 1 turn drew 115 115 borders=115"
        row_absent = {"step": "drag", "of": "drag", "do": "line", "word": 1.0, "picture": 1.0, "dropped": 0, "turns": journey.pictures_told(journey.turns_of(journey.marks_of("\n".join(absent)), 0.0, 10.0))}
        missed_absent = journey.misses(script, [row_absent])
        self.assertEqual(len(missed_absent), 1, missed_absent)
        self.assertIn("frame 15", missed_absent[0])
        self.assertIn("counters=missing", missed_absent[0])

        # Zero recorded marks on a drag fails rather than passing with goals met.
        row_empty = {"step": "drag", "of": "drag", "do": "line", "word": 1.0, "picture": 1.0, "dropped": 0, "turns": journey.pictures_told(journey.turns_of(journey.marks_of(""), 0.0, 10.0))}
        missed_empty = journey.misses(script, [row_empty])
        self.assertEqual(len(missed_empty), 1, missed_empty)
        self.assertIn("no picture marks recorded", missed_empty[0])

    def test_clicking_a_ships_design_picks_a_leaf_row_refinds_before_press_and_requires_the_designer_dialog(self):
        script = json.loads(journey.SCRIPT.read_text(encoding="utf-8"))
        step = next(one for one in script["steps"] if one["name"] == "click a ship's design")
        self.assertEqual(step["expects"], {"names": "dialog Equipment Designer"})
        self.assertFalse(step.get("stays", False))
        self.assertIsNotNone(journey.unanswered(step["expects"], {"row Improved Submarine"}, [], (0.5, 0.5)))
        self.assertIsNone(journey.unanswered(step["expects"], {"dialog Equipment Designer"}, [], (0.5, 0.5)))
        region = {"role": "region", "name": "Ship Designs", "box": [700, 600, 960, 1000], "at": [830, 800]}
        expanded_group = {"role": "row", "name": "Capital Ships", "value": "expanded", "box": [710, 650, 950, 690], "at": [830, 670]}
        leaf_before = {"role": "row", "name": "King George V Class", "value": "", "box": [710, 695, 950, 735], "at": [830, 715]}
        leaf_moved = {"role": "row", "name": "King George V Class", "value": "", "box": [710, 745, 950, 785], "at": [830, 765]}
        self.assertEqual(journey.pick_row([region, expanded_group, leaf_before], step)["name"], "King George V Class")
        collapsed_group = {"role": "row", "name": "Capital Ships", "value": "collapsed", "box": [710, 650, 950, 690], "at": [830, 670]}
        self.assertIsNone(journey.pick_row([region, collapsed_group], step))
        self.assertEqual(journey.collapsed_row([region, collapsed_group], step)["name"], "Capital Ships")
        flight = object.__new__(journey.Flight)
        snaps = iter([[region, expanded_group, leaf_before], [region, expanded_group, leaf_moved]])
        pressed = []
        flight.hand = types.SimpleNamespace(click=lambda at: None)
        flight.place = lambda name, role="button": (50, 50)
        flight.ready = lambda since, on_map, heard=True: {}
        flight.nodes = lambda **kw: next(snaps)
        flight.press_at = lambda s, at, on_map: pressed.append(at)
        with mock.patch.object(journey.time, "sleep"):
            flight.row(step)
        self.assertEqual(pressed, [(770, 765)])

    def test_all_there_and_still_moving_split_bounded_animations_from_late_layers(self):
        script = {"moves": {"longest": 8, "most": 4, "dropped": 0, "behind": 0, "missing": 0}, "steps": [{"name": "zoom", "goal": 0.016}]}
        turns = {"count": 10, "own": [1, 2, 3], "passed": [1, 2, 3], "behind": [0, 0, 0], "missing": 0}
        base = {"step": "zoom", "of": "zoom", "do": "wheel", "since": 10.0, "began": 9.0, "ended": 9.99, "word": 0.007, "first": 0.009, "picture": 0.703, "moves": True, "waited": [], "dropped": 0, "a_second": 95, "gap": 11, "of_turns": 10, "beside": {"blocks": 0}, "turns": turns}

        before_stop = "mark 9500000000 9502000000 1000000 7 turn drew 100 100 - content"
        camera_marks = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 - content",
            "mark 10007000000 10007000000 0 7 counts draws of models 4, of trees 0, squares 4, bodies 4, bytes 1000, layers built 0",
            "mark 10010000000 10020000000 1000000 7 turn drew 100 100 - motion:map.camera",
            "mark 10702000000 10712000000 1000000 7 turn drew 100 100 - motion:map.camera",
        ]
        [row] = journey.with_marks([dict(base)], journey.marks_of("\n".join(camera_marks)))
        self.assertAlmostEqual(journey.all_there(row), 0.009, places=6)
        self.assertAlmostEqual(journey.still_moving(row), 0.712, places=6)
        self.assertEqual(journey.whole(row), journey.all_there(row))
        self.assertEqual(journey.misses(script, [row]), [])
        self.assertIn("all there 9 ms", journey.cell(row))
        self.assertIn("still moving until 712 ms", journey.cell(row))

        ambient_only = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 - content",
            "mark 10010000000 10020000000 1000000 7 turn drew 100 100 - motion:map",
            "mark 10500000000 10510000000 1000000 7 turn drew 100 100 - motion:map",
        ]
        [late_silent] = journey.with_marks([{**base, "picture": 0.5}], journey.marks_of("\n".join(ambient_only)))
        self.assertAlmostEqual(journey.all_there(late_silent), 0.5, places=6)
        self.assertIsNone(journey.still_moving(late_silent))
        self.assertEqual(len(journey.misses(script, [late_silent])), 1)
        self.assertIn("goal", journey.misses(script, [late_silent])[0])

        lacking_during_motion = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 layers content",
            "mark 10010000000 10060000000 1000000 7 turn drew 100 100 layers motion:map.camera",
            "mark 10061000000 10070000000 1000000 7 turn drew 100 100 - motion:map.camera",
            "mark 10200000000 10210000000 1000000 7 turn drew 100 100 - motion:map.camera",
        ]
        [late_layers] = journey.with_marks([{**base, "word": 0.092, "waited": [[0.007, "Map: layers"]], "picture": 0.2}], journey.marks_of("\n".join(lacking_during_motion)))
        self.assertAlmostEqual(journey.all_there(late_layers), 0.092, places=6)
        self.assertAlmostEqual(journey.still_moving(late_layers), 0.21, places=6)
        self.assertEqual(len(journey.misses(script, [late_layers])), 1)
        self.assertIn("goal", journey.misses(script, [late_layers])[0])

        built_during_motion = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 - content",
            "mark 10398000000 10408000000 1000000 7 turn drew 100 100 - motion:map.camera",
            "mark 10408000000 10408000000 0 7 counts draws of models 4, of trees 0, squares 8, bodies 4, bytes 1000, layers built 1",
            "mark 10702000000 10712000000 1000000 7 turn drew 100 100 - motion:map.camera",
        ]
        [late_built] = journey.with_marks([dict(base)], journey.marks_of("\n".join(built_during_motion)))
        self.assertAlmostEqual(journey.all_there(late_built), 0.408, places=6)
        self.assertAlmostEqual(journey.still_moving(late_built), 0.712, places=6)

        after_tooltip = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 - content",
            "mark 10085000000 10095000000 1000000 7 turn drew 100 100 - motion:map.tooltip",
            "mark 10169000000 10179000000 1000000 7 turn drew 100 100 - motion:map",
        ]
        [late_after_anim] = journey.with_marks([{**base, "picture": 0.179}], journey.marks_of("\n".join(after_tooltip)))
        self.assertAlmostEqual(journey.all_there(late_after_anim), 0.179, places=6)

        reopened_seek = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 - content",
            "mark 10085000000 10095000000 1000000 7 turn drew 100 100 - motion:map.camera",
            "mark 10190000000 10200000000 1000000 7 turn drew 100 100 layers motion:map",
            "mark 10398000000 10408000000 1000000 7 turn drew 100 100 - motion:map",
        ]
        [seek_reopened] = journey.with_marks([{**base, "do": "seek", "moves": False, "watched": 3.001, "picture": 0.095}], journey.marks_of("\n".join(reopened_seek)))
        self.assertAlmostEqual(journey.all_there(seek_reopened), 0.408, places=6)

        unclosed = [
            before_stop,
            "mark 10000000000 10010000000 1000000 7 turn drew 100 100 layers content",
        ]
        [still_open] = journey.with_marks([{**base, "word": 0.01, "picture": 0.01}], journey.marks_of("\n".join(unclosed)))
        self.assertIsNone(journey.all_there(still_open))
        self.assertIsNone(journey.still_moving(still_open))

        [nonmove_late] = journey.with_marks([{**base, "do": "row", "moves": False, "word": 0.007, "picture": 0.179, "watched": 3.001}], journey.marks_of("\n".join(after_tooltip)))
        self.assertAlmostEqual(journey.all_there(nonmove_late), 0.179, places=6)

        ambient_116 = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 - content",
            "mark 10085000000 10095000000 1000000 7 turn drew 100 100 - motion:map.camera",
            "mark 10106000000 10116000000 1000000 7 turn drew 100 100 - motion:map",
        ]
        [wheel_116] = journey.with_marks([{**base, "picture": 0.116, "turn": 10.5}], journey.marks_of("\n".join(ambient_116)))
        self.assertAlmostEqual(journey.all_there(wheel_116), 0.116, places=6)

        for bogus_clear in (
            "mark 10090000000 10095000000 1000000 7 turn drew 90 90 - content",
            "mark 10090000000 10095000000 1000000 7 turn drew 100 0 - content",
            "mark 10090000000 10095000000 1000000 7 turn drew 100 100 - same",
        ):
            bad = [
                before_stop,
                "mark 10000000000 10010000000 1000000 7 turn drew 100 100 layers content",
                bogus_clear,
            ]
            [still_bad] = journey.with_marks([{**base, "word": 0.095, "picture": 0.095}], journey.marks_of("\n".join(bad)))
            self.assertIsNone(journey.all_there(still_bad), bogus_clear)

        final_rests_lacking = [
            before_stop,
            "mark 10000000000 10007000000 1000000 7 turn drew 100 100 - content",
            "mark 10090000000 10091000000 1000000 7 turn rests 100 100 layers -",
        ]
        [rests_lacking] = journey.with_marks([{**base, "word": 0.007, "picture": 0.007, "watched": 3.001}], journey.marks_of("\n".join(final_rests_lacking)))
        self.assertIsNone(journey.all_there(rests_lacking))

        window_gap = [
            before_stop,
            "mark 10000000000 10010000000 1000000 7 turn drew 100 100 window content",
            "mark 10080000000 10090000000 1000000 7 turn drew 100 100 - content",
        ]
        [win_closed] = journey.with_marks([{**base, "do": "row", "moves": False, "word": 0.01, "picture": 0.09}], journey.marks_of("\n".join(window_gap)))
        self.assertAlmostEqual(journey.all_there(win_closed), 0.09, places=6)

        leave_map_battle = [
            before_stop,
            "mark 10000000000 10002000000 1000000 7 turn drew 60800060 -1 - content",
            "mark 10002100000 10005500000 1000000 7 turn drew 60800060 60800060 window,layers content",
            "mark 10006800000 10010800000 1000000 7 turn drew 60800060 -1 window content",
            "mark 10030400000 10038700000 1000000 7 turn drew 60800060 -1 art content",
            "mark 10039100000 10049400000 1000000 7 turn drew 60800060 -1 - content",
            "mark 10050000000 10060000000 1000000 7 turn drew 60800060 -1 - motion:windows",
        ]
        [battle_closed] = journey.with_marks([{**base, "do": "row", "moves": False, "word": 0.087, "picture": 0.094, "watched": 6.3}], journey.marks_of("\n".join(leave_map_battle)))
        self.assertFalse(battle_closed.get("unclosed_gap", False))
        self.assertAlmostEqual(journey.all_there(battle_closed), 0.094, places=6)

        hijacked_target = [
            before_stop,
            "mark 10000000000 10010000000 1000000 7 turn drew 100 100 layers content",
            "mark 10020000000 10030000000 1000000 7 turn drew 90 90 layers content",
            "mark 10040000000 10050000000 1000000 7 turn drew 90 90 - content",
        ]
        [hijacked_none] = journey.with_marks([{**base, "do": "seek", "word": 0.05, "picture": 0.05, "target": 100}], journey.marks_of("\n".join(hijacked_target)))
        self.assertIsNone(journey.all_there(hijacked_none))
        [hijacked_unpinned] = journey.with_marks([{**base, "do": "seek", "word": 0.05, "picture": 0.05}], journey.marks_of("\n".join(hijacked_target)))
        self.assertIsNone(journey.all_there(hijacked_unpinned))
        for unproved_seek in (
            [before_stop, "mark 10000000000 10040000000 1000000 7 turn drew 90 90 - content"],
            [before_stop, "mark 10000000000 10040000000 1000000 7 turn drew 100 0 - content"],
            [before_stop, "mark 10000000000 10010000000 1000000 7 turn drew 100 100 layers content", "mark 10020000000 10040000000 1000000 7 turn drew 100 -1 - content"],
        ):
            [missing_seek] = journey.with_marks([{**base, "do": "seek", "word": 0.04, "picture": 0.04, "target": 100}], journey.marks_of("\n".join(unproved_seek)))
            self.assertIsNone(journey.all_there(missing_seek))
        [proved_seek] = journey.with_marks(
            [{**base, "do": "seek", "word": 0.04, "picture": 0.04, "target": 100}],
            journey.marks_of("\n".join([before_stop, "mark 10000000000 10040000000 1000000 7 turn drew 100 100 - content"])),
        )
        self.assertAlmostEqual(journey.all_there(proved_seek), 0.04, places=6)
        self.assertEqual(journey.behind([(1.0, 1.0, 60800060, -1, "")]), [0])

        no_marks = dict(base)
        self.assertAlmostEqual(journey.all_there(no_marks), 0.703, places=6)
        self.assertIsNone(journey.still_moving(no_marks))

    @staticmethod
    def unheld(took, change=lambda marks: None, leg="play"):
        """A flight without the beat: a picture behind each of `took` ms, by the thread's clock and by the card's own, which began at another time. `change`: what is wrong with it. The camera goes to and fro in a pan and a zoom, and in a drag the hour."""
        now, card, marks = 100_000_000_000, 7_000_000, [[99_000_000_000, 99_000_000_000, "surface Immediate 3440x1440"]]
        half = (len(took) + 1) // 2
        for at, ms in enumerate([2.0, *took]):
            there = half - abs(at - half)
            hour = 60821256 + (there if leg == "drag" else at if leg == "play" else 0)
            now, card = now + round(ms * 1e6), card + round(ms * 1e6)
            marks += [[now - 500_000, now, f"turn drew {hour} {hour} - clock"], [now - 150_000, now - 20_000, "hand-over"], [now - 150_000, now - 150_000, f"camera {2900 + (there if leg in ('pan', 'zoom') else 0)}.5 1350 {900 - (there if leg in ('pan', 'zoom') else 0)}"], [now - 150_000, now - 70_000, f"card 900000 {card - 1_200_000} {card}"]]
        change(marks)
        row = {"step": f"nobody holds it: {leg}", "of": "zoom", "do": "free", "since": 100.0, "began": 100.0, "ended": now / 1e9 + 0.001, "word": 0.0, "picture": 0.0}
        return journey.with_marks([row], journey.marks_of("\n".join(f"mark {begin} {end} 1000 7 {what}" for begin, end, what in marks)))

    def test_the_real_rate_is_that_of_every_picture_by_the_thread_and_by_the_card(self):
        def behind(marks):
            for one in marks[1 + 80 * 4::4]:
                one[2] = " ".join([*one[2].split(" ")[:3], str(int(one[2].split(" ")[3]) - 1), *one[2].split(" ")[4:]])
            for one in marks[1 + 10 * 4:1 + 13 * 4:4]:
                one[2] = one[2].replace(" - ", " layers ")
        rows = self.unheld([2.0] * 94 + [50.0] * 5, behind)
        rate = rows[0]["real_rate"]
        self.assertTrue(rate["proved"], rate["unproved_reason"])
        for side in ("thread", "card_done"):
            self.assertEqual([round(rate[side][name], 2) for name in ("count", "mean_fps", "low1_fps", "longest_ms", "above_417_pct")], [99, 226.03, 20.0, 50.0, 5.05])
        self.assertEqual(round(rate["card_work"]["longest_ms"], 3), 0.9)
        self.assertEqual((rate["pictures"], rate["exact"], rate["whole"], rate["same"], rate["surface"]), (100, 80, 77, 1, "Immediate 3440x1440"))
        self.assertEqual(rate["lacked_ms"], 278.5)
        self.assertIn("thread 226 a second, slowest 1 % 20, longest 50.0 ms", journey.cell(rows[0]))
        told = [one for one in journey.misses(self.SCRIPT, rows) if "nobody holds it" in one]
        self.assertEqual(len(told), 3, told)
        self.assertIn("20 of 100 pictures not at the asked hour", told[2])
        self.assertEqual([one for one in journey.misses(self.SCRIPT, self.unheld([2.0] * 99)) if "nobody holds it" in one], [])
        self.assertEqual(round(journey.rate_stats([2.0] * 198 + [6.0, 10.0])["low1_ms"], 6), 8.0)

    def test_a_real_rate_that_nothing_proves_has_no_number(self):
        """Each of these once read as 500 a second where 226 were made, or could have."""
        kind = lambda marks, word: [one for one in marks if one[2].startswith(word)]

        def without(word, *which):
            def change(marks):
                gone = [kind(marks, word)[at] for at in which]
                marks[:] = [one for one in marks if not any(one is other for other in gone)]
            return change

        def told(word, at, **new):
            def change(marks):
                one = kind(marks, word)[at]
                one[:] = [new.get("begin", one[0]) + new.get("later", 0), one[1] + new.get("later", 0), new.get("what", one[2])]
            return change

        def more(word, at, later=0):
            return lambda marks: marks.append([kind(marks, word)[at][0] + later, kind(marks, word)[at][1] + later, kind(marks, word)[at][2]])

        def shifted(marks):
            for one in kind(marks, "card "):
                one[0] += 123

        def ticks(many, of):
            def change(marks):
                for one in kind(marks, "card "):
                    one[2] = " ".join(["card", *(str(int(ns) * many // of) for ns in one[2].split(" ")[1:])])
            return change

        def leaps(marks):
            for one in kind(marks, "card ")[20:]:
                spent, begin, end = map(int, one[2].split(" ")[1:])
                one[2] = f"card {spent} {begin + 30_000_000} {end + 30_000_000}"

        cases = {
            "the last five records are missing": (without("card ", *range(-5, 0)), "5 of 100 pictures have no record of the card"),
            "no record at all": (without("card ", *range(100)), "100 of 100 pictures have no record of the card"),
            "a record twice": (more("card ", 1), "1 pictures have more than one record"),
            "a record of another picture": (shifted, "100 records of the card have the number of no picture"),
            "a foreign record beside the whole row": (more("card ", 50, 777), "1 records of the card have the number of no picture"),
            "a time that didn't pass": (told("card ", 40, what="card 0 5 5"), "no time that passed"),
            "a time that isn't said": (told("card ", 40, what="card 900000"), "no time that passed"),
            "a length that isn't that of its ends": (told("card ", 40, what="card 900000 5 800000"), "no time that passed"),
            "a clock that goes back": (told("card ", 40, what="card 900000 100000 1000000"), "the card's clock goes back"),
            "a card's clock at half the speed": (ticks(1, 2), "the card's clock and the thread's go apart by"),
            "one at twice the speed": (ticks(2, 1), "the card's clock and the thread's go apart by"),
            "one that is a tenth too slow": (ticks(9, 10), "the card's clock and the thread's go apart by"),
            "one that leaps ahead": (leaps, "the card's clock and the thread's go apart by 30.0 ms"),
            "a picture without a hand-over": (without("hand-over", 10), "1 of 100 pictures have no hand-over"),
            "a picture with two": (more("hand-over", 10, 1000), "1 pictures have more than one hand-over"),
            "a picture that is told twice": (more("turn drew", 50), "two pictures share one hand-over"),
            "a hand-over of no picture": (more("hand-over", 97, 20_000_000), "1 hand-overs belong to no picture"),
            "nothing about the window": (without("surface ", 0), "nothing says how the window took its pictures"),
            "a window with the beat": (told("surface ", 0, what="surface Fifo 3440x1440"), "by Fifo"),
            "a window with a loose beat": (told("surface ", 0, what="surface FifoRelaxed 3440x1440"), "by FifoRelaxed"),
            "the beat until the middle": (lambda marks: (told("surface ", 0, what="surface Fifo 3440x1440")(marks), marks.append([100_100_000_000, 100_100_000_000, "surface Immediate 3440x1440"])), "by Fifo"),
            "the beat from the middle on": (lambda marks: marks.append([100_100_000_000, 100_100_000_000, "surface Fifo 3440x1440"]), "by Fifo"),
            "another size from the middle on": (lambda marks: marks.append([100_100_000_000, 100_100_000_000, "surface Immediate 1920x1080"]), "set up anew"),
            "a picture without a map": (told("turn drew", 99, what="turn drew 60821355 -1 map clock"), "1 of 100 pictures have no map"),
            "an hour of nothing": (told("turn drew", 0, what="turn drew 0 0 map clock"), "1 of 100 pictures have no map"),
            "the slow end wasn't drawn": (lambda marks: marks.__setitem__(slice(1 + 95 * 4, None), []), "at an end of it"),
        }
        for name, (change, why) in cases.items():
            with self.subTest(name):
                rows = self.unheld([2.0] * 94 + [50.0] * 5, change)
                rate = rows[0]["real_rate"]
                self.assertFalse(rate["proved"])
                self.assertIn(why, rate["unproved_reason"])
                self.assertEqual([rate[side] for side in ("thread", "card_done", "card_work")], [None] * 3)
                self.assertTrue(journey.cell(rows[0]).startswith("no measurement: "))
                self.assertEqual(len([one for one in journey.misses(self.SCRIPT, rows) if "nobody holds it: play: no measurement" in one]), 1)

    def test_a_card_for_which_two_more_pictures_wait_from_the_middle_on_keeps_its_rate(self):
        def behind(marks):
            for one in [one for one in marks if one[2].startswith("card ")][50:]:
                spent, begin, end = map(int, one[2].split(" ")[1:])
                one[2] = f"card {spent} {begin + 3_900_000} {end + 3_900_000}"
        rate = self.unheld([2.0] * 99, behind)[0]["real_rate"]
        self.assertTrue(rate["proved"], rate["unproved_reason"])

    def test_a_leg_in_which_nothing_moved_has_no_real_rate(self):
        """The pictures of a map that stands are the quickest of all, and each at the exact hour."""
        legs = ("play", "pan", "zoom", "drag")
        for leg in legs:
            rate = self.unheld([2.0] * 299, leg=leg)[0]["real_rate"]
            self.assertTrue(rate["proved"], (leg, rate["unproved_reason"]))
            self.assertEqual(rate["same"], 0)

        def stands(begin, end=300):
            def change(marks):
                for at in range(begin, end):
                    for one, first in zip(marks[1 + at * 4:5 + at * 4], marks[1 + begin * 4:5 + begin * 4]):
                        one[2] = first[2] if one[2].startswith(("turn", "camera")) else one[2]
            return change

        def one_way(leg):
            def change(marks):
                for at in range(300):
                    turn, _, camera, _ = marks[1 + at * 4:5 + at * 4]
                    turn[2] = f"turn drew {60821256 + at} {60821256 + at} - clock" if leg == "drag" else turn[2]
                    camera[2] = f"camera {at} 1350 {at + 100}"
            return change
        for leg in legs:
            for name, change, why in (("never moves", stands(0), "stood still for 598 ms"), ("stops in the middle", stands(150), "stood still for 298 ms"), ("moves one way", one_way(leg), " went up in a ")):
                if leg == "play" and name == "moves one way":
                    continue
                with self.subTest(leg, name=name):
                    rate = self.unheld([2.0] * 299, change, leg)[0]["real_rate"]
                    self.assertFalse(rate["proved"])
                    self.assertIn(why, rate["unproved_reason"])
                    self.assertIsNone(rate["thread"])
        back = self.unheld([2.0] * 299, lambda marks: marks[1 + 200 * 4].__setitem__(2, "turn drew 60821000 60821000 - clock"))[0]["real_rate"]
        self.assertIn("the shown hour went up and down in a play", back["unproved_reason"])
        self.assertEqual(self.unheld([2.0] * 299, stands(290))[0]["real_rate"]["same"], 9)
        for leg in ("play", "drag"):
            def lags(marks):
                for one in marks:
                    if one[2].startswith("turn drew "):
                        one[2] = " ".join([*one[2].split(" ")[:3], "70000000", *one[2].split(" ")[4:]])
            self.assertIn("the shown hour stood still for 598 ms", self.unheld([2.0] * 299, lags, leg)[0]["real_rate"]["unproved_reason"])

        def every_other(marks):
            for one, before in zip(marks[5::8], marks[1::8]):
                one[2] = " ".join([*one[2].split(" ")[:3], before[2].split(" ")[3], *one[2].split(" ")[4:]])
        rate = self.unheld([2.0] * 299, every_other)[0]["real_rate"]
        self.assertEqual((rate["same"], rate["exact"], rate["lacked_ms"]), (150, 150, 2.5))
        silent = self.unheld([2.0] * 99, lambda marks: marks.__setitem__(slice(None), [one for one in marks if not one[2].startswith("camera")]), "zoom")[0]["real_rate"]
        self.assertIn("100 of 100 pictures don't say from where they were drawn", silent["unproved_reason"])
        self.assertIn("nobody knows what moves", self.unheld([2.0] * 99, leg="dance")[0]["real_rate"]["unproved_reason"])

    def test_the_card_has_not_worked_while_it_waited_for_the_other_half_and_work_behind_the_start_is_told(self):
        def halved(marks):
            for one in marks:
                if one[2].startswith("card "):
                    _, _, begin, end = one[2].split(" ")
                    one[2] = f"card 300000 {begin} {end}"
            marks.append([90_000_000_000, 100_050_000_000, "keep the installed files compared"])
            marks.append([90_000_000_000, 100_050_000_000, "map next hour"])
        rows = self.unheld([2.0] * 299, halved)
        self.assertEqual(round(rows[0]["real_rate"]["card_work"]["mean_ms"], 6), 0.3)
        self.assertEqual(round(rows[0]["real_rate"]["card_done"]["mean_ms"], 6), 2.0)
        self.assertTrue(journey.cell(rows[0]).endswith("; beside it: keep the installed files compared"))
        self.assertEqual(self.unheld([2.0] * 299)[0]["real_rate"]["under"], [])
        more = self.unheld([2.0] * 299, lambda marks: marks[3 + 40 * 4 + 1].__setitem__(2, "card 1300000 5 1200005"))
        self.assertIn("no time that passed", more[0]["real_rate"]["unproved_reason"])

    def test_no_picture_is_kept_behind_the_close(self):
        """The window is gone then, and what the screen shows in its place is the desktop of whoever sits there."""
        kept = []
        with tempfile.TemporaryDirectory() as folder:
            flight = journey.Flight.__new__(journey.Flight)
            flight.window = flight.app = flight.uncalm = None
            flight.rows, flight.has_threads, flight.out, flight.keep_picture = [], 16, Path(folder), kept.append
            with contextlib.redirect_stdout(io.StringIO()):
                flight.note({"do": "press", "name": "into the map"}, word=0.1, picture=0.1)
                flight.note({"do": "close", "name": "close"}, seconds=0.1)
        self.assertEqual(kept, ["into the map"])

    def test_what_has_no_beat_is_a_flight_of_its_own(self):
        script = json.loads(journey.SCRIPT.read_text(encoding="utf-8"))
        flown = lambda unpaced: {step["do"] for step in script["steps"] if journey.is_of(step, unpaced)}
        self.assertEqual(flown(True), {"start", "background", "free", "close"})
        self.assertEqual(flown(False), {step["do"] for step in script["steps"]} - {"free"})
        self.assertEqual(journey.parse_size("3440x1440"), (3440, 1440))
        for wrong in ("bad", "0x5", "5", "3x4x5", ""):
            with self.assertRaises(journey.Refused):
                journey.parse_size(wrong)


if __name__ == "__main__":
    unittest.main()
