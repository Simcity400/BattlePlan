"""Tests for tools/dev.py: python tools/dev_test.py"""

import importlib.util
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("dev", ROOT / "tools" / "dev.py")
dev = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(dev)
sys.path.insert(0, str(ROOT / "tools" / "e2e"))
import suite


def scenario(*argv):
    return dev.scenario_of(dev.parse(["measure", "--recording", "vanilla", "--view", "game-score", *argv]))


class Cores(unittest.TestCase):
    def test_the_weak_profile_throttles_page_and_workers_on_four_cores(self):
        found = scenario("--profile", "weak")
        self.assertEqual((found["throttle"], found["workerThrottle"], found["cores"]), (4.0, True, "4"))
        cores = dev.confine(found, suite.parse_cores, 0xFFFF)
        self.assertEqual((cores["count"], found["cores"]), (4, "0x55"))

    def test_a_mask_of_the_profiles_size_is_kept_and_a_wrong_size_is_refused(self):
        found = scenario("--profile", "weak", "--cores", "0xAA")
        self.assertEqual(dev.confine(found, suite.parse_cores, 0xFFFF)["cpus"], [1, 3, 5, 7])
        self.assertEqual(found["cores"], "0xaa")
        with self.assertRaises(RuntimeError):
            dev.confine(scenario("--profile", "weak", "--cores", "0x5"), suite.parse_cores, 0xFFFF)
        with self.assertRaises(ValueError):
            dev.confine(scenario("--cores", "0x10000"), suite.parse_cores, 0xFFFF)

    def test_no_cores_means_no_confinement_and_an_explicit_throttle_wins(self):
        found = scenario("--throttle", "2")
        self.assertIsNone(dev.confine(found, suite.parse_cores, 0xFFFF))
        self.assertEqual((found["throttle"], found["workerThrottle"]), (2.0, False))


class CaptureGuard(unittest.TestCase):
    def test_a_recorder_or_smoke_command_must_send_its_output_into_scratch(self):
        import tempfile
        with tempfile.TemporaryDirectory() as work:
            inside = str(Path(work) / "captures")
            dev.capture_guard(["python", "tools/map_golden.py", "--help"], Path(work))
            dev.capture_guard(["recorder.exe", "record", "--out", inside], Path(work))
            dev.capture_guard(["powershell", "-File", "tools/smoke.ps1", "-CaptureRoot", inside], Path(work))
            dev.capture_guard(["powershell", "-File", "tools/smoke.ps1", "-GameExe", sys.executable, "-CaptureRoot", inside], Path(work))
            for command in (["recorder.exe", "record"], ["recorder.exe", "record", "--out", str(Path(work).parent / "elsewhere")],
                            ["powershell", "-File", "tools/smoke.ps1", "-Action", "Launch"], ["target/release/recorder", "record"],
                            ["recorder", "record", "--out", "captures"], ["battleplan-recorder.exe", "--out", inside],
                            ["powershell", "-Command", "target/release/recorder.exe record"],
                            ["recorder.exe", "finalize", str(Path(work).parent), "--out", inside]):
                with self.assertRaises((RuntimeError, ValueError)):
                    dev.capture_guard(command, Path(work))


class Arguments(unittest.TestCase):
    def test_a_page_or_a_view_is_required_and_the_empty_view_is_allowed(self):
        with self.assertRaises(SystemExit):
            dev.parse(["measure", "--recording", "vanilla"])
        self.assertEqual(dev.parse(["measure", "--recording", "vanilla", "--view", ""]).view, "")

    def test_the_runs_filter_by_task_keeps_the_task_name(self):
        args = dev.parse(["runs", "--task", "measure", "--last", "3"])
        self.assertEqual((args.task, args.only_task, args.last), ("runs", "measure", 3))

    def test_run_takes_the_command_after_the_separator(self):
        args = dev.parse(["run", "--label", "golden", "--", "python", "tools/map_golden.py", "--help"])
        self.assertEqual(args.command, ["--", "python", "tools/map_golden.py", "--help"])
        nested = dev.parse(["run", "--", "cargo", "run", "-p", "x", "--", "--flag"]).command
        self.assertEqual(nested[1:] if nested[:1] == ["--"] else nested, ["cargo", "run", "-p", "x", "--", "--flag"])


if __name__ == "__main__":
    unittest.main()
