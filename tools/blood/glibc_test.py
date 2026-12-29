"""Tests for tools/blood/glibc.py: python tools/test-python.py tools/blood/glibc_test.py"""
from pathlib import Path
import re
import struct
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import cargo_lib
import glibc
import graph
import join
from tickets import Refused


def elf_with(verneeds, symbols=(), extra_sections=()):
    """Minimal valid 64-bit little-endian ELF with `.dynstr`, `.dynsym`, `.gnu.version` and `.gnu.version_r`.

    `verneeds`: list of `(library, [(version_index, version_name), ...])`.
    `symbols`: list of `(name, version_index, defined)` tuples.
    `extra_sections`: list of `(sh_type, payload)` tuples.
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
    placed_extra = [(sh_type, *place(payload)) for sh_type, payload in extra_sections]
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
    for sh_type, off, sz in placed_extra:
        shdrs.append(glibc.SHDR.pack(0, sh_type, 0, 0, off, sz, 0, 0, 8, 8))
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


def elf_with_dynamic(verneeds=(), symbols=(), retype_verneed=False, dt_relr=False, use_gnu_hash=False,
                     *, needed=(), runpath=None, weak=(), definitions=(), executable_stack=False, interpreter=None):
    """ELF64 with `PT_LOAD` and `PT_DYNAMIC` tables, optionally retyping `.gnu.version_r` to `SHT_PROGBITS`."""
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
        sym_bytes.extend(glibc.SYM.pack(soff, 0x22 if name in weak else 0x12, 0, shndx, 0, 0))
        vs_bytes.extend(struct.pack("<H", ndx))
    nsyms = 1 + len(symbols)
    dynamic_strings = [(glibc.DT_NEEDED, add_str(name)) for name in needed]
    if runpath is not None:
        dynamic_strings.append((glibc.DT_RUNPATH, add_str(runpath)))
    vd_bytes = bytearray()
    for i, (index, name) in enumerate(definitions):
        size = glibc.VERDEF.size + glibc.VERDAUX.size
        step = size if i + 1 < len(definitions) else 0
        vd_bytes.extend(glibc.VERDEF.pack(1, 0, index, 1, 0, glibc.VERDEF.size, step))
        vd_bytes.extend(glibc.VERDAUX.pack(add_str(name), 0))

    if use_gnu_hash:
        hash_blob = struct.pack("<IIIIQII", 1, nsyms, 1, 0, 0, 0, 1)
    else:
        hash_blob = struct.pack("<II", 1, nsyms) + b"\0" * (4 * (1 + nsyms))

    base_vaddr = 0x400000
    phoff = 64
    phnum = 2 + executable_stack + (interpreter is not None)
    body = bytearray(phoff + phnum * glibc.PHDR.size)

    def place(blob):
        while len(body) % 8:
            body.append(0)
        off = len(body)
        body.extend(blob)
        return off, len(blob)

    str_off, str_sz = place(strtab)
    sym_off, sym_sz = place(sym_bytes)
    vs_off, vs_sz = place(vs_bytes)
    hash_off, _ = place(hash_blob)
    vn_off, vn_sz = place(vn_bytes) if verneeds else (0, 0)
    relr_off, relr_sz = place(b"\0" * 16) if dt_relr else (0, 0)

    dyn_entries = [
        *dynamic_strings,
        (glibc.DT_STRTAB, base_vaddr + str_off),
        (glibc.DT_STRSZ, str_sz),
        (glibc.DT_SYMTAB, base_vaddr + sym_off),
        (glibc.DT_SYMENT, glibc.SYM.size),
        (glibc.DT_VERSYM, base_vaddr + vs_off),
        (glibc.DT_GNU_HASH if use_gnu_hash else glibc.DT_HASH, base_vaddr + hash_off),
    ]
    if definitions:
        vd_off, _ = place(vd_bytes)
        dyn_entries.extend([(glibc.DT_VERDEF, base_vaddr + vd_off), (glibc.DT_VERDEFNUM, len(definitions))])
    if verneeds:
        dyn_entries.extend([
            (glibc.DT_VERNEED, base_vaddr + vn_off),
            (glibc.DT_VERNEEDNUM, len(verneeds)),
        ])
    if dt_relr:
        dyn_entries.extend([
            (glibc.DT_RELR, base_vaddr + relr_off),
            (glibc.DT_RELRSZ, relr_sz),
        ])
    dyn_entries.append((glibc.DT_NULL, 0))
    dyn_blob = b"".join(glibc.DYN.pack(tag, val) for tag, val in dyn_entries)
    dyn_off, dyn_sz = place(dyn_blob)
    load_end = len(body)

    while len(body) % 8:
        body.append(0)
    shoff = len(body)
    vn_type = 1 if retype_verneed else glibc.SHT_GNU_VERNEED
    shdrs = [
        glibc.SHDR.pack(0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        glibc.SHDR.pack(0, 3, 0, 0, str_off, str_sz, 0, 0, 1, 0),
        glibc.SHDR.pack(0, 1 if retype_verneed else glibc.SHT_DYNSYM, 0, 0, sym_off, sym_sz, 1, 1, 8, glibc.SYM.size),
        glibc.SHDR.pack(0, 1 if retype_verneed else glibc.SHT_GNU_VERSYM, 0, 0, vs_off, vs_sz, 2, 0, 2, 2),
    ]
    if verneeds:
        shdrs.append(glibc.SHDR.pack(0, vn_type, 0, 0, vn_off, vn_sz, 1, len(verneeds), 4, 0))
    for shdr in shdrs:
        body.extend(shdr)

    phdrs = [
        glibc.PHDR.pack(glibc.PT_LOAD, 5, 0, base_vaddr, base_vaddr, load_end, load_end, 0x1000),
        glibc.PHDR.pack(glibc.PT_DYNAMIC, 6, dyn_off, base_vaddr + dyn_off, base_vaddr + dyn_off, dyn_sz, dyn_sz, 8),
    ]
    if interpreter is not None:
        phdrs.append(glibc.PHDR.pack(3, 4, len(body), 0, 0, len(interpreter), len(interpreter), 1))
        body.extend(interpreter)
    if executable_stack:
        phdrs.append(glibc.PHDR.pack(glibc.PT_GNU_STACK, 7, 0, 0, 0, 0, 0, 16))
    body[phoff:phoff + phnum * glibc.PHDR.size] = b"".join(phdrs)

    ehdr = bytearray(64)
    ehdr[0:4] = glibc.ELF_MAGIC
    ehdr[4] = 2
    ehdr[5] = 1
    ehdr[6] = 1
    struct.pack_into("<H", ehdr, 16, 3)
    struct.pack_into("<H", ehdr, 18, 0x3E)
    struct.pack_into("<Q", ehdr, 32, phoff)
    struct.pack_into("<Q", ehdr, 40, shoff)
    struct.pack_into("<H", ehdr, 54, glibc.PHDR.size)
    struct.pack_into("<H", ehdr, 56, phnum)
    struct.pack_into("<H", ehdr, 58, glibc.SHDR.size)
    struct.pack_into("<H", ehdr, 60, len(shdrs))
    body[0:64] = ehdr
    return bytes(body)


def elf_without_sections():
    ehdr = bytearray(64)
    ehdr[0:4] = glibc.ELF_MAGIC
    ehdr[4] = 2
    ehdr[5] = 1
    ehdr[6] = 1
    struct.pack_into("<H", ehdr, 16, 3)
    struct.pack_into("<H", ehdr, 18, 0x3E)
    return bytes(ehdr)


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
             ("libm.so.6", [(5, "GLIBC_2.29")]),
             ("libstdc++.so.6", [(6, "GLIBCXX_3.4.29"), (7, "CXXABI_1.3.13")]),
             ("libgcc_s.so.1", [(8, "GCC_7.0.0")]),
             ("libasound.so.2", [(9, "ALSA_0.9"), (10, "ALSA_0.9.0rc4"), (11, "ALSA_1.1.6")])],
            [("memcpy", 2, False), ("pthread_create", 4, False), ("pow", 5, False), ("_Znwm", 6, False),
             ("__cxa_atexit", 7, False), ("_Unwind_Resume", 8, False), ("snd_pcm_open", 9, False),
             ("snd_pcm_hw_params", 10, False), ("snd_pcm_info", 11, False), ("own_sym", 4, True)],
        ))
        self.assertFalse(any(glibc.version_exceeds(ver, library=lib) for ver, lib, _ in glibc.needed_versions(path)))
        self.assertIn("no DT_SYMTAB", "\n".join(glibc.problems(path)))

    def test_alsa_versions_are_scoped_to_libasound_and_ubuntu_22_04(self):
        too_new = self.write("alsa-new.so", elf_with(
            [("libasound.so.2", [(2, "ALSA_0.9"), (3, "ALSA_1.2.9")])],
            [("snd_pcm_open", 2, False), ("snd_new", 3, False)],
        ))
        found_new = glibc.problems(too_new)
        self.assertEqual(len(found_new), 1)
        self.assertIn("ALSA_1.2.9", found_new[0])
        self.assertIn("libasound.so.2", found_new[0])
        self.assertIn("snd_new", found_new[0])

        wrong_lib = self.write("alsa-wrong-lib.so", elf_with(
            [("libc.so.6", [(2, "ALSA_0.9")]), ("libfoo.so.1", [(3, "ALSA_0.9"), (4, "GLIBC_2.34")]),
             ("libc.so.6", [(5, "GLIBCXX_3.4.29")])],
            [("fake1", 2, False), ("fake2", 3, False), ("fake3", 4, False), ("fake4", 5, False)],
        ))
        found_wrong = glibc.problems(wrong_lib)
        self.assertEqual(len(found_wrong), 4)
        self.assertTrue(all("unknown version" in line for line in found_wrong))

    def test_dynamic_tags_catch_retyped_verneed_section_and_dt_relr(self):
        libc = self.write("libc.so.6", elf_with_dynamic(definitions=[(2, "GLIBC_2.34")], symbols=[("pthread_create", 2, True)]))
        self.enterContext(mock.patch.dict(glibc.SYSTEM, {"libc.so.6": libc}))
        for use_gnu_hash in (False, True):
            hidden = self.write(f"hidden-{int(use_gnu_hash)}.so", elf_with_dynamic(
                [("libc.so.6", [(2, "GLIBC_2.34"), (3, "GLIBC_2.38")])],
                [("pthread_create", 2, False), ("__isoc23_strtol", 3, False)],
                retype_verneed=True,
                use_gnu_hash=use_gnu_hash,
                needed=["libc.so.6"],
            ))
            found = glibc.problems(hidden)
            self.assertIn("unresolved import __isoc23_strtol@GLIBC_2.38", "\n".join(found))
            self.assertIn("GLIBC_2.38", found[0])
            self.assertIn("__isoc23_strtol", found[0])
            self.assertEqual(glibc.check_file(hidden), 1)

        relr = self.write("dt-relr.so", elf_with_dynamic(
            [("libc.so.6", [(2, "GLIBC_2.34")])],
            [("pthread_create", 2, False)],
            retype_verneed=True,
            dt_relr=True,
            needed=["libc.so.6"],
        ))
        found_relr = glibc.problems(relr)
        self.assertEqual(len(found_relr), 1)
        self.assertIn("DT_RELR", found_relr[0])
        self.assertEqual(glibc.check_file(relr), 1)

    def test_private_library_needs_both_a_dependency_and_a_search_path(self):
        wgpu = "libwgpu_native.so"
        library = self.write(wgpu, elf_with_dynamic(symbols=[("wgpuCreateInstance", 1, True)]))
        def app(needed, runpath):
            path = self.write("recorder", elf_with_dynamic(symbols=[("wgpuCreateInstance", 1, False)],
                                                           needed=needed, runpath=runpath, use_gnu_hash=True))
            return "\n".join(glibc.problems(path))
        self.assertIn("lacks $ORIGIN", app([wgpu], None))
        self.assertIn("lacks $ORIGIN", app([wgpu], "$ORIGIN/other"))
        self.assertIn("unresolved import wgpuCreateInstance", app([], "$ORIGIN"))
        self.assertEqual(app([wgpu], "${ORIGIN}"), "")
        self.assertIn("not shipped", "\n".join(glibc.problems(self.root / "recorder", packaged=())))
        library.unlink()
        self.assertIn("is missing", app([wgpu], "$ORIGIN"))

    def test_transitive_providers_need_their_own_runpath_and_are_also_checked(self):
        self.write("child.so", elf_with_dynamic(symbols=[("draw", 1, True), ("absent", 1, False)]))
        self.write("middle.so", elf_with_dynamic(needed=["child.so"]))
        app = self.write("app", elf_with_dynamic(needed=["middle.so"], runpath="$ORIGIN", symbols=[("draw", 1, False)]))
        self.assertIn("middle.so: DT_NEEDED child.so is unreachable", "\n".join(glibc.problems(app)))
        self.write("middle.so", elf_with_dynamic(needed=["child.so"], runpath="$ORIGIN"))
        self.assertEqual(glibc.problems(app), [f"{self.root / 'child.so'}: unresolved import absent"])

    def test_version_must_match_the_symbol_and_version_hidden_exports_are_not_default(self):
        name = "libc.so.6"
        provider = self.write(name, elf_with_dynamic(definitions=[(2, "GLIBC_2.2.5"), (3, "GLIBC_2.34")],
                                                     symbols=[("foo", 0x8002, True), ("bar", 3, True)]))
        self.enterContext(mock.patch.dict(glibc.SYSTEM, {name: provider}))
        app = self.write("app", elf_with_dynamic([(name, [(4, "GLIBC_2.34"), (5, "GLIBC_2.2.5")])],
                                                 [("foo", 4, False), ("foo", 1, False), ("foo", 5, False),
                                                  ("bar", 1, False), ("missing", 4, False)], needed=[name], weak=["missing"]))
        self.assertEqual(glibc.problems(app), [f"{app}: unresolved import foo@GLIBC_2.34 from libc.so.6",
                                               f"{app}: unresolved import foo",
                                               f"{app}: unresolved weak import missing@GLIBC_2.34 from libc.so.6"])

    def test_only_named_optional_weak_probes_may_be_absent(self):
        probes = sorted(glibc.OPTIONAL_WEAK)
        app = self.write("app", elf_with_dynamic(symbols=[(name, 1, False) for name in probes + ["typo"]],
                                                 weak=[*probes, "typo"]))
        self.assertEqual(glibc.problems(app), [f"{app}: unresolved weak import typo"])
        app = self.write("app", elf_with_dynamic(symbols=[("__gmon_start__", 1, False)]))
        self.assertEqual(glibc.problems(app), [f"{app}: unresolved import __gmon_start__"])

    def test_only_the_system_loader_can_start_a_packaged_program(self):
        def check(loader):
            return glibc.problems(self.write("battleplan", elf_with_dynamic(interpreter=loader)))

        self.assertEqual(check(b"/lib64/ld-linux-x86-64.so.2\0"), [])
        for loader in (b"/build/worker/ld.so\0", b"/lib64/ld-linux-x86-64.so.2", b""):
            self.assertIn("PT_INTERP", " ".join(check(loader)))

    def test_executable_stack_is_refused(self):
        app = self.write("app", elf_with_dynamic(executable_stack=True))
        self.assertIn("executable stack", "\n".join(glibc.problems(app)))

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

    def test_newer_cpp_and_gcc_versions_are_refused(self):
        path = self.write("cpp.so", elf_with(
            [("libstdc++.so.6", [(2, "GLIBCXX_3.4.32"), (3, "CXXABI_1.3.15")]),
             ("libgcc_s.so.1", [(4, "GCC_12.0.0")])],
            [("_ZSt21__glibcxx_assert_fail", 2, False), ("__cxa_new", 3, False), ("_Unwind_New", 4, False)],
        ))
        found = glibc.problems(path)
        self.assertEqual(len(found), 3)
        self.assertTrue(any("GLIBCXX_3.4.32" in line for line in found))
        self.assertTrue(any("CXXABI_1.3.15" in line for line in found))
        self.assertTrue(any("GCC_12.0.0" in line for line in found))

    def test_unknown_version_names_are_refused(self):
        path = self.write("unknown.so", elf_with(
            [("libfoo.so.1", [(2, "LIBFOO_1.0")]), ("libdbus-1.so.3", [(3, "LIBDBUS_1_3")])],
            [("foo_open", 2, False), ("dbus_bus_get", 3, False)],
        ))
        found = glibc.problems(path)
        self.assertEqual(len(found), 2)
        self.assertTrue(any("unknown version LIBFOO_1.0" in line and "foo_open" in line for line in found))
        self.assertTrue(any("unknown version LIBDBUS_1_3" in line and "dbus_bus_get" in line for line in found))
        self.assertEqual(glibc.check_file(path), 1)

    def test_abi_tag_private_version_and_sht_relr_are_refused(self):
        path = self.write("relr.so", elf_with(
            [("libc.so.6", [(2, "GLIBC_ABI_DT_RELR"), (3, "GLIBC_PRIVATE")])],
        ))
        found = glibc.problems(path)
        self.assertEqual(len(found), 2)
        self.assertTrue(any("GLIBC_ABI_DT_RELR" in line for line in found))
        self.assertTrue(any("GLIBC_PRIVATE" in line for line in found))
        section_only = self.write("relr-sec.so", elf_with([], extra_sections=[(glibc.SHT_RELR, b"\0" * 16)]))
        found_sec = glibc.problems(section_only)
        self.assertEqual(len(found_sec), 1)
        self.assertIn("SHT_RELR", found_sec[0])
        self.assertEqual(glibc.check_file(section_only), 1)

    def test_missing_file_and_sectionless_elf_are_refused(self):
        missing = self.root / "absent.so"
        with self.assertRaisesRegex(Refused, "does not exist"):
            glibc.problems(missing)
        self.assertEqual(glibc.check_file(missing), 1)
        self.assertEqual(glibc.main([str(missing)]), 2)

        stripped = self.write("no-sections", elf_without_sections())
        with self.assertRaisesRegex(Refused, "section header table"):
            glibc.problems(stripped)
        self.assertEqual(glibc.check_file(stripped), 1)
        self.assertEqual(glibc.main([str(stripped)]), 2)

    def test_version_tuple_comparison(self):
        self.assertFalse(glibc.version_exceeds("GLIBC_2.2.5", (2, 34)))
        self.assertFalse(glibc.version_exceeds("GLIBC_2.34", (2, 34)))
        self.assertFalse(glibc.version_exceeds("GLIBC_2.34.0", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_2.34.1", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_2.35", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_2.38", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_ABI_DT_RELR", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBC_PRIVATE", (2, 34)))
        self.assertFalse(glibc.version_exceeds("GLIBCXX_3.4.29", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GLIBCXX_3.4.30", (2, 34)))
        self.assertFalse(glibc.version_exceeds("CXXABI_1.3.13", (2, 34)))
        self.assertTrue(glibc.version_exceeds("CXXABI_1.3.14", (2, 34)))
        self.assertFalse(glibc.version_exceeds("GCC_7.0.0", (2, 34)))
        self.assertTrue(glibc.version_exceeds("GCC_12.0.0", (2, 34)))
        self.assertTrue(glibc.version_exceeds("UNKNOWN_1.0", (2, 34)))
        self.assertFalse(glibc.version_exceeds("ALSA_0.9", (2, 34), "libasound.so.2"))
        self.assertFalse(glibc.version_exceeds("ALSA_1.1.6", (2, 34), "libasound.so.2"))
        self.assertTrue(glibc.version_exceeds("ALSA_1.2.6", (2, 34), "libasound.so.2"))
        self.assertTrue(glibc.version_exceeds("ALSA_0.9", (2, 34), "libc.so.6"))

    def test_static_elf_and_non_elf(self):
        static = self.write("static", elf_with([]))
        self.assertEqual(glibc.problems(static), [])
        pe = self.write("app.exe", b"MZ" + bytes(128))
        self.assertEqual(glibc.check_file(pe), 0)
        self.assertEqual(glibc.check_file(pe, require_elf=True), 1)
        with self.assertRaises(Refused):
            glibc.problems(pe)

    def test_max_argument_override(self):
        provider = self.write("libc.so.6", elf_with_dynamic(definitions=[(2, "GLIBC_2.35")], symbols=[("epoll_pwait2", 2, True)]))
        self.enterContext(mock.patch.dict(glibc.SYSTEM, {"libc.so.6": provider}))
        path = self.write("v35.so", elf_with_dynamic(
            [("libc.so.6", [(2, "GLIBC_2.35")])],
            [("epoll_pwait2", 2, False)],
            needed=["libc.so.6"],
        ))
        self.assertEqual(glibc.main([str(path)]), 1)
        self.assertEqual(glibc.main(["--max", "2.35", str(path)]), 0)

    def test_shared_features_header_reaches_all_linux_c_and_cpp_builds_directly(self):
        tree = glibc.workspace(glibc.ROOT)
        include = tree / "libs" / "glibc"
        header = (include / "features.h").read_text(encoding="utf-8")
        self.assertIn("#include_next <features.h>", header)
        self.assertIn("#define __GLIBC_USE_C2X_STRTOL 0", header)
        self.assertIn("#define __GLIBC_USE_C23_STRTOL 0", header)
        shaper = (tree / "pkg" / "glyph" / "native" / "shaper.cc").read_text(encoding="utf-8")
        self.assertNotIn("__GLIBC_USE_C2X_STRTOL", shaper)
        self.assertNotIn("__GLIBC_USE_C23_STRTOL", shaper)
        sdl = (tree / "libs" / "sdl3-linux.sh").read_text(encoding="utf-8")
        self.assertNotIn("__GLIBC_USE_C2X_STRTOL", sdl)
        self.assertIn('glibc=$(cd "$(dirname "$0")/glibc" && pwd)', sdl)
        self.assertIn('export CFLAGS="-isystem $glibc', sdl)
        self.assertIn('export CXXFLAGS="-isystem $glibc', sdl)
        for function in ("STRLCAT", "STRLCPY", "WCSLCAT", "WCSLCPY"):
            self.assertIn(f"-DLIBC_HAS_{function}=0", sdl)

        for path in sorted((tree / "pkg").glob("*/package.blood")) + [tree / "apps/collector_linux/package.blood"]:
            manifest = graph.without_comments(path.read_text(encoding="utf-8"))
            links = re.findall(r"(?:common|linux)\s*:\s*Link\s*\{([^}]*)\}", manifest)
            if any("c_sources:" in link for link in links):
                self.assertIn('"native/glibc"', " ".join(links), path)

        fake_tree = self.root / "blood"
        (fake_tree / "libs" / "glibc").mkdir(parents=True)
        (fake_tree / "libs" / "glibc" / "features.h").write_text(header, encoding="utf-8")
        (fake_tree / "pkg" / "glyph").mkdir(parents=True)
        (fake_tree / "pkg" / "glyph" / "package.blood").write_text('Package { name: "glyph" ffi: Ffi { linux: Link { include_dirs: ["native/glibc"] } } }\n', encoding="utf-8")
        join.sync_glibc(fake_tree / "pkg")
        self.assertEqual((fake_tree / "pkg" / "glyph" / "native" / "glibc" / "features.h").read_text(encoding="utf-8"), header)

        with mock.patch.object(cargo_lib, "IS_WINDOWS", False):
            cenv = cargo_lib.environment({"cargo": {}}, self.root / "src")
        self.assertIn("-Clink-arg=-Wl,-z,nopack-relative-relocs", cenv["RUSTFLAGS"])
        self.assertIn(f"-isystem {include}", cenv["CFLAGS"])
        self.assertIn(f"-isystem {include}", cenv["CXXFLAGS"])


if __name__ == "__main__":
    unittest.main()
