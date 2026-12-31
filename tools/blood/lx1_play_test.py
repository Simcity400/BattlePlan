"""Tests for parity/LX1/play.py startup SIGSYS retry (python tools/blood/lx1_play_test.py)."""
import importlib.util
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("lx1_play", ROOT / "parity/LX1/play.py")
play = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(play)


class PlayStartupRetryTests(unittest.TestCase):
    def run_scripted(self, outcomes):
        calls = []

        def fake_popen(command, stdout, **_):
            index = len(calls)
            calls.append(command)
            code, output, touch = outcomes[index]
            if output:
                stdout.write(output.encode("utf-8"))
                stdout.flush()
            if touch:
                folder = Path(command[3].removeprefix("Z:").replace("\\", "/"))
                (folder / touch).write_text("seen", encoding="utf-8")
            return SimpleNamespace(wait=lambda timeout=None: code, kill=lambda: None)

        with tempfile.TemporaryDirectory() as held:
            root = Path(held)
            asked = SimpleNamespace(wine="proton", host=str(root / "host.exe"), dll=str(root / "collector.dll"), patience=5)
            with mock.patch.object(play.subprocess, "Popen", side_effect=fake_popen), mock.patch.object(play, "Path", wraps=Path):
                cwd = Path.cwd()
                try:
                    import os
                    os.chdir(root)
                    result = play.judged(asked, "smoke", 0)
                finally:
                    os.chdir(cwd)
        return result, len(calls)

    def test_retries_proton_startup_sigsys_before_dll_load(self):
        result, count = self.run_scripted([(-31, "", None), (0, "PASS ok\nEND\n", None)])
        self.assertEqual(count, 2)
        self.assertFalse(any(line.startswith("FAIL") for line in result["lines"]), result["lines"])
        self.assertTrue(any(line.startswith("PASS") for line in result["lines"]), result["lines"])
        self.assertTrue(any(line.startswith("NOTE") and "-31" in line for line in result["lines"]), result["lines"])

    def test_retries_wrapped_sigsys_159_and_gives_up_after_limit(self):
        result, count = self.run_scripted([(159, "", None), (159, "", None), (159, "", None)])
        self.assertEqual(count, 3)
        self.assertTrue(any("died with 159" in line for line in result["lines"]), result["lines"])

    def test_does_not_retry_sigsys_after_output_or_dll_activity(self):
        result_out, count_out = self.run_scripted([(-31, "started\n", None), (0, "PASS ok\nEND\n", None)])
        self.assertEqual(count_out, 1)
        self.assertTrue(any("died with -31" in line for line in result_out["lines"]))

        result_file, count_file = self.run_scripted([(-31, "", "progress"), (0, "PASS ok\nEND\n", None)])
        self.assertEqual(count_file, 1)
        self.assertTrue(any("died with -31" in line for line in result_file["lines"]))


if __name__ == "__main__":
    unittest.main()
