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
            dev.capture_guard(["battleplan-cli.exe", "dev", "record", "--out", inside, "--confirm"], Path(work))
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

    def test_dev_build_uses_dev_app_profile_and_stages_dev_dylibs(self):
        import os
        import tempfile
        cmd = dev.app_loop.build_command()
        self.assertIn("--profile", cmd)
        self.assertIn("dev-app", cmd)
        self.assertIn("app-dev", cmd)
        self.assertIn("battleplan-dev", cmd)
        self.assertNotIn("--offline", cmd)
        self.assertNotIn("--local", cmd, "a dev build may overflow to Boat")
        offline_cmd = dev.app_loop.build_command(offline=True)
        self.assertIn("--offline", offline_cmd)
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            profile = root / "target" / "dev-app"
            sysroot = root / "sysroot"
            dest = root / "run"
            profile.mkdir(parents=True)
            sysroot.mkdir()
            dest.mkdir()
            exe = profile / dev.app_loop.EXE
            exe.write_bytes(b"exe")
            prefix, ext = ("", ".dll") if os.name == "nt" else ("lib", ".so")
            for stem in dev.app_loop.DEV_DYLIBS:
                (profile / f"{prefix}{stem}{ext}").write_bytes(b"dll")
            (sysroot / f"{prefix}std-test{ext}").write_bytes(b"std")
            (sysroot / f"{prefix}std-both{ext}").write_bytes(b"local std")
            (profile / f"{prefix}std-both{ext}").write_bytes(b"std the build brought")
            (profile / f"{prefix}std-boat{ext}").write_bytes(b"remote std")
            dev.app_loop.stage_dev_libs(exe, dest, sysroot)
            for stem in dev.app_loop.DEV_DYLIBS:
                self.assertTrue((dest / f"{prefix}{stem}{ext}").is_file())
            self.assertTrue((dest / f"{prefix}std-test{ext}").is_file())
            self.assertEqual((dest / f"{prefix}std-boat{ext}").read_bytes(), b"remote std")
            self.assertEqual((dest / f"{prefix}std-both{ext}").read_bytes(), b"std the build brought")

    def test_app_loop_builds_through_the_scheduler_and_fails_on_a_dylib_near_the_export_limit(self):
        import os
        from unittest.mock import Mock, patch
        cargo_tool = Mock()
        cargo_tool.main.side_effect = lambda args: self.assertEqual(os.getcwd(), str(dev.app_loop.ROOT)) or 0
        with patch.object(dev.app_loop.dev_exports, "check", return_value=True) as exports:
            ok, _ = dev.app_loop.build(scheduler=(cargo_tool, Path("slots")), offline=True)
        self.assertTrue(ok)
        exports.assert_called_once_with(dev.app_loop.built().parent)
        cargo_tool.main.assert_called_once_with(dev.app_loop.cargo_args(offline=True))
        with patch.object(dev.app_loop.dev_exports, "check", return_value=False):
            self.assertFalse(dev.app_loop.build(scheduler=(cargo_tool, Path("slots")))[0], "a dylib near the export limit fails the build")


class Shot(unittest.TestCase):
    def test_benchmark_reports_failure_for_over_budget_shot_or_missing_picture(self):
        import contextlib
        import io
        import tempfile
        from unittest.mock import Mock, patch
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp) / "repo"
            adr = root / "docs/adr/1416-live-design-styles.md"
            adr.parent.mkdir(parents=True)
            adr.write_text((ROOT / adr.relative_to(root)).read_text(encoding="utf-8"), encoding="utf-8")
            leaf = root / "crates/widget-frame/src/lib.rs"
            leaf.parent.mkdir(parents=True)
            original = br'format!("{READING} \u{b7} ")'
            leaf.write_bytes(original)
            cargo = Mock()
            cargo.is_heavy_build.return_value = True
            cargo.admission.return_value = contextlib.nullcontext(None)
            cargo.run_local.return_value = 0
            for duration, picture, result in [(1, True, 0), (100, True, 1), (1, False, 1)]:
                def shot(args, build):
                    out = Path(args.out)
                    self.assertEqual(leaf.read_bytes() == original, out.name == "no-op")
                    out.mkdir()
                    if picture:
                        (out / "end.png").write_bytes(b"png")
                    return 0
                with patch.object(dev, "ROOT", root), patch.object(dev, "shot_task", shot), \
                        patch.object(dev.app_loop, "load_cargo_scheduler", return_value=(cargo, None)), \
                        patch.object(dev.app_loop.dev_exports, "check", return_value=True), \
                        patch.object(dev.time, "monotonic", side_effect=[0, 1, 1, 2, 2, 2 + duration]), \
                        contextlib.redirect_stdout(io.StringIO()) as output:
                    self.assertEqual(dev.bench_task(dev.parse(["bench", "--scratch", temp])), result)
                self.assertIn(("PASS" if result == 0 else "FAIL") + " leaf-edit", output.getvalue())
                self.assertEqual(leaf.read_bytes(), original)

    def test_benchmark_undoes_only_its_own_edit_even_after_a_failed_shot(self):
        import tempfile
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "lib.rs"
            original = br'format!("{READING} \u{b7} ", date)' + b"\r\n"
            path.write_bytes(original)
            with self.assertRaises(InterruptedError), dev.bench_edit(path):
                self.assertNotEqual(path.read_bytes(), original)
                path.write_bytes(path.read_bytes() + b"another edit\r\n")
                raise InterruptedError()
            self.assertEqual(path.read_bytes(), original + b"another edit\r\n")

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
        args = dev.parse(["run", "--label", "golden", "--", "python", "tools/map_golden.py", "--help"])
        self.assertEqual(args.command, ["--", "python", "tools/map_golden.py", "--help"])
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
