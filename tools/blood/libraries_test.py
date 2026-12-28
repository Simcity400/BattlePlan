import os
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest import mock

sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]
import blood
import libraries


class Libraries(unittest.TestCase):
    def test_every_folder_that_the_compiler_makes_for_a_test_program_gets_the_dlls(self):
        with tempfile.TemporaryDirectory() as held:
            tree = Path(held).resolve()
            for name in ("pkg/wgpu/lib/wgpu_native.dll", "pkg/window/native/sdl/SDL3.dll"):
                (tree / name).parent.mkdir(parents=True)
                (tree / name).write_bytes(b"library")
            with libraries.beside_tests(libraries.dlls(tree), held) as more:
                made = [Path(more["TEMP"]) / name for name in ("k2-cohort1", "k2-cohort2")]
                for place in made:
                    place.mkdir()
                until = time.monotonic() + 5
                while time.monotonic() < until and sum(len(list(place.iterdir())) for place in made) < 4:
                    time.sleep(0.01)
                self.assertEqual([sorted(one.name for one in place.iterdir()) for place in made], [["SDL3.dll", "wgpu_native.dll"]] * 2)
            self.assertFalse(Path(more["TEMP"]).exists())
            self.assertEqual((tree / "pkg/window/native/sdl/SDL3.dll").read_bytes(), b"library")

    def test_the_limits_are_the_compilers_and_no_scripts(self):
        shell = {name: value for name, value in os.environ.items() if name not in ("BLOOD_THREADS", "BLOOD_JOBS")}
        with mock.patch.object(blood.tickets, "held", return_value=[]), mock.patch.dict(os.environ, shell, clear=True):
            self.assertEqual((blood.environment(Path("kit"))["BLOOD_THREADS"], blood.environment(Path("kit"), compiles=False).get("BLOOD_THREADS")), ("4", None))


if __name__ == "__main__":
    unittest.main()
