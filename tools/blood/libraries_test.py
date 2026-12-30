import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]
import blood
import libraries


class Libraries(unittest.TestCase):
    def test_linux_cohorts_get_the_shared_graphics_library_but_not_the_link_sysroot(self):
        with tempfile.TemporaryDirectory() as held:
            tree = Path(held)
            sysroot = tree / "pkg/sys/native/glibc-2.34/libc.so"
            sysroot.parent.mkdir(parents=True)
            sysroot.touch()
            self.assertEqual(libraries.for_tests(tree, "linux"), [])
            library = tree / "pkg/wgpu/lib/libwgpu_native.so"
            library.parent.mkdir(parents=True)
            library.touch()
            self.assertEqual(libraries.for_tests(tree, "linux"), [library])

    def test_each_windows_test_program_gets_the_dlls_beside_it(self):
        with tempfile.TemporaryDirectory() as held:
            tree = Path(held)
            for name in ("pkg/wgpu/lib/wgpu_native.dll", "pkg/window/native/sdl/SDL3.dll"):
                (tree / name).parent.mkdir(parents=True)
                (tree / name).write_bytes(b"library")
            for name in ("one", "two"):
                stage = tree / name
                data = stage / "test-data"
                data.mkdir(parents=True)
                libraries.stage(tree, "windows", stage)
                self.assertEqual(sorted(path.name for path in stage.glob("*.dll")), ["SDL3.dll", "wgpu_native.dll"])
                self.assertEqual(list(data.iterdir()), [])
                self.assertEqual((stage / "SDL3.dll").read_bytes(), b"library")
            self.assertEqual((tree / "pkg/window/native/sdl/SDL3.dll").read_bytes(), b"library")

    def test_the_limits_are_the_compilers_and_no_scripts(self):
        shell = {name: value for name, value in os.environ.items() if name != "NEW_THREADS"}
        with mock.patch.object(blood.tickets, "held", return_value=[]), mock.patch.dict(os.environ, shell, clear=True):
            self.assertEqual((blood.environment(Path("kit"))["NEW_THREADS"], blood.environment(Path("kit"), compiles=False).get("NEW_THREADS")), ("4", None))


if __name__ == "__main__":
    unittest.main()
