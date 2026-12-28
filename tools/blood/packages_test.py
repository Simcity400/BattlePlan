from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest import mock

sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]
import packages

HELD = ("tools/shipped.json", "packaging/windows/shipped.json", "packaging/linux/deb/shipped.json", "packaging/linux/appimage/shipped.json", "packaging/updater.pub", *packages.SETUP)
KEY = "the public key"
BLOOD = {
    "apps/battleplan/main.blood": "app.start.run(words, shipped.MADE)",
    "apps/recorder/main.blood": "tray.program.run(words, shipped.MADE)",
    packages.INSTALLER: (
        'let guard = Shell.open_mutex(0x0010_0000, 0, wide("Local\\\\BattlePlan.Setup"))\n'
        r'let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan"'
    ),
    packages.TRAY: 'pub const STARTUP: str = "--startup"\npub const RUN_KEY: str = r"Software\\Microsoft\\Windows\\CurrentVersion\\Run"\npub const RUN_VALUE: str = "BattlePlan Recorder"',
    packages.PIPE: '"\\\\\\\\.\\\\pipe\\\\BattlePlan.$session.${if role == .Dashboard { "dashboard" } else { "recorder" }}"',
    packages.FLAGS: 'if role == .Dashboard { "/P /R" } else { "/P /BATTLEPLANRECORDER" }',
    packages.FEED: f'pub const PUBLIC_KEY: str = "{KEY}"',
    "pkg/recorder/proton/prefix.blood": 'pub const WINDOWS_FILES: [str; 6] = ["battleplan.exe", "battleplan-recorder.exe", "battleplan-cli.exe", "collector.dll", "SDL3.dll", "wgpu_native.dll"]',
    "pkg/recorder/native/native.blood": 'pub const PROGRAM: str = "battleplan-linux-recorder"',
    "pkg/publish/games/started.blood": 'pub const LIBRARY: str = "libbattleplan_collector.so"',
    "libs/sdl3.toml": 'into = "pkg/window/native/sdl"\n[take]\n"a/SDL3.dll" = "SDL3.dll"\n"a/SDL3.lib" = "SDL3.lib"',
    "libs/wgpu-native.toml": 'into = "pkg/wgpu/lib"\n[take]\n"wgpu.h" = "wgpu.h"\n[take_win32]\n"a.dll" = "wgpu_native.dll"\n[take_linux]\n"a.so" = "libwgpu_native.so"',
}


def today(path):
    """Where a file of the packages lies: in blood/switch/new until the switch, and in its place afterwards."""
    new = packages.ROOT / "blood" / "switch" / "new" / path
    return new if new.is_file() else packages.ROOT / path


class Fixture(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name).resolve()
        for path in HELD:
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(today(path), self.root / path)
        for path, text in BLOOD.items():
            self.write(path, text + "\n")
        self.write("packaging/updater.pub", KEY + "\n")
        self.write("tools/blood/linux.py", "")
        patch = mock.patch.object(packages, "workspace", side_effect=Path)
        patch.start()
        self.addCleanup(patch.stop)

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text, encoding="utf-8")

    def change(self, path, before, after):
        text = (self.root / path).read_text(encoding="utf-8")
        self.assertIn(before, text)
        self.write(path, text.replace(before, after))

    def said(self, *parts):
        with mock.patch.object(packages, "PARTS", parts):
            return packages.problems(self.root)


class Check(Fixture):
    def test_the_link_sysroot_is_never_gathered_as_a_runtime_library(self):
        for name in ("libm.so", "libgcc_s.so", "libstdc++.so"):
            self.write(f"libs/{name}.toml", f'into = "pkg/sys/native/link"\n[sysroot]\n"usr/lib/{name}" = "{name}"\n')
        self.assertEqual(sorted(packages.libraries(self.root)), ["SDL3.dll", "libwgpu_native.so", "wgpu_native.dll"])
        self.assertEqual(self.said(packages.unshipped), [])

    def test_what_is_shipped_is_what_the_programs_ask_for(self):
        self.assertEqual(self.said(packages.unshipped, packages.setup, packages.linux, packages.key), [])
        self.assertEqual(packages.files("windows-x86_64", self.root)[:3], ["battleplan.exe", "battleplan-recorder.exe", "collector.dll"])
        self.assertNotIn("BattlePlan ({label}).lnk", packages.files("windows-x86_64", self.root))
        with self.assertRaisesRegex(packages.Refused, "is not one of windows-x86_64"):
            packages.files("windows-arm64", self.root)

    def test_a_library_that_no_package_ships_is_named(self):
        self.write("libs/new.toml", 'into = "pkg/x"\n[take]\n"a" = "New.dll"\n"b" = "libnew.so"')
        found = "\n".join(self.said(packages.unshipped))
        for wanted in ("New.dll beside our programs, but no Windows package", "linux-deb-amd64 doesn't ship usr/lib/battleplan/proton/New.dll", "linux-appimage-x86_64 doesn't ship usr/lib/battleplan/libnew.so"):
            self.assertIn(wanted, found)

    def test_a_graphics_library_whose_patches_changed_behind_its_pin_is_named(self):
        pin = 'commit = "c"\npatches = ["a.patch"]\n[cargo]\nfeatures = ["dx12"]\n'
        self.write("libs/wgpu-native.toml", pin)
        self.write("libs/wgpu-native/a.patch", "one\n")
        self.write("rust-toolchain.toml", '[toolchain]\nchannel = "1.2.3"\n')
        made = packages.made_of(self.root)
        self.assertIn(f"source_build {made}", self.said(packages.graphics)[0])
        held = packages.manifest(packages.WINDOWS, self.root)
        self.change("packaging/windows/shipped.json", next(entry["source_build"] for entry in held["entries"] if "source_build" in entry), made)
        self.assertEqual(self.said(packages.graphics), [])
        (self.root / "rust-toolchain.toml").unlink()
        self.write("libs/wgpu-native.toml", pin + 'toolchain = "1.2.3"\n')
        self.assertEqual(self.said(packages.graphics), [], "the switch moves the release of Rust and changes nothing of the library")
        self.write("libs/wgpu-native/a.patch", "two\n")
        self.assertIn("one of its patches has changed", self.said(packages.graphics)[0])

    def test_the_pin_of_this_repository_is_of_its_own_patches(self):
        entry = next(entry for entry in packages.json.loads(today("packaging/windows/shipped.json").read_text(encoding="utf-8"))["entries"] if entry["path"] == "wgpu_native.dll")
        mock.patch.stopall()
        self.assertEqual(entry["source_build"], packages.made_of(packages.ROOT))

    def test_a_file_that_setup_forgets_somewhere_is_named(self):
        nsi, _, nsh = packages.SETUP
        self.change(nsi, '  !insertmacro ${action} "${BP_SDL_DLL}"\n', "")
        self.change(nsh, "!insertmacro BP_EACH_SHIPPED BP_PUBLISH_FILE", '!insertmacro BP_PUBLISH_FILE "${BP_APP_EXE}"')
        found = self.said(packages.setup)
        self.assertEqual(found, ["SDL3.dll stands in the Windows manifest, but not in setup's list BP_EACH_SHIPPED", "setup never does BP_PUBLISH_FILE for the files of its list"])

    def test_a_name_that_two_sides_write_differently_is_named(self):
        self.change(packages.INSTALLER, r"Uninstall\BattlePlan", r"Uninstall\Other")
        self.change(packages.TRAY, "BattlePlan Recorder", "BattlePlan Tray")
        self.change(packages.PIPE, "BattlePlan.$session", "BattlePlan2.$session")
        self.change(packages.SETUP[0], 'BP_PROG_ID "BattlePlan.Recording"', 'BP_PROG_ID "BattlePlan.Replay"')
        found = "\n".join(self.said(packages.setup))
        self.assertIn("which setup calls BP_UNINST_KEY", found)
        for wanted in ("doesn't write 'BattlePlan Recorder', which setup calls BP_RUN_VALUE", "the pipe that asks a program to close", "setup's BP_PROG_ID is 'BattlePlan.Replay'"):
            self.assertIn(wanted, found)

    def test_what_linux_needs_and_lacks_is_named(self):
        self.change("pkg/recorder/proton/prefix.blood", ', "SDL3.dll", "wgpu_native.dll"', "")
        self.change("packaging/linux/deb/shipped.json", "battleplan-linux-recorder", "battleplan-recorder")
        self.write("tools/blood/linux.py", "import sys\nprint('ends 640')\nsys.exit(1)\n")
        found = "\n".join(self.said(packages.linux))
        for wanted in ("the app looks for battleplan-cli.exe, battleplan-recorder.exe, battleplan.exe, collector.dll", "linux-deb-amd64 lacks usr/lib/battleplan/battleplan-linux-recorder", "numbers of that game are missing: ends 640"):
            self.assertIn(wanted, found)

    def test_a_program_with_a_private_development_version_loses_its_update_feed(self):
        for program in ("battleplan", "recorder"):
            self.change(f"apps/{program}/main.blood", "shipped.MADE", "MADE")
        self.assertEqual(len(self.said(packages.key)), 2)

    def test_another_public_key_is_named(self):
        self.write("packaging/updater.pub", "somebody's key\n")
        self.assertIn("by which the apps judge an update", self.said(packages.key)[0])

    def test_vendor_bgpu_notices_are_carried_verbatim_in_licenses_and_notices(self):
        self.write("packaging/notices.json", '{"components": []}\n')
        self.write("vendor/bgpu/LICENSE", "MIT bgpu\n")
        self.write("vendor/bgpu/THIRD-PARTY-NOTICES.md", "# Notices\n")
        found = "\n".join(self.said(packages.licences))
        self.assertIn("LICENSES/bgpu-LICENSE-MIT.txt is missing", found)
        self.assertIn("LICENSES/bgpu-THIRD-PARTY-NOTICES.txt is missing", found)
        self.write("LICENSES/bgpu-LICENSE-MIT.txt", "MIT bgpu\n")
        self.write("LICENSES/bgpu-THIRD-PARTY-NOTICES.txt", "stale\n")
        self.write("packaging/notices.json", '{"components": [{"name": "bgpu", "use": "gpu", "files": ["LICENSES/bgpu-LICENSE-MIT.txt", "LICENSES/bgpu-THIRD-PARTY-NOTICES.txt"]}]}\n')
        self.assertEqual(self.said(packages.licences), ["LICENSES/bgpu-THIRD-PARTY-NOTICES.txt does not match vendor/bgpu/THIRD-PARTY-NOTICES.md"])
        self.write("LICENSES/bgpu-THIRD-PARTY-NOTICES.txt", "# Notices\n")
        self.assertEqual(self.said(packages.licences), [])
        shipped = packages.ROOT / "blood" / "switch" / "new"
        repo_notices = shipped / "packaging" / "notices.json" if (shipped / "packaging" / "notices.json").is_file() else packages.ROOT / "packaging" / "notices.json"
        import json
        listed = {name for c in json.loads(repo_notices.read_text(encoding="utf-8"))["components"] for name in c["files"]}
        for source, copy in packages.VENDOR_NOTICES:
            origin = packages.ROOT / ("blood/" + source if (packages.ROOT / "blood" / source).is_file() else source)
            target = shipped / copy if (shipped / "LICENSES").is_dir() else packages.ROOT / copy
            self.assertTrue(target.is_file(), f"{copy} missing for {source}")
            self.assertEqual(target.read_bytes().replace(b"\r\n", b"\n"), origin.read_bytes().replace(b"\r\n", b"\n"))
            self.assertIn(copy, listed)


class Gather(Fixture):
    def test_the_programs_and_their_libraries_come_into_one_folder(self):
        for path in ("pkg/window/native/sdl/SDL3.dll", "pkg/wgpu/lib/wgpu_native.dll", "pkg/wgpu/lib/libwgpu_native.so"):
            self.write(path, path)
        for name in ("battleplan.exe", "battleplan-recorder.exe", "battleplan-cli.exe", "collector.dll", "battleplan", "battleplan-linux-recorder", "libbattleplan_collector.so"):
            self.write(f"build/release/{name}", name)
        self.assertEqual(sorted(packages.gather("windows", self.root / "w", root=self.root)), ["SDL3.dll", "battleplan-cli.exe", "battleplan-recorder.exe", "battleplan.exe", "collector.dll", "wgpu_native.dll"])
        self.assertEqual((self.root / "w" / "wgpu_native.dll").read_text(encoding="utf-8"), "pkg/wgpu/lib/wgpu_native.dll")
        self.assertEqual(sorted(packages.gather("linux", self.root / "l", root=self.root)), ["battleplan", "battleplan-linux-recorder", "libbattleplan_collector.so", "libwgpu_native.so"])
        with self.assertRaisesRegex(packages.Refused, "is not empty"):
            packages.gather("linux", self.root / "l", root=self.root)
        (self.root / "build" / "release" / "collector.dll").unlink()
        with self.assertRaisesRegex(packages.Refused, "collector.dll is not there: python tools/blood.py build"):
            packages.gather("windows", self.root / "again", root=self.root)
        self.assertEqual(packages.gather("windows", self.root / "part", root=self.root, only=["battleplan-cli.exe", "SDL3.dll"]), ["battleplan-cli.exe", "SDL3.dll"])
        with self.assertRaisesRegex(packages.Refused, "x.dll is none of battleplan.exe"):
            packages.gather("windows", self.root / "none", root=self.root, only=["x.dll"])


if __name__ == "__main__":
    unittest.main()
