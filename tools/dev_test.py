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
            dev.capture_guard(["python", "tools/e2e/outputs.py", "--help"], Path(work))
            dev.capture_guard(["battleplan-cli.exe", "dev", "record", "--out", inside], Path(work))
            dev.capture_guard(["battleplan-cli.exe", "data", "datasets"], Path(work))
            dev.capture_guard(["powershell", "-File", "tools/smoke.ps1", "-CaptureRoot", inside], Path(work))
            dev.capture_guard(["powershell", "-File", "tools/smoke.ps1", "-GameExe", sys.executable, "-CaptureRoot", inside], Path(work))
            for command in (["battleplan-cli.exe", "dev", "record"], ["battleplan-cli.exe", "dev", "record", "--out", str(Path(work).parent / "elsewhere")],
                            ["powershell", "-File", "tools/smoke.ps1", "-Action", "Launch"], ["target/release/battleplan-cli", "dev", "record"], ["battleplan-recorder-cli.exe", "inspect", inside],
                            ["battleplan-cli", "dev", "record", "--out", "captures"], ["battleplan-recorder.exe", "--out", inside],
                            ["powershell", "-Command", "target/release/battleplan-recorder-cli.exe record"], ["powershell", "-Command", "target/release/battleplan-cli.exe dev record"],
                            ["battleplan-cli.exe", "dev", "finalize", str(Path(work).parent), "--out", inside],
                            ["recorder.exe", "record"], ["target/release/recorder", "record"]):
                with self.assertRaises((RuntimeError, ValueError)):
                    dev.capture_guard(command, Path(work))


class AppLoop(unittest.TestCase):
    def test_a_save_of_our_source_rebuilds_and_a_design_save_only_restyles(self):
        decide = dev.app_loop.decide
        self.assertEqual(decide(["pkg/widget/core/frame.blood"]), "rebuild")
        self.assertEqual(decide(["design/tokens.json"]), "restyle", "the running app reads the design files itself")
        self.assertEqual(decide(["design/family-styles.json", "apps/battleplan/main.blood"]), "rebuild")
        self.assertEqual(decide(["package.lock"]), "rebuild")
        self.assertEqual(decide(["pkg/app/.bars.blood.swp", "pkg/app/bars.blood~", "pkg/draw/4913"]), None,
                         "editor leftovers are not source")
        self.assertEqual(decide(["pkg/collector/native/hooks.def", "pkg/shipped/made.blood", "design/README.md", "docs/adr/1416-live-design-styles.md", "apps/recorder/main.blood"]), None,
                         "what the build itself writes is not a save")

    def test_the_sources_snapshot_names_what_changed_and_when_it_was_saved(self):
        import os
        import tempfile
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "pkg" / "a" / ".kept").mkdir(parents=True)
            (root / "design").mkdir()
            source, design = root / "pkg" / "a" / "a.blood", root / "design" / "tokens.json"
            source.write_text("fn a() {}")
            design.write_text("{}")
            (root / "pkg" / "a" / ".kept" / "out.blood").write_text("")
            before = dev.app_loop.sources(root)
            self.assertEqual(sorted(before), ["design/tokens.json", "pkg/a/a.blood"])
            source.write_text("fn a() { b() }")
            os.utime(source, ns=(1_700_000_000_000_000_000, 1_700_000_000_000_000_000))
            after = dev.app_loop.sources(root)
            diff = dev.app_loop.changed(before, after)
            self.assertEqual((diff, dev.app_loop.decide(diff)), (["pkg/a/a.blood"], "rebuild"))
            self.assertEqual(dev.app_loop.saved_at(after, diff), 1_700_000_000.0)
            design.unlink()
            self.assertEqual(dev.app_loop.changed(after, dev.app_loop.sources(root)), ["design/tokens.json"], "a removed file is a change")

    def test_a_copy_of_the_app_has_every_library_it_is_linked_with(self):
        import tempfile
        from unittest.mock import patch
        loop = dev.app_loop
        self.assertEqual(loop.build_command()[-3:], ["build", "battleplan", "--dev"])
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            exe = root / "build" / "dev" / loop.EXE
            for path in (exe, *(root / library for library in loop.LIBRARIES)):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(path.name.encode())
            with patch.object(loop, "ROOT", root), patch.object(loop, "stage_compiler") as compiler:
                self.assertEqual(loop.built(), exe)
                for _ in range(2):
                    self.assertEqual(loop.stage(exe, root / "run"), root / "run" / loop.EXE)
                    (root / "run" / "dxcompiler.dll").touch()
            self.assertEqual({path.name for path in (root / "run").iterdir()}, {loop.EXE, "dxcompiler.dll", *(Path(library).name for library in loop.LIBRARIES)})
            compiler.assert_called_once()
        with patch.object(loop.subprocess, "call", return_value=1):
            self.assertFalse(loop.build()[0])


class Shot(unittest.TestCase):
    def test_pictures_and_settings_stay_inside_scratch_and_every_run_has_its_own_folder(self):
        import tempfile
        with tempfile.TemporaryDirectory() as work:
            work = Path(work) / "scratch"
            for refused in (["--out", str(work.parent / "elsewhere")], ["--data", str(work.parent / "elsewhere")], ["--out", str(work)]):
                with self.assertRaises(ValueError, msg=refused):
                    dev.shot_plan(dev.parse(["shot", *refused]), work)
            (one,), _ = dev.shot_plan(dev.parse(["shot"]), work)
            (two,), _ = dev.shot_plan(dev.parse(["shot"]), work)
            both, data = dev.shot_plan(dev.parse(["shot", "--scheme", "both", "--out", str(work / "mine"), "--data", str(work / "data")]), work)
            folders = [one[3], two[3], *(run[3] for run in both)]
            self.assertEqual(len(set(folders)), 4, "no run shares its folder with another, at once or from another worktree")
            self.assertTrue(all(work in folder.parents for folder in [*folders, one[2], two[2]]))
            self.assertNotEqual(one[2], two[2], "each run without --out writes its pictures to a folder of its own")
            self.assertEqual([(name, scheme, out) for name, scheme, out, _ in both], [("dark", "Dark", work / "mine" / "dark"), ("light", "Light", work / "mine" / "light")])
            self.assertEqual(data, work / "data")

    def test_the_script_writes_into_the_picture_folder_in_the_scheme_asked_for(self):
        out = Path("pictures")
        played = dev.shot_script([{"shot": "a.png"}], out, "Light")
        self.assertEqual(played[:2], [{"scratch": str(out)}, {"scheme": "Light"}])
        self.assertNotIn("scheme", str(dev.shot_script([], out, None)), "without --scheme the saved scheme stays")
        self.assertLess(played.index({"shot": "a.png"}), len(played) - 1, "the end picture is settled after the last step")
        for wrong in ({"shot": "a.png"}, [{"scratch": "elsewhere"}, {"shot": "a.png"}]):
            with self.assertRaises(ValueError):
                dev.shot_script(wrong, out, "Dark")


class Arguments(unittest.TestCase):
    def test_the_runs_filter_by_task_keeps_the_task_name(self):
        args = dev.parse(["runs", "--task", "measure", "--last", "3"])
        self.assertEqual((args.task, args.only_task, args.last), ("runs", "measure", 3))

    def test_app_passes_what_follows_the_separator_to_the_app(self):
        args = dev.parse(["app", "--recording", "Spain.battleplan", "--", "--size", "1600x900"])
        self.assertEqual((args.task, args.recording, args.extra), ("app", "Spain.battleplan", ["--", "--size", "1600x900"]))

    def test_shot_takes_its_own_options_and_passes_what_follows_the_separator_to_the_app(self):
        args = dev.parse(["shot", "--recording", "Spain", "--script", "menu.json", "--scheme", "both", "--", "--size", "1280x800"])
        self.assertEqual((args.task, args.recording, args.script, args.scheme, args.extra),
                         ("shot", "Spain", "menu.json", "both", ["--", "--size", "1280x800"]))
        import contextlib
        import io
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            dev.parse(["shot", "--scheme", "system"])

    def test_run_takes_the_command_after_the_separator(self):
        args = dev.parse(["run", "--label", "outputs", "--", "python", "tools/e2e/outputs.py", "--help"])
        self.assertEqual(args.command, ["--", "python", "tools/e2e/outputs.py", "--help"])
        nested = dev.parse(["run", "--", "cargo", "run", "-p", "x", "--", "--flag"]).command
        self.assertEqual(nested[1:] if nested[:1] == ["--"] else nested, ["cargo", "run", "-p", "x", "--", "--flag"])

    def test_startup_bench_parses_options_and_clears_only_startup_caches(self):
        import tempfile
        args = dev.parse(["startup-bench", "--bin", "battleplan.exe", "--recording", "Spain", "--runs", "7", "--cold-runs", "2"])
        self.assertEqual((args.task, args.bin, args.recording, args.runs, args.cold_runs),
                         ("startup-bench", "battleplan.exe", "Spain", 7, 2))
        cells = [dev.startup_bench.all_widgets_cell(index) for index in range(5)]
        self.assertEqual([cell["x"] for cell in cells], ["0", "1/4", "1/2", "3/4", "0"])
        self.assertEqual([cell["w"] for cell in cells], ["1/4"] * 5)
        self.assertEqual(cells[4], {"x": "0", "y": 4, "w": "1/4", "h": 4})
        with tempfile.TemporaryDirectory() as work:
            data = Path(work)
            (data / "cache").mkdir()
            (data / "config").mkdir()
            for name in dev.startup_bench.CACHE_FILES:
                (data / "cache" / name).write_bytes(b"cached")
            keep = data / "config" / "settings.json"
            keep.write_text("{}", encoding="utf-8")
            removed = dev.startup_bench.clear_startup_caches(data)
            self.assertEqual(len(removed), len(dev.startup_bench.CACHE_FILES))
            self.assertTrue(keep.is_file(), "clearing startup caches must keep user config files")
            summary = dev.startup_bench.summarize_runs([
                (340.0, {"steps": {"a": {"adapter": {"name": "GPU"}}}, "timeline": {"mainMsFromProcessStart": 12.0, "stamps": [{"name": "first frame drawn", "msFromProcessStart": 300.0, "tookMs": None}]}}),
                (380.0, {"steps": {"a": {"adapter": {"name": "GPU"}}}, "timeline": {"mainMsFromProcessStart": 16.0, "stamps": [{"name": "first frame drawn", "msFromProcessStart": 350.0, "tookMs": None}]}}),
                (360.0, {"steps": {"a": {"adapter": {"name": "GPU"}}}, "timeline": {"mainMsFromProcessStart": 14.0, "stamps": [{"name": "first frame drawn", "msFromProcessStart": 320.0, "tookMs": None}]}}),
            ])
            self.assertEqual((summary["firstFrameMedianMs"], summary["firstFrameWorstMs"]), (320.0, 350.0))


if __name__ == "__main__":
    unittest.main()
