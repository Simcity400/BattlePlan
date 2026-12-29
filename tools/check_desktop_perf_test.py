"""Tests for tools/check-desktop-perf.py: python tools/check_desktop_perf_test.py"""

import copy
import importlib.util
import io
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("check_desktop_perf", ROOT / "tools" / "check-desktop-perf.py")
MOD = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MOD)


def sample_baseline():
    return {
        "schema": 2,
        "noise_pct": 0.10,
        "noise_spreads": 3.0,
        "mem_noise_pct": 0.05,
        "recording": {"size": "1920x1080", "sha256": "abc123", "pages_sha256": "fed987"},
        "operation": [
            {"name": "page_switch_first_a", "label": "Page switch (first)", "baseline_ms": 120.0, "spread_ms": 2.0, "target_ms": 50.0},
            {"name": "seek_warm_p50", "label": "Seek (warm p50)", "baseline_ms": 40.0, "spread_ms": 2.0, "target_ms": 50.0},
            {"name": "pan_p50", "label": "Chart pan (p50)", "baseline_ms": 1.0, "spread_ms": 0.02, "target_ms": 50.0},
        ],
        "memory": [
            {"name": "library_private_ws_mib", "label": "Memory: library Private WS", "baseline_mib": 60.0, "spread_mib": 0.5},
            {"name": "peak_private_ws_mib", "label": "Memory: peak Private WS", "baseline_mib": 320.0, "spread_mib": 4.0},
        ],
    }


def steady(values):
    return {name: (value, 0.0) for name, value in values.items()}


OPS = {"page_switch_first_a": 120.0, "seek_warm_p50": 40.0, "pan_p50": 1.0}
MEM = {"library_private_ws_mib": 60.0, "peak_private_ws_mib": 320.0}


class DesktopPerfGateTests(unittest.TestCase):
    def test_toml_round_trip(self):
        base = sample_baseline()
        text = MOD.format_toml(base)
        parsed = MOD.parse_baseline(text, "test.toml")
        self.assertEqual(parsed, base)

    def test_a_baseline_without_a_spread_or_under_the_old_schema_is_refused(self):
        old = sample_baseline()
        old["schema"] = 1
        with self.assertRaises(MOD.Refused):
            MOD.parse_baseline(MOD.format_toml(old), "old.toml")
        text = MOD.format_toml(sample_baseline()).replace("spread_ms = 0.02\n", "")
        with self.assertRaises(MOD.Refused):
            MOD.parse_baseline(text, "no-spread.toml")

    def test_ratchet_against_base_forbids_loosening_and_allows_tightening(self):
        base = sample_baseline()
        tighter = copy.deepcopy(base)
        tighter["operation"][0]["baseline_ms"] = 85.0
        tighter["memory"][0]["baseline_mib"] = 55.0
        self.assertEqual(MOD.check_ratchet_against_base(tighter, base), [])

        looser = copy.deepcopy(base)
        looser["operation"][0]["baseline_ms"] = 125.0
        looser["operation"][1]["spread_ms"] = 6.0
        looser["memory"][0]["baseline_mib"] = 65.0
        looser["noise_pct"] = 0.25
        failures = MOD.check_ratchet_against_base(looser, base)
        self.assertEqual(len(failures), 4, failures)
        self.assertTrue(any("page_switch_first_a" in f and "baseline_ms" in f for f in failures))
        self.assertTrue(any("seek_warm_p50" in f and "spread_ms" in f for f in failures), "a wider spread is a wider allowance")
        self.assertTrue(any("library_private_ws_mib" in f for f in failures))
        self.assertTrue(any("noise_pct" in f for f in failures))

        dropped = copy.deepcopy(base)
        dropped["operation"].pop()
        failures = MOD.check_ratchet_against_base(dropped, base)
        self.assertTrue(any("pan_p50" in f and "removed" in f for f in failures))

    def test_a_baseline_measured_on_another_recording_is_not_compared(self):
        base = sample_baseline()
        other = copy.deepcopy(base)
        other["recording"]["sha256"] = "def456"
        other["operation"][0]["baseline_ms"] = 400.0
        self.assertFalse(MOD.comparable(other, base))
        self.assertEqual(MOD.check_ratchet_against_base(other, base), [])
        self.assertEqual(MOD.check_ratchet_against_base(other, None), [])

    def test_evaluate_passes_within_noise_fails_regression_and_ratchets_down_when_faster(self):
        base = sample_baseline()
        mem_ok = steady({"library_private_ws_mib": 62.0, "peak_private_ws_mib": 330.0})
        regs, tight, rows, _ = MOD.evaluate_measurements(base, steady({"page_switch_first_a": 131.0, "seek_warm_p50": 45.0, "pan_p50": 1.09}), mem_ok)
        self.assertEqual(regs, [])
        self.assertEqual(tight, [])
        table = MOD.format_table(rows)
        self.assertIn("50 ms", table)
        self.assertIn("ON TARGET", table)
        self.assertIn("2.6x target", table)

        regs, _, _, _ = MOD.evaluate_measurements(base, steady({"page_switch_first_a": 133.0, "seek_warm_p50": 42.0, "pan_p50": 1.0}), mem_ok)
        self.assertEqual(len(regs), 1)
        self.assertIn("page_switch_first_a", regs[0])

        fast = {"page_switch_first_a": (80.0, 1.5), "seek_warm_p50": (42.0, 0.3), "pan_p50": (0.5, 0.01)}
        regs, tight, _, updated = MOD.evaluate_measurements(base, fast, mem_ok)
        self.assertEqual(regs, [])
        self.assertEqual(len(tight), 2, tight)
        by_name = {e["name"]: e for e in updated["operation"]}
        self.assertEqual((by_name["page_switch_first_a"]["baseline_ms"], by_name["page_switch_first_a"]["spread_ms"]), (80.0, 1.5), "a tightened baseline takes this run's narrower spread")
        self.assertEqual(MOD.check_ratchet_against_base(updated, base), [], "and is one the ratchet accepts")

        wider = {"page_switch_first_a": (80.0, 9.0), "seek_warm_p50": (40.0, 0.0), "pan_p50": (1.0, 0.0)}
        _, _, _, updated = MOD.evaluate_measurements(base, wider, mem_ok)
        self.assertEqual(updated["operation"][0]["spread_ms"], 2.0, "a wider spread seen while tightening never widens the allowance")
        self.assertEqual(MOD.check_ratchet_against_base(updated, base), [])
        self.assertEqual((by_name["seek_warm_p50"]["baseline_ms"], by_name["seek_warm_p50"]["spread_ms"]), (40.0, 2.0), "slightly slower within noise never loosens baseline")
        self.assertEqual(by_name["pan_p50"]["baseline_ms"], 0.5)

    def test_a_small_operation_is_judged_as_closely_as_a_large_one(self):
        base = sample_baseline()
        regs, _, _, _ = MOD.evaluate_measurements(base, steady({**OPS, "pan_p50": 1.2}), steady(MEM))
        self.assertEqual(len(regs), 1, "a 1 ms pan that takes 1.2 ms has regressed; no fixed allowance hides it")
        self.assertIn("pan_p50", regs[0])
        regs, tight, _, _ = MOD.evaluate_measurements(base, steady({**OPS, "pan_p50": 0.8}), steady(MEM))
        self.assertEqual((regs, len(tight)), ([], 1), "and one that takes 0.8 ms can tighten")

    def test_a_reading_on_its_allowed_figure_passes_at_the_stored_precision(self):
        base = sample_baseline()
        base["operation"][2].update(baseline_ms=0.84, spread_ms=0.09)
        regs, tight, rows, _ = MOD.evaluate_measurements(base, steady({**OPS, "pan_p50": 1.11}), steady(MEM))
        self.assertEqual((regs, tight), ([], []), MOD.format_table(rows))
        regs, tight, _, _ = MOD.evaluate_measurements(base, steady({**OPS, "pan_p50": 0.57}), steady(MEM))
        self.assertEqual((regs, tight), ([], []), "nor does one on its tighten figure tighten")

    def test_a_baseline_names_the_recording_it_was_measured_on(self):
        text = MOD.format_toml(sample_baseline()).replace('sha256 = "abc123"\n', "")
        with self.assertRaises(MOD.Refused):
            MOD.parse_baseline(text, "no-recording.toml")

    def test_the_gate_measures_its_own_pages_and_no_script_makes_a_map_before_its_timer(self):
        pages = MOD.gate_pages()
        self.assertEqual(len(set(pages)), 3, "a start page and two timed pages, so neither timed page is shown before its timer")
        steps = MOD.build_timing_script(Path("out"), Path("campaign.battleplan"), *pages)
        load = steps.index({"app": {"Load": "campaign.battleplan"}})
        self.assertEqual(steps[1:3], [{"app": {"Go": "Analytics"}}, {"app": {"Pages": {"Show": pages[0]}}}], "the app leaves the map it starts on before a recording is loaded")
        self.assertLess(steps.index({"measure": {"name": "recording_first_open"}}), load)
        to_map = [at for at, step in enumerate(steps) if step == {"app": {"Go": "Map"}}]
        timers = [steps.index({"measure": {"name": name}}) for name in ("map_load_cold", "map_reopen")]
        self.assertEqual(to_map, [at + 1 for at in timers], "each map is made by the step after its timer starts")
        self.assertEqual(MOD.build_repeat_script(Path("out"))[1], {"measure": {"name": "map_load_repeat"}})

    def test_a_run_that_did_not_picture_the_gate_s_pages_fully_built_is_refused(self):
        start, a, b = MOD.gate_pages()
        shown = lambda page, **states: {"done": True, "page": page, "states": {"picture": 20, **states}}
        good = {"steps": {"dashboard_load_cold": shown(a), "dashboard_page_switch_cold": shown(b), "dashboard_page_switch_warm": shown(a)}}
        MOD.check_pages(good, (start, a, b))
        elsewhere = {"steps": {**good["steps"], "dashboard_page_switch_cold": shown("army")}}
        with self.assertRaisesRegex(RuntimeError, "not the gate's"):
            MOD.check_pages(elsewhere, (start, a, b))
        unbuilt = {"steps": {**good["steps"], "dashboard_load_cold": shown(a, unavailable=2)}}
        with self.assertRaisesRegex(RuntimeError, "2 widget"):
            MOD.check_pages(unbuilt, (start, a, b))

    def test_a_baseline_rises_only_with_a_reason_stated_on_its_entry(self):
        base = sample_baseline()
        over = {"library_private_ws_mib": (90.0, 0.4), "peak_private_ws_mib": (320.0, 0.0)}
        regs, _, _, _ = MOD.evaluate_measurements(base, steady(OPS), over)
        self.assertEqual(len(regs), 1, "without a reason it is a regression")
        regs, tight, rows, updated = MOD.evaluate_measurements(base, steady(OPS), over, raising={"library_private_ws_mib": "the map stays parked"})
        self.assertEqual((regs, tight), ([], []))
        self.assertIn("RAISE", MOD.format_table(rows))
        raised = updated["memory"][0]
        self.assertEqual((raised["baseline_mib"], raised["spread_mib"], raised["raised"]), (90.0, 0.4, "the map stays parked"))
        written = MOD.parse_baseline(MOD.format_toml(updated), "raised.toml")
        self.assertEqual(written, updated, "the reason is written with the baseline")
        self.assertEqual(MOD.check_ratchet_against_base(written, base), [], "and the ratchet accepts a rise whose reason is newly stated")
        self.assertEqual(MOD.raises_against_base(written, base), [("library_private_ws_mib", 60.0, 90.0, "MiB", "the map stays parked")])

        again = copy.deepcopy(written)
        again["memory"][0]["baseline_mib"] = 120.0
        self.assertTrue(MOD.check_ratchet_against_base(again, written), "the same reason does not cover a second rise")
        silent = copy.deepcopy(base)
        silent["memory"][0]["baseline_mib"] = 90.0
        self.assertTrue(MOD.check_ratchet_against_base(silent, base))

        _, tight, _, lowered = MOD.evaluate_measurements(written, steady(OPS), {"library_private_ws_mib": (50.0, 0.1), "peak_private_ws_mib": (320.0, 0.0)})
        self.assertEqual(len(tight), 1)
        self.assertNotIn("raised", lowered["memory"][0], "a baseline that tightens again no longer carries the reason")

    def test_a_slower_timing_on_a_busier_host_than_the_baseline_s_is_not_judged(self):
        base = {**sample_baseline(), "host_busy": 0.30, "host_margin": 0.10}
        self.assertEqual(MOD.parse_baseline(MOD.format_toml(base), "host.toml"), base)
        self.assertIsNone(MOD.busier_host(base, [0.25, 0.38]), "within the margin the host is the same host")
        self.assertAlmostEqual(MOD.busier_host(base, [0.25, 0.65, None]), 0.35)
        self.assertIsNone(MOD.busier_host(sample_baseline(), [0.9]), "a baseline that names no host load judges every run")
        self.assertIsNone(MOD.busier_host(base, [None]))

    def test_noise_is_the_larger_of_the_share_and_the_measured_spread(self):
        self.assertEqual(MOD.noise(100.0, 1.0, 0.10, 3.0), 10.0)
        self.assertEqual(MOD.noise(1.0, 0.5, 0.10, 3.0), 1.5)
        self.assertEqual(MOD.reading([4.0, 1.0, 2.0]), (2.0, 1.5))
        self.assertEqual(MOD.reading([4.0, None, 2.0]), (None, 0.0), "a metric one trial lacks has no reading")

    def test_memory_is_ratcheted_with_no_ceiling(self):
        base = sample_baseline()
        regs, _, _, _ = MOD.evaluate_measurements(base, steady(OPS), steady({"library_private_ws_mib": 64.0, "peak_private_ws_mib": 320.0}))
        self.assertEqual(len(regs), 1)
        self.assertIn("library_private_ws_mib", regs[0])
        regs, tight, _, updated = MOD.evaluate_measurements(base, steady(OPS), {"library_private_ws_mib": (30.0, 0.2), "peak_private_ws_mib": (2000.0, 0.0)})
        self.assertTrue(any("peak_private_ws_mib" in r for r in regs), "a peak above its baseline fails whatever its size")
        self.assertEqual(len(tight), 1)
        self.assertEqual(updated["memory"][0], {"name": "library_private_ws_mib", "label": "Memory: library Private WS", "baseline_mib": 30.0, "spread_mib": 0.2})

    def test_evaluate_fails_on_timeout_or_missing_metric(self):
        base = sample_baseline()
        regs, _, _, _ = MOD.evaluate_measurements(base, {**steady(OPS), "page_switch_first_a": (None, 0.0)}, steady(MEM))
        self.assertEqual(len(regs), 1)
        self.assertIn("page_switch_first_a", regs[0])

    def test_extract_timing_metrics(self):
        measure = {
            "steps": {
                "recording_first_open": {"ms": 37410.0},
                "dashboard_load_cold": {"done": True, "picturedMs": 88.5, "memory": {"peakPrivateWorkingSetBytes": 200_000_000}},
                "dashboard_page_switch_cold": {"done": True, "picturedMs": 72.0, "memory": {"peakPrivateWorkingSetBytes": 210_000_000}},
                "dashboard_page_switch_warm": {"done": True, "picturedMs": 22.3, "memory": {"peakPrivateWorkingSetBytes": 215_000_000}},
                "dashboard_seeks": {"cold": {"p50": 31.2}, "warm": {"p50": 14.8}},
                "dashboard_play_cold": {"runs": [{"startMs": 18.4, "frameMs": {"p50": 5.1, "p95": 11.2}}]},
                "dashboard_play_warm": {"runs": [{"startMs": 12.1, "frameMs": {"p50": 4.2, "p95": 8.9}}]},
                "dashboard_drag_cold": {"sweeps": [{"presentMs": {"p50": 19.0}, "settledAfterMs": 20.0}, {"presentMs": {"p50": 18.0}, "settledAfterMs": 168.05}]},
                "dashboard_drag_warm": {"sweeps": [{"presentMs": {"p50": 11.5}, "settledAfterMs": 36.7}], "cpu": {"machineBusyOthers": 0.2}},
                "dashboard_interactions": {
                    "scroll": {"cold": {"p50": 8.1}, "warm": {"p50": 4.0}},
                    "zoom": {"cold": {"p50": 10.2}, "warm": {"p50": 5.3}},
                    "pan": {"cold": {"p50": 9.4}, "warm": {"p50": 4.8}},
                    "hover": {"cold": {"p50": 7.5}, "warm": {"p50": 3.2}},
                    "expand": {"coldMs": 26.4, "warmMs": 14.2},
                    "drill": {"coldMs": 29.8, "warmMs": 16.1, "drilled": True},
                },
                "map_load_cold": {"done": True, "picturedMs": 440.0, "memory": {"peakPrivateWorkingSetBytes": 620_000_000}},
                "map_seeks": {"cold": {"p50": 39.0}, "warm": {"p50": 12.0}},
                "map_drag_cold": {"sweeps": [{"presentMs": {"p50": 16.0}, "settledAfterMs": 1291.55}], "cpu": {"machineBusyOthers": 0.6}},
                "map_drag_warm": {"sweeps": [{"presentMs": {"p50": 9.0}, "settledAfterMs": 10423.12}], "cpu": {"machineBusyOthers": 0.4}},
                "map_storm_used": {"timedOut": 0, "perSecond": 0.4, "wallMs": {"p50": 150.0, "p95": 10161.2}, "changes": {}},
                "map_interactions": {
                    "zoom": {"cold": {"p50": 12.5}, "warm": {"p50": 6.0}},
                    "pan": {"cold": {"p50": 11.0}, "warm": {"p50": 5.5}},
                    "hover": {"cold": {"p50": 8.0}, "warm": {"p50": 4.1}},
                    "click": {"coldMs": 15.0, "warmMs": 7.2},
                },
                "dashboard_storm": {
                    "timedOut": 0,
                    "perSecond": 40.0,
                    "changes": {
                        "seek-near": {"wallMs": {"p50": 21.5, "p95": 30.25}},
                        "seek-far": {"wallMs": {"p50": 33.125, "p95": 44.0}},
                        "page": {"wallMs": {"p50": 8.5, "p95": 12.0}},
                    },
                },
                "map_storm": {
                    "timedOut": 0,
                    "perSecond": 20.0,
                    "changes": {"seek-near": {"wallMs": {"p50": 45.0, "p95": 46.0}}, "seek-far": {"wallMs": {"p50": 47.0, "p95": 90.0}}},
                },
                "analytics_return": {"done": True, "picturedMs": 51.0},
                "map_reopen": {"done": True, "picturedMs": 3900.0},
                "map_load_repeat": {"done": True, "picturedMs": 2100.0},
                "export_scrub": {
                    "jumpsSummary": {"p50": 35.0},
                    "warmJumpsSummary": {"p50": 14.0},
                    "drag": {"steps": 16, "distinctPreviewHoursDuringDrag": 8, "distinctShownHoursDuringDrag": 4, "settleAfterUpMs": 42.5, "frameMs": {"p50": 7.5}},
                },
            }
        }
        ops, peak = MOD.extract_timing_metrics(measure)
        drag = MOD.extract_export_drag(measure)
        self.assertEqual(drag, {"steps": 16, "preview_hours": 8, "shown_hours": 4, "settle_ms": 42.5})
        self.assertEqual(peak, 620_000_000)
        for name, _, _ in MOD.TIMING_OPERATIONS:
            self.assertIsNotNone(ops.get(name), f"missing extracted metric {name}")
        self.assertEqual(ops["recording_first_open"], 37410.0)
        self.assertEqual(ops["dashboard_load_cold"], 88.5)
        self.assertEqual(ops["dashboard_page_switch_warm"], 22.3)
        self.assertEqual(ops["dashboard_seek_cold_p50"], 31.2)
        self.assertEqual(ops["dashboard_scroll_cold_p50"], 8.1)
        self.assertEqual(ops["dashboard_zoom_cold_p50"], 10.2)
        self.assertEqual(ops["dashboard_pan_cold_p50"], 9.4)
        self.assertEqual(ops["dashboard_drag_cold_p50"], 19.0)
        self.assertEqual(ops["dashboard_drill_cold"], 29.8)
        self.assertEqual(ops["map_load_cold"], 440.0)
        self.assertEqual(ops["map_seek_cold_p50"], 39.0)
        self.assertEqual(ops["map_zoom_cold_p50"], 12.5)
        self.assertEqual(ops["map_pan_cold_p50"], 11.0)
        self.assertEqual(ops["map_drag_cold_p50"], 16.0)
        self.assertEqual(ops["map_click_cold"], 15.0)
        self.assertEqual(ops["export_preview_scrub_cold_p50"], 35.0)
        self.assertEqual(ops["export_preview_scrub_warm_p50"], 14.0)
        self.assertEqual(ops["export_preview_drag_frame_p50"], 7.5)
        self.assertEqual(ops["dashboard_storm_change"], 25.0, "the wall time of one change is the storm's seconds over its changes")
        self.assertEqual(ops["dashboard_storm_seek_far_p95"], 44.0)
        self.assertEqual(ops["map_storm_change"], 50.0)
        self.assertEqual(ops["map_reopen"], 3900.0)
        self.assertEqual(ops["map_load_repeat"], 2100.0)
        self.assertEqual(ops["dashboard_drag_settle"], 168.05, "the slowest sweep of the cold and warm drags")
        self.assertEqual(ops["map_drag_settle"], 10423.12)
        self.assertEqual(ops["map_storm_used_change"], 2500.0)
        self.assertEqual(ops["map_storm_used_p95"], 10161.2)
        self.assertEqual(MOD.host_busy(measure), 0.4)
        self.assertIn("40%", MOD.host_line([0.2, 0.4, None]))

    def test_a_storm_with_a_change_that_never_finished_has_no_reading(self):
        measure = {"steps": {"dashboard_storm": {"timedOut": 1, "perSecond": None, "changes": {"page": {"wallMs": {"p50": 8.5, "p95": 12.0}}}}}}
        ops, _ = MOD.extract_timing_metrics(measure)
        self.assertIsNone(ops["dashboard_storm_page_p50"], "the changes that finished never stand in for the one that did not")
        self.assertIsNone(ops["dashboard_storm_change"])

    def test_export_drag_fails_when_preview_is_starved_and_passes_when_multiple_hours_show(self):
        base = sample_baseline()
        ops_ok, mem_ok = steady(OPS), steady(MEM)

        regs_starved, _, rows_starved, _ = MOD.evaluate_measurements(
            base, ops_ok, mem_ok, export_drag={"preview_hours": 8, "shown_hours": 1}
        )
        self.assertTrue(any("export_preview_drag_shown_hours" in r and "starved" in r for r in regs_starved))
        self.assertIn("STARVED", MOD.format_table(rows_starved))

        regs_missing, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, export_drag={})
        self.assertTrue(any("export_preview_drag_shown_hours" in r for r in regs_missing))

        regs_ok, _, rows_ok, _ = MOD.evaluate_measurements(
            base, ops_ok, mem_ok, export_drag={"preview_hours": 8, "shown_hours": 3, "settle_ms": 42.5}
        )
        self.assertEqual(regs_ok, [])
        self.assertIn("3/8 hrs", MOD.format_table(rows_ok))
        self.assertIn("42.50 ms", MOD.format_table(rows_ok))

    def test_export_drag_fails_when_any_trial_stalls_after_mouse_up_though_hours_showed_during_it(self):
        base = sample_baseline()
        ops_ok, mem_ok = steady(OPS), steady(MEM)
        trial = lambda settle: MOD.extract_export_drag({"steps": {"export_scrub": {"drag": {"steps": 16, "distinctPreviewHoursDuringDrag": 8, "distinctShownHoursDuringDrag": 4, "settleAfterUpMs": settle}}}})
        self.assertIsNone(trial(None)["settle_ms"], "measure.rs writes null when the preview never settles before its timeout")
        self.assertIsNone(trial(float("inf"))["settle_ms"])
        self.assertIsNone(trial(True)["settle_ms"])

        settled = MOD.combine_export_drags([trial(40.0), trial(55.0)])
        self.assertEqual(settled, {"preview_hours": 8, "shown_hours": 4, "settle_ms": 55.0})
        shown = lambda hours: {"preview_hours": 16, "shown_hours": hours, "settle_ms": 100.0}
        self.assertEqual(MOD.combine_export_drags([shown(3), shown(1), shown(3)])["shown_hours"], 3, "the hours shown are the median trial's, as every reading is")
        self.assertEqual(MOD.combine_export_drags([shown(1), shown(3), shown(1)])["shown_hours"], 1)
        self.assertEqual(MOD.combine_export_drags([shown(3), shown(1)])["shown_hours"], 1, "of two trials, the lower")
        stalled = MOD.combine_export_drags([trial(40.0), trial(None)])
        self.assertEqual(stalled, {"preview_hours": 8, "shown_hours": 4, "settle_ms": None}, "one stalled trial fails the drag, never hidden by another that settled")

        regs, _, rows, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, export_drag=stalled)
        self.assertTrue(any("export_preview_drag_settle" in r for r in regs), regs)
        self.assertIn("TIMEOUT", MOD.format_table(rows))
        self.assertFalse(any("export_preview_drag_shown_hours" in r for r in regs), "the hours shown during the drag still pass on their own")

    def test_skips_plainly_when_gpu_or_recording_unavailable(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "desktop-baseline.toml"
            path.write_text(MOD.format_toml(sample_baseline()), encoding="utf-8")
            buf = io.StringIO()
            with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}, clear=False), redirect_stdout(buf):
                code = MOD.main(["--baseline", str(path)])
            self.assertEqual(code, 0)
            self.assertIn("not run here: timed release gate (", buf.getvalue())

            buf = io.StringIO()
            with redirect_stdout(buf):
                code = MOD.main(["--baseline", str(path), "--tree-only"])
            self.assertEqual(code, 0)
            self.assertIn("not run here: timed release gate (--tree-only)", buf.getvalue())

    def test_drag_with_one_previous_hour_picture_fails_and_names_frame_and_layer(self):
        base = sample_baseline()
        ops_ok, mem_ok = steady(OPS), steady(MEM)
        clean_frames = [{"frame": i, "askedHour": 100 + i, "shownHour": 100 + i, "layers": {"borders": 100 + i, "counters": 100 + i}} for i in range(188)]
        clean_measure = {
            "steps": {
                "map_drag_warm": {"sweeps": [{"presentMs": {"p50": 8.0}, "settledAfterMs": 10.0, "frames": clean_frames}]},
                "export_scrub": {"drag": {"steps": 16, "distinctPreviewHoursDuringDrag": 16, "distinctShownHoursDuringDrag": 16, "settleAfterUpMs": 12.0, "frames": clean_frames[:16]}},
            }
        }
        regs_ok, _, rows_ok, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.extract_drag_frames(clean_measure))
        self.assertEqual(regs_ok, [])
        self.assertIn("204 frames", MOD.format_table(rows_ok))

        # Plant one picture drawn for the previous hour on layer `counters` at frame 32.
        stale_frames = copy.deepcopy(clean_frames)
        stale_frames[32] = {"frame": 32, "askedHour": 132, "shownHour": 131, "layers": {"borders": 132, "counters": 131}}
        stale_measure = {"steps": {"map_drag_warm": {"sweeps": [{"presentMs": {"p50": 8.0}, "settledAfterMs": 10.0, "frames": stale_frames}]}}}
        regs_bad, _, rows_bad, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.extract_drag_frames(stale_measure))
        self.assertEqual(len(regs_bad), 1, regs_bad)
        self.assertIn("frame 32", regs_bad[0])
        self.assertIn("asked hour 132", regs_bad[0])
        self.assertIn("shown 131", regs_bad[0])
        self.assertIn("counters=131", regs_bad[0])
        self.assertIn("WRONG HOUR", MOD.format_table(rows_bad))

        # Even if shownHour claims 112, a single lagging layer fails naming that frame and layer.
        layer_only = copy.deepcopy(clean_frames)
        layer_only[12] = {"frame": 12, "askedHour": 112, "shownHour": 112, "layers": {"borders": 112, "counters": 111}}
        regs_layer, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.combine_drag_frames([
            MOD.extract_drag_frames(clean_measure),
            MOD.extract_drag_frames({"steps": {"map_drag_warm": {"sweeps": [{"frames": layer_only}]}}}),
        ]))
        self.assertEqual(len(regs_layer), 1, regs_layer)
        self.assertIn("trial 2", regs_layer[0])
        self.assertIn("frame 12", regs_layer[0])
        self.assertIn("counters=111", regs_layer[0])

        # An absent layer on one frame fails naming that frame and missing layer.
        absent = copy.deepcopy(clean_frames)
        absent[19] = {"frame": 19, "askedHour": 119, "shownHour": 119, "layers": {"borders": 119}}
        regs_absent, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.extract_drag_frames({"steps": {"map_drag_warm": {"sweeps": [{"frames": absent}]}}}))
        self.assertEqual(len(regs_absent), 1, regs_absent)
        self.assertIn("frame 19", regs_absent[0])
        self.assertIn("counters=missing", regs_absent[0])

        # Real Rust measure.rs aggregate sweeps (frames: int, exact, widgetFrames) and export aggregates pass when clean and fail when non-exact.
        agg_ok = {
            "steps": {
                "map_drag_cold": {"sweeps": [{"frames": 188, "widgetFrames": 188, "exact": 188, "blank": 0, "lagFramesUnknown": 0, "presentMs": {"p50": 10.0}, "settledAfterMs": 20.0}]},
                "export_scrub": {"drag": {"steps": 16, "distinctPreviewHoursDuringDrag": 8, "distinctShownHoursDuringDrag": 4, "finalTargetHour": 200, "finalShownHour": 200, "settleAfterUpMs": 42.5, "frameMs": {"p50": 7.5}}},
            }
        }
        regs_agg_ok, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.extract_drag_frames(agg_ok))
        self.assertEqual(regs_agg_ok, [], regs_agg_ok)

        agg_bad = copy.deepcopy(agg_ok)
        agg_bad["steps"]["map_drag_cold"]["sweeps"][0].update(exact=187, widgets=[{"widget": "factories", "exactShare": 0.99, "maxLagFrames": 1}])
        regs_agg_bad, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.extract_drag_frames(agg_bad))
        self.assertEqual(len(regs_agg_bad), 1, regs_agg_bad)
        self.assertIn("1 of 188 widget frames not at asked hour", regs_agg_bad[0])
        self.assertIn("factories", regs_agg_bad[0])

        # Bare frame counts, missing exact-hour evidence, null finalShownHour, and empty drag reports are all refused with 0 verified frames.
        bare_frames = {"steps": {"map_drag_cold": {"sweeps": [{"frames": 48, "presentMs": {"p50": 10.0}, "settledAfterMs": 20.0}]}}}
        bare_checked = MOD.combine_drag_frames([MOD.extract_drag_frames(bare_frames)])
        self.assertEqual(bare_checked["checked_frames"], 0)
        regs_bare, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=bare_checked)
        self.assertEqual(len(regs_bare), 1, regs_bare)
        self.assertIn("missing exact-hour drag evidence", regs_bare[0])

        for observed in (1, 47, 49):
            sweep = {"frames": 48, "widgetFrames": observed, "exact": observed, "blank": 0, "lagFramesUnknown": 0}
            report = {"steps": {"map_drag_warm": {"sweeps": [sweep]}}}
            result = MOD.combine_drag_frames([MOD.extract_drag_frames(report)])
            self.assertEqual(result["checked_frames"], 0)
            self.assertIn("widget observations", result["faults"][0])

        null_final = {"steps": {"export_scrub": {"drag": {"steps": 16, "finalTargetHour": 200, "finalShownHour": None}}}}
        null_checked = MOD.combine_drag_frames([MOD.extract_drag_frames(null_final)])
        self.assertEqual(null_checked["checked_frames"], 0)
        regs_null, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=null_checked)
        self.assertEqual(len(regs_null), 1, regs_null)
        self.assertIn("missing final drag hour evidence", regs_null[0])

        wrong_final = {"steps": {"export_scrub": {"drag": {"steps": 16, "finalTargetHour": 200, "finalShownHour": 199}}}}
        regs_wrong_final, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.extract_drag_frames(wrong_final))
        self.assertEqual(len(regs_wrong_final), 1, regs_wrong_final)
        self.assertIn("final target hour 200, shown 199", regs_wrong_final[0])

        regs_empty, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames={})
        self.assertEqual(len(regs_empty), 1, regs_empty)
        self.assertIn("no drag frame evidence verified", regs_empty[0])

        missing_measure = {"steps": {"map_drag_cold": {"sweeps": [{"presentMs": {"p50": 10.0}, "settledAfterMs": 20.0}]}}}
        regs_missing, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, drag_frames=MOD.extract_drag_frames(missing_measure))
        self.assertEqual(len(regs_missing), 1, regs_missing)
        self.assertIn("missing exact-hour drag evidence", regs_missing[0])

    def test_main_timed_pass_unpacks_memory_metrics_and_handles_aggregate_sweeps(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rec = root / "rec.battleplan"
            rec.write_bytes(b"rec")
            exe = root / "battleplan.exe"
            exe.write_bytes(b"exe")
            sha = MOD.sha256_of(rec)
            base = {
                "schema": 2, "noise_pct": 0.10, "noise_spreads": 3.0, "mem_noise_pct": 0.05,
                "recording": {"size": "1920x1080", "sha256": sha, "pages_sha256": "pages-sha"},
                "operation": [{"name": name, "label": label, "baseline_ms": 10.0, "spread_ms": 1.0, "target_ms": target} for name, label, target in MOD.TIMING_OPERATIONS],
                "memory": [{"name": name, "label": label, "baseline_mib": 100.0, "spread_mib": 1.0} for name, label in MOD.MEMORY_METRICS],
            }
            base_path = root / "baseline.toml"
            base_path.write_text(MOD.format_toml(base), encoding="utf-8")
            fake_measure = {
                "gpu": {"name": "TestGPU", "deviceType": "DiscreteGpu", "backend": "Vulkan"},
                "steps": {
                    "map_drag_cold": {"sweeps": [{"frames": 188, "widgetFrames": 188, "exact": 188, "blank": 0, "lagFramesUnknown": 0, "presentMs": {"p50": 10.0}, "settledAfterMs": 10.0}]},
                    "export_scrub": {"drag": {"steps": 16, "distinctPreviewHoursDuringDrag": 8, "distinctShownHoursDuringDrag": 4, "finalTargetHour": 200, "finalShownHour": 200, "settleAfterUpMs": 10.0, "frameMs": {"p50": 10.0}}},
                },
            }
            fake_ops = {name: 10.0 for name, _, _ in MOD.TIMING_OPERATIONS}
            fake_mem = {name: 100.0 for name, _ in MOD.MEMORY_METRICS if name != "peak_private_ws_mib"}
            buf = io.StringIO()
            with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": ""}, clear=False), \
                 mock.patch.object(MOD, "gate_pages", return_value=("start", "a", "b")), \
                 mock.patch.object(MOD, "pages_digest", return_value="pages-sha"), \
                 mock.patch.object(MOD, "resolve_game_folders", return_value=(None, None)), \
                 mock.patch.object(MOD, "run_timing_pass", return_value=fake_measure), \
                 mock.patch.object(MOD, "extract_timing_metrics", return_value=(fake_ops, 100 * MOD.MIB)), \
                 mock.patch.object(MOD, "run_memory_pass", return_value=(fake_mem, 100 * MOD.MIB)), \
                 redirect_stdout(buf):
                code = MOD.main(["--exe", str(exe), "--recording", str(rec), "--baseline", str(base_path), "--trials", "1"])
            self.assertEqual(code, 0, buf.getvalue())

    def test_t134_map_click_withheld_window_and_unfinished_first_open_fail(self):
        base = sample_baseline()
        ops_ok, mem_ok = steady(OPS), steady(MEM)
        # Map click that withholds its window fails both extraction and gate evaluation.
        withheld = {"steps": {"map_interactions": {"click": {"coldMs": 12.0, "warmMs": 8.0, "coldOpened": False, "warmOpened": True, "opened": False}}}}
        ops_w, _ = MOD.extract_timing_metrics(withheld)
        self.assertIsNone(ops_w["map_click_cold"])
        self.assertIsNone(ops_w["map_click_warm"])
        click_status = MOD.combine_map_clicks([MOD.extract_map_click(withheld)])
        regs, _, rows, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, map_click=click_status)
        self.assertEqual(len(regs), 1, regs)
        self.assertIn("map_click_window", regs[0])
        self.assertIn("NO WINDOW", MOD.format_table(rows))
        # Healthy click that opens a window passes.
        opened = {"steps": {"map_interactions": {"click": {"coldMs": 12.0, "warmMs": 8.0, "coldOpened": True, "warmOpened": True, "opened": True}}}}
        ops_o, _ = MOD.extract_timing_metrics(opened)
        self.assertEqual((ops_o["map_click_cold"], ops_o["map_click_warm"]), (12.0, 8.0))
        regs_ok, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, map_click=MOD.combine_map_clicks([MOD.extract_map_click(opened)]))
        self.assertEqual(regs_ok, [])
        # First open that did not reach content ready (done=False or pending>0) is refused.
        for bad in ({"ms": 15.0, "done": False}, {"ms": 15.0, "pending": 2}, {"picturedMs": 15.0, "done": False}):
            ops_bad, _ = MOD.extract_timing_metrics({"steps": {"recording_first_open": bad}})
            self.assertIsNone(ops_bad["recording_first_open"], bad)
        ops_good, _ = MOD.extract_timing_metrics({"steps": {"recording_first_open": {"picturedMs": 420.0, "done": True, "pending": 0}}})
        self.assertEqual(ops_good["recording_first_open"], 420.0)

    def test_t138_mislabeled_percentiles_timeouts_failed_drill_and_true_peak_memory(self):
        bad_measure = {
            "steps": {
                "dashboard_seeks": {"cold": {"p50": 10.0, "timedOut": 1}, "warm": {"p50": 10.0, "p95": 15.0, "timedOut": 0}},
                "dashboard_play_warm": {"runs": [{"startMs": 5.0, "frameMs": {"p50": 12.0, "p95": 4.0, "max": 3.0}}]},
                "dashboard_interactions": {"drill": {"coldMs": 10.0, "warmMs": 8.0, "drilled": False}},
                "export_scrub": {"jumpsSummary": {"p50": 20.0, "timedOut": 2}, "warmJumpsSummary": {"p50": 10.0, "p95": 12.0}},
            }
        }
        ops_bad, _ = MOD.extract_timing_metrics(bad_measure)
        self.assertIsNone(ops_bad["dashboard_seek_cold_p50"])
        self.assertEqual(ops_bad["dashboard_seek_warm_p50"], 10.0)
        self.assertIsNone(ops_bad["dashboard_play_frame_p50"])
        self.assertIsNone(ops_bad["dashboard_play_frame_p95"])
        self.assertIsNone(ops_bad["dashboard_drill_cold"])
        self.assertIsNone(ops_bad["dashboard_drill_warm"])
        self.assertIsNone(ops_bad["export_preview_scrub_cold_p50"])
        self.assertEqual(ops_bad["export_preview_scrub_warm_p50"], 10.0)
        # True maximum across trials for peak memory metrics instead of median.
        self.assertEqual(MOD.peak_reading([100.0, 102.0, 350.0])[0], 350.0)
        self.assertIsNone(MOD.peak_reading([100.0, None, 350.0])[0])
        # summarize_trials unpacks TIMING_OPERATIONS (triples) and MEMORY_METRICS (pairs) without crashing
        # and uses true peak across trials for peak_private_ws_mib.
        ops_trials = [{name: 10.0 + i for name, _, _ in MOD.TIMING_OPERATIONS} for i in range(3)]
        mem_trials = [{name: (500.0 if name == "peak_private_ws_mib" and i == 0 else 100.0 + i) for name, _ in MOD.MEMORY_METRICS} for i in range(3)]
        m_ops, m_mem, _, _, _ = MOD.summarize_trials(ops_trials, mem_trials, [], [], [])
        self.assertEqual(len(m_ops), len(MOD.TIMING_OPERATIONS))
        self.assertEqual(len(m_mem), len(MOD.MEMORY_METRICS))
        self.assertEqual(m_mem["peak_private_ws_mib"][0], 500.0)
        self.assertEqual(m_mem["library_private_ws_mib"][0], 101.0)


if __name__ == "__main__":
    unittest.main()
