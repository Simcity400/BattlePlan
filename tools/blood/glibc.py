"""Check that a built Linux ELF binary asks for no newer glibc than the oldest supported system (Python 3.11+).

    python tools/blood.py glibc [--max VERSION] FILE [FILE ...]

Reads the ELF64 `.gnu.version_r`, `.gnu.version`, `.dynsym` and `.dynstr` sections directly, so it runs on Linux and
Windows alike without external tools. Exits 1 when any file asks for a `GLIBC_*` version above `--max` (default 2.34),
`GLIBC_PRIVATE`, or an ABI tag newer than the ceiling (such as `GLIBC_ABI_DT_RELR`, glibc 2.36+), naming each offending
version and every undefined dynamic symbol that requires it.
"""
import argparse
from pathlib import Path
import re
import struct
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]
from tickets import Refused

MAX_GLIBC = (2, 34)
ELF_MAGIC = b"\x7fELF"
SHT_DYNSYM = 11
SHT_GNU_VERNEED = 0x6FFFFFFE
SHT_GNU_VERSYM = 0x6FFFFFFF
VERSION_RE = re.compile(r"^GLIBC_(\d+(?:\.\d+)*)$")

SHDR = struct.Struct("<IIQQQQIIQQ")
SYM = struct.Struct("<IBBHQQ")
VERNEED = struct.Struct("<HHIII")
VERNAUX = struct.Struct("<IHHII")


def format_version(version):
    return ".".join(str(part) for part in version)


def parse_max(text):
    text = text.removeprefix("GLIBC_")
    if not re.fullmatch(r"\d+(?:\.\d+)*", text):
        raise Refused(f"{text!r} is not a glibc version such as 2.34")
    return tuple(int(part) for part in text.split("."))


def is_elf(path):
    try:
        with open(path, "rb") as file:
            return file.read(4) == ELF_MAGIC
    except OSError:
        return False


def _cstring(table, offset):
    if offset >= len(table):
        raise Refused(f"ELF string table offset {offset} is out of bounds")
    end = table.find(b"\0", offset)
    return table[offset:len(table) if end < 0 else end].decode("utf-8", errors="replace")


def _sections(data):
    if len(data) < 64 or data[:4] != ELF_MAGIC:
        raise Refused("not an ELF file")
    if data[4] != 2 or data[5] != 1:
        raise Refused("not a 64-bit little-endian ELF file")
    shoff = struct.unpack_from("<Q", data, 40)[0]
    shentsize, shnum = struct.unpack_from("<HH", data, 58)
    if not shoff:
        return []
    if shentsize < SHDR.size or shoff + shentsize > len(data):
        raise Refused("ELF section header table is truncated")
    if shnum == 0:
        shnum = SHDR.unpack_from(data, shoff)[5]
    if shoff + shnum * shentsize > len(data):
        raise Refused("ELF section header table is truncated")
    return [SHDR.unpack_from(data, shoff + i * shentsize) for i in range(shnum)]


def _slice(data, section):
    offset, size = section[4], section[5]
    if offset + size > len(data):
        raise Refused("ELF section lies past end of file")
    return data[offset:offset + size]


def _version_sort_key(item):
    ver, lib = item[0]
    match = VERSION_RE.fullmatch(ver)
    if match is None:
        return (1, (), ver, lib)
    return (0, tuple(int(part) for part in match[1].split(".")), ver, lib)


def needed_versions(path):
    """Every `GLIBC_*` version required by `path`, as `(version, library, sorted_symbols)`."""
    data = Path(path).read_bytes()
    sections = _sections(data)
    verneed = next((s for s in sections if s[1] == SHT_GNU_VERNEED), None)
    if verneed is None:
        return []
    if verneed[6] >= len(sections):
        raise Refused("ELF SHT_GNU_VERNEED links to an invalid string table")
    strtab = _slice(data, sections[verneed[6]])
    vn_bytes = _slice(data, verneed)
    vn_count = verneed[7]

    by_index = {}
    entries = {}
    at = 0
    for _ in range(vn_count):
        if at + VERNEED.size > len(vn_bytes):
            raise Refused("ELF verneed entry is truncated")
        _, aux_count, file_off, aux_off, next_off = VERNEED.unpack_from(vn_bytes, at)
        library = _cstring(strtab, file_off)
        aux_at = at + aux_off
        for _ in range(aux_count):
            if aux_at + VERNAUX.size > len(vn_bytes):
                raise Refused("ELF vernaux entry is truncated")
            _, _, other, name_off, aux_next = VERNAUX.unpack_from(vn_bytes, aux_at)
            name = _cstring(strtab, name_off)
            if name.startswith("GLIBC_"):
                key = (name, library)
                entries.setdefault(key, set())
                by_index[other & 0x7FFF] = key
            if aux_next == 0:
                break
            aux_at += aux_next
        if next_off == 0:
            break
        at += next_off

    dynsym = next((s for s in sections if s[1] == SHT_DYNSYM), None)
    versym = next((s for s in sections if s[1] == SHT_GNU_VERSYM), None)
    if dynsym is not None and versym is not None and dynsym[6] < len(sections):
        dynstr = _slice(data, sections[dynsym[6]])
        sym_bytes = _slice(data, dynsym)
        vs_bytes = _slice(data, versym)
        entsize = dynsym[9] or SYM.size
        if entsize < SYM.size:
            raise Refused("ELF dynsym entry size is too small")
        count = min(len(sym_bytes) // entsize, len(vs_bytes) // 2)
        for i in range(count):
            st_name, _, _, st_shndx, _, _ = SYM.unpack_from(sym_bytes, i * entsize)
            if st_shndx != 0:
                continue
            ndx = struct.unpack_from("<H", vs_bytes, i * 2)[0] & 0x7FFF
            if ndx in by_index:
                entries[by_index[ndx]].add(_cstring(dynstr, st_name))

    return [(ver, lib, sorted(syms)) for (ver, lib), syms in sorted(entries.items(), key=_version_sort_key)]


def version_exceeds(name, ceiling=MAX_GLIBC):
    """Whether a `GLIBC_*` version tag exceeds `ceiling` (tuple of ints)."""
    match = VERSION_RE.fullmatch(name)
    if match is None:
        return True
    parsed = tuple(int(part) for part in match[1].split("."))
    width = max(len(parsed), len(ceiling))
    return parsed + (0,) * (width - len(parsed)) > ceiling + (0,) * (width - len(ceiling))


def problems(path, ceiling=MAX_GLIBC):
    """Refusal messages for every `GLIBC_*` requirement in `path` above `ceiling`."""
    limit = format_version(ceiling)
    found = []
    for ver, lib, syms in needed_versions(path):
        if version_exceeds(ver, ceiling):
            detail = f": {', '.join(syms)}" if syms else " (version tag without symbol)"
            found.append(f"{path} asks for {ver} (max GLIBC_{limit}) from {lib}{detail}")
    return found


def check_file(path, ceiling=MAX_GLIBC):
    """1 when an ELF file asks for a glibc newer than `ceiling`, else 0. Skips non-ELF files."""
    if not is_elf(path):
        return 0
    found = problems(path, ceiling)
    for line in found:
        print(line, file=sys.stderr)
    return 1 if found else 0


def main(argv=None):
    parser = argparse.ArgumentParser(prog="python tools/blood.py glibc")
    parser.add_argument("--max", dest="ceiling", default=format_version(MAX_GLIBC), help=f"newest allowed glibc version (default {format_version(MAX_GLIBC)})")
    parser.add_argument("files", nargs="+", type=Path)
    args = parser.parse_args(argv)
    try:
        ceiling = parse_max(args.ceiling)
        failed = 0
        for path in args.files:
            if not path.is_file():
                raise Refused(f"{path} does not exist")
            found = problems(path, ceiling)
            for line in found:
                print(line, file=sys.stderr)
            failed |= bool(found)
        return 1 if failed else 0
    except (Refused, OSError) as error:
        print(f"glibc: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
