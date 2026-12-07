"""Tests for tools/dev.py: python tools/dev_test.py"""

import importlib.util
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("dev", ROOT / "tools" / "dev.py")
dev = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(dev)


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


class AppLoop(unittest.TestCase):
    def test_a_save_under_crates_rebuilds_and_a_design_save_only_restyles(self):
        decide = dev.app_loop.decide
        self.assertEqual(decide(["crates/widget-core/src/frame.rs"]), "rebuild")
        self.assertEqual(decide(["design/tokens.json"]), "restyle", "the running app reads the design files itself")
        self.assertEqual(decide(["design/family-styles.json", "crates/app-shell/src/chrome.rs"]), "rebuild")
        self.assertEqual(decide(["Cargo.lock"]), "rebuild")
        self.assertEqual(decide(["crates/app-shell/src/.chrome.rs.swp", "crates/app-shell/src/chrome.rs~", "crates/scene-style/4913"]), None,
                         "editor leftovers are not source")
        self.assertEqual(decide(["design/README.md", "docs/adr/1416-live-design-styles.md"]), None)

    def test_the_sources_snapshot_names_what_changed_and_when_it_was_saved(self):
        import os
        import tempfile
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "crates" / "a" / "src").mkdir(parents=True)
            (root / "crates" / "a" / "target").mkdir()
            (root / "design").mkdir()
            source, design = root / "crates" / "a" / "src" / "lib.rs", root / "design" / "tokens.json"
            source.write_text("fn a() {}")
            design.write_text("{}")
            (root / "crates" / "a" / "target" / "out.rs").write_text("")
            before = dev.app_loop.sources(root)
            self.assertEqual(sorted(before), ["crates/a/src/lib.rs", "design/tokens.json"])
            source.write_text("fn a() { b() }")
            os.utime(source, ns=(1_700_000_000_000_000_000, 1_700_000_000_000_000_000))
            after = dev.app_loop.sources(root)
            diff = dev.app_loop.changed(before, after)
            self.assertEqual((diff, dev.app_loop.decide(diff)), (["crates/a/src/lib.rs"], "rebuild"))
            self.assertEqual(dev.app_loop.saved_at(after, diff), 1_700_000_000.0)
            design.unlink()
            self.assertEqual(dev.app_loop.changed(after, dev.app_loop.sources(root)), ["design/tokens.json"], "a removed file is a change")


class Arguments(unittest.TestCase):
    def test_the_runs_filter_by_task_keeps_the_task_name(self):
        args = dev.parse(["runs", "--task", "measure", "--last", "3"])
        self.assertEqual((args.task, args.only_task, args.last), ("runs", "measure", 3))

    def test_app_passes_what_follows_the_separator_to_the_app(self):
        args = dev.parse(["app", "--recording", "Spain.battleplan", "--", "--size", "1600x900"])
        self.assertEqual((args.task, args.recording, args.extra), ("app", "Spain.battleplan", ["--", "--size", "1600x900"]))

    def test_run_takes_the_command_after_the_separator(self):
        args = dev.parse(["run", "--label", "golden", "--", "python", "tools/map_golden.py", "--help"])
        self.assertEqual(args.command, ["--", "python", "tools/map_golden.py", "--help"])
        nested = dev.parse(["run", "--", "cargo", "run", "-p", "x", "--", "--flag"]).command
        self.assertEqual(nested[1:] if nested[:1] == ["--"] else nested, ["cargo", "run", "-p", "x", "--", "--flag"])


if __name__ == "__main__":
    unittest.main()
