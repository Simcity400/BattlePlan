"""Tests for the shared pieces of tools/dev.py: python tools/local/local_test.py"""

import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import machine
import record
import recordings
import scratch
import stats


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

    def test_a_program_can_put_a_thread_first_only_in_a_job_without_a_class(self):
        import subprocess
        import machine
        asks = "import ctypes as c; k = c.WinDLL('kernel32'); k.GetCurrentThread.restype = c.c_void_p; me = c.c_void_p(k.GetCurrentThread()); k.SetThreadPriority(me, 2); print(k.GetThreadPriority(me))"
        for priority, level in ((0, "2"), (0x20, "0")):
            job = machine.OwnedJob()
            try:
                job.configure(affinity=0, priority=priority, kill_on_close=True)
                process = job.start([sys.executable, "-c", asks], stdout=subprocess.PIPE, text=True)
                self.assertEqual(process.communicate(timeout=60)[0].strip(), level, f"priority {priority:#x}")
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

    @unittest.skipUnless(os.name == "nt", "the game runs on Windows")
    def test_a_lock_is_removed_only_when_its_owner_is_gone_and_no_game_runs(self):
        import machine
        game, other = [(7, "hoi4.exe")], [(8, "battleplan.exe")]
        with tempfile.TemporaryDirectory() as base:
            path = Path(base) / "hoi4_game.lock"
            self.assertFalse(machine.remove_left_lock(path, lambda pid: False, lambda: []), "there is none")
            for owner, lives, running, goes in (("41-a", True, [], False), ("41-a", False, game, False), ("41-a", False, None, False),
                                                ("somebody", False, [], False), ("41-a", False, other, True)):
                path.mkdir(exist_ok=True)
                (path / "owner").write_text(owner, encoding="utf-8")
                self.assertEqual(machine.remove_left_lock(path, lambda pid: lives, lambda: running), goes, (owner, lives, running))
                self.assertEqual(path.exists(), not goes)
            self.assertEqual([one.name for one in Path(base).iterdir()], ["hoi4_game.lock.removing"])

    @unittest.skipUnless(os.name == "nt", "the game runs on Windows")
    def test_the_owner_is_asked_before_the_games_and_only_one_removes_at_a_time(self):
        import machine
        with tempfile.TemporaryDirectory() as base:
            path = Path(base) / "hoi4_game.lock"
            path.mkdir()
            (path / "owner").write_text("41-a", encoding="utf-8")
            games = []

            def starts_a_game_and_ends(pid):
                games.append((7, "hoi4.exe"))
                return False
            self.assertFalse(machine.remove_left_lock(path, starts_a_game_and_ends, lambda: list(games)))

            def another_looks_too():
                self.assertFalse(machine.remove_left_lock(path, lambda pid: False, lambda: []), "somebody is at it")
                self.assertTrue(path.exists())
                return []
            self.assertTrue(machine.remove_left_lock(path, lambda pid: False, another_looks_too))
            path.mkdir()
            self.assertFalse(machine.remove_left_lock(path, lambda pid: False, lambda: []), "the next run hasn't written its name yet")
            self.assertTrue(path.exists())

    @unittest.skipUnless(os.name == "nt", "asks Windows")
    def test_a_process_that_was_ended_is_not_alive(self):
        import machine
        child = subprocess.Popen([sys.executable, "-c", "input()"], stdin=subprocess.PIPE)
        self.assertTrue(machine.is_alive(child.pid) and machine.is_alive(os.getpid()))
        child.kill()
        child.wait()
        self.assertFalse(machine.is_alive(child.pid))
        child.stdin.close()


class DesktopBudgets(unittest.TestCase):
    def test_startup_and_memory_runners_can_read_their_budgets(self):
        import memory_bench
        import startup_bench

        with self.subTest("startup"):
            budget = startup_bench.load_budget(HERE.parents[1] / "docs/adr/1430-desktop-cold-start.md")
            self.assertGreater(budget["relaunch_ms"], 0)
        with self.subTest("memory"):
            budget = memory_bench.load_budget()
            for scenario in ("library", "analytics_idle", "analytics_play", "after_map"):
                self.assertGreater(budget[f"{scenario}_private_ws_mib"], 0)
            for scenario in ("library", "analytics_idle", "analytics_play"):
                self.assertGreater(budget[f"{scenario}_commit_mib"], 0)


class FrameCostTest(unittest.TestCase):
    def test_budget_loads_from_adr_1432_and_evaluates_conditions(self):
        import frame_cost
        budget = frame_cost.load_budget(HERE.parents[1])
        self.assertGreaterEqual(budget["min_fps"], 58.0)
        self.assertEqual(budget["cpu_extrapolation_factor"], 4.0)
        good = {
            "gpu": {"name": "Test iGPU", "deviceType": "IntegratedGpu", "backend": "Vulkan"},
            "steps": {"playback": {"runs": [{
                "speed": 3, "hoursPerSecond": 24.0, "frames": 180, "seconds": 3.0,
                "frameMs": {"p50": 11.0, "p95": 14.0, "p99": 15.0, "max": 18.0},
                "frameThreadCpuMsPerFrame": {"p50": 3.0, "p99": 5.0},
                "gpuMs": {"p50": 4.0, "p99": 4.5},
                "framesWithWidgetsBehind": 0,
            }]}},
        }
        ok, _ = frame_cost.evaluate(good, budget, expect_igpu=True, check_extrapolated_cpu=True)
        self.assertTrue(ok)
        wrong_gpu = {**good, "gpu": {"name": "Discrete", "deviceType": "DiscreteGpu", "backend": "Vulkan"}}
        ok, lines = frame_cost.evaluate(wrong_gpu, budget, expect_igpu=True, check_extrapolated_cpu=True)
        self.assertFalse(ok)
        self.assertTrue(any("IntegratedGpu" in line for line in lines))
        slow_cpu = json.loads(json.dumps(good))
        slow_cpu["steps"]["playback"]["runs"][0]["frameThreadCpuMsPerFrame"] = {"p50": 5.0, "p99": 7.0}
        ok, lines = frame_cost.evaluate(slow_cpu, budget, expect_igpu=True, check_extrapolated_cpu=True)
        self.assertFalse(ok)
        self.assertTrue(any("4x-cpu-p50" in line and "4x-cpu-p99" in line for line in lines))

    def test_dense_compact_pages_packs_minimum_grid_cells_with_and_without_map(self):
        import frame_cost
        placements = [
            {"id": 1, "view": {"kind": "scoreboard", "view": "default"}, "cell": {"x": 0, "y": 0, "w": 6, "h": 12}},
            {"id": 2, "view": {"kind": "map", "view": "default"}, "cell": {"x": 6, "y": 0, "w": 6, "h": 12}},
            {"id": 3, "view": {"kind": "game-score", "view": "lines"}, "cell": {"x": 0, "y": 12, "w": 6, "h": 10}},
            {"id": 4, "view": {"kind": "eapm", "view": "table"}, "cell": {"x": 6, "y": 12, "w": 6, "h": 10}},
            {"id": 5, "view": {"kind": "event-feed", "view": "default"}, "cell": {"x": 0, "y": 22, "w": 6, "h": 10}},
        ]
        doc = {"version": 16, "document": {"shown": "p1", "pages": [{"id": "p1", "current": 1, "layouts": [{"id": 1, "placements": placements}]}]}}
        with tempfile.TemporaryDirectory() as base:
            with_map = Path(base) / "with_map.json"
            with_map.write_text(json.dumps(doc), encoding="utf-8")
            self.assertEqual(frame_cost.compact_pages_file(with_map, include_map=True), 5)
            packed = json.loads(with_map.read_text(encoding="utf-8"))["document"]["pages"][0]["layouts"][0]["placements"]
            self.assertEqual(json.loads(with_map.read_text(encoding="utf-8"))["version"], 2, "the cells are written as shares of the page")
            self.assertEqual(packed[0]["view"]["kind"], "map")
            self.assertEqual(packed[0]["cell"], {"x": "0", "y": 0, "w": "1/4", "h": 8})
            for pl in packed[1:]:
                self.assertEqual((pl["cell"]["w"], pl["cell"]["h"]), ("1/4", 6))
            for i, a in enumerate(packed):
                ca = a["cell"]
                for b in packed[i + 1:]:
                    cb = b["cell"]
                    share = lambda text: __import__("fractions").Fraction(text)
                    overlap = share(ca["x"]) < share(cb["x"]) + share(cb["w"]) and share(cb["x"]) < share(ca["x"]) + share(ca["w"]) and ca["y"] < cb["y"] + cb["h"] and cb["y"] < ca["y"] + ca["h"]
                    self.assertFalse(overlap, f"cells overlap: {ca} vs {cb}")

            no_map = Path(base) / "no_map.json"
            no_map.write_text(json.dumps(doc), encoding="utf-8")
            self.assertEqual(frame_cost.compact_pages_file(no_map, include_map=False), 4)
            packed_no_map = json.loads(no_map.read_text(encoding="utf-8"))["document"]["pages"][0]["layouts"][0]["placements"]
            self.assertTrue(all(pl["view"]["kind"] != "map" for pl in packed_no_map))


if __name__ == "__main__":
    unittest.main()
