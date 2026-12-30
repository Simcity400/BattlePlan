"""How the C libraries come into the tree: python tools/blood/libs_test.py"""
import hashlib
import http.client
import io
from pathlib import Path
import shutil
import sys
import tarfile
import tempfile
import unittest
import urllib.error
from unittest import mock

sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]

import libs


class Libraries(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.tree = self.folder / "tree"
        (self.tree / "libs").mkdir(parents=True)
        (self.tree / "pkg").mkdir()
        self.enterContext(mock.patch.object(libs, "TREE", self.tree))
        self.enterContext(mock.patch.object(libs, "shared", lambda: self.folder / "shared"))
        out = io.BytesIO()
        with tarfile.open(fileobj=out, mode="w:gz") as files:
            for name, data in (("lib-1/a.h", b"int a;\n"), ("lib-1/src/a.c", b"int a = 1;\n"), ("lib-1/other", b"x")):
                info = tarfile.TarInfo(name)
                info.size = len(data)
                files.addfile(info, io.BytesIO(data))
        self.data = out.getvalue()
        (self.folder / "lib-1.tar.gz").write_bytes(self.data)

    def pin(self, more, sha256=None):
        path = self.tree / "libs" / "lib.toml"
        path.write_text(f'address = "{(self.folder / "lib-1.tar.gz").as_uri()}"\nsha256 = "{sha256 or hashlib.sha256(self.data).hexdigest()}"\ninto = "pkg/lib"\n{more}', encoding="utf-8")
        return path

    def test_signer_installs_both_windows_libraries_on_a_clean_checkout(self):
        self.pin('[take]\n"lib-1/other" = "unrelated"\n')
        for name, files in (("accesskit", '"lib-1/a.h" = "libaccesskit.a"\n"lib-1/other" = "accesskit.lib"'),
                            ("sdl3", '"lib-1/other" = "SDL3.lib"')):
            manifest = self.tree / "libs" / f"{name}.toml"
            manifest.write_text(f'address = "lib-1.tar.gz"\nsha256 = "{hashlib.sha256(self.data).hexdigest()}"\n'
                                f'into = "pkg/{name}"\nlinux_build_root = "/build/"\n[take]\n{files}\n', encoding="utf-8")
        with mock.patch.object(sys, "argv", ["libs.py", "--signer", "--offline", "--from", str(self.folder)]):
            self.assertEqual(libs.main(), 0)
        self.assertEqual((self.tree / "pkg/accesskit/accesskit.lib").read_bytes(), b"x")
        self.assertEqual((self.tree / "pkg/sdl3/SDL3.lib").read_bytes(), b"x")
        self.assertFalse((self.tree / "pkg/lib").exists())

    def test_an_archive_is_fetched_once_and_only_what_is_wanted_is_laid(self):
        manifest = self.pin('[take]\n"lib-1/a.h" = "include/a.h"\n')
        self.assertEqual(libs.install(manifest, []), "laid into pkg/lib")
        self.assertEqual(sorted(path.name for path in (self.tree / "pkg" / "lib").rglob("*") if path.is_file()), [".pinned", "a.h"])
        self.assertEqual(libs.install(manifest, []), "is there")
        shutil.rmtree(self.tree / "pkg" / "lib")
        with mock.patch.object(libs.urllib.request, "urlopen", side_effect=OSError("no network")):
            self.assertEqual(libs.install(manifest, []), "laid into pkg/lib", "another worktree takes the kept archive")

    def test_an_interrupted_download_starts_over_and_only_verified_bytes_are_kept(self):
        pin = {"address": "https://example.invalid/lib.tar.gz", "sha256": hashlib.sha256(self.data).hexdigest()}
        kept = libs.shared() / "archives" / pin["sha256"]
        reset = urllib.error.URLError(ConnectionResetError(104, "Connection reset by peer"))
        outage = urllib.error.HTTPError(pin["address"], 503, "busy", {}, io.BytesIO())
        broken = mock.MagicMock()
        broken.__enter__.return_value.read.side_effect = http.client.IncompleteRead(b"part")
        replies = [reset, outage, broken, io.BytesIO(self.data)]
        with mock.patch("time.sleep"), mock.patch.object(libs.urllib.request, "urlopen", side_effect=replies):
            self.assertEqual(libs.archive(pin, []), self.data)
        self.assertTrue(outage.closed)
        self.assertEqual(kept.read_bytes(), self.data)

    def test_permanent_errors_and_wrong_bytes_are_final_and_outages_still_fail(self):
        pin = {"address": "https://example.invalid/lib.tar.gz", "sha256": hashlib.sha256(self.data).hexdigest()}
        missing = urllib.error.HTTPError(pin["address"], 404, "missing", {}, io.BytesIO())
        cases = [(missing, urllib.error.HTTPError, 1), (io.BytesIO(b"wrong"), libs.Refused, 1), (TimeoutError(), TimeoutError, 4)]
        for result, error, attempts in cases:
            get = mock.Mock(side_effect=[result] * attempts)
            with self.subTest(error=error), mock.patch("time.sleep"), mock.patch.object(libs.urllib.request, "urlopen", get):
                with self.assertRaises(error):
                    libs.archive(pin, [])
                self.assertEqual(get.call_count, attempts)
                self.assertFalse((libs.shared() / "archives" / pin["sha256"]).exists())

    def test_other_bytes_than_the_pinned_ones_are_refused_wherever_they_come_from(self):
        manifest = self.pin('[take]\n"lib-1/a.h" = "a.h"\n', "0" * 64)
        with self.assertRaisesRegex(libs.Refused, "not the pinned 000"):
            libs.install(manifest, [])
        kept = self.folder / "shared" / "archives" / ("0" * 64)
        self.assertFalse(kept.exists())
        kept.parent.mkdir(parents=True)
        kept.write_bytes(b"damaged")
        with self.assertRaisesRegex(libs.Refused, "not the pinned 000"):
            libs.install(manifest, [])
        self.assertFalse(kept.exists(), "a kept archive that was damaged is fetched again")

    def test_sysroot_inputs_are_installed_for_the_linker(self):
        manifest = self.pin('[sysroot]\n"lib-1/other" = "libm.so"\n')
        self.assertEqual(libs.install(manifest, []), "laid into pkg/lib")
        self.assertEqual((self.tree / "pkg/lib/libm.so").read_bytes(), b"x")
        (self.tree / "pkg/lib/libm.so").unlink()
        self.assertEqual(libs.install(manifest, []), "laid into pkg/lib")
        self.assertEqual((self.tree / "pkg/lib/libm.so").read_bytes(), b"x")

    def test_offline_setup_names_a_missing_archive_and_repairs_a_partial_install(self):
        manifest = self.pin('[take]\n"lib-1/src" = "src"\n')
        with mock.patch.object(libs.urllib.request, "urlopen", side_effect=AssertionError("network")):
            with self.assertRaisesRegex(libs.Refused, "lib-1.tar.gz"):
                libs.install(manifest, [], offline=True)
            libs.install(manifest, [self.folder], offline=True)
            path = self.tree / "pkg/lib/src/a.c"
            path.write_bytes(b"changed")
            libs.install(manifest, [self.folder], offline=True)
            self.assertEqual(path.read_bytes(), b"int a = 1;\n")

    def test_prebuilt_library_is_bound_to_every_patch(self):
        manifest = self.pin('patches = ["change.patch"]\n[cargo]\n')
        pin = {"cargo": {}, "patches": ["change.patch"]}
        patch = manifest.with_suffix("") / "change.patch"
        patch.parent.mkdir()
        patch.write_bytes(b"one")
        files = self.folder / "native/lib"
        files.mkdir(parents=True)
        (files / "lib.a").write_bytes(b"built")
        kit = ({"native": {"lib": libs.recipe(manifest, pin)}, "toolchain": "kit", "archive": "kit.tar.gz"}, self.folder)
        self.assertEqual(libs.install(manifest, [], offline=True, kit=kit), "laid into pkg/lib")
        patch.write_bytes(b"two")
        with self.assertRaisesRegex(libs.Refused, "kit.tar.gz"):
            libs.install(manifest, [], offline=True, kit=kit)

    @unittest.skipUnless(shutil.which("bash"), "needs bash")
    def test_a_library_that_is_built_here_is_built_once_and_again_after_its_script_changed(self):
        script = self.tree / "libs" / "lib.sh"
        script.write_text('cat "$1/src/a.c" "$1/a.h" > "$2/lib.a"\necho built >> "$2/../../../runs"\n', encoding="utf-8", newline="\n")
        build = '[build]\nsystem = "{}"\nscript = "lib.sh"\nsource = "lib-1"\nmakes = ["lib.a"]\n'
        self.assertEqual(libs.install(self.pin(build.format("elsewhere")), []), "is for elsewhere")
        manifest = self.pin(build.format(sys.platform))
        for _ in range(2):
            libs.install(manifest, [])
            self.assertEqual((self.tree / "pkg" / "lib" / "lib.a").read_bytes(), b"int a = 1;\nint a;\n")
            shutil.rmtree(self.tree / "pkg" / "lib")
        runs = self.folder / "shared" / "runs"
        self.assertEqual(runs.read_text().split(), ["built"])
        script.write_text(script.read_text(encoding="utf-8") + "true\n", encoding="utf-8", newline="\n")
        libs.install(manifest, [])
        self.assertEqual(runs.read_text().split(), ["built", "built"])


if __name__ == "__main__":
    unittest.main()
