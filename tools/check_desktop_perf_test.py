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


if __name__ == "__main__":
    unittest.main()
