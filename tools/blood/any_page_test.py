"""What tools/blood/any_page.py reckons: each case fails when the rule that it is about is left out. The names of views are made up, for the tool must not know any."""
from pathlib import Path
import random
import sys
import unittest

sys.path[:0] = [str(Path(__file__).resolve().parent)]

import any_page
import journey

CHOICE = {"name": "by", "choices": ["ships", "tons"], "value": {"Choice": "ships"}}
OPTIONS = [CHOICE, {"name": "sum", "choices": ["on", "off"], "value": {"Toggle": False}}, {"name": "top", "choices": ["1..30", "none"], "value": {"Count": 5}}, {"name": "country", "choices": ["TAG", "none"], "value": "NoCountry"},
           {"name": "countries", "choices": ["TAG,TAG,…"], "value": {"Countries": []}}, {"name": "hidden", "choices": ["set through the widget's menu"], "value": {"Rows": []}}, {"name": "digits", "choices": ["0..3", "none"], "value": "default"}, {"name": "axis", "choices": ["auto", "zero"], "value": "default"}, {"name": "country_names", "choices": ["on", "off"], "value": "default"}]
CATALOGUE = {**{f"kind{at}/{view}": OPTIONS for at in range(30) for view in ("a", "b")}, "map/default": []}
SPAN, TAGS = (60759385, 60789433), ["GER", "ENG", "SOV", "USA", "JAP", "ITA"]


def turn(at, lacks, why="content"):
    return (at, at + .001, 1.0, 7, f"turn drew 5 5 {lacks} {why}")


class Looks(unittest.TestCase):
    def test_content_begins_when_one_widget_less_is_missing(self):
        marks = [turn(1.00, "-"), turn(1.01, "widget1,widget2,art"), turn(1.02, "widget1,widget2"), turn(1.05, "widget2"), turn(1.09, "-"), turn(1.2, "-", "motion:page.layout")]
        first, last = any_page.ends(marks, 1.0, 2.0)
        self.assertAlmostEqual(first, .051)
        self.assertAlmostEqual(last, .091)

    def test_widgets_that_the_page_names_later_are_not_content(self):
        # The page is told in two turns: first one widget is missing, then three, then two.
        self.assertAlmostEqual(any_page.ends([turn(1.0, "widget1"), turn(1.01, "widget1,widget2,widget3"), turn(1.04, "widget2,widget3")], 1.0, 2.0)[0], .041)

    def test_what_was_there_at_once_has_its_content_with_the_first_picture(self):
        self.assertAlmostEqual(any_page.ends([turn(.9, "widget4"), turn(1.01, "-"), turn(1.02, "-")], 1.0, 2.0)[0], .011)

    def test_a_widget_that_never_comes_has_none(self):
        self.assertIsNone(any_page.ends([turn(1.0, "widget1"), turn(1.5, "widget1")], 1.0, 2.0)[0])
        self.assertEqual(any_page.ends([], 1.0, 2.0), (None, None))


class Work(unittest.TestCase):
    MARKS = [(1.30, 1.30, 0, 1, "make a sweep of 1 findings over 30048 hours, by the crew, from 5000 to 5250 ms"), (1.31, 1.31, 0, 1, "make a sweep of 2 findings over 30048 hours, by the crew, from 5000 to 5100 ms"),
             (1.40, 1.40, 0, 1, "make 3 charts, by the draws, from 5260 to 5380 ms"), (1.41, 1.43, 1, 3, "keep a feed"), (.5, .6, 1, 3, "keep a feed"), (1.0, 1.4, 1, 7, "room")]

    def test_a_piece_that_was_made_tells_its_own_times(self):
        work = any_page.work_of(self.MARKS, 1.0, 1.5)
        self.assertEqual(work["sweeps (crew)"], [.31, .35, 2, "a sweep of 1 findings over 30048 hours"])
        self.assertEqual(work["names and texts (keeper)"][:3], [.43, .02, 1])
        self.assertEqual(set(work), {"sweeps (crew)", "charts (draws)", "names and texts (keeper)"})

    def test_what_ended_last_and_was_long_holds_it_up(self):
        row = {"whole": .45, "work": any_page.work_of(self.MARKS, 1.0, 1.5)}
        self.assertEqual(any_page.held_up_by(row), "charts (draws)")   # the feed ended later, and is a twentieth of it
        self.assertEqual(any_page.held_up_by({"whole": .1, "work": {}}), "the drawing thread")
        self.assertEqual(any_page.held_up_by({"whole": None}), "never whole")

    def test_every_piece_of_a_campaign_has_a_kind(self):
        """The words of `Job.told` and `Made.told`: a new one would fall out of the table without a word."""
        told = (Path(any_page.ROOT) / "pkg/campaign/open/making.blood").read_text(encoding="utf-8")
        begin = told.index("pub fn Job.told")
        words = [line[line.index('"') + 1:line.rindex('"')] for line in told[begin:told.index("pub fn Missing.is_flying")].splitlines() if '"' in line and "let what" not in line]
        self.assertGreater(len(words), 9)
        self.assertEqual([one for one in words if any_page.kind_of(__import__("re").sub(r"\$\{[^}]*\}|\$\w+", "7", one)) is None], [])


class Pages(unittest.TestCase):
    def test_a_seed_gives_the_same_pages_again(self):
        self.assertEqual(any_page.by_chance(CATALOGUE, 3, 5, TAGS, SPAN), any_page.by_chance(CATALOGUE, 3, 8, TAGS, SPAN)[:5])
        self.assertNotEqual(any_page.by_chance(CATALOGUE, 3, 5, TAGS, SPAN), any_page.by_chance(CATALOGUE, 4, 5, TAGS, SPAN))

    def test_pages_by_chance_are_of_every_kind(self):
        pages = any_page.by_chance(CATALOGUE, 1, 60, TAGS, SPAN)
        placed = [one for _, widgets in pages for one in widgets]
        self.assertEqual({len(widgets) for _, widgets in pages} - set(range(1, 25)), set())
        self.assertTrue(10 < sum(any(one["view"]["kind"] == "map" for one in widgets) for _, widgets in pages) < 35)
        self.assertEqual({one["time"] if isinstance(one["time"], str) else next(iter(one["time"])) for one in placed}, {"Follow", "Campaign", "Pin", "Range"})
        ranges = [one["time"]["Range"] for one in placed if isinstance(one["time"], dict) and "Range" in one["time"]]
        self.assertEqual(min(one["to"] - one["from"] for one in ranges), 24)
        self.assertEqual(max(one["to"] - one["from"] for one in ranges), SPAN[1] - SPAN[0])
        self.assertTrue(all(SPAN[0] <= one["from"] <= one["to"] <= SPAN[1] for one in ranges))

    def test_only_values_that_the_program_offers(self):
        held = [one["options"] for _, widgets in any_page.by_chance(CATALOGUE, 2, 60, TAGS, SPAN) for one in widgets]
        self.assertEqual({one["by"]["Choice"] for one in held if one}, {"ships", "tons"})
        self.assertTrue(all(1 <= one["top"]["Count"] <= 30 for one in held if one))
        self.assertTrue(all(one["hidden"] == {"Rows": []} for one in held if one))
        self.assertEqual({str(one.get("axis")) for one in held if one}, {"None", "{'Choice': 'auto'}", "{'Choice': 'zero'}"})
        self.assertEqual({str(one.get("country_names")) for one in held if one}, {"None", "{'Toggle': True}", "{'Toggle': False}"})
        self.assertFalse(any("digits" in one for one in held))   # its default is the user's to say, and its kind isn't told

    def test_no_widget_lies_over_another_or_beside_the_page(self):
        from fractions import Fraction
        for seed in range(20):
            taken = []
            for cell in any_page.cells(24, random.Random(seed)):
                x, w = Fraction(cell["x"]), Fraction(cell["w"])
                self.assertLessEqual(x + w, 1)
                self.assertFalse(any(x < right and left < x + w and cell["y"] < low and high < cell["y"] + cell["h"] for left, right, high, low in taken))
                taken.append((x, x + w, cell["y"], cell["y"] + cell["h"]))

    def test_crowds_ask_for_one_kind(self):
        same, ways = any_page.crowds(CATALOGUE, "kind7/b", 1, TAGS, SPAN)
        self.assertEqual([len(same[1]), len(ways[1])], [24, 24])
        self.assertEqual({str({**one, "id": 0, "cell": 0}) for one in same[1]}.__len__(), 1)
        self.assertEqual({one["view"]["kind"] for one in ways[1]}, {"kind7"})
        self.assertGreater(len({str(one["options"]) for one in ways[1]}), 12)

    def test_backwards_is_the_same_sample_the_other_way_round(self):
        self.assertEqual(any_page.order(CATALOGUE, 5, 9), any_page.order(reversed(list(CATALOGUE)), 5, 9, True)[::-1])


class Begins(unittest.TestCase):
    def test_nothing_begins_while_somebody_has_the_computer(self):
        import tempfile
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "closed"
            any_page.begins_unless(None)
            any_page.begins_unless(file)
            file.write_text("version 29", encoding="utf-8")
            with self.assertRaisesRegex(journey.Refused, "version 29"):
                any_page.begins_unless(file)


class Rows(unittest.TestCase):
    def test_the_worst_of_two_orders_counts(self):
        def row(view, whole, **more):
            return {"do": "any", "view": view, "whole": whole, "first_content": whole, **more}
        flights = [[row("a/x", .3), row("a/y", .02, ready=True), row("b/x", .1)], [row("a/x", .01, ready=True), row("a/y", .4), row("b/x", None), {"do": "start"}]]
        self.assertEqual({one["view"]: one["whole"] for one in any_page.worst(flights)}, {"a/x": .3, "a/y": .4, "b/x": .1})
        said = any_page.table(any_page.worst(flights))
        self.assertIn("3 looks, 0 without an end", said)
        self.assertLess(said.index("a/y" + " " * 40), said.index("a/x" + " " * 40))

    def test_the_marks_join_the_row(self):
        marks = [*Work.MARKS, turn(1.01, "widget1"), turn(1.42, "-")]
        rows = any_page.told_by([{"do": "any", "view": "a/x", "since": 1.0, "word": .43, "picture": .44}], marks)
        self.assertAlmostEqual(rows[0]["whole"], .43)
        self.assertAlmostEqual(rows[0]["first_content"], .421)
        self.assertEqual(rows[0]["turn"], 1.0)


if __name__ == "__main__":
    unittest.main()
