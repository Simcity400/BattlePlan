"""Tests for tools/release_cache.py."""
import json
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
            for prof in (host_prof, cross_prof):
                for sub in (".fingerprint", "build", "deps", "incremental"):
                    (prof / sub).mkdir(parents=True)

            live_hash = "0123456789abcdef"
            dead_hash = "fedcba9876543210"
            (cross_prof / "deps" / f"libfoo-{live_hash}.rlib").write_bytes(b"live")
            (cross_prof / "deps" / f"libbar-{dead_hash}.rlib").write_bytes(b"dead")
            (cross_prof / ".fingerprint" / f"foo-{live_hash}").mkdir()
            (cross_prof / ".fingerprint" / f"bar-{dead_hash}").mkdir()
            (cross_prof / "build" / f"foo-{live_hash}").mkdir()
            (cross_prof / "build" / f"bar-{dead_hash}").mkdir()
            (cross_prof / "battleplan.exe").write_bytes(b"exe")
            (cross_prof / "battleplan.pdb").write_bytes(b"pdb")
            (cross_prof / "deps" / f"battleplan-{live_hash}.exe").write_bytes(b"exe")
            (cross_prof / "deps" / f"collector-{live_hash}.dll").write_bytes(b"dll")
            (host_prof / "battleplan").write_bytes(b"elf")
            (host_prof / "deps" / f"libproc-{live_hash}.so").write_bytes(b"proc")
            (host_prof / "deps" / f"proc_macro-{live_hash}.dll").write_bytes(b"proc-win")
            (target / "thinlto-cache").mkdir()
            (target / "thinlto-cache" / "llvmcache-1").write_bytes(b"obj")
            (target / "cargo-timings").mkdir()
            (target / "cargo-timings" / "cargo-timing.html").write_text("const UNIT_DATA = [];", encoding="utf-8")

            messages = root / "cargo.jsonl"
            messages.write_text(
                "\n".join([
                    json.dumps({"reason": "compiler-artifact", "filenames": [str(cross_prof / "deps" / f"libfoo-{live_hash}.rlib")]}),
                    json.dumps({"reason": "build-script-executed", "out_dir": str(cross_prof / "build" / f"foo-{live_hash}" / "out")}),
                ]) + "\n",
                encoding="utf-8",
            )

            live_count, removed = rc.prune_target(target, messages, commit="a" * 40)
            self.assertEqual(live_count, 1)
            self.assertGreaterEqual(removed, 10)
            self.assertTrue((cross_prof / "deps" / f"libfoo-{live_hash}.rlib").is_file())
            self.assertTrue((cross_prof / ".fingerprint" / f"foo-{live_hash}").is_dir())
            self.assertTrue((cross_prof / "build" / f"foo-{live_hash}").is_dir())
            self.assertTrue((host_prof / "deps" / f"libproc-{live_hash}.so").is_file())
            self.assertTrue((host_prof / "deps" / f"proc_macro-{live_hash}.dll").is_file())
            self.assertTrue((target / "thinlto-cache" / "llvmcache-1").is_file())
            self.assertFalse((target / "cargo-timings").exists())
            self.assertFalse((cross_prof / "deps" / f"collector-{live_hash}.dll").exists())
            self.assertFalse((cross_prof / "deps" / f"libbar-{dead_hash}.rlib").exists())
            self.assertFalse((cross_prof / ".fingerprint" / f"bar-{dead_hash}").exists())
            self.assertFalse((cross_prof / "build" / f"bar-{dead_hash}").exists())
            self.assertFalse((cross_prof / "battleplan.exe").exists())
            self.assertFalse((cross_prof / "battleplan.pdb").exists())
            self.assertFalse((cross_prof / "deps" / f"battleplan-{live_hash}.exe").exists())
            self.assertFalse((host_prof / "battleplan").exists())
            self.assertFalse((cross_prof / "incremental").exists())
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


if __name__ == "__main__":
    unittest.main()
