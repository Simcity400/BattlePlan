"""Tests for tools/perf.py: python tools/perf_test.py"""

import importlib.util
import json
import os
import tempfile
import unittest
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("perf", os.path.join(ROOT, "tools", "perf.py"))
perf = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(perf)

SCENARIO = {
    "schema": 1,
    "scenario": "sample-read",
    "package": "app-harness",
    "target": "performance",
    "test": "perf_sample_read",
    "fixture": {"generator": "sample", "version": 1, "countries": 3, "hours": 48},
    "placement": [{"key": 0, "view": "kind/one", "width": 10, "height": 10}, {"key": 1, "view": "kind/two", "width": 10, "height": 10}],
    "warm": {"hour": 5, "generation": 0},
    "play": {"frames": 3, "speed": 1440, "frame_rate": 60, "offset": 0.5},
    "metric": [{"name": "scene_patch", "unit": "bytes", "phase": "play", "reduction": "max-per-frame"}],
}


def frame(phase, ordinal, patch):
    counts = {} if patch is None else {"scene_patch": sum(patch)}
    placements = [{"key": key, "view": view, "scene_patch": value} for key, view, value in zip((0, 1), ("kind/one", "kind/two"), patch or (0, 0))]
    return {"record": "frame", "phase": phase, "ordinal": ordinal, "position": 5.5, "hour": 5, "counts": counts, "placements": placements, "reads": []}


def report(play, run="run-a", os_name="linux", profile="ci", scenario=SCENARIO, skip=None, twice=None):
    header = {"record": "header", "schema": 1, "scenario": scenario["scenario"], "fixture_hash": perf.fixture_hash(scenario), "run": run, "revision": "abc", "profile": profile, "os": os_name, "datasets": [{"instance": "army(count=owner)", "version": 2}]}
    records = [header, frame("warm", 0, (40, 50))]
    for ordinal, patch in enumerate(play):
        if ordinal != skip:
            records.append(frame("play", ordinal, patch))
        if ordinal == twice:
            records.append(frame("play", ordinal, patch))
    records.append({"record": "coverage", "complete": True, "frames": {"warm": 1, "play": len(play)}})
    return "".join(json.dumps(r) + "\n" for r in records)


PLAY = [(10, 20), (70, 30), (5, 5)]


class Budgets(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.path = Path(self.folder.name) / "budgets.toml"

    def tearDown(self):
        self.folder.cleanup()

    def accepted(self, play=PLAY, reason="first Linux ci baseline"):
        return perf.accept(SCENARIO, [report(play, run="one"), report(play, run="two")], reason, self.path)

    def compared(self, play, **given):
        parsed = perf.check_report(SCENARIO, perf.parse_report(report(play, **given)))
        return perf.compare_budget(SCENARIO, parsed, perf.load_budgets(self.path))

    def test_two_agreeing_reports_set_the_worst_frame_as_the_ceiling_and_it_compares_clean(self):
        self.assertEqual(self.accepted(), ["sample-read linux/ci play scene_patch max-per-frame: new ceiling 100 bytes"])
        (entry,) = perf.load_budgets(self.path)
        self.assertEqual((entry["ceiling"], entry["first"], entry["worst"], entry["datasets"]), (100, 100, 1, ["army(count=owner)@2"]))
        failures, lines = self.compared(PLAY)
        self.assertEqual(failures, [])
        self.assertIn("100 bytes at the ceiling 100, worst play frame 1 of 3 (placement 0 kind/one 70, placement 1 kind/two 30)", lines[0])

    def test_a_count_over_a_lower_ceiling_fails_naming_the_scenario_frame_and_owner(self):
        self.accepted(play=[(10, 20), (60, 30), (5, 5)])
        failures, _ = self.compared(PLAY)
        self.assertEqual(failures, ["sample-read linux/ci play scene_patch max-per-frame: 100 bytes is over the ceiling 90 at worst play frame 1 of 3 (placement 0 kind/one 70, placement 1 kind/two 30)"])

    def test_a_confirmed_lower_count_fails_until_its_ceiling_is_accepted_and_then_a_rise_fails(self):
        self.accepted()
        failures, _ = self.compared([(10, 20), (30, 30), (5, 5)])
        self.assertEqual(len(failures), 1)
        self.assertIn("ratchet update required: 60 bytes is under the ceiling 100", failures[0])
        self.assertEqual(self.accepted(play=[(10, 20), (30, 30), (5, 5)], reason="fewer marks"), ["sample-read linux/ci play scene_patch max-per-frame: ceiling 100 -> 60 bytes"])
        (entry,) = perf.load_budgets(self.path)
        self.assertEqual((entry["ceiling"], entry["first"], entry["reason"]), (60, 100, "fewer marks"))
        failures, _ = self.compared([(10, 20), (60, 30), (5, 5)])
        self.assertIn("90 bytes is over the ceiling 60", failures[0])

    def test_an_omitted_patch_count_fails_naming_its_frame(self):
        self.accepted()
        with self.assertRaisesRegex(perf.Refused, "sample-read: play frame 2 has no scene_patch count"):
            self.compared([(10, 20), (70, 30), None])

    def test_a_missing_or_doubled_frame_is_refused_by_ordinal(self):
        with self.assertRaisesRegex(perf.Refused, "play frame 1 is missing"):
            perf.check_report(SCENARIO, perf.parse_report(report(PLAY, skip=1)))
        with self.assertRaisesRegex(perf.Refused, "play frame 2 appears twice"):
            perf.parse_report(report(PLAY, twice=2))

    def test_a_report_without_its_coverage_summary_is_incomplete(self):
        text = "".join(line + "\n" for line in report(PLAY).splitlines()[:-1])
        with self.assertRaisesRegex(perf.Refused, "without its coverage summary"):
            perf.parse_report(text)

    def test_another_platform_or_profile_never_inherits_a_budget(self):
        self.accepted()
        for given in ({"os_name": "windows"}, {"profile": "dev"}):
            failures, _ = self.compared(PLAY, **given)
            self.assertEqual(len(failures), 1)
            self.assertIn("no budget", failures[0])

    def test_a_changed_definition_is_refused_rather_than_compared(self):
        self.accepted()
        changed = dict(SCENARIO, play=dict(SCENARIO["play"], frames=4))
        with self.assertRaisesRegex(perf.Refused, "another definition of the scenario"):
            perf.check_report(changed, perf.parse_report(report(PLAY)))
        parsed = perf.check_report(changed, perf.parse_report(report(PLAY + [(1, 1)], scenario=changed)))
        failures, _ = perf.compare_budget(changed, parsed, perf.load_budgets(self.path))
        self.assertIn("the budget was accepted for another definition", failures[0])

    def test_accept_refuses_one_run_twice_and_disagreeing_reports(self):
        with self.assertRaisesRegex(perf.Refused, "same run"):
            perf.accept(SCENARIO, [report(PLAY), report(PLAY)], "x", self.path)
        with self.assertRaisesRegex(perf.Refused, "play frame 1 scene_patch: 100 and 101"):
            perf.accept(SCENARIO, [report(PLAY, run="one"), report([(10, 20), (71, 30), (5, 5)], run="two")], "x", self.path)
        with self.assertRaisesRegex(perf.Refused, "two independently launched reports"):
            perf.accept(SCENARIO, [report(PLAY)], "x", self.path)
        self.assertFalse(self.path.exists())

    def test_comparing_leaves_the_budget_file_byte_for_byte_intact(self):
        self.accepted()
        before = self.path.read_bytes()
        self.compared([(1, 1), (1, 1), (1, 1)])
        self.compared(PLAY)
        self.assertEqual(self.path.read_bytes(), before)


class Scenarios(unittest.TestCase):
    def test_the_committed_scenarios_load_and_their_budgets_name_known_scenarios(self):
        names = sorted(path.stem for path in perf.SCENARIOS.glob("*.toml"))
        self.assertIn("engine-shared-read", names)
        for name in names:
            perf.load_scenario(name)
        for entry in perf.load_budgets():
            self.assertIn(entry["scenario"], names)
            self.assertEqual(entry["fixture"], perf.fixture_hash(perf.load_scenario(entry["scenario"])), f"{entry['scenario']} {entry['platform']}/{entry['profile']}")

    def test_the_profile_comes_from_the_executable_path(self):
        self.assertEqual(perf.profile_of(os.path.join("target", "ci", "deps", "performance-1a2b.exe")), "ci")
        self.assertEqual(perf.profile_of(os.path.join("target", "debug", "deps", "performance-1a2b")), "dev")
        self.assertIsNone(perf.profile_of("performance"))


if __name__ == "__main__":
    unittest.main()
