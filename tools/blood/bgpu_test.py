"""When tools/blood/bgpu.py builds our graphics library, and which one tools/blood/libs.py lays in place: python tools/blood/bgpu_test.py"""
import contextlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import bgpu
import blood
import cargo_lib
import libs

NAME = bgpu.SYSTEMS[bgpu.HERE][0]


class Library(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()
        self.tree, self.built, self.answer = self.folder / "blood", [], 0
        for owner, name, value in ((blood, "shared", lambda: self.folder / "shared"), (blood, "TREE", self.tree), (libs, "TREE", self.tree), (bgpu, "FOLDER", self.tree / "vendor" / "bgpu"),
                                   (blood, "compiler", self.compile), (blood, "wide_instructions", lambda program: 0), (sys, "argv", ["libs.py"])):
            self.enterContext(mock.patch.object(owner, name, value))
        self.enterContext(mock.patch.dict(os.environ))
        os.environ.pop("WGPU", None)
        self.write("toolchain/pin.toml", "[win32]\ntoolchain = 'made'\n")
        self.write("vendor/bgpu/pkg/core.blood", "namespace core\n")
        for name in bgpu.NOTICES:
            self.write(f"vendor/bgpu/{name}", name)

    def write(self, name, text):
        path = self.tree / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def compile(self, command, arguments, tree=None, **more):
        self.built.append((command, tree))
        if command == "build" and not self.answer:
            Path(arguments[arguments.index("-o") + 1]).write_text(f"bgpu, build {len(self.built)}")
        return self.answer

    def make(self):
        with contextlib.redirect_stderr(io.StringIO()), mock.patch.object(blood.glibc, "check_file", return_value=0):
            return bgpu.built()

    def test_it_is_built_once_for_each_state_of_its_sources(self):
        first = self.make()
        self.assertEqual((first / NAME).read_text(), "bgpu, build 1")
        self.assertEqual(sorted(path.name for path in first.iterdir()), sorted([NAME, *bgpu.NOTICES]))
        self.write("vendor/bgpu/.blood/journal", "what the compiler keeps is no source")
        self.assertEqual((self.make(), self.built), (first, [("build", bgpu.FOLDER)]))
        source = self.write("vendor/bgpu/pkg/core.blood", "namespace core\n\npub fn changed() {}\n")
        self.assertNotEqual(self.make(), first)
        source.write_text("namespace core\n", encoding="utf-8")
        self.assertEqual((self.make(), len(self.built)), (first, 2), "an earlier state is kept")
        self.write("vendor/bgpu/pkg/build/more.blood", "namespace build\n")
        self.assertNotEqual(self.make(), first, "a package of ours may be called build")

    def test_a_build_that_fails_leaves_nothing_that_looks_finished(self):
        self.answer = 1
        with self.assertRaisesRegex(bgpu.Refused, "was not built"):
            self.make()
        self.assertEqual(list((self.folder / "shared" / "libs").glob("bgpu-*")), [])
        self.answer = 0
        self.assertTrue((self.make() / NAME).is_file())

    def test_linux_tests_link_the_same_shared_library_as_the_app(self):
        with mock.patch.object(blood, "compiler", wraps=self.compile) as compiler, mock.patch.object(blood.glibc, "check_file", return_value=0):
            self.answer = 1
            with self.assertRaises(bgpu.Refused):
                bgpu.built("linux")
            self.answer = 0
            folder = bgpu.built("linux")
            command, words = compiler.call_args.args
            self.assertEqual((command, words[:3]), ("build", ["pkg/bgpu-c", "--emit", "cdylib"]))
            self.assertEqual(words[words.index("--target") + 1], blood.LINUX_TARGET)
            self.assertEqual((folder / "libwgpu_native.so").read_text(), "bgpu, build 2")
            self.assertEqual(bgpu.built("linux"), folder)
            self.assertEqual(compiler.call_count, 2)

    def test_a_linux_library_asking_for_newer_glibc_is_refused(self):
        import glibc_test

        def emit_bad(command, arguments, tree=None, **more):
            Path(arguments[arguments.index("-o") + 1]).write_bytes(
                glibc_test.elf_with([("libc.so.6", [(2, "GLIBC_2.38")])], [("__isoc23_strtol", 2, False)])
            )
            return 0

        with mock.patch.object(blood, "compiler", emit_bad), contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaisesRegex(bgpu.Refused, "newer glibc"):
                bgpu.built("linux")
        self.assertEqual(list((self.folder / "shared" / "libs").glob("bgpu-linux-*")), [])

    def test_cached_linux_bgpu_and_wgpu_native_asking_for_newer_glibc_are_refused(self):
        import glibc_test

        bad_elf = glibc_test.elf_with([("libc.so.6", [(2, "GLIBC_2.38")])], [("__isoc23_strtol", 2, False)])
        cached = self.folder / "shared" / "libs" / f"bgpu-linux-{bgpu.mark('linux')[:16]}"
        cached.mkdir(parents=True)
        (cached / "libwgpu_native.so").write_bytes(bad_elf)
        with contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaisesRegex(bgpu.Refused, "cached bgpu"):
                bgpu.built("linux")

        manifest = self.write("libs/wgpu-native.toml", 'into = "pkg/wgpu/lib"\npatches = []\n[cargo]\n')
        pin = {"patches": [], "into": "pkg/wgpu/lib", "take": {}, "take_linux": {"target/release/libwgpu_native.so": "libwgpu_native.so"}}
        with mock.patch.object(cargo_lib, "git_common_dir", lambda _: self.folder / "git"), \
                mock.patch.object(cargo_lib.sys, "platform", "linux"), \
                mock.patch.object(cargo_lib, "mark", lambda m, p: "0" * 64), \
                contextlib.redirect_stderr(io.StringIO()):
            wgpu_cache = self.folder / "git" / "blood" / "libs" / f"wgpu-native-{'0' * 16}"
            wgpu_cache.mkdir(parents=True)
            (wgpu_cache / "libwgpu_native.so").write_bytes(bad_elf)
            with self.assertRaisesRegex(RuntimeError, "newer glibc"):
                cargo_lib.built(manifest, pin)
            installed = self.folder / "installed"
            installed.mkdir()
            (installed / ".pinned").write_text("0" * 64)
            (installed / "libwgpu_native.so").write_bytes(bad_elf)
            with self.assertRaisesRegex(RuntimeError, "newer glibc"):
                cargo_lib.install(manifest, pin, installed, ".pinned")

    def test_it_is_proven_once_for_each_state(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.answer = 1
            self.assertEqual((bgpu.proven(), [command for command, _ in self.built]), (1, ["check"]))
            self.answer = 0
            self.assertEqual((bgpu.proven(), bgpu.proven()), (0, 0))
            self.assertEqual([command for command, _ in self.built], ["check", "check", "test"])
            made = self.make()
            self.write("vendor/bgpu/pkg/core_tests.blood", "namespace core\n")
            self.assertEqual((self.make(), bgpu.proven(), len(self.built)), (made, 0, 6), "a new test is proven and makes no new library")

    def test_the_word_decides_which_library_lies_there(self):
        self.enterContext(mock.patch.object(blood.glibc, "check_file", return_value=0))
        self.write("libs/wgpu-native.toml", 'into = "pkg/wgpu/lib"\npatches = []\n[cargo]\n')
        self.write("pkg/wgpu/calls.blood", "")
        native = self.folder / "native"
        native.mkdir()
        for name in (NAME, "webgpu.h"):
            (native / name).write_text("wgpu-native")
        self.enterContext(mock.patch.object(cargo_lib, "built", lambda manifest, pin: native))
        self.enterContext(mock.patch.object(cargo_lib, "mark", lambda manifest, pin: "of wgpu-native"))
        self.enterContext(mock.patch.object(blood, "setting", lambda name: ""))

        def lay(word=None):
            with mock.patch.dict(os.environ, {"WGPU": word} if word else {}), contextlib.redirect_stdout(io.StringIO()) as said, contextlib.redirect_stderr(said):
                code = libs.main()
            return code, said.getvalue(), *((self.tree / "pkg/wgpu/lib" / name).read_text() for name in (NAME, "webgpu.h"))

        folder = self.tree / "pkg/wgpu/lib"
        self.assertEqual((lay("wgpu-native")[2:], bgpu.lies_in(folder)), (("wgpu-native", "wgpu-native"), False))
        self.assertEqual(self.built, [], "nobody builds bgpu who asked for the other")
        self.assertEqual((lay()[2:], bgpu.lies_in(folder)), (("bgpu, build 1", "wgpu-native"), True))
        self.assertIn("wgpu-native: is there", lay("bgpu")[1])
        (folder / NAME).write_text("old library with the same exports")
        self.assertEqual(lay()[2], "bgpu, build 1")
        self.assertEqual((lay("wgpu-native")[2:], bgpu.lies_in(folder)), (("wgpu-native", "wgpu-native"), False))
        code, said, *_ = lay("dawn")
        self.assertEqual(code, 1)
        self.assertIn("and not dawn", said)
        self.assertEqual(len(self.built), 1)


if __name__ == "__main__":
    unittest.main()
