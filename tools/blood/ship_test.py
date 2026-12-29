"""The one command that makes the Windows setup, with stand-ins for what compiles and packs: python tools/blood/ship_test.py"""
import hashlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock
import zipfile

sys.path[:0] = [str(Path(__file__).resolve().parent)]

import packages
import ship
from tickets import Refused


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


class Ship(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.root, self.other, self.out = (self.home / name for name in ("app", "recorder", "out"))
        for tree in (self.root, self.other):
            self.write(tree / "tools" / "blood.py", "")
            self.write(tree / "workspace.blood", "")
        self.heads = {self.root: "a" * 40, self.other: "b" * 40}
        self.dirty = set()
        self.libraries = {name: self.root / "lib" / name for name in ("SDL3.dll", "wgpu_native.dll")}
        for name, path in self.libraries.items():
            self.write(path, name)
        self.write(self.root / "lib" / ".pinned", "of wgpu-native bgpu-windows-0123")
        packed = io.BytesIO()
        with zipfile.ZipFile(packed, "w") as files:
            files.writestr("nsis-3.13/makensis.exe", "")
        self.manifest = {
            "tools": {"nsis": {"version": "3.13", "archive_sha256": "n", "binary_name": "makensis.exe"}},
            "entries": [*({"path": name, "origin": "blood", "program": key} for key, name in ship.PROGRAMS.items()),
                        {"path": "SDL3.dll", "origin": "library", "sha256": digest("SDL3.dll")}, {"path": "wgpu_native.dll", "origin": "blood"}],
        }
        self.asked, self.built, self.terms = [], [], None
        for patch in (mock.patch.object(ship, "ROOT", self.root), mock.patch.object(ship, "run", self.ran), mock.patch.object(ship.shutil, "which", return_value="7z"),
                      mock.patch.object(ship, "git", self.git), mock.patch.object(ship, "git_common_dir", return_value=self.root / ".git"),
                      mock.patch.object(packages, "manifest", lambda platform, root: self.manifest), mock.patch.object(packages, "libraries", lambda root: self.libraries),
                      mock.patch.object(ship.libs, "archive", lambda pin, folders: packed.getvalue()), mock.patch("builtins.print")):
            patch.start()
            self.addCleanup(patch.stop)

    def write(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def git(self, tree, *words):
        if words == ("status", "--porcelain"):
            return " M tools/blood.py" if tree in self.dirty else ""
        self.assertEqual(words, ("show", "-s", "--format=%H %ct", "HEAD"))
        return self.heads[tree] + " 1000"

    def ran(self, what, *command, cwd=None, **more):
        self.asked.append(what)
        words = [str(word) for word in command]
        if "build" in words:
            name = words[-1]
            self.built.append((name, Path(cwd), more["BATTLEPLAN_VERSION"], more["BATTLEPLAN_RELEASES"]))
            self.write(Path(cwd) / "build" / "release" / ship.PROGRAMS[name], f"{name} of {Path(cwd).name}")
        elif "pack" in words:
            self.assertEqual(words[words.index("--profile") + 1], "release")
            given, package = (Path(words[words.index(flag) + 1]) for flag in ("--prebuilt-dir", "--out"))
            self.assertEqual(json.loads((given / "tested-libraries.json").read_text()),
                             {name: digest(name) for name in self.libraries})
            entries = [{"path": path.name, "size": path.stat().st_size, "sha256": digest(path.read_text(encoding="utf-8"))}
                       for path in sorted(given.iterdir()) if path.suffix != ".json"]
            self.write(package / "windows-package-manifest.json", json.dumps({"installer": {"filename": "setup.exe", "size": 5, "sha256": "s"}, "entries": [*entries, {"path": "a.lnk"}]}))
        elif "LEAK_GATE_TERMS" in more:
            self.terms = json.loads(more["LEAK_GATE_TERMS"])

    def shipped(self, *words):
        code = ship.main(["--version", "1.2.3", "--out", str(self.out), *words])
        return code, json.loads((self.out / "ship.json").read_text(encoding="utf-8")) if (self.out / "ship.json").is_file() else None

    def refusal(self, why, *words):
        with mock.patch.object(ship.sys, "stderr", io.StringIO()), mock.patch("builtins.print") as said:
            self.assertEqual(self.shipped(*words), (1, None))
        self.assertRegex(said.call_args[0][0], why)
        self.assertEqual(self.built, [], "nothing is compiled before it is refused")

    def test_one_checkout_makes_a_release(self):
        code, record = self.shipped("--feed", "https://example.invalid/releases")
        self.assertEqual((code, record["release"]), (0, True))
        self.assertEqual(self.built, [(name, self.root, "1.2.3", "https://example.invalid/releases") for name in ship.PROGRAMS])
        self.assertEqual(set(record["commits"].values()), {self.heads[self.root]})
        self.assertEqual({entry["path"]: entry["sha256"] for entry in record["installed"]},
                         {**{name: digest(name) for name in self.libraries},
                          **{file: digest(f"{name} of app") for name, file in ship.PROGRAMS.items()}})
        self.assertLess(self.asked.index("the check of the package lists"), self.asked.index("the build of cli"))
        self.assertEqual(self.asked[-3:], ["the packing of the setup", "the check of the setup", "the search for paths of this computer"])
        self.assertLessEqual({str(self.root), str(Path.home()), str(self.out)}, set(self.terms))

    def test_programs_of_two_checkouts_are_no_release_and_each_says_its_commit(self):
        code, record = self.shipped("--tree", f"recorder,collector={self.other}")
        self.assertEqual((code, record["release"], record["feed"]), (0, False, None))
        self.assertEqual({name: where for name, where, *_ in self.built}, {"cli": self.root, "battleplan": self.root, "recorder": self.other, "collector": self.other})
        self.assertEqual({record["commits"][name] for name in ("recorder", "collector")}, {self.heads[self.other]})
        self.assertIn(str(self.other), self.terms)

    def test_the_checkout_that_packs_the_programs_is_checked_even_if_another_one_supplies_them_all(self):
        elsewhere = f"{','.join(ship.PROGRAMS)}={self.other}"
        self.dirty.add(self.root)
        self.refusal("has changes that are in no commit", "--tree", elsewhere)
        self.dirty.clear()
        code, record = self.shipped("--tree", elsewhere)
        self.assertEqual((code, record["release"]), (0, False))
        self.assertEqual(set(record["commits"].values()), {self.heads[self.other]})

    def test_a_tree_moving_during_the_build_cannot_sign_its_old_name_to_the_result(self):
        def move_head(what, *command, **more):
            self.ran(what, *command, **more)
            self.heads[self.root] = "c" * 40

        with mock.patch.object(ship, "run", move_head), mock.patch.object(ship.sys, "stderr", io.StringIO()):
            self.assertEqual(self.shipped(), (1, None))

    def test_a_finished_program_is_taken_and_not_built(self):
        self.write(self.home / "finished" / "battleplan.exe", "finished")
        code, record = self.shipped("--programs", str(self.home / "finished"))
        self.assertEqual((code, record["release"], record["commits"]["battleplan"]), (0, False, "a finished program"))
        self.assertNotIn("battleplan", [name for name, *_ in self.built])
        self.assertIn(digest("finished"), [entry["sha256"] for entry in record["installed"]])

    def test_rejects_an_invalid_channel_before_building(self):
        self.refusal("Stable channel", "--version", "1.2.3-beta")
        self.assertFalse(self.out.exists())

    def test_private_terms_are_checked_before_building_and_retained_with_the_paths(self):
        with mock.patch.dict(os.environ, {"LEAK_GATE_TERMS": "malformed"}):
            self.refusal("LEAK_GATE_TERMS")
        with mock.patch.dict(os.environ, {"LEAK_GATE_TERMS": '["private term"]'}):
            self.assertEqual(self.shipped()[0], 0)
        self.assertIn("private term", self.terms)

    def test_rejects_a_private_profile_before_laying_out_the_repository(self):
        with mock.patch.dict(os.environ, {"LOCALAPPDATA": str(self.home)}):
            self.out = self.home / "BattlePlan" / "stage"
            self.refusal("user data directory")
        self.assertFalse(self.out.exists())

    def test_what_is_wrong_is_said_before_anything_is_compiled(self):
        self.write(self.libraries["SDL3.dll"], "another one")
        self.refusal(f"SDL3.dll is {digest('another one')}, and packaging/windows/shipped.json pins {digest('SDL3.dll')}")
        self.write(self.libraries["SDL3.dll"], "SDL3.dll")
        self.write(self.root / "lib" / ".pinned", "of wgpu-native")
        self.out = self.home / "first"
        self.refusal("is wgpu-native, and the packages ship our own graphics library")
        self.write(self.root / "lib" / ".pinned", "of wgpu-native bgpu-windows-0123")
        self.out = self.home / "second"
        self.dirty.add(self.other)
        self.refusal("has changes that are in no commit", "--tree", f"recorder={self.other}")
        self.refusal("name some of cli, collector, recorder, battleplan", "--tree", f"viewer={self.other}")
        self.refusal("holds none of battleplan-cli.exe", "--programs", str(self.home))
        self.refusal("is no release|version", "--version", "one")
        self.write(self.out / "old", "")
        self.refusal("is not empty")

    def test_a_step_that_fails_ends_it(self):
        mock.patch.stopall()
        with self.assertRaisesRegex(Refused, "the build of cli ended with 3"):
            ship.run("the build of cli", sys.executable, "-c", "raise SystemExit(3)", cwd=self.home)


if __name__ == "__main__":
    unittest.main()
