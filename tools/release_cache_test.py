"""Tests for tools/release_cache.py."""
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_cache as rc


class ReleaseCacheTests(unittest.TestCase):
    def test_prune_keeps_live_units_and_drops_dead_units_and_binaries_across_triple_dirs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / "target"
            host_prof = target / "release-lto"
            cross_prof = target / "x86_64-pc-windows-msvc" / "release-lto"
            live_hash, dead_hash, script_hash, run_hash = "0123456789abcdef", "fedcba9876543210", "1111222233334444", "5555666677778888"
            app_hash, collector_hash = "aaaabbbbccccdddd", "eeeeffff00001111"

            def unit(profile, package, unit_hash, *files):
                folder = profile / "build" / package / unit_hash
                (folder / "fingerprint").mkdir(parents=True)
                for name in files:
                    (folder / name).parent.mkdir(exist_ok=True)
                    (folder / name).write_bytes(b"x")
                return folder

            foo = unit(cross_prof, "foo", live_hash, f"out/libfoo-{live_hash}.rlib")
            bar = unit(cross_prof, "bar", dead_hash, f"out/libbar-{dead_hash}.rlib")
            app = unit(cross_prof, "battleplan", app_hash, "out/battleplan.exe", "out/battleplan.pdb")
            collector = unit(cross_prof, "collector", collector_hash, "out/collector.dll")
            script = unit(host_prof, "proc", script_hash, "out/build_script_build.exe", "out/build_script_build.pdb")
            ran = unit(host_prof, "proc", run_hash, "run/output", "out/generated.exe")
            proc = unit(host_prof, "proc", live_hash, f"out/libproc-{live_hash}.so", f"out/proc-{live_hash}.dll", f"out/proc-{live_hash}.pdb")
            for prof in (host_prof, cross_prof):
                for legacy in (".fingerprint", "deps", "incremental"):
                    (prof / legacy).mkdir()
                    (prof / legacy / "stale").write_bytes(b"old")
            (cross_prof / "build" / f"old-{live_hash}").mkdir()
            for name in ("battleplan.exe", "battleplan.pdb"):
                os.link(app / "out" / name, cross_prof / name)
            os.link(collector / "out" / "collector.dll", cross_prof / "collector.dll")
            (host_prof / "battleplan").write_bytes(b"elf")
            (target / "thinlto-cache").mkdir()
            (target / "thinlto-cache" / "llvmcache-1").write_bytes(b"obj")
            (target / "cargo-timings").mkdir()
            (target / "cargo-timings" / "cargo-timing.html").write_text("const UNIT_DATA = [];", encoding="utf-8")

            messages = root / "cargo.jsonl"
            messages.write_text(
                "\n".join([
                    json.dumps({"reason": "compiler-artifact", "filenames": [str(foo / "out" / f"libfoo-{live_hash}.rlib")]}),
                    json.dumps({"reason": "compiler-artifact", "filenames": [str(script / "out" / "build_script_build.exe")]}),
                    json.dumps({"reason": "build-script-executed", "out_dir": str(ran / "out")}),
                    json.dumps({"reason": "compiler-artifact", "filenames": [str(cross_prof / "battleplan.exe"), str(cross_prof / "battleplan.pdb")]}),
                    json.dumps({"reason": "compiler-artifact", "filenames": [str(cross_prof / "collector.dll")]}),
                ]) + "\n",
                encoding="utf-8",
            )

            live_count, removed = rc.prune_target(target, messages, commit="a" * 40)
            self.assertEqual(live_count, 5)
            self.assertGreaterEqual(removed, 10)
            self.assertTrue((foo / "out" / f"libfoo-{live_hash}.rlib").is_file())
            self.assertTrue((foo / "fingerprint").is_dir())
            self.assertTrue((script / "out" / "build_script_build.exe").is_file(), "a build script is kept")
            self.assertTrue((script / "out" / "build_script_build.pdb").is_file())
            self.assertTrue((ran / "out" / "generated.exe").is_file(), "a build script's OUT_DIR is kept")
            self.assertTrue((ran / "run" / "output").is_file())
            self.assertTrue((proc / "out" / f"libproc-{live_hash}.so").is_file())
            self.assertTrue((proc / "out" / f"proc-{live_hash}.dll").is_file(), "a host proc-macro is kept")
            self.assertFalse((proc / "out" / f"proc-{live_hash}.pdb").exists())
            self.assertTrue((target / "thinlto-cache" / "llvmcache-1").is_file())
            self.assertFalse((target / "cargo-timings").exists())
            self.assertTrue((collector / "fingerprint").is_dir(), "the unit behind a copy Cargo hard-linked up is kept")
            self.assertTrue((app / "fingerprint").is_dir())
            self.assertFalse((collector / "out" / "collector.dll").exists())
            self.assertFalse((app / "out" / "battleplan.exe").exists())
            self.assertFalse((app / "out" / "battleplan.pdb").exists())
            self.assertFalse((cross_prof / "collector.dll").exists())
            self.assertFalse((cross_prof / "build" / "bar").exists())
            self.assertFalse(bar.exists())
            self.assertFalse((cross_prof / "build" / f"old-{live_hash}").exists())
            self.assertFalse((cross_prof / "battleplan.exe").exists())
            self.assertFalse((cross_prof / "battleplan.pdb").exists())
            self.assertFalse((host_prof / "battleplan").exists())
            for prof in (host_prof, cross_prof):
                for legacy in (".fingerprint", "deps", "incremental"):
                    self.assertFalse((prof / legacy).exists(), prof / legacy)
            self.assertEqual((target / rc.BUILT_FROM).read_text(encoding="utf-8").strip(), "a" * 40)

    def test_stage_xwin_copies_crt_and_sdk_without_pdbs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            msvc = root / "msvc"
            inc = root / "sdk_inc"
            lib = root / "sdk_lib"
            (msvc / "include").mkdir(parents=True)
            (msvc / "include" / "stdio.h").write_text("/* h */", encoding="utf-8")
            (msvc / "lib" / "x64").mkdir(parents=True)
            (msvc / "lib" / "x64" / "msvcrt.lib").write_bytes(b"lib")
            (msvc / "lib" / "x64" / "msvcrt.pdb").write_bytes(b"pdb")
            for sub in ("ucrt", "um", "shared"):
                (inc / sub).mkdir(parents=True)
                (inc / sub / f"{sub.title()}.h").write_text("/* h */", encoding="utf-8")
            for sub in ("ucrt", "um"):
                (lib / sub / "x64").mkdir(parents=True)
                (lib / sub / "x64" / "Kernel32.Lib").write_bytes(b"lib")
                (lib / sub / "x64" / "Kernel32.pdb").write_bytes(b"pdb")
            out = root / "out"
            copied = rc.stage_xwin(out, msvc=msvc, sdk_include=inc, sdk_lib=lib)
            self.assertEqual(copied, 7)
            self.assertTrue((out / "xwin" / "crt" / "include" / "stdio.h").is_file())
            self.assertTrue((out / "xwin" / "crt" / "lib" / "x86_64" / "msvcrt.lib").is_file())
            self.assertFalse((out / "xwin" / "crt" / "lib" / "x86_64" / "msvcrt.pdb").exists())
            self.assertTrue((out / "xwin" / "sdk" / "lib" / "um" / "x86_64" / "Kernel32.Lib").is_file())
            self.assertEqual((out / "xwin" / "DONE").read_text(encoding="utf-8").strip(), "x86_64")

    def test_a_saved_cache_retires_only_older_generations_of_its_own_name(self):
        def cache(name, inputs, commit, created):
            return {"id": len(name) + created, "key": f"{name}-{inputs * 64}-{commit * 40}", "createdAt": f"2026-12-2{created}T00:00:00Z"}

        saved = cache("rust-rust-linux", "a", "3", 3)
        older = [cache("rust-rust-linux", "a", "1", 1), cache("rust-rust-linux", "b", "2", 2)]
        others = [cache("rust-rust-linux", "a", "4", 4), cache("rust-rust-linux-clippy", "a", "1", 1),
                  cache("release-v3-linux-release-lto", "a", "1", 1), {"id": 9, "key": "xwin-sdk", "createdAt": "2026-12-20T00:00:00Z"}]
        self.assertEqual(rc.superseded(saved["key"], [*others, saved, *older]), older)
        self.assertEqual(rc.superseded(saved["key"], [*others, *older]), [])


if __name__ == "__main__":
    unittest.main()
