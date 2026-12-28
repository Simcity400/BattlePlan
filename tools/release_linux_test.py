import gzip
import json
import shutil
import sys
import tarfile
import tempfile
import threading
import unittest
import xml.etree.ElementTree as ElementTree
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent / "blood"))
import glibc_test
import release_linux as rl
import release_pack_appimage as pack_appimage
import release_pack_deb as pack_deb
import release_smoke_appimage as smoke_appimage
import release_smoke_deb as smoke_deb
from release_pack_windows_test import create_synthetic_prebuilt

MAINTAINER = "Invented Maintainers <maintainers@example.invalid>"
HOMEPAGE = "https://example.invalid/battleplan"


def stand_in_elf(path, machine=0x3E, width=2, elf_type=3, filler=b"stand-in"):
    elf = bytearray(glibc_test.elf_with_dynamic())
    elf[4] = width
    elf[16:20] = elf_type.to_bytes(2, "little") + machine.to_bytes(2, "little")
    path.write_bytes(elf + filler)
    return path


class Fixture(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.app = stand_in_elf(self.root / "battleplan")
        self.recorder = stand_in_elf(self.root / "battleplan-linux-recorder", filler=b"native-recorder")
        self.collector = stand_in_elf(self.root / "libbattleplan_collector.so", filler=b"native-collector")
        self.graphics = stand_in_elf(self.root / "libwgpu_native.so", filler=b"graphics")
        self.prebuilt = create_synthetic_prebuilt(self.root / "prebuilt", "0.2.0", "Nightly")
        self.dxc = stand_in_elf(self.root / "libdxcompiler.so")
        digest = rl.sha256_file(self.dxc)
        self.pin = ("https://example.invalid/dxc.tar.gz", "0" * 64, "dxc/lib/libdxcompiler.so", digest)
        patcher = mock.patch.object(rl, "dxc_pin", return_value=self.pin)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.addCleanup(self.temp.cleanup)

    def manifest(self, source, **changes):
        manifest = rl.load_manifest(source)
        for entry in manifest["entries"]:
            if entry.get("from") == "dxc":
                entry["size"], entry["sha256"] = self.dxc.stat().st_size, rl.sha256_file(self.dxc)
        manifest.update(changes)
        path = self.root / f"{Path(source).parent.name}-manifest.json"
        path.write_text(json.dumps(manifest))
        return path

    def pack_deb(self, out="out", version="0.2.0-nightly.20261202.5", manifest=None):
        args = SimpleNamespace(
            version=version, app=self.app, prebuilt_dir=self.prebuilt, dxc_archive=None, dxc_library=self.dxc, maintainer=MAINTAINER,
            homepage=HOMEPAGE, out=self.root / out, depends="libc6 (>= 2.34), libasound2t64 (>= 1.0.16)",
            commit="a" * 40, source_date=1764633600, manifest=manifest or self.manifest(pack_deb.MANIFEST),
        )
        return pack_deb.pack(args)


class Versions(unittest.TestCase):
    def test_a_prerelease_sorts_before_its_release_in_debian_form(self):
        self.assertEqual(rl.debian_version("0.2.0"), "0.2.0")
        self.assertEqual(rl.debian_version("0.1.2-nightly.20261123.5"), "0.1.2~nightly.20261123.5")

    def test_versions_without_a_debian_form_are_refused_by_name(self):
        for version in ("1.0.0-alpha-1", "1.0", "1.0.0+build.7", "01.0.0"):
            with self.subTest(version=version), self.assertRaises(rl.PackError):
                rl.debian_version(version)


class Inputs(Fixture):
    def test_the_packaged_cli_reads_the_recorded_start_of_the_main_branch(self):
        recording = self.root / "FRA 1936.battleplan"
        first = 60759371
        branches = {"main": 4, "branches": [{"number": 3, "start": {"hour": 91}}, {"number": 4, "start": {"hour": first}}]}
        def response(result):
            return SimpleNamespace(returncode=0, stdout=json.dumps({"ok": True, "result": result}))

        read = {"branch": 4, "readings": [{"hour": first, "rows": [["FRA"]]}]}
        with mock.patch.object(rl.subprocess, "run", side_effect=[response(branches), response(read)]) as launch:
            self.assertEqual(rl.recording_problems(self.app, recording, {}), [])
            self.assertEqual(launch.call_args.args[0], [self.app, "data", "read", recording, "world.factories", "--hour", str(first)])
        with mock.patch.object(rl.subprocess, "run", side_effect=[response(branches), response({"branch": 4, "readings": []})]):
            self.assertIn(str(first), str(rl.recording_problems(self.app, recording, {})))

    def test_only_a_64_bit_x86_64_elf_is_taken_as_the_program(self):
        rl.elf_x86_64(self.app, "--app")
        for name, path in (("arm", stand_in_elf(self.root / "arm", machine=0xB7)), ("32-bit", stand_in_elf(self.root / "x86", width=1)),
                           ("PE", self.root / "app.exe")):
            if name == "PE":
                path.write_bytes(b"MZ" + bytes(62))
            with self.subTest(name), self.assertRaises(rl.PackError):
                rl.elf_x86_64(path, "--app")

    def test_dxc_comes_only_from_the_pinned_archive_or_the_pinned_library(self):
        archive = self.root / "dxc.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(self.dxc, arcname=self.pin[2])
        pin = (self.pin[0], rl.sha256_file(archive), self.pin[2], self.pin[3])
        out = rl.dxc_library(self.root / "from-archive.so", archive=archive, pin=pin)
        self.assertEqual(out.read_bytes(), self.dxc.read_bytes())
        with self.assertRaisesRegex(rl.PackError, "not the pinned"):
            rl.dxc_library(self.root / "wrong-archive.so", archive=archive, pin=self.pin)
        other = stand_in_elf(self.root / "other.so", machine=0x3E)
        other.write_bytes(other.read_bytes() + b"changed")
        with self.assertRaisesRegex(rl.PackError, "not the pinned"):
            rl.dxc_library(self.root / "wrong-library.so", library=other, pin=self.pin)
        self.assertFalse((self.root / "wrong-library.so").exists())
        with self.assertRaisesRegex(rl.PackError, "exactly one"):
            rl.dxc_library(self.root / "neither.so", pin=self.pin)

    def test_the_desktop_entry_and_mime_package_register_the_recording_type(self):
        desktop = rl.desktop_entry("/usr/bin/battleplan").decode()
        self.assertIn("Exec=/usr/bin/battleplan %f\n", desktop)
        self.assertIn("Actions=Recorder;\n", desktop)
        self.assertIn("[Desktop Action Recorder]\n", desktop)
        self.assertIn("Exec=/usr/bin/battleplan --recorder\n", desktop)
        self.assertIn(f"MimeType={rl.MIME_TYPE};\n", desktop)
        self.assertIn("Icon=battleplan\n", desktop)
        mime = ElementTree.fromstring(rl.mime_package())
        namespace = "{http://www.freedesktop.org/standards/shared-mime-info}"
        kind = mime.find(f"{namespace}mime-type")
        self.assertEqual(kind.get("type"), rl.MIME_TYPE)
        self.assertEqual(kind.find(f"{namespace}glob").get("pattern"), "*.battleplan")

    @unittest.skipUnless(all(map(shutil.which, ("desktop-file-validate", "update-mime-database", "update-desktop-database", "gio"))), "the desktop's own tools open the recording")
    def test_a_desktop_opens_a_recording_by_the_packaged_entry_and_type(self):
        def tried(name, desktop, mime):
            share, scratch = self.root / name / "share", self.root / name / "scratch"
            for path, data in (("applications/battleplan.desktop", desktop), ("mime/packages/battleplan.xml", mime)):
                (share / path).parent.mkdir(parents=True)
                (share / path).write_bytes(data)
            scratch.mkdir()
            return "\n".join(rl.desktop_problems(share, scratch))
        desktop, mime = rl.desktop_entry("/usr/bin/battleplan"), rl.mime_package()
        self.assertEqual(tried("whole", desktop, mime), "")
        self.assertIn("no program opens a recording", tried("other-type", desktop.replace(b"x-battleplan-recording", b"x-battleplan"), mime))
        self.assertIn("another type of file", tried("other-name", desktop, mime.replace(b"*.battleplan", b"*.battle")))
        self.assertIn("not with its path", tried("no-path", desktop.replace(b" %f", b" --recorder %f"), mime))
        self.assertIn("desktop-file-validate", tried("no-section", desktop.replace(b"[Desktop Action Recorder]", b"[Desktop Action Record]"), mime))

    def test_every_linux_notice_exists_and_a_notice_listed_twice_or_missing_is_named(self):
        text = rl.notices(rl.notice_sections()).decode()
        self.assertIn("Microsoft DirectX Shader Compiler", text)
        self.assertNotIn("Tauri", text)
        with self.assertRaisesRegex(rl.PackError, "more than once"):
            rl.notices([{"name": "A", "use": "a", "files": ["LICENSE"]}, {"name": "B", "use": "b", "files": ["LICENSE"]}])
        with self.assertRaisesRegex(rl.PackError, "does not exist"):
            rl.notices([{"name": "A", "use": "a", "files": ["LICENSES/absent.txt"]}])

    def test_the_changelog_is_the_same_bytes_for_the_same_release_and_commit(self):
        first = rl.changelog("0.2.0", "a" * 40, 1764633600, MAINTAINER)
        self.assertEqual(first, rl.changelog("0.2.0", "a" * 40, 1764633600, MAINTAINER))
        text = gzip.decompress(first).decode()
        self.assertTrue(text.startswith("battleplan (0.2.0) unstable; urgency=medium\n"))
        self.assertIn(" -- Invented Maintainers <maintainers@example.invalid>  Tue, 02 Dec 2025 00:00:00 +0000\n", text)

    def test_the_copyright_carries_the_mit_terms_and_holder(self):
        text = rl.debian_copyright(rl.text_input(rl.ROOT / "LICENSE"), HOMEPAGE).decode()
        self.assertIn("Copyright: 2026 BattlePlan contributors\n", text)
        self.assertIn("License: Expat\n MIT License\n .\n", text)


class Debian(Fixture):
    def test_a_newer_native_helper_stops_both_packages(self):
        for helper in (self.app, self.recorder, self.collector, self.graphics):
            with self.subTest(helper=helper.name):
                helper.write_bytes(glibc_test.elf_with([("libc.so.6", [(2, "GLIBC_2.38")])], [("__isoc23_strtol", 2, False)]))
                with self.assertRaisesRegex(rl.PackError, helper.name + ".*GLIBC_2.38.*__isoc23_strtol"):
                    rl.native_files(self.app)
                stand_in_elf(helper)

    def test_the_packaged_recorder_must_find_its_graphics_imports(self):
        self.graphics.write_bytes(glibc_test.elf_with_dynamic(symbols=[("wgpuDraw", 1, True)]))
        for needed, runpath, error in (([self.graphics.name], None, "RUNPATH"), ([], "$ORIGIN", "unresolved import wgpuDraw")):
            self.recorder.write_bytes(glibc_test.elf_with_dynamic(needed=needed, runpath=runpath, symbols=[("wgpuDraw", 1, False)]))
            with self.assertRaisesRegex(rl.PackError, self.recorder.name + ".*" + error):
                rl.native_files(self.app)
        self.recorder.write_bytes(glibc_test.elf_with_dynamic(needed=[self.graphics.name], runpath="$ORIGIN", symbols=[("wgpuDraw", 1, False)]))
        self.assertEqual(rl.native_files(self.app)["recorder"], self.recorder)

    def test_a_missing_or_foreign_native_helper_stops_the_pack(self):
        for helper in (self.recorder, self.collector, self.graphics):
            with self.subTest(helper=helper.name):
                helper.unlink()
                with self.assertRaisesRegex(rl.PackError, helper.name):
                    self.pack_deb("missing")
                stand_in_elf(helper, machine=0xB7)
                with self.assertRaisesRegex(rl.PackError, f"{helper.name}.*x86-64"):
                    self.pack_deb("foreign")
                stand_in_elf(helper)
        stand_in_elf(self.collector, elf_type=2)
        with self.assertRaisesRegex(rl.PackError, "libbattleplan_collector.so.*ET_DYN"):
            self.pack_deb("executable")

    def test_a_missing_or_mislabelled_proton_file_stops_both_packages(self):
        for name in rl.PROTON_FILES:
            with self.subTest(name=name):
                path = self.prebuilt / name
                whole = path.read_bytes()
                path.unlink()
                with self.assertRaisesRegex(rl.PackError, name):
                    self.pack_deb("missing")
                other = "battleplan.exe" if name.endswith(".dll") else "collector.dll"
                path.write_bytes((self.prebuilt / other).read_bytes())
                with self.assertRaisesRegex(rl.PackError, name):
                    rl.proton_files(self.prebuilt)
                path.write_bytes(whole)
        self.assertEqual(list(rl.proton_files(self.prebuilt)), list(rl.PROTON_FILES))

    def test_the_package_holds_exactly_the_approved_entries_and_checks_clean(self):
        deb, inventory = self.pack_deb()
        self.assertEqual(deb.name, "battleplan_0.2.0~nightly.20261202.5_amd64.deb")
        self.assertEqual(sorted(path.name for path in deb.parent.iterdir()), sorted([deb.name, inventory.name]))
        document, entries = rl.read_inventory(inventory)
        for helper, mode in ((self.recorder, "0755"), (self.collector, "0644"), (self.graphics, "0644")):
            entry = next(entry for entry in entries if entry.path == f"usr/lib/battleplan/{helper.name}")
            self.assertEqual((entry.mode, entry.origin, entry.sha256), (mode, "build", rl.sha256_file(helper)))
            self.assertIn(entry.path, rl.PACKAGED_ELFS)
        for name in rl.PROTON_FILES:
            helper = next(entry for entry in entries if entry.path == f"usr/lib/battleplan/proton/{name}")
            self.assertEqual((helper.origin, helper.sha256), ("build", rl.sha256_file(self.prebuilt / name)))
        self.assertEqual(sorted(entry.path for entry in entries), sorted(spec["path"] for spec in rl.load_manifest(pack_deb.MANIFEST)["entries"]))
        link = next(entry for entry in entries if entry.path == "usr/bin/battleplan")
        self.assertEqual((link.type, link.target, len(link.target)), ("symlink", "../lib/battleplan/battleplan", 28))
        fields = smoke_deb.fields(document["control"])
        self.assertEqual(fields["Depends"].split(", ")[:3], ["libc6 (>= 2.34)", "libasound2t64 (>= 1.0.16) | libasound2 (>= 1.0.16)", "libvulkan1"])
        self.assertEqual(fields["Depends"].count("libasound2t64"), 1)
        self.assertEqual(smoke_deb.check(deb, inventory, self.root / "deb-manifest.json"), [])

    def test_a_library_that_no_debian_package_has_stops_the_pack(self):
        refused = SimpleNamespace(returncode=255, stdout="", stderr="dpkg-shlibdeps: error: no dependency information found for /usr/local/lib/libown.so.3 (used by battleplan)")
        with mock.patch.object(pack_deb.shutil, "which", return_value="dpkg-shlibdeps"), mock.patch.object(pack_deb.subprocess, "run", return_value=refused) as launch:
            with self.assertRaisesRegex(rl.PackError, "libown.so.3"):
                pack_deb.shlibdeps([self.app, self.graphics])
        asked = launch.call_args.args[0]
        self.assertNotIn("--ignore-missing-info", asked)
        self.assertIn(f"-l{self.root.resolve()}", asked)

    def test_the_libraries_that_the_program_opens_by_itself_are_dependencies(self):
        _, inventory = self.pack_deb()
        depends = smoke_deb.fields(rl.read_inventory(inventory)[0]["control"])["Depends"].split(", ")
        for library in ("libwayland-client0", "libwayland-cursor0", "libwayland-egl1", "libxkbcommon0", "libcurl4t64 | libcurl4 | libcurl3t64-gnutls | libcurl3-gnutls"):
            self.assertIn(library, depends)

    def test_the_same_inputs_give_the_same_package_bytes(self):
        first, _ = self.pack_deb("first")
        second, _ = self.pack_deb("second")
        self.assertEqual(rl.sha256_file(first), rl.sha256_file(second))

    def test_an_extra_file_a_changed_mode_or_a_moved_link_is_named(self):
        deb, inventory = self.pack_deb()
        manifest = self.root / "deb-manifest.json"
        _, entries = rl.read_inventory(inventory)
        stray = self.root / "stray"
        stray.write_bytes(b"not approved")
        with tempfile.TemporaryDirectory() as work:
            extracted = Path(work) / "extracted"
            extracted.mkdir()
            with open(deb, "rb") as file:
                for name, _, size in smoke_deb.ar_members(file):
                    if name.startswith("data.tar"):
                        with tarfile.open(fileobj=smoke_deb.Slice(file, size), mode="r|*") as tar:
                            for info in tar:
                                if info.isreg():
                                    target = extracted / info.name.removeprefix("./")
                                    target.parent.mkdir(parents=True, exist_ok=True)
                                    target.write_bytes(tar.extractfile(info).read())
            placed = []
            for entry in entries:
                source = None if entry.type == "symlink" else extracted / entry.path
                if entry.path == "usr/share/applications/battleplan.desktop":
                    entry = rl.Entry(**{**entry.__dict__, "mode": "0755"})
                if entry.path == "usr/bin/battleplan":
                    entry = rl.Entry(**{**entry.__dict__, "target": "/usr/lib/battleplan/battleplan"})
                placed.append((entry, source))
            placed.append((rl.file_entry("usr/lib/battleplan/libdxil.so", stray, "0644", "build"), stray))
            control_files = {"control": smoke_deb.control_bytes(deb, "control"), "md5sums": pack_deb.md5sums(placed)}
            tampered = self.root / "out" / deb.name
            pack_deb.write_deb(tampered, control_files, placed, 1764633600, work)
        problems = "\n".join(smoke_deb.check(tampered, inventory, manifest))
        self.assertIn("usr/lib/battleplan/libdxil.so is in", problems)
        self.assertIn("usr/lib/battleplan/libdxil.so is in the package but not in the approved manifest", problems)
        self.assertIn("usr/share/applications/battleplan.desktop has mode 0755, approved as 0644", problems)
        self.assertIn("usr/bin/battleplan points to /usr/lib/battleplan/battleplan, approved as ../lib/battleplan/battleplan", problems)
        self.assertIn("is not the file its inventory recorded", problems)

    def test_a_missing_approved_entry_stops_the_pack_by_name(self):
        manifest = json.loads(self.manifest(pack_deb.MANIFEST).read_text())
        manifest["entries"].append({"id": "L10", "path": "usr/share/doc/battleplan/extra", "type": "file", "mode": "0644", "from": "absent"})
        path = self.root / "extended.json"
        path.write_text(json.dumps(manifest))
        with self.assertRaisesRegex(rl.PackError, "needs input 'absent'"):
            self.pack_deb(manifest=path)

    def test_an_inventory_that_departs_from_the_manifest_is_named(self):
        manifest = rl.load_manifest(pack_deb.MANIFEST)
        entries = [rl.Entry(path=spec["path"], type=spec["type"], mode=spec.get("mode", "0777"), target=spec.get("target"),
                            size=spec.get("size"), sha256=spec.get("sha256")) for spec in manifest["entries"] if spec["id"] != "L9"]
        entries[0] = rl.Entry(**{**entries[0].__dict__, "type": "symlink", "target": "x"})
        problems = rl.approval_problems(manifest, entries)
        self.assertIn("usr/share/doc/battleplan/changelog.gz is approved but not in the package", problems)
        self.assertIn("usr/lib/battleplan/battleplan is a symlink, approved as a file", problems)
        self.assertEqual(rl.directories_problems([".", "usr", "opt"], entries, "it"), ["it has directory opt/ that holds no approved entry"])


class AppImage(Fixture):
    def test_the_appdir_manifest_matches_the_debian_bytes_it_shares(self):
        deb = {entry["from"]: entry for entry in rl.load_manifest(pack_deb.MANIFEST)["entries"] if "from" in entry}
        image = rl.load_manifest(pack_appimage.MANIFEST)
        self.assertEqual(len(image["entries"]), 17)
        for role, helper in (("recorder", self.recorder), ("collector", self.collector), ("graphics", self.graphics)):
            self.assertEqual(next(entry["path"] for entry in image["entries"] if entry.get("from") == role),
                             f"usr/lib/battleplan/{helper.name}")
        for entry in image["entries"]:
            if entry.get("from") in ("dxc", "icon", "app", *rl.NATIVE_HELPERS, *rl.PROTON_FILES):
                self.assertEqual({key: entry.get(key) for key in ("mode", "size", "sha256")},
                                 {key: deb[entry["from"]].get(key) for key in ("mode", "size", "sha256")})
        run = next(entry for entry in image["entries"] if entry["path"] == "AppRun")
        self.assertEqual(len(run["target"]), 29)

    def test_an_unpinned_or_foreign_runtime_is_refused_by_name(self):
        pin = rl.load_manifest(pack_appimage.MANIFEST)["runtime"]
        self.assertEqual(pin["release"], "20251108")
        self.assertEqual(pin["size"], 944632)
        self.assertEqual(pin["sha256"], "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d")
        self.assertTrue(pin["notices"])
        extra = [{"name": pin["name"], "use": "Starts the AppImage.", "files": notice["files"]} for notice in pin["notices"]]
        notices_text = rl.notices(rl.notice_sections(extra)).decode()
        self.assertIn(pin["name"], notices_text)
        self.assertIn("squashfuse", notices_text)

        unpinned = {**pin, "release": None, "size": None, "sha256": None}
        self.assertRegex(pack_appimage.runtime_problems(self.root / "runtime", unpinned)[0], "not pinned yet")
        no_notices = {**pin, "notices": []}
        self.assertRegex(pack_appimage.runtime_problems(self.root / "runtime", no_notices)[0], "no redistribution notices")
        self.assertRegex(pack_appimage.runtime_problems(self.root / "absent", pin)[0], "does not exist")

        runtime = stand_in_elf(self.root / "runtime")
        pinned = {**pin, "release": "invented-1", "size": runtime.stat().st_size, "sha256": rl.sha256_file(runtime)}
        self.assertEqual(pack_appimage.runtime_problems(runtime, pinned), ["AppImage runtime " + str(runtime) + " does not carry the Type 2 magic"])
        typed = bytearray(runtime.read_bytes())
        typed[8:11] = b"AI\x02"
        runtime.write_bytes(bytes(typed))
        self.assertRegex(pack_appimage.runtime_problems(runtime, pinned)[0], "not the pinned")
        pinned.update(size=runtime.stat().st_size, sha256=rl.sha256_file(runtime))
        self.assertEqual(pack_appimage.runtime_problems(runtime, pinned), [])

        arm_runtime = stand_in_elf(self.root / "arm-runtime", machine=0xB7)
        arm_bytes = bytearray(arm_runtime.read_bytes())
        arm_bytes[8:11] = b"AI\x02"
        arm_runtime.write_bytes(bytes(arm_bytes))
        arm_pin = {**pinned, "size": arm_runtime.stat().st_size, "sha256": rl.sha256_file(arm_runtime)}
        self.assertRegex(pack_appimage.runtime_problems(arm_runtime, arm_pin)[0], "not built for x86-64")

    def test_a_listing_names_a_non_root_owner_and_a_loose_directory(self):
        listing = ("drwxr-xr-x 0/0                41 2025-12-02 00:00 squashfs-root\n"
                   "lrwxrwxrwx 0/0                29 2025-12-02 00:00 squashfs-root/AppRun -> usr/lib/battleplan/battleplan\n"
                   "-rw-r--r-- 1000/1000      258492 2025-12-02 00:00 squashfs-root/battleplan.png\n"
                   "drwxrwxrwx 0/0                 3 2025-12-02 00:00 squashfs-root/usr\n")
        self.assertEqual(smoke_appimage.listing_problems(listing), [
            "squashfs-root/battleplan.png is owned by 1000/1000, not root",
            "directory squashfs-root/usr has mode drwxrwxrwx, not drwxr-xr-x",
        ])

    def test_smoke_detects_desktop_registrations_and_runtime_shared_libs(self):
        home = self.root / "home"
        xdg = self.root / "xdg"
        home.mkdir()
        xdg.mkdir()
        self.assertEqual(smoke_appimage.desktop_registration_problems(home, xdg), [])
        desktop = home / ".local" / "share" / "applications" / "battleplan.desktop"
        desktop.parent.mkdir(parents=True)
        desktop.write_text("[Desktop Entry]\n")
        found = smoke_appimage.desktop_registration_problems(home, xdg)
        self.assertEqual(len(found), 1)
        self.assertIn("applications/battleplan.desktop", found[0])

        self.assertEqual(smoke_appimage.runtime_needed_problems(" 0x000000000000000c (INIT) 0x5000\n"), [])
        self.assertIn("libfuse.so.2", smoke_appimage.runtime_needed_problems(" 0x0000000000000001 (NEEDED) Shared library: [libfuse.so.2]\n")[0])

    def test_a_mount_the_runtime_is_still_taking_down_is_not_left_behind_but_one_that_stays_is_named(self):
        tmp = self.root / "tmp"
        going = tmp / ".mount_battleGoing"
        going.mkdir(parents=True)
        threading.Timer(0.2, going.rmdir).start()
        self.assertEqual(smoke_appimage.leftover_mounts(tmp, "FUSE", grace=5), [], "the runtime unmounts only after its program exits")

        (tmp / ".mount_battleStays").mkdir()
        with mock.patch.object(smoke_appimage, "mount_holders", return_value=["4242 (battleplan --help)"]), \
                mock.patch.object(smoke_appimage.subprocess, "run", return_value=SimpleNamespace(returncode=0)):
            self.assertEqual(smoke_appimage.leftover_mounts(tmp, "FUSE", grace=0.2), [
                "FUSE: the image left its FUSE mount .mount_battleStays behind 0.2 s after its program exited, kept by 4242 (battleplan --help)",
            ])

    def test_appimage_manifest_approval_names_missing_extra_and_moved_entries(self):
        manifest = rl.load_manifest(pack_appimage.MANIFEST)
        entries = [
            rl.Entry(
                path=spec["path"],
                type=spec["type"],
                mode=spec.get("mode", "0777"),
                target=spec.get("target"),
                size=spec.get("size"),
                sha256=spec.get("sha256"),
            )
            for spec in manifest["entries"]
            if spec["id"] != "A3"
        ]
        entries[0] = rl.Entry(**{**entries[0].__dict__, "target": "/usr/lib/battleplan/battleplan"})
        entries.append(rl.Entry(path="usr/lib/battleplan/libdxil.so", type="file", mode="0644", size=1, sha256="0" * 64))
        problems = "\n".join(rl.approval_problems(manifest, entries))
        self.assertIn(".DirIcon is approved but not in the package", problems)
        self.assertIn("usr/lib/battleplan/libdxil.so is in the package but not in the approved manifest", problems)
        self.assertIn("AppRun points to /usr/lib/battleplan/battleplan, approved as usr/lib/battleplan/battleplan", problems)


if __name__ == "__main__":
    unittest.main()
