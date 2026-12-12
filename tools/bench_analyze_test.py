"""Tests for tools/bench_analyze.py."""
import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench_analyze


class BenchAnalyzeTest(unittest.TestCase):
    def test_read_save_mods_text_and_binary(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            text_save = root / "modded.hoi4"
            text_save.write_text(
                'HOI4txt\nplayer="AAA"\nmods={\n\t"Synthetic Mod Alpha"\n\t"Synthetic Mod Beta"\n}\n',
                encoding="utf-8",
            )
            self.assertEqual(
                bench_analyze.read_save_mods(text_save),
                {"format": "text", "mods": ["Synthetic Mod Alpha", "Synthetic Mod Beta"]},
            )

            vanilla_save = root / "vanilla.hoi4"
            vanilla_save.write_text('HOI4txt\nplayer="GER"\n', encoding="utf-8")
            self.assertEqual(
                bench_analyze.read_save_mods(vanilla_save),
                {"format": "text", "mods": []},
            )

            bin_save = root / "binary.hoi4"
            bin_save.write_bytes(b"HOI4bin\x01\x02\x03\x04")
            self.assertEqual(
                bench_analyze.read_save_mods(bin_save),
                {"format": "binary", "mods": None},
            )

    def test_compare_runs_computes_noise_immune_deltas_and_skew_warning(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            base_dir = root / "base"
            rec_dir = root / "rec"
            base_dir.mkdir()
            rec_dir.mkdir()

            (base_dir / "bench_result.json").write_text(
                json.dumps(
                    {
                        "tag": "base",
                        "mode": "baseline",
                        "hours_advanced": 500,
                        "wall_sec": 25.0,
                        "hours_per_sec": 20.0,
                        "ms_per_hour_wall": 50.0,
                        "game_cpu_sec": 50.0,
                        "game_cores": 2.0,
                        "game_ms_per_hour": 100.0,
                        "rec_cpu_sec": 0.0,
                        "rec_cores": 0.0,
                        "rec_ms_per_hour": 0.0,
                        "sys_busy_cores": 4.0,
                        "other_sys_cores": 2.0,
                    }
                ),
                encoding="utf-8",
            )
            (rec_dir / "bench_result.json").write_text(
                json.dumps(
                    {
                        "tag": "rec",
                        "mode": "record",
                        "hours_advanced": 475,
                        "wall_sec": 25.0,
                        "hours_per_sec": 19.0,
                        "ms_per_hour_wall": 52.632,
                        "game_cpu_sec": 75.0,
                        "game_cores": 3.0,
                        "game_ms_per_hour": 157.895,
                        "rec_cpu_sec": 10.0,
                        "rec_cores": 0.4,
                        "rec_ms_per_hour": 21.053,
                        "sys_busy_cores": 8.4,
                        "other_sys_cores": 5.0,
                        "finalize_sec": 1.8,
                        "battleplan_mb": 25.0,
                    }
                ),
                encoding="utf-8",
            )
            (rec_dir / "status_start.json").write_text(
                json.dumps(
                    {
                        "hours": 100,
                        "dropped_frames": 0,
                        "capture": {"beside": 100, "held": 0, "beside_ns": 500_000_000, "writer_wait_ns": 100_000_000},
                        "collector_thread_cpu": {
                            "threads": [
                                {"role": "acquisition", "index": 0, "cycle_ns": 1_000_000_000, "user_ns": 1_000_000_000, "kernel_ns": 0}
                            ]
                        },
                    }
                ),
                encoding="utf-8",
            )
            (rec_dir / "status_end.json").write_text(
                json.dumps(
                    {
                        "hours": 600,
                        "dropped_frames": 0,
                        "callback_tail": {
                            "over_budget_total": 300,
                            "over_budget": [{"hour": 103, "held_ns": 17_000_000}] * 256,
                        },
                        "capture": {"placement": "beside the game", "beside": 600, "held": 0, "beside_ns": 3_500_000_000, "writer_wait_ns": 600_000_000},
                        "collector_thread_cpu": {
                            "threads": [
                                {"role": "acquisition", "index": 0, "cycle_ns": 25_000_000_000, "user_ns": 23_000_000_000, "kernel_ns": 2_000_000_000}
                            ]
                        },
                    }
                ),
                encoding="utf-8",
            )
            (rec_dir / "recorder_stdout.log").write_text(
                "finalize_s=1.234 replay_bytes=26214400 hours_saved=6\n"
                "gaps=0 damaged_segments=0\n"
                'Stop to save-ready: {"detach_s":0.3,"publication_s":0.01,"stop_to_save_ready_s":1.65}\n',
                encoding="utf-8",
            )

            report = bench_analyze.compare_runs(base_dir, rec_dir)
            self.assertAlmostEqual(report["wall_slowdown_pct"], 5.0, places=2)
            self.assertAlmostEqual(report["record_game_non_collector_ms_per_hour"], 107.37, places=2)
            self.assertAlmostEqual(report["game_cpu_delta_pct"], 7.37, places=2)
            self.assertAlmostEqual(report["writer_wait_ms_per_hour"], 1.0, places=3)
            self.assertAlmostEqual(report["writer_wait_pct_of_baseline_wall"], 2.0, places=2)
            self.assertAlmostEqual(report["collector_cores"], 0.96, places=2)
            self.assertAlmostEqual(report["finalize_internal_s"], 1.234, places=3)
            self.assertTrue(report["host_load_skew_warning"])
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                bench_analyze.summarize_dir(rec_dir)
            self.assertIn("300 total", output.getvalue())

            (rec_dir / "status_start.json").unlink()
            with self.assertRaises(FileNotFoundError):
                bench_analyze.compare_runs(base_dir, rec_dir)

    def test_missing_run_directory_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.assertEqual(
                bench_analyze.main(["--compare", str(root / "no_base"), str(root / "no_rec")]),
                1,
            )

    def test_record_mode_case_insensitive_requires_snapshots(self):
        with tempfile.TemporaryDirectory() as tmp:
            rec_dir = Path(tmp) / "rec"
            rec_dir.mkdir()
            (rec_dir / "bench_result.json").write_text(
                json.dumps(
                    {
                        "tag": "rec_caps",
                        "mode": "Record",
                        "hours_advanced": 100,
                        "wall_sec": 10.0,
                        "game_cpu_sec": 10.0,
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaises(FileNotFoundError):
                bench_analyze.load_run_metrics(rec_dir)
            self.assertEqual(bench_analyze.main([str(rec_dir)]), 1)

            (rec_dir / "status_start.json").write_text(json.dumps({}), encoding="utf-8")
            (rec_dir / "status_end.json").write_text(json.dumps({"hours": 100}), encoding="utf-8")
            with self.assertRaises(ValueError):
                bench_analyze.load_run_metrics(rec_dir)


if __name__ == "__main__":
    unittest.main()
