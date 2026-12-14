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
        "schema": 1,
        "target_ms": 50.0,
        "noise_pct": 0.20,
        "noise_ms": 5.0,
        "tighten_pct": 0.15,
        "tighten_ms": 3.0,
        "mem_noise_pct": 0.10,
        "mem_noise_mib": 15.0,
        "mem_tighten_pct": 0.10,
        "mem_tighten_mib": 10.0,
        "peak_private_ws_bytes": 1_000_000_000,
        "recording": {"page_a": "economy", "page_b": "army", "size": "1920x1080", "sha256": "abc123"},
        "operation": [
            {"name": "page_switch_first_a", "label": "Page switch (first)", "baseline_ms": 120.0, "target_ms": 50.0},
            {"name": "seek_warm_p50", "label": "Seek (warm p50)", "baseline_ms": 40.0, "target_ms": 50.0},
            {"name": "hover_p50", "label": "Hover tooltip (p50)", "baseline_ms": 10.0, "target_ms": 50.0},
        ],
        "memory": [
            {"name": "library_private_ws_mib", "label": "Memory: library Private WS", "baseline_mib": 60.0, "ceiling_mib": 100.0},
            {"name": "peak_private_ws_mib", "label": "Memory: peak Private WS", "baseline_mib": 320.0, "ceiling_mib": 953.6},
        ],
    }


class DesktopPerfGateTests(unittest.TestCase):
    def test_toml_round_trip(self):
        base = sample_baseline()
        text = MOD.format_toml(base)
        parsed = MOD.parse_baseline(text, "test.toml")
        self.assertEqual(parsed, base)

    def test_memory_over_adr_1431_ceiling_fails_once_on_target_and_ratchets_when_above(self):
        base = sample_baseline()
        ops_ok = {"page_switch_first_a": 120.0, "seek_warm_p50": 40.0, "hover_p50": 10.0}
        mem_over = {"library_private_ws_mib": 105.0, "peak_private_ws_mib": 320.0}
        regs, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_over, 320 * MOD.MIB)
        self.assertTrue(any("library_private_ws_mib" in r and "ADR 1431" in r for r in regs))

        above = sample_baseline()
        above["memory"][1]["baseline_mib"] = 1020.0
        parsed = MOD.parse_baseline(MOD.format_toml(above), "above.toml")
        regs_ok, _, rows, _ = MOD.evaluate_measurements(parsed, ops_ok, {"library_private_ws_mib": 60.0, "peak_private_ws_mib": 1030.0}, 1030 * MOD.MIB)
        self.assertEqual(regs_ok, [])
        self.assertIn("over ADR 1431", MOD.format_table(rows))
        regs_bad, _, _, _ = MOD.evaluate_measurements(parsed, ops_ok, {"library_private_ws_mib": 60.0, "peak_private_ws_mib": 1150.0}, 1150 * MOD.MIB)
        self.assertTrue(any("peak_private_ws_mib" in r for r in regs_bad))

    def test_ratchet_against_base_forbids_loosening_and_allows_tightening(self):
        base = sample_baseline()
        tighter = copy.deepcopy(base)
        tighter["operation"][0]["baseline_ms"] = 85.0
        tighter["memory"][0]["baseline_mib"] = 55.0
        self.assertEqual(MOD.check_ratchet_against_base(tighter, base), [])

        looser = copy.deepcopy(base)
        looser["operation"][0]["baseline_ms"] = 125.0
        looser["memory"][0]["baseline_mib"] = 65.0
        looser["noise_pct"] = 0.25
        failures = MOD.check_ratchet_against_base(looser, base)
        self.assertEqual(len(failures), 3, failures)
        self.assertTrue(any("page_switch_first_a" in f for f in failures))
        self.assertTrue(any("library_private_ws_mib" in f for f in failures))
        self.assertTrue(any("noise_pct" in f for f in failures))

        dropped = copy.deepcopy(base)
        dropped["operation"].pop()
        failures = MOD.check_ratchet_against_base(dropped, base)
        self.assertTrue(any("hover_p50" in f and "removed" in f for f in failures))

    def test_evaluate_passes_within_noise_fails_regression_and_ratchets_down_when_faster(self):
        base = sample_baseline()
        ops_ok = {"page_switch_first_a": 135.0, "seek_warm_p50": 46.0, "hover_p50": 13.0}
        mem_ok = {"library_private_ws_mib": 68.0, "peak_private_ws_mib": 340.0}
        regs, tight, rows, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, 340 * MOD.MIB)
        self.assertEqual(regs, [])
        self.assertEqual(tight, [])
        table = MOD.format_table(rows)
        self.assertIn("50 ms", table)
        self.assertIn("ON TARGET", table)

        ops_reg = {"page_switch_first_a": 150.0, "seek_warm_p50": 42.0, "hover_p50": 11.0}
        regs, _, _, _ = MOD.evaluate_measurements(base, ops_reg, mem_ok, 340 * MOD.MIB)
        self.assertEqual(len(regs), 1)
        self.assertIn("page_switch_first_a", regs[0])

        regs, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, 1_050_000_000)
        self.assertTrue(any("peak_private_ws_bytes" in r for r in regs))

        ops_fast = {"page_switch_first_a": 80.0, "seek_warm_p50": 42.0, "hover_p50": 6.0}
        regs, tight, _, updated = MOD.evaluate_measurements(base, ops_fast, mem_ok, 340 * MOD.MIB)
        self.assertEqual(regs, [])
        self.assertEqual(len(tight), 2, tight)
        by_name = {e["name"]: e["baseline_ms"] for e in updated["operation"]}
        self.assertEqual(by_name["page_switch_first_a"], 80.0)
        self.assertEqual(by_name["seek_warm_p50"], 40.0, "slightly slower within noise never loosens baseline")
        self.assertEqual(by_name["hover_p50"], 6.0)

    def test_evaluate_fails_on_timeout_or_missing_metric(self):
        base = sample_baseline()
        ops = {"page_switch_first_a": None, "seek_warm_p50": 40.0, "hover_p50": 10.0}
        mem = {"library_private_ws_mib": 60.0, "peak_private_ws_mib": 320.0}
        regs, _, _, _ = MOD.evaluate_measurements(base, ops, mem, 320 * MOD.MIB)
        self.assertEqual(len(regs), 1)
        self.assertIn("page_switch_first_a", regs[0])

    def test_extract_timing_metrics(self):
        measure = {
            "steps": {
                "dashboard_load_cold": {"done": True, "picturedMs": 88.5, "memory": {"peakPrivateWorkingSetBytes": 200_000_000}},
                "dashboard_page_switch_cold": {"done": True, "picturedMs": 72.0, "memory": {"peakPrivateWorkingSetBytes": 210_000_000}},
                "dashboard_page_switch_warm": {"done": True, "picturedMs": 22.3, "memory": {"peakPrivateWorkingSetBytes": 215_000_000}},
                "dashboard_seeks": {"cold": {"p50": 31.2}, "warm": {"p50": 14.8}},
                "dashboard_play_cold": {"runs": [{"startMs": 18.4, "frameMs": {"p50": 5.1, "p95": 11.2}}]},
                "dashboard_play_warm": {"runs": [{"startMs": 12.1, "frameMs": {"p50": 4.2, "p95": 8.9}}]},
                "dashboard_drag_cold": {"sweeps": [{"presentMs": {"p50": 19.0}}]},
                "dashboard_drag_warm": {"sweeps": [{"presentMs": {"p50": 11.5}}]},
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
                "map_drag_cold": {"sweeps": [{"presentMs": {"p50": 16.0}}]},
                "map_drag_warm": {"sweeps": [{"presentMs": {"p50": 9.0}}]},
                "map_interactions": {
                    "zoom": {"cold": {"p50": 12.5}, "warm": {"p50": 6.0}},
                    "pan": {"cold": {"p50": 11.0}, "warm": {"p50": 5.5}},
                    "hover": {"cold": {"p50": 8.0}, "warm": {"p50": 4.1}},
                    "click": {"coldMs": 15.0, "warmMs": 7.2},
                },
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

    def test_export_drag_fails_when_preview_is_starved_and_passes_when_multiple_hours_show(self):
        base = sample_baseline()
        ops_ok = {"page_switch_first_a": 120.0, "seek_warm_p50": 40.0, "hover_p50": 10.0}
        mem_ok = {"library_private_ws_mib": 60.0, "peak_private_ws_mib": 320.0}

        regs_starved, _, rows_starved, _ = MOD.evaluate_measurements(
            base, ops_ok, mem_ok, 320 * MOD.MIB, export_drag={"preview_hours": 8, "shown_hours": 1}
        )
        self.assertTrue(any("export_preview_drag_shown_hours" in r and "starved" in r for r in regs_starved))
        self.assertIn("STARVED", MOD.format_table(rows_starved))

        regs_missing, _, _, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, 320 * MOD.MIB, export_drag={})
        self.assertTrue(any("export_preview_drag_shown_hours" in r for r in regs_missing))

        regs_ok, _, rows_ok, _ = MOD.evaluate_measurements(
            base, ops_ok, mem_ok, 320 * MOD.MIB, export_drag={"preview_hours": 8, "shown_hours": 3, "settle_ms": 42.5}
        )
        self.assertEqual(regs_ok, [])
        self.assertIn("3/8 hrs", MOD.format_table(rows_ok))
        self.assertIn("42.50 ms", MOD.format_table(rows_ok))

    def test_export_drag_fails_when_any_trial_stalls_after_mouse_up_though_hours_showed_during_it(self):
        base = sample_baseline()
        ops_ok = {"page_switch_first_a": 120.0, "seek_warm_p50": 40.0, "hover_p50": 10.0}
        mem_ok = {"library_private_ws_mib": 60.0, "peak_private_ws_mib": 320.0}
        trial = lambda settle: MOD.extract_export_drag({"steps": {"export_scrub": {"drag": {"steps": 16, "distinctPreviewHoursDuringDrag": 8, "distinctShownHoursDuringDrag": 4, "settleAfterUpMs": settle}}}})
        self.assertIsNone(trial(None)["settle_ms"], "measure.rs writes null when the preview never settles before its timeout")
        self.assertIsNone(trial(float("inf"))["settle_ms"])
        self.assertIsNone(trial(True)["settle_ms"])

        settled = MOD.combine_export_drags([trial(40.0), trial(55.0)])
        self.assertEqual(settled, {"preview_hours": 8, "shown_hours": 4, "settle_ms": 55.0})
        stalled = MOD.combine_export_drags([trial(40.0), trial(None)])
        self.assertEqual(stalled, {"preview_hours": 8, "shown_hours": 4, "settle_ms": None}, "one stalled trial fails the drag, never hidden by another that settled")

        regs, _, rows, _ = MOD.evaluate_measurements(base, ops_ok, mem_ok, 320 * MOD.MIB, export_drag=stalled)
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
