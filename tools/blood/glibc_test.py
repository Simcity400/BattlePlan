"""Tests for tools/blood/glibc.py: python tools/test-python.py tools/blood/glibc_test.py"""
from pathlib import Path
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import glibc
from tickets import Refused


def elf_with(verneeds, symbols=()):
    """Minimal valid 64-bit little-endian ELF with `.dynstr`, `.dynsym`, `.gnu.version` and `.gnu.version_r`.

    `verneeds`: list of `(library, [(version_index, version_name), ...])`.
    `symbols`: list of `(name, version_index, defined)` tuples.
    """
    strtab = bytearray(b"\0")

    def add_str(text):
        at = len(strtab)
        strtab.extend(text.encode("utf-8") + b"\0")
        return at

    vn_bytes = bytearray()
    for li, (lib, auxes) in enumerate(verneeds):
        lib_off = add_str(lib)
        aux_blob = bytearray()
        for ai, (ndx, vname) in enumerate(auxes):
            voff = add_str(vname)
            anext = glibc.VERNAUX.size if ai + 1 < len(auxes) else 0
            aux_blob.extend(glibc.VERNAUX.pack(0, 0, ndx, voff, anext))
        entry_size = glibc.VERNEED.size + len(aux_blob)
        vnext = entry_size if li + 1 < len(verneeds) else 0
        vn_bytes.extend(glibc.VERNEED.pack(1, len(auxes), lib_off, glibc.VERNEED.size, vnext))
        vn_bytes.extend(aux_blob)

    sym_bytes = bytearray(glibc.SYM.size)
    vs_bytes = bytearray(struct.pack("<H", 0))
    for name, ndx, defined in symbols:
        soff = add_str(name)
        shndx = 1 if defined else 0
        sym_bytes.extend(glibc.SYM.pack(soff, 0x12, 0, shndx, 0, 0))
        vs_bytes.extend(struct.pack("<H", ndx))

    body = bytearray(64)
    def place(blob):
        while len(body) % 8:
            body.append(0)
        off = len(body)
        body.extend(blob)
        return off, len(blob)

    str_off, str_sz = place(strtab)
    sym_off, sym_sz = place(sym_bytes)
    vs_off, vs_sz = place(vs_bytes)
    vn_off, vn_sz = place(vn_bytes) if verneeds else (0, 0)
    while len(body) % 8:
        body.append(0)
    shoff = len(body)

    shdrs = [
        glibc.SHDR.pack(0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        glibc.SHDR.pack(0, 3, 0, 0, str_off, str_sz, 0, 0, 1, 0),
        glibc.SHDR.pack(0, glibc.SHT_DYNSYM, 0, 0, sym_off, sym_sz, 1, 1, 8, glibc.SYM.size),
        glibc.SHDR.pack(0, glibc.SHT_GNU_VERSYM, 0, 0, vs_off, vs_sz, 2, 0, 2, 2),
    ]
    if verneeds:
        shdrs.append(glibc.SHDR.pack(0, glibc.SHT_GNU_VERNEED, 0, 0, vn_off, vn_sz, 1, len(verneeds), 4, 0))
    for shdr in shdrs:
        body.extend(shdr)

    ehdr = bytearray(64)
    ehdr[0:4] = glibc.ELF_MAGIC
    ehdr[4] = 2
    ehdr[5] = 1
    ehdr[6] = 1
    struct.pack_into("<H", ehdr, 16, 3)
    struct.pack_into("<H", ehdr, 18, 0x3E)
    struct.pack_into("<Q", ehdr, 40, shoff)
    struct.pack_into("<H", ehdr, 58, glibc.SHDR.size)
    struct.pack_into("<H", ehdr, 60, len(shdrs))
    body[0:64] = ehdr
    return bytes(body)


class GlibcCheck(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    def write(self, name, data):
        path = self.root / name
        path.write_bytes(data)
        return path

    def test_versions_up_to_ceiling_pass(self):
        path = self.write("ok.so", elf_with(
            [("libc.so.6", [(2, "GLIBC_2.2.5"), (3, "GLIBC_2.3.2"), (4, "GLIBC_2.34")]),
             ("libm.so.6", [(5, "GLIBC_2.29")])],
            [("memcpy", 2, False), ("pthread_create", 4, False), ("pow", 5, False), ("own_sym", 4, True)],
        ))
        self.assertEqual(glibc.problems(path), [])
        self.assertEqual(glibc.check_file(path), 0)

    def test_newer_glibc_version_and_symbols_are_named(self):
        path = self.write("bad.so", elf_with(
            [("libc.so.6", [(2, "GLIBC_2.34"), (3, "GLIBC_2.38")])],
            [("pthread_create", 2, False), ("__isoc23_sscanf", 3, False), ("__isoc23_fscanf", 3, False)],
        ))
        found = glibc.problems(path)
        self.assertEqual(len(found), 1)
        self.assertIn("GLIBC_2.38", found[0])
        self.assertIn("libc.so.6", found[0])
        self.assertIn("__isoc23_fscanf, __isoc23_sscanf", found[0])
        self.assertEqual(glibc.main([str(path)]), 1)

    def test_abi_tag_and_private_version_without_symbols_are_refused(self):
        path = self.write("relr.so", elf_with(
            [("libc.so.6", [(2, "GLIBC_ABI_DT_RELR"), (3, "GLIBC_PRIVATE")])],
        ))
        found = glibc.problems(path)
        self.assertEqual(len(found), 2)
        self.assertTrue(any("GLIBC_ABI_DT_RELR" in line for line in found))
        self.assertTrue(any("GLIBC_PRIVATE" in line for line in found))

    def test_version_tuple_comparison(self):
        self.assertFalse(glibc.version_exceeds("GLIBC_2.2.5", (2, 34)))
        self.assertFalse(glibc.version_exceeds("GLIBC_2.34", (2, 34)))
        self.assertFalse(glibc.version_exceeds("GLIBC_2.34.0", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_2.34.1", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_2.35", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_2.38", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_ABI_DT_RELR", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_PRIVATE", (2, 34)))

    def test_static_elf_and_non_elf(self):
        static = self.write("static", elf_with([]))
        self.assertEqual(glibc.problems(static), [])
        pe = self.write("app.exe", b"MZ" + bytes(128))
        self.assertEqual(glibc.check_file(pe), 0)
        with self.assertRaises(Refused):
            glibc.problems(pe)

    def test_max_argument_override(self):
        path = self.write("v35.so", elf_with(
            [("libc.so.6", [(2, "GLIBC_2.35")])],
            [("epoll_pwait2", 2, False)],
        ))
        self.assertEqual(glibc.main([str(path)]), 1)
        self.assertEqual(glibc.main(["--max", "2.35", str(path)]), 0)


if __name__ == "__main__":
    unittest.main()
