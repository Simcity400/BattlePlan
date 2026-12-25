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
        self.write("toolchain/pin.toml", "[win32]\n")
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
        with contextlib.redirect_stderr(io.StringIO()):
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

    def test_a_build_that_fails_leaves_nothing_that_looks_finished(self):
        self.answer = 1
        with self.assertRaisesRegex(bgpu.Refused, "was not built"):
            self.make()
        self.assertEqual(list((self.folder / "shared" / "libs").glob("bgpu-*")), [])
        self.answer = 0
        self.assertTrue((self.make() / NAME).is_file())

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
        self.write("libs/wgpu-native.toml", 'into = "pkg/wgpu/lib"\npatches = []\n[cargo]\n')
        self.write("pkg/wgpu/calls.blood", "")
        native = self.folder / "native"
        native.mkdir()
        for name in (NAME, "webgpu.h"):
            (native / name).write_text("wgpu-native")
        self.enterContext(mock.patch.object(cargo_lib, "built", lambda manifest, pin: native))
        self.enterContext(mock.patch.object(cargo_lib, "mark", lambda manifest, pin: "of wgpu-native"))
        self.enterContext(mock.patch.object(libs, "stand_in", lambda: ""))

        def lay(word=None):
            with mock.patch.dict(os.environ, {"WGPU": word} if word else {}), contextlib.redirect_stdout(io.StringIO()) as said, contextlib.redirect_stderr(said):
                code = libs.main()
            return code, said.getvalue(), *((self.tree / "pkg/wgpu/lib" / name).read_text() for name in (NAME, "webgpu.h"))

        self.assertEqual(lay()[2:], ("wgpu-native", "wgpu-native"))
        self.assertEqual(self.built, [], "nobody builds bgpu who did not ask for it")
        self.assertEqual(lay("bgpu")[2:], ("bgpu, build 1", "wgpu-native"))
        self.assertIn("wgpu-native: is there", lay("bgpu")[1])
        self.assertEqual(lay()[2:], ("wgpu-native", "wgpu-native"))
        code, said, *_ = lay("dawn")
        self.assertEqual(code, 1)
        self.assertIn("and not dawn", said)
        self.assertEqual(len(self.built), 1)


if __name__ == "__main__":
    unittest.main()
