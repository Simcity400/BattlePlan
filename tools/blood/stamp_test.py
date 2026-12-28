from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]
import release_pack_windows as judge
from release_pack_windows_test import build_synthetic_pe
import stamp

NIGHTLY = stamp.Made("1.4.4-nightly.20261202.7", "https://example.invalid/releases", stamp.MIN_NATIVE)
OF_THE_LINKER = [(stamp.VERSION, 1, b"Blood's own"), (stamp.MANIFEST, 1, b"<assembly/>")]
ROW = 0x80 + 24 + 240


def program(subsystem=3, relocations=b"\x00\x10\x00\x00\x08\x00\x00\x00"):
    """A made-up program as the linker leaves it: imports, its own small resources and, behind them, `.reloc`."""
    data = bytearray(build_synthetic_pe(subsystem=subsystem, direct_imports=["KERNEL32.dll", "SDL3.dll"], resources=OF_THE_LINKER))
    count = struct.unpack_from("<H", data, 0x86)[0]
    last = struct.unpack_from(stamp.SECTION, data, ROW + 40 * (count - 1))
    address, start = stamp.aligned(last[2] + last[1], 0x1000), len(data)
    struct.pack_into(stamp.SECTION, data, ROW + 40 * count, b".reloc", len(relocations), address, 0x200, start, 0, 0, 0, 0, 0x42000040)
    struct.pack_into("<H", data, 0x86, count + 1)
    struct.pack_into("<I", data, 0x98 + 56, address + 0x1000)
    struct.pack_into("<II", data, 0x98 + 112 + 8 * 5, address, len(relocations))
    return bytes(data + stamp.padded(relocations, 0x200))


def icon(folder, name, pictures=(b"\x89PNG small", b"\x89PNG large")):
    data, start = struct.pack("<HHH", 0, 1, len(pictures)), 6 + 16 * len(pictures)
    for picture in pictures:
        data += struct.pack("<BBBBHHII", 16, 16, 0, 0, 0, 32, len(picture), start)
        start += len(picture)
    path = folder / stamp.ASSETS / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data + b"".join(pictures))


class Finished(unittest.TestCase):
    def test_only_native_source_roots_are_removed_and_offsets_are_preserved(self):
        for encoding in ("utf-8", "utf-16-le"):
            root = "D:\\work\\Łódź\\build space\\"
            caller = "D:\\work\\other\\mine.txt"
            library = "pkg\\glyph\\native\\harfbuzz\\src\\hb-shape.cc"
            crate = ".cargo\\registry\\src\\index.crates.io-1234\\accesskit\\src\\lib.rs"
            data = bytearray(f"{caller}\0file at {root}{library}:10\0{root}{crate}\0".encode(encoding))
            before = bytes(data)
            stamp.relative_sources(data, 0, len(data))
            self.assertEqual(len(data), len(before))
            self.assertNotIn(root.encode(encoding), data)
            for name in (caller, library, crate):
                self.assertEqual(data.index(name.encode(encoding)), before.index(name.encode(encoding)))
            after = bytes(data)
            stamp.relative_sources(data, 0, len(data))
            self.assertEqual(data, after)
            untouched = bytearray(before)
            stamp.relative_sources(untouched, 0, len(caller.encode(encoding)))
            self.assertEqual(untouched, before)

    def test_clang_uses_both_slashes_in_one_wide_harfbuzz_filename(self):
        here = "D:/work/build/"
        source = "pkg/glyph/native/harfbuzz/src\\hb-buffer.cc"
        other = "pkg/glyph/native/harfbuzz/src-other\\mine.cc"
        data = bytearray(f"{here}{source}\0{here}{other}\0".encode("utf-16-le"))
        stamp.relative_sources(data, 0, len(data))
        self.assertEqual(data.decode("utf-16-le"), f"{'./'.rjust(len(here))}{source}\0{here}{other}\0")

    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name)
        for name in (*stamp.CHANNEL_ICONS.values(), "recorder.ico"):
            icon(self.root, name)

    def finish(self, name, made=NIGHTLY, data=None, **more):
        path = self.root / "made-up.exe"
        path.write_bytes(program() if data is None else data)
        stamp.finish(path, name, made, root=self.root, **more)
        return path

    def test_a_program_shows_its_channels_icon_name_and_version_and_opens_no_console(self):
        found = judge.inspect_pe(self.finish("battleplan"))
        held = found["resources"]
        self.assertEqual((found["subsystem"], held["group_icon_ids"], held["group_icon_frames"], held["icon_ids"]), ("gui", [1], [2], [1, 2]))
        texts = held["version"]["strings"]
        self.assertEqual((texts["ProductName"], texts["FileDescription"], texts["OriginalFilename"], texts["FileVersion"], texts["ProductVersion"]),
                         ("BattlePlan (Nightly)", "BattlePlan (Nightly)", "battleplan.exe", NIGHTLY.version, NIGHTLY.version))
        self.assertEqual((held["version"]["fixed"]["file_version"], held["version"]["fixed"]["file_flags"]), ("1.4.4.0", 2))
        self.assertEqual((held["manifest"]["common_controls_v6"], held["manifest"]["segment_heap"]), (True, True))
        self.assertEqual(found["direct_imports"], ["KERNEL32.dll", "SDL3.dll"])

    def test_a_checkout_that_leaves_packaging_out_still_gives_the_icon(self):
        for words in (["init", "--quiet"], ["add", "--all"]):
            subprocess.run(["git", "-C", str(self.root), *words], check=True, capture_output=True)
        for path in (self.root / stamp.ASSETS).iterdir():
            path.unlink()
        self.assertEqual(judge.inspect_pe(self.finish("battleplan"))["resources"]["icon_ids"], [1, 2])

    def test_the_command_line_keeps_its_console_and_each_program_its_own_name(self):
        stable = stamp.Made("1.4.4", None, stamp.MIN_NATIVE)
        for name, wanted in (("cli", ("cui", "BattlePlan (Alpha)", "BattlePlan CLI (Alpha)")),
                             ("recorder", ("gui", "BattlePlan Recorder (Alpha)", "BattlePlan Recorder (Alpha)"))):
            found = judge.inspect_pe(self.finish(name, stable))
            texts = found["resources"]["version"]["strings"]
            self.assertEqual((found["subsystem"], texts["ProductName"], texts["FileDescription"]), wanted)
            self.assertFalse(found["resources"]["manifest"]["segment_heap"])
        self.assertEqual(judge.inspect_pe(self.finish("battleplan", stable, dev=True))["resources"]["version"]["strings"]["ProductName"], "BattlePlan (Dev)")

    def test_the_sections_follow_each_other_and_the_moved_one_keeps_its_bytes(self):
        icon(self.root, "nightly.ico", (b"p" * 9000,))
        data = self.finish("battleplan").read_bytes()
        count = struct.unpack_from("<H", data, 0x86)[0]
        rows = [struct.unpack_from(stamp.SECTION, data, ROW + 40 * at) for at in range(count)]
        for before, after in zip(rows, rows[1:]):
            self.assertEqual(after[2], stamp.aligned(before[2] + max(before[1], 1), 0x1000))
            self.assertEqual(after[4], before[4] + before[3])
        name, size, address, length, start = rows[-1][:5]
        self.assertEqual((name.rstrip(b"\0"), data[start:start + size]), (b".reloc", b"\x00\x10\x00\x00\x08\x00\x00\x00"))
        self.assertEqual(struct.unpack_from("<II", data, 0x98 + 112 + 8 * 5), (address, size))
        self.assertEqual((struct.unpack_from("<I", data, 0x98 + 56)[0], start + length), (address + 0x1000, len(data)))

    def test_a_second_call_and_a_program_without_a_look_change_nothing(self):
        path = self.finish("battleplan")
        once = path.read_bytes()
        stamp.finish(path, "battleplan", NIGHTLY, root=self.root)
        self.assertEqual(path.read_bytes(), once)
        self.assertEqual(self.finish("inputshim").read_bytes(), program())
        self.assertEqual(self.finish("battleplan", data=b"\x7fELF and more").read_bytes(), b"\x7fELF and more")

    def test_prebuilt_program_keeps_its_own_version_and_source_copy(self):
        path = self.finish("recorder")
        data = bytearray(path.read_bytes().replace(b".idata", b".rdata"))
        start = struct.unpack_from(stamp.SECTION, data, ROW)[4] + 120
        root = b"D:/compiler/profile/"
        diagnostic = root + b".cargo/registry/src/index.crates.io-1234/accesskit/src/lib.rs"
        data[start:start + len(diagnostic)] = diagnostic
        path.write_bytes(data)
        copied = self.root / "recorder.exe"
        stamp.copy_finished(path, copied)
        self.assertEqual(path.read_bytes(), data)
        self.assertEqual(copied.read_bytes(), data.replace(root, b"./".rjust(len(root))))
        self.assertEqual(judge.inspect_pe(copied)["resources"]["version"]["strings"]["ProductVersion"], NIGHTLY.version)

    def test_the_collector_shows_the_release_version_without_an_executable_manifest(self):
        found = judge.inspect_pe(self.finish("collector"))
        self.assertEqual(found["subsystem"], "cui")
        self.assertEqual(set(found["resources"]), {"version"})
        version = found["resources"]["version"]
        self.assertEqual(version["strings"]["OriginalFilename"], "collector.dll")
        self.assertEqual(version["strings"]["ProductVersion"], NIGHTLY.version)
        self.assertEqual(version["fixed"]["file_version"], "1.4.4.0")

    def test_a_program_that_cant_be_changed_safely_is_refused_and_left_alone(self):
        signed = bytearray(program())
        struct.pack_into("<II", signed, 0x98 + 112 + 8 * 4, 1, 1)
        for data, why in ((program() + b"more", "behind its sections"), (bytes(signed), "signed already"),
                          (program().replace(b".reloc", b".later"), "nothing but .reloc"), (build_synthetic_pe(), ".rsrc has to be there"), (b"MZ", "can't get its icon")):
            with self.subTest(why=why), self.assertRaisesRegex(stamp.Refused, why):
                self.finish("battleplan", data=data)
            self.assertEqual((self.root / "made-up.exe").read_bytes(), data)


class Facts(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name)
        (self.root / "version.txt").write_text("0.1.0\n", encoding="utf-8")
        self.code = self.root / stamp.CODE
        self.code.parent.mkdir(parents=True)
        self.code.write_bytes(b'/// About it.\npub const MADE: update.Made = update.Made { version: "0.0.0", releases: .None, min_native: "0.0.0" }\n')
        patch = mock.patch.object(stamp, "workspace", side_effect=lambda root: root)
        patch.start()
        self.addCleanup(patch.stop)

    def test_what_nobody_says_is_the_last_stable_version_without_updates(self):
        self.assertEqual(stamp.facts({"BATTLEPLAN_VERSION": " "}, self.root), stamp.Made("0.1.0", None, stamp.MIN_NATIVE))
        (self.root / "version.txt").write_text("1.4.3\n", encoding="utf-8")
        self.assertEqual(stamp.facts({}, self.root).version, "1.4.3")
        said = {"BATTLEPLAN_VERSION": NIGHTLY.version, "BATTLEPLAN_RELEASES": NIGHTLY.releases}
        self.assertEqual(stamp.facts(said, self.root), NIGHTLY)

    def test_what_would_be_no_version_or_no_address_is_refused(self):
        for said in ({"BATTLEPLAN_VERSION": '1.0.0" }'}, {"BATTLEPLAN_VERSION": "1.0"}, {"BATTLEPLAN_RELEASES": "http://example.invalid"},
                     {"BATTLEPLAN_RELEASES": 'https://example.invalid/"$x'}, {"BATTLEPLAN_MIN_NATIVE_WINDOWS_VERSION": "x"}):
            with self.subTest(said=said), self.assertRaises(stamp.Refused):
                stamp.facts(said, self.root)

    def test_the_code_holds_the_facts_only_inside_the_block_even_when_it_fails(self):
        before = self.code.read_bytes()
        with self.assertRaisesRegex(RuntimeError, "the compiler"):
            with stamp.written(NIGHTLY, self.root):
                self.assertIn(b'version: "1.4.4-nightly.20261202.7", releases: .Some("https://example.invalid/releases"), min_native: "0.1.1-nightly.20261202.0" }',
                              self.code.read_bytes())
                raise RuntimeError("the compiler")
        self.assertEqual(self.code.read_bytes(), before)
        self.code.write_bytes(b"namespace shipped\n")
        with self.assertRaisesRegex(stamp.Refused, "no line for the version"):
            with stamp.written(NIGHTLY, self.root):
                pass


if __name__ == "__main__":
    unittest.main()
