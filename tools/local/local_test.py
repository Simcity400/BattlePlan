"""Tests for the shared pieces of tools/dev.py: python tools/local/local_test.py"""

import json
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import machine
import perflog
import record
import recordings
import scratch
import stats
import threads


class Stats(unittest.TestCase):
    def test_a_spread_leaves_unrecorded_figures_out_rather_than_counting_them_as_zero(self):
        summary = stats.spread([10.0, None, 12.0, 8.0])
        self.assertEqual((summary["median"], summary["min"], summary["max"], summary["n"]), (10.0, 8.0, 12.0, 3))
        self.assertAlmostEqual(summary["spreadPercent"], 40.0)
        self.assertTrue(stats.wide(summary))
        self.assertEqual(stats.spread([None])["n"], 0)
        self.assertEqual(stats.fmt_spread(stats.spread([None])), "not recorded")

    def test_one_run_or_a_tight_spread_is_not_wide(self):
        self.assertFalse(stats.wide(stats.spread([5.0])))
        self.assertFalse(stats.wide(stats.spread([10.0, 11.0])))
        self.assertIsNone(stats.spread([0.0, 0.0])["spreadPercent"])

    def test_the_schedule_alternates_abba_so_drift_falls_on_both_arms(self):
        self.assertEqual(stats.schedule(["A", "B"], 3), [(1, "A"), (1, "B"), (2, "B"), (2, "A"), (3, "A"), (3, "B")])
        with self.assertRaises(ValueError):
            stats.schedule(["A", "B"], 0)

    def test_paired_differences_use_only_repeats_both_arms_recorded(self):
        self.assertEqual(stats.paired({1: 10.0, 2: 12.0, 3: None}, {1: 11.0, 2: 9.0, 3: 4.0, 4: 1.0}), {1: 1.0, 2: -3.0})
        self.assertEqual(stats.median([1.0, -3.0]), -1.0)

    def test_a_paired_percentage_uses_each_pairs_own_base(self):
        self.assertEqual(stats.paired_percent({1: 10.0, 2: 100.0, 3: 100.0}, {1: 20.0, 2: None}), {1: 100.0})
        self.assertEqual(stats.paired_percent({1: 0.0, 2: 4.0}, {1: 1.0, 2: 3.0}), {2: -25.0})


class Record(unittest.TestCase):
    def test_a_run_is_written_beside_its_artifacts_and_appended_to_the_ledger(self):
        with tempfile.TemporaryDirectory() as folder:
            run = record.new("measure", "game score/default", work={"perHour": {"rendererMain": 1.5}}, accepted=True, loaded=True)
            written = record.write(folder, run)
            self.assertEqual(json.loads((written / "record.json").read_text(encoding="utf-8"))["id"], run["id"])
            self.assertNotIn("/", run["id"])
            record.write(folder, record.new("run", "smoke", accepted=False))
            with open(Path(folder) / record.LEDGER, "a", encoding="utf-8") as ledger:
                ledger.write('{"cut')
            record.write(folder, record.new("build", "after the cut"))
            found = record.read(folder)
            self.assertEqual(found[-1]["label"], "after the cut")
            found = found[:-1]
            self.assertEqual([entry["task"] for entry in found], ["measure", "run"])
            self.assertEqual(list(found[0])[:4], ["schema", "id", "task", "label"])
            table = record.table(found)
            self.assertIn("accepted, loaded", table)
            self.assertIn("refused", table)
            self.assertIn("not recorded", table.splitlines()[3])

    def test_the_results_folder_comes_from_the_argument_or_the_environment_and_has_no_default(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertEqual(record.results_dir(None, {record.RESULTS_ENV: folder}), Path(folder).resolve())
            with self.assertRaises(ValueError):
                record.results_dir(None, {})


class Scratch(unittest.TestCase):
    def test_scratch_refuses_the_repository_and_the_users_battleplan_data(self):
        with tempfile.TemporaryDirectory() as local:
            env = {"LOCALAPPDATA": local}
            for bad in (scratch.ROOT, scratch.ROOT / "captures", Path(local) / "BattlePlan" / "captures", Path(local)):
                with self.assertRaises(ValueError):
                    scratch.check(bad, env)
            with self.assertRaises(ValueError):
                scratch.check(Path(scratch.ROOT.anchor), env)
            with self.assertRaises(ValueError):
                scratch.root(None, env)
            self.assertEqual(scratch.check(Path(local).parent / "elsewhere", env), Path(local).parent / "elsewhere")
            profile = {"USERPROFILE": local, "BATTLEPLAN_GAME_DIR": str(Path(local) / "game")}
            for bad in (Path(local) / "Documents" / "Paradox Interactive" / "Hearts of Iron IV" / "save games", Path(local) / "game" / "x"):
                with self.assertRaises(ValueError):
                    scratch.check(bad, profile)

    def test_a_junction_on_the_way_into_protected_data_is_seen_through(self):
        with tempfile.TemporaryDirectory() as base:
            real = Path(base) / "real"
            (real / "BattlePlan" / "captures").mkdir(parents=True)
            link = Path(base) / "link"
            if os.name == "nt":
                import _winapi
                _winapi.CreateJunction(str(real), str(link))
            else:
                os.symlink(real, link)
            with self.assertRaises(ValueError):
                scratch.check(link / "BattlePlan" / "captures", {"LOCALAPPDATA": str(real)})
            work = Path(base) / "work"
            work.mkdir()
            self.assertEqual(scratch.within(work / "b", work), work / "b")
            for outside in (work, Path(base) / "other", work / ".." / "other"):
                with self.assertRaises(ValueError):
                    scratch.within(outside, work)

    def test_clean_removes_read_only_and_hidden_files_and_never_follows_a_link_out(self):
        with tempfile.TemporaryDirectory() as base:
            outside = Path(base) / "outside"
            outside.mkdir()
            (outside / "keep.txt").write_text("the user's", encoding="utf-8")
            work = Path(base) / "work"
            nested = work / "a" / ".git" / "objects"
            nested.mkdir(parents=True)
            locked = nested / "pack"
            locked.write_bytes(b"x" * 100)
            os.chmod(locked, stat.S_IREAD)
            if os.name == "nt":
                import ctypes
                import _winapi
                ctypes.windll.kernel32.SetFileAttributesW(str(work / "a" / ".git"), 0x2 | 0x1)
                _winapi.CreateJunction(str(outside), str(work / "a" / "linked"))
            else:
                os.symlink(outside, work / "a" / "linked")
            self.assertEqual(scratch.size(work), (100, 2))
            left, files, failures = scratch.clean(work, {})
            self.assertEqual((left, files, failures), (0, 0, []))
            self.assertFalse(work.exists())
            self.assertEqual((outside / "keep.txt").read_text(encoding="utf-8"), "the user's")


class Recordings(unittest.TestCase):
    def test_a_recording_is_copied_once_hashed_and_a_changed_copy_is_refused(self):
        with tempfile.TemporaryDirectory() as base:
            source = Path(base) / "campaign.battleplan"
            source.write_bytes(b"recording bytes")
            work = Path(base) / "scratch"
            with self.assertRaises(ValueError):
                recordings.add(work, source, "vanilla", expect="0" * 64)
            entry = recordings.add(work, source, "vanilla")
            self.assertEqual(entry["sha256"], recordings.sha256(source))
            self.assertEqual(recordings.add(work, source, "vanilla"), entry)
            self.assertEqual(recordings.get(work, "vanilla")["sha256"], entry["sha256"])
            self.assertTrue(all(found["ok"] for found in recordings.verify(work)))
            copy = recordings.folder(work) / "vanilla.battleplan"
            copy.write_bytes(b"recording bytez!")
            with self.assertRaises(ValueError):
                recordings.get(work, "vanilla")
            with self.assertRaises(ValueError):
                recordings.get(work, "dawn")
            for bad in ("../vanilla", str(Path(base) / "x"), "a/b", ".", "nul", "COM1.part", "trailing "):
                with self.assertRaises(ValueError):
                    recordings.add(work, source, bad)
            own = recordings.add(work, source, "France 1936–1940")
            self.assertEqual(recordings.get(work, "France 1936–1940")["file"], "France 1936–1940.battleplan")
            self.assertEqual(sorted(recordings.manifest(work)), ["France 1936–1940", "vanilla"])
            self.assertEqual(own["sha256"], entry["sha256"])

    def test_a_changed_source_is_copied_again_rather_than_answered_from_the_old_copy(self):
        with tempfile.TemporaryDirectory() as base:
            source = Path(base) / "campaign.battleplan"
            source.write_bytes(b"first bytes")
            work = Path(base) / "scratch"
            first = recordings.add(work, source, "vanilla")
            source.write_bytes(b"other bytes")
            os.utime(source, ns=(first["sourceStamp"]["mtimeNs"] + 10 ** 9,) * 2)
            again = recordings.add(work, source, "vanilla")
            self.assertNotEqual(again["sha256"], first["sha256"])
            self.assertEqual(again["sha256"], recordings.sha256(source))


class OwnedJobTest(unittest.TestCase):
    def test_a_command_runs_inside_its_own_job_and_leaves_nothing_behind(self):
        import subprocess
        import machine
        job = machine.OwnedJob()
        try:
            process = job.start([sys.executable, "-c", "import sys; sys.exit(7)"], stdout=subprocess.DEVNULL)
            self.assertEqual(process.wait(timeout=60), 7)
            self.assertTrue(job.wait_empty(30))
        finally:
            job.close()


class GameLockTest(unittest.TestCase):
    def test_the_lock_is_held_once_and_released_only_by_its_owner(self):
        import machine
        with tempfile.TemporaryDirectory() as base:
            path = Path(base) / "hoi4_game.lock"
            with machine.GameLock(path) as lock:
                self.assertTrue(lock.owned())
                with self.assertRaises(RuntimeError):
                    machine.GameLock(path).__enter__()
            self.assertFalse(path.exists())
            with machine.GameLock(path):
                (path / "owner").write_text("someone else", encoding="utf-8")
            self.assertTrue(path.exists())
            (path / "owner").unlink()
            path.rmdir()
            with machine.GameLock(path) as lock:
                lock.keep = True
            self.assertTrue(path.exists())


def sample(at, capacity, idle, job, thread_ticks, sampler=0.0):
    return {"at": at, "capacity": capacity, "idle": idle, "job": job, "threads": thread_ticks, "sampler": sampler}


class Threads(unittest.TestCase):
    INFOS = {
        "1:10": {"exe": "msedgewebview2.exe", "name": "CrRendererMain", "bornMs": 0.0},
        "1:11": {"exe": "msedgewebview2.exe", "name": "DedicatedWorker thread", "bornMs": 0.0},
        "1:12": {"exe": "msedgewebview2.exe", "name": "DedicatedWorker thread", "bornMs": 1500.0},
        "2:20": {"exe": "replay-desktop.exe", "name": "loader 3", "bornMs": 0.0},
        "2:21": {"exe": "replay-desktop.exe", "name": "late", "bornMs": 100.0},
        "1:13": {"exe": "msedgewebview2.exe", "name": "CPUThrottlingThread", "bornMs": 0.0},
    }

    def samples(self):
        first = sample(1000.0, 0, 0, 0, {"1:10": 0, "1:11": 50_000, "2:20": 10_000, "1:13": 0}, sampler=1.0)
        middle = sample(1500.0, 40_000_000, 20_000_000, 5_000_000, {"1:10": 1_000_000, "1:11": 60_000, "2:20": 20_000, "2:21": 10_000})
        last = sample(2000.0, 80_000_000, 40_000_000, 10_000_000,
                      {"1:10": 2_000_000, "1:11": 150_000, "1:12": 30_000, "2:20": 110_000, "2:21": 40_000, "1:13": 5_000_000}, sampler=11.0)
        return [first, middle, last]

    def test_a_window_counts_each_threads_cpu_by_name_and_a_thread_born_inside_from_zero(self):
        summary = threads.summarise(self.samples(), self.INFOS, 1000.0, 2000.0)
        self.assertEqual(summary["seconds"], 1.0)
        self.assertEqual(summary["ms"]["rendererMain"], 200.0)
        self.assertEqual(summary["ms"]["workers"], 13.0)
        self.assertEqual(summary["ms"]["webview"], 213.0)
        self.assertEqual(summary["ms"]["throttler"], 500.0)
        self.assertIsNone(summary["ms"]["app"])
        self.assertIsNone(summary["ms"]["viewer"])
        self.assertEqual(summary["groups"]["msedgewebview2.exe: DedicatedWorker thread"], {"ms": 13.0, "threads": 2})
        self.assertEqual(summary["groups"]["replay-desktop.exe: loader"], {"ms": 10.0, "threads": 1})
        self.assertEqual(summary["threadsLeftOut"], 1)
        self.assertEqual(summary["samplerMsPerSecond"], 10.0)

    def test_load_outside_the_apps_job_is_busy_time_less_the_jobs_own(self):
        summary = threads.summarise(self.samples(), self.INFOS, 1000.0, 2000.0)
        self.assertEqual(summary["systemPercent"], 50.0)
        self.assertEqual(summary["outsidePercent"], 37.5)
        no_job = [dict(entry, job=None) for entry in self.samples()]
        self.assertIsNone(threads.summarise(no_job, self.INFOS, 1000.0, 2000.0)["outsidePercent"])

    def test_playback_samples_omit_ended_threads_while_local_measurements_keep_their_final_ticks(self):
        with patch.object(threads, "kernel32"):
            counters = threads.ThreadCounters()
        counters.handles = {"1:10": 10, "1:11": 11, "1:12": 12}
        times = {10: (1, 0, 25), 11: (1, 2, 30), 12: None}
        accounting = SimpleNamespace(user=40, kernel=10)
        with patch.object(machine, "system_times", return_value=(60, 200)), \
                patch.object(machine, "job_accounting", return_value=accounting), \
                patch.object(counters, "times", side_effect=times.get):
            playback = counters.sample(1, live_only=True)
            local = counters.sample(1, strict=False)
        self.assertEqual(playback, {"idle": 60, "capacity": 200, "job": 50, "threads": {"1:10": 25}})
        self.assertEqual(local, {**playback, "threads": {"1:10": 25, "1:11": 30}})

    def test_every_counter_is_interpolated_to_the_exact_window(self):
        summary = threads.summarise(self.samples(), self.INFOS, 1200.0, 1800.0)
        self.assertEqual((summary["seconds"], summary["ms"]["rendererMain"]), (0.6, 120.0))
        self.assertEqual((summary["systemPercent"], summary["samplerMsPerSecond"]), (50.0, 10.0))
        later = threads.summarise(self.samples(), self.INFOS, 1500.0, 1700.0)
        self.assertEqual((later["seconds"], later["ms"]["rendererMain"]), (0.2, 40.0))

    def test_a_thread_born_after_the_window_is_not_charged_to_it(self):
        infos = {"1:30": {"exe": "msedgewebview2.exe", "name": "DedicatedWorker thread", "bornMs": 1900.0}}
        samples = [sample(1000.0, 0, 0, 0, {}), sample(2000.0, 10, 5, 0, {"1:30": 1_000_000})]
        self.assertEqual(threads.summarise(samples, infos, 1000.0, 1800.0)["ms"]["workers"], 0.0)
        self.assertEqual(threads.summarise(samples, infos, 1000.0, 1950.0)["ms"]["workers"], 50.0)

    def test_a_window_the_sampler_did_not_cover_is_refused(self):
        with self.assertRaises(ValueError):
            threads.summarise(self.samples(), self.INFOS, 900.0, 1800.0)
        with self.assertRaises(ValueError):
            threads.summarise(self.samples(), self.INFOS, 1200.0, 2100.0)

    def test_per_unit_figures_are_not_recorded_when_there_are_no_units(self):
        self.assertEqual(threads.per_unit({"rendererMain": 200.0}, 40), {"rendererMain": 5.0})
        self.assertEqual(threads.per_unit({"rendererMain": 200.0}, 0), {"rendererMain": None})
        self.assertEqual(threads.per_unit({"rendererMain": None}, 40), {"rendererMain": None})
        with self.assertRaises(ValueError):
            threads.summarise(self.samples()[:1], self.INFOS, 0, 1)

    def test_a_thread_family_drops_its_number(self):
        self.assertEqual(threads.family("map worker 3"), "map worker")
        self.assertEqual(threads.family("tokio-runtime-worker"), "tokio-runtime-worker")
        self.assertEqual(threads.family("42"), "42")


class PerfLog(unittest.TestCase):
    RECORDS = [
        {"t": "tick", "at": 900, "hour": 100, "playing": False, "seek": 1},
        {"t": "tick", "at": 1000, "hour": 100, "playing": True, "seek": 1},
        {"t": "frame", "at": 1010, "dt": 16, "playing": True, "pictures": 2, "paint": {"a": 1.0, "b": 2.0}, "paint_ms": 3.0},
        {"t": "frame", "at": 1026, "dt": 17, "playing": True, "pictures": 0, "paint": {"a": 1.0}, "paint_ms": 1.0},
        {"t": "frame", "at": 1043, "dt": 40, "playing": True, "pictures": 1},
        {"t": "frame", "at": 1060, "dt": 16, "playing": False, "pictures": 5},
        {"t": "tick", "at": 1100, "hour": 124, "playing": True, "seek": 1},
        {"t": "tick", "at": 1150, "hour": 5000, "playing": True, "seek": 2},
        {"t": "tick", "at": 1200, "hour": 5048, "playing": True, "seek": 2},
        {"t": "q", "at": 1050, "product": "x"}, {"t": "q", "at": 1051, "product": "x", "cache": True},
        {"t": "loaf", "at": 1052, "dur": 80},
        {"t": "frame", "at": 5000, "dt": 16, "playing": True, "pictures": 9},
    ]

    def test_counts_inside_the_window_skip_seek_jumps_and_paused_frames(self):
        counts, wall, reasons = perflog.window(self.RECORDS, 1000, 1200)
        self.assertEqual(reasons, [])
        self.assertEqual(counts["playingFrames"], 3)
        self.assertEqual(counts["frames"], 4)
        self.assertEqual(counts["gameHours"], 72)
        self.assertEqual(counts["pictures"], 3)
        self.assertEqual((counts["framesWithPicture"], counts["framesWithPaint"], counts["framesPaintedWithoutPicture"]), (2, 2, 1))
        self.assertEqual(counts["widgetPaints"], 3)
        self.assertEqual((counts["requests"], counts["longAnimationFrames"], counts["seeks"]), (1, 1, 1))
        self.assertEqual((wall["frameMsP50"], wall["frameMsMax"], wall["paintMs"]), (17, 40, 4.0))

    def test_lost_records_a_cut_log_or_no_playing_frames_make_the_counts_incomplete(self):
        lost = self.RECORDS + [{"t": "lost", "at": 1100, "count": 4}]
        self.assertIn("the perf log lost 4 records in the window", perflog.window(lost, 1000, 1200)[2])
        self.assertIn("the perf log ends in a cut line", perflog.window(self.RECORDS, 1000, 1200, cut=True)[2])
        empty = perflog.window(self.RECORDS, 2000, 3000)
        self.assertEqual(empty[2][0], "no playing frames in the window")
        self.assertIsNone(empty[0]["gameHours"])
        unpictured = [dict(record) for record in self.RECORDS]
        del unpictured[2]["pictures"]
        counts, _, reasons = perflog.window(unpictured, 1000, 1200)
        self.assertIsNone(counts["pictures"])
        self.assertIn("1 playing frames carry no picture count: new pictures are not recorded", reasons)

    def test_percentiles_follow_the_apps_nearest_rank(self):
        twenty = list(range(1, 20)) + [1000]
        self.assertEqual(perflog.rank(twenty, 0.95), 19)
        self.assertEqual(perflog.rank(twenty, 0.5), 10)
        self.assertEqual(perflog.rank([5], 0.99), 5)
        self.assertIsNone(perflog.rank([], 0.5))

    def test_reading_a_log_keeps_a_cut_last_line_out_and_refuses_a_broken_middle(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "perf.jsonl"
            path.write_text('{"t":"frame","at":1}\n{"t":"fra', encoding="utf-8")
            self.assertEqual(perflog.read(path), ([{"t": "frame", "at": 1}], True))
            path.write_text('{"t":"fra\n{"t":"frame","at":1}\n', encoding="utf-8")
            with self.assertRaises(ValueError):
                perflog.read(path)


if __name__ == "__main__":
    unittest.main()
