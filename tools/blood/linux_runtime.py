"""Verify the linked Linux implementations and selectors of CPU-specific library functions."""
from pathlib import Path
import re
import struct

import glibc
import native_names
from tickets import Refused


NATIVE = Path(__file__).resolve().parents[2] / "pkg/window/native"
SDL = {
    "SDL_CalculateBlitA": "Blit8888to8888PixelAlphaSwizzleAVX2",
    "SDL_CalculateBlitN": "Blit8888to8888PixelSwizzleAVX2",
}
CPU = {"SDL_GetCPUFeatures", "SDL_HasAVX2_REAL"}
FMA = re.compile(r"compiler_builtins4math9libm_math4arch3x86(?:3fma\d+fmaf?(?:_with_fma4?|_fallback|11initializer)?|6detect17load_x86_features)$")
SHT_SYMTAB, SHT_RELA, STT_FUNC = 2, 4, 2
PC32, PLT32, GOTPCRELX, REX_GOTPCRELX = 2, 4, 41, 42
RELA = struct.Struct("<QQq")


def functions(data, sections):
    """Find the library routines by their full static symbols in a linked image or archive member."""
    result = {}
    for table in sections:
        if table[1] != SHT_SYMTAB:
            continue
        names = glibc._slice(data, sections[table[6]])
        for name, info, _, section, start, length in glibc.SYM.iter_unpack(glibc._slice(data, table)):
            if info & 15 != STT_FUNC or not length or not section:
                continue
            name = glibc._cstring(names, name)
            if name in SDL or name in SDL.values() or name in CPU or name == "SDL_BlitCopy" or FMA.search(name):
                result[name] = section, start, length
    return result


def object_at(archive, position):
    with archive.open("rb") as file:
        file.seek(position)
        head = file.read(60)
        if head[58:] != b"\x60\n":
            raise Refused(f"Invalid member in {archive}")
        return file.read(int(head[48:58]))


def body(data, sections, symbol):
    section, start, size = symbol
    entry = sections[section]
    offset = start - entry[3]
    if not entry[2] & 4 or offset < 0 or offset + size > entry[5]:
        raise Refused("An ELF function lies outside its executable section")
    at = entry[4] + offset
    return data[at:at + size]


def relocations(obj, headers, symbol):
    """Relocations touching this function, relative to its first instruction."""
    section, start, length = symbol
    names = glibc._slice(obj, headers[struct.unpack_from("<H", obj, 62)[0]])
    for row in headers:
        if row[1] != SHT_RELA or row[7] != section:
            continue
        table = headers[row[6]]
        strings = glibc._slice(obj, headers[table[6]])
        for at, info, addend in RELA.iter_unpack(glibc._slice(obj, row)):
            if start <= at < start + length:
                sym, _, _, index, _, _ = glibc.SYM.unpack_from(obj, table[4] + (info >> 32) * glibc.SYM.size)
                target = glibc._cstring(strings, sym) if sym else glibc._cstring(names, headers[index][0]).removeprefix(".text.")
                yield at - start, info & 0xffffffff, addend, target


def compare(data, sections, linked, obj, needed):
    """Require every byte apart from actual four-byte x86-64 relocations. Resolve calls to the CPU selector and its variants."""
    headers = glibc._sections(obj)
    symbols = functions(obj, headers)
    for name in needed:
        if name not in linked or name not in symbols:
            return False
        expected = body(obj, headers, symbols[name])
        actual = bytearray(body(data, sections, linked[name]))
        if not expected or len(expected) != len(actual):
            return False
        for offset, kind, addend, target in relocations(obj, headers, symbols[name]):
            if kind not in (PC32, PLT32, GOTPCRELX, REX_GOTPCRELX) or offset + 4 > len(actual):
                return False
            value = struct.unpack_from("<i", actual, offset)[0]
            destination = linked[name][1] + offset + value - addend
            if kind == REX_GOTPCRELX and target == "SDL_BlitCopy":
                if offset < 3 or expected[offset - 3:offset] != bytes.fromhex("488b05"):
                    return False
                if actual[offset - 3:offset] == bytes.fromhex("48c7c0"):
                    destination = value
                elif actual[offset - 3:offset] != bytes.fromhex("488d05"):
                    return False
                actual[offset - 3:offset] = expected[offset - 3:offset]
            if target in linked and destination != linked[target][1]:
                return False
            actual[offset:offset + 4] = expected[offset:offset + 4]
        if expected != actual:
            return False
    return True


def sdl_variants(data, sections, linked):
    archive = NATIVE / "sdl-linux/libSDL3.a"
    if not archive.is_file() or not CPU <= linked.keys():
        return set()
    index = native_names.archive_index(archive)
    if "SDL_HasAVX2_REAL" not in index or not compare(data, sections, linked, object_at(archive, index["SDL_HasAVX2_REAL"]), CPU):
        return set()
    return {variant for selector, variant in SDL.items() if selector in index
            and compare(data, sections, linked, object_at(archive, index[selector]), (selector, variant))}


def fma_variants(data, sections, linked):
    archive = NATIVE / "accesskit/libaccesskit.a"
    routines = {name for name in linked if FMA.search(name)}
    if not routines or not archive.is_file():
        return set()
    index = native_names.archive_index(archive)
    detect = {name for name in routines if name.endswith("load_x86_features")}
    variants = {name for name in routines if "_with_fma" in name}
    selectors = {name for name in routines if name.endswith("11initializer")}
    objects = {at for name, at in index.items() if FMA.search(name) and name.endswith(("3fma3fma", "3fma4fmaf"))}
    if len(detect) != 1 or len(objects) != 1 or len(variants) != 4 or len(selectors) != 2:
        return set()
    detector = next(iter(detect))
    if detector not in index or not compare(data, sections, linked, object_at(archive, index[detector]), detect):
        return set()
    if not compare(data, sections, linked, object_at(archive, objects.pop()), routines - detect):
        return set()
    return variants


def verified_ranges(data, sections):
    """Allow only complete routines from the linked archive with their corresponding CPU dispatch."""
    linked = functions(data, sections)
    allowed = sdl_variants(data, sections, linked) | fma_variants(data, sections, linked)
    return {(linked[name][1], linked[name][1] + linked[name][2]) for name in allowed}
