"""Tests for tools/leak-gate.py: python tools/leak_gate_test.py"""

import base64
import importlib.util
import io
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]
GATE = ROOT / "tools" / "leak-gate.py"
SPEC = importlib.util.spec_from_file_location("leak_gate", GATE)
gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(gate)



def at(local, domain):
    return local + "@" + domain


TERM = "Planted" + "term"
KEY_LINE = "RWRT" + "y0Iy" + "planted" + "updater" + "keyline"
UPDATER_KEY = base64.b64encode(f"untrusted comment: test key\n{KEY_LINE}\n".encode()).decode()
SAMPLES = {
    "term": "see " + TERM.upper() + " here",
    "user-path": "C:" + "\\" + "Users" + "\\" + "someone" + "\\x",
    "steam-path": "D:/" + "Steam" + "Library" + "/x",
    "email": at("someone", "example.com"),
    "github-token": "gh" + "p_" + "a1" * 18,
    "private-key": "-----BEGIN " + "RSA PRIVATE" + " KEY-----",
    "aws-key": "AK" + "IA" + "ABCDEFGHIJ234567",
    "slack-token": "xo" + "xb-" + "1234567890abc",
    "secret-key": "encrypted " + "secret key",
    "updater-key": KEY_LINE.lower(),
}
NOREPLY = "users.noreply." + "github.com"
NAMED = {"pdb": "app.pdb", "source-map": "app.js.map"}
LINE = re.compile(r"^(.+): ([a-z-]+) x[1-9]\d*$")
FORMS = {
    "utf8": lambda text: text.encode(),
    "utf16": lambda text: text.encode("utf-16-le"),
    "utf16-odd": lambda text: b"\x01" + text.encode("utf-16-le"),
}


def run_gate(test, cwd, *paths):
    env = {**os.environ, "LEAK_GATE_TERMS": f'["{TERM}"]', "TAURI_SIGNING_PRIVATE_KEY": UPDATER_KEY}
    result = subprocess.run([sys.executable, str(GATE), *paths], cwd=cwd, env=env, capture_output=True, text=True)
    test.assertEqual(result.stderr, "")
    *lines, total = result.stdout.splitlines()
    test.assertRegex(total, r"^Leak gate: \d+ files checked, \d+ matches\.$")
    found = {}
    for line in lines:
        test.assertRegex(line, LINE)
        label, kind = LINE.fullmatch(line).groups()
        found.setdefault(label, set()).add(kind)
    return result, found


class Planted(unittest.TestCase):
    def test_each_kind_is_found_in_plain_files_and_archive_members_and_nothing_else_is(self):
        with tempfile.TemporaryDirectory() as scratch:
            scratch = Path(scratch)
            (scratch / "plain").mkdir()
            expected = {}
            inner = scratch / "inner.zip"
            with zipfile.ZipFile(inner, "w", zipfile.ZIP_DEFLATED) as archive:
                archive.writestr("deep/email.txt", SAMPLES["email"])
            expected["outer.zip/inner.zip/deep/email.txt"] = {"email"}
            with zipfile.ZipFile(scratch / "outer.zip", "w", zipfile.ZIP_DEFLATED) as archive:
                for kind, text in SAMPLES.items():
                    for form, encode in FORMS.items():
                        (scratch / "plain" / f"{kind}-{form}.txt").write_bytes(b"\x00 x " + encode(text) + b" x")
                        expected[f"plain/{kind}-{form}.txt"] = {kind}
                        archive.writestr(f"in/{kind}-{form}.txt", b"x " + encode(text) + b"\x00")
                        expected[f"outer.zip/in/{kind}-{form}.txt"] = {kind}
                for kind, name in NAMED.items():
                    (scratch / "plain" / name).write_bytes(b"{}")
                    expected[f"plain/{name}"] = {kind}
                    archive.writestr(f"in/{name}", b"{}")
                    expected[f"outer.zip/in/{name}"] = {kind}
                archive.write(inner, "inner.zip")
                archive.writestr("in/clean.txt", "nothing to see " * 100)
            (scratch / "plain" / "noreply.txt").write_text(
                at("1+me", NOREPLY) + " " + at("noreply", "github.com")
                + " CRYPTOGAMS by <" + at("appro", "openssl.org") + ">"
            )
            (scratch / "plain" / "LICENSE").write_text("Copyright someone " + SAMPLES["email"])
            inner.unlink()
            result, found = run_gate(self, scratch, "plain", "outer.zip")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(found, expected)
        for text in [*SAMPLES.values(), TERM]:
            self.assertNotIn(text.lower(), result.stdout.lower())

    def test_one_kind_does_not_hide_another_in_the_same_bytes(self):
        with tempfile.TemporaryDirectory() as scratch:
            Path(scratch, "LICENSE").write_text(at(SAMPLES["aws-key"], "example.com"))
            Path(scratch, "notes.txt").write_text(SAMPLES["user-path"].replace("someone", TERM))
            _, found = run_gate(self, scratch, "LICENSE", "notes.txt")
        self.assertEqual(found, {"LICENSE": {"aws-key"}, "notes.txt": {"term", "user-path"}})

    def test_a_debian_packages_data_and_control_members_are_opened(self):
        with tempfile.TemporaryDirectory() as scratch:
            scratch = Path(scratch)

            def tar_xz(name, members):
                path = scratch / name
                with tarfile.open(path, "w:xz") as tar:
                    for member, data in members.items():
                        info = tarfile.TarInfo(member)
                        if isinstance(data, str):
                            info.type, info.linkname = tarfile.SYMTYPE, data
                            tar.addfile(info)
                        else:
                            info.size = len(data)
                            tar.addfile(info, io.BytesIO(data))
                return path

            parts = [("debian-binary", b"2.0\n"),
                     ("control.tar.xz", tar_xz("control.tar.xz", {"./control": f"Maintainer: {SAMPLES['term']}\n".encode()}).read_bytes()),
                     ("data.tar.xz", tar_xz("data.tar.xz", {"./usr/lib/battleplan/battleplan": SAMPLES["user-path"].encode("utf-16-le"),
                                                            "./usr/bin/battleplan": "../lib/battleplan/battleplan",
                                                            "./usr/share/doc/battleplan/THIRD-PARTY-NOTICES.txt": SAMPLES["email"].encode(),
                                                            "./usr/share/battleplan/leak": SAMPLES["user-path"]}).read_bytes())]
            body = b"!<arch>\n"
            for name, data in parts:
                body += f"{name:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n".encode() + data + (b"\n" if len(data) % 2 else b"")
            (scratch / "battleplan_0.2.0_amd64.deb").write_bytes(body)
            result, found = run_gate(self, scratch, "battleplan_0.2.0_amd64.deb")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(found, {"battleplan_0.2.0_amd64.deb/control.tar.xz/control.tar/control": {"term"},
                                 "battleplan_0.2.0_amd64.deb/data.tar.xz/data.tar/usr/lib/battleplan/battleplan": {"user-path"},
                                 "battleplan_0.2.0_amd64.deb/data.tar.xz/data.tar/usr/share/battleplan/leak": {"user-path"}})

    def test_an_appimages_squashfs_starts_where_its_runtime_elf_ends_or_it_is_refused(self):
        def elf(sections_at, count, tail):
            header = bytearray(64)
            header[:6] = b"\x7fELF\x02\x01"
            header[0x28:0x30] = sections_at.to_bytes(8, "little")
            header[0x3A:0x3C] = (64).to_bytes(2, "little")
            header[0x3C:0x3E] = count.to_bytes(2, "little")
            return bytes(header) + bytes(sections_at + 64 * count - 64) + tail

        with tempfile.TemporaryDirectory() as scratch:
            image = Path(scratch, "battleplan-0.2.0-x86_64.AppImage")
            image.write_bytes(elf(200, 3, b"hsqs" + bytes(60)))
            self.assertEqual(gate.squashfs_offset(image, image.name), 392)
            image.write_bytes(elf(200, 3, b"junk" + bytes(60)))
            with self.assertRaisesRegex(SystemExit, "holds no SquashFS after its runtime"):
                gate.squashfs_offset(image, image.name)
            image.write_bytes(b"#!/bin/sh\n" + bytes(100))
            with self.assertRaisesRegex(SystemExit, "is not a 64-bit little-endian ELF AppImage"):
                gate.squashfs_offset(image, image.name)


class Addresses(unittest.TestCase):
    def test_packed_reader_records_and_adjacent_addresses(self):
        records = (at("_NAME_RVA000X]anY100", "events.NO_OBJECT0@0000Jevents.Natio"),
                   at("nt.EquipmentVariantX", "800jm1Bship.NO_FUEL_RANGE000Xaold10"),
                   at(".ProvinceRailwayInfo", "800ab1Hproduction.INFO_COOLDOWNNpro"))
        adjacent = (at("ab", "events.no"), at("xy", "800jm1bship.no"))
        matcher = gate.Matcher([TERM], [], [])
        for encode in FORMS.values():
            self.assertEqual(matcher.scan_bytes("recorder.exe", encode(" ".join(records))), [])
            for record in records:
                for partial in (record[1:], record[:-1]):
                    self.assertEqual(matcher.scan_bytes("recorder.exe", encode(partial)), [("email", 1)])
            mixed = " ".join([adjacent[0], *records, adjacent[1]])
            self.assertEqual(matcher.scan_bytes("recorder.exe", encode(mixed)), [("email", 2)])

    def test_an_address_counts_once_unless_it_is_a_github_noreply_one(self):
        def count(*parts):
            return gate.addresses("".join(parts).encode())
        self.assertEqual(count(at("ab", "example.com"), ", ", at("cd", "example.org")), 2)
        self.assertEqual(count(at("1+me", NOREPLY), " ", at("noreply", "github.com")), 0)
        self.assertEqual(count(at("xnoreply", "github.com")), 1)
        self.assertEqual(count(at("a", "example.com"), " ", at("", "example.com"), " ", at("ab", "example.comx")), 0)
        self.assertEqual(count(at("ab", "cd.com.ef"), at("", "gh.com")), 2)
        self.assertEqual(count(at("x", NOREPLY), at("", "example.org")), 1)

    def test_a_noreply_address_does_not_hide_the_address_after_it(self):
        matcher = gate.Matcher([TERM], [], [("note.txt", "steam-path")])
        data = ("Steam" + "Library" + at("", NOREPLY) + at("", "example.org")).encode()
        self.assertEqual(matcher.scan_bytes("note.txt", data), [("email", 1)])


class Strings(unittest.TestCase):
    def test_words_a_binary_packs_side_by_side_are_not_read_as_a_path_or_a_key(self):
        matcher = gate.Matcher([TERM], [], [])
        packed = ("auto locate scan steam" + "library replays" + "Slov" + "akia" + "Slovenian" + "Slovenia").encode()
        for form in FORMS.values():
            self.assertEqual(matcher.scan_bytes("battleplan", form(packed.decode())), [], "a settings keyword list and a locale table")
        for kind in ("steam-path", "aws-key"):
            for form in FORMS.values():
                self.assertEqual(matcher.scan_bytes("battleplan", b"x " + form(SAMPLES[kind]) + b" x"), [(kind, 1)], kind)


class Terms(unittest.TestCase):
    def test_overlapping_terms_count_one_match(self):
        for terms in (["foo", "foobar"], ["FOOBAR", "foo"]):
            self.assertEqual(gate.Matcher(terms, [], []).scan_bytes("a.txt", b"x FOOBAR x"), [("term", 1)])

    def test_a_term_inside_a_noreply_address_does_not_make_it_an_address(self):
        matcher = gate.Matcher(["nor"], [], [])
        self.assertEqual(matcher.scan_bytes("a.txt", at("noreply", "github.com").encode()), [("term", 1)])


if __name__ == "__main__":
    unittest.main()
