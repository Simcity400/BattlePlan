"""Resolve the imports of a Linux ELF and its shipped libraries against the oldest supported system (Python 3.11+).

    python tools/blood/libs.py --linux-runtime
    python tools/blood.py glibc [--max VERSION] FILE [FILE ...]

Each file must load on its own, with no LD_LIBRARY_PATH. Only DT_NEEDED brings a provider into scope. The package lays
libraries beside the program, so a private library must be reachable through the referring object's $ORIGIN search path.
Reads the ELF64 `PT_DYNAMIC` tags (`DT_VERNEED`, `DT_VERNEEDNUM`, `DT_STRTAB`, `DT_SYMTAB`, `DT_VERSYM`, `DT_HASH`,
`DT_GNU_HASH`, `DT_RELR`, `DT_RELRSZ`) as well as section headers directly, so it runs on Linux and Windows alike without
external tools and is not fooled by retyped sections. Exits 1 when any file asks for a version outside its library's
supported set on the glibc 2.34 link system (`GLIBC_*` above `--max`, default 2.34; `GLIBCXX_*` above 3.4.29; `CXXABI_*`
above 1.3.13; `GCC_*` above 7.0.0; ALSA versions on `libasound.so.2` outside Ubuntu 22.04's `ALSA_0.9`..`ALSA_1.1.6`),
`GLIBC_ABI_DT_RELR` (or `DT_RELR` / `SHT_RELR`), `GLIBC_PRIVATE`, or any unknown library or version name, naming each
offending version and every undefined dynamic symbol that requires it. Refuses missing files and sectionless ELFs.
"""
import argparse
from dataclasses import dataclass, field
from pathlib import Path
import re
import struct
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]
from check_support import workspace
from tickets import Refused

NATIVE = workspace(ROOT) / "pkg" / "sys" / "native"
SYSTEM = {
    name: NATIVE / "glibc-2.34" / name
    for name in ("libc.so.6", "ld-linux-x86-64.so.2", "libdl.so.2", "libpthread.so.0", "librt.so.1")
}
SYSTEM.update({
    "libm.so.6": NATIVE / "glibc-2.34" / "libm.so",
    "libgcc_s.so.1": NATIVE / "libgcc" / "libgcc_s.so",
    "libstdc++.so.6": NATIVE / "libstdcpp" / "libstdc++.so",
    "libasound.so.2": NATIVE / "alsa" / "libasound.so.2",
})
# GCC's optional profiling/transaction hooks and Rust std's probes with a fallback on older Linux.
OPTIONAL_WEAK = {
    "__cxa_finalize", "__gmon_start__", "_ITM_deregisterTMCloneTable", "_ITM_registerTMCloneTable",
    "pidfd_getpid", "pidfd_spawnp", "posix_spawn_file_actions_addchdir",
}

MAX_GLIBC = (2, 34)
CEILINGS = {
    "GLIBC": MAX_GLIBC,
    "GLIBCXX": (3, 4, 29),
    "CXXABI": (1, 3, 13),
    "GCC": (7, 0, 0),
}
LIBRARY_CEILINGS = {
    "libc.so.6": {"GLIBC": MAX_GLIBC},
    "libm.so.6": {"GLIBC": MAX_GLIBC},
    "libdl.so.2": {"GLIBC": MAX_GLIBC},
    "libpthread.so.0": {"GLIBC": MAX_GLIBC},
    "librt.so.1": {"GLIBC": MAX_GLIBC},
    "ld-linux-x86-64.so.2": {"GLIBC": MAX_GLIBC},
    "libstdc++.so.6": {"GLIBCXX": CEILINGS["GLIBCXX"], "CXXABI": CEILINGS["CXXABI"]},
    "libgcc_s.so.1": {"GCC": CEILINGS["GCC"]},
}
LIBRARY_VERSIONS = {
    "libasound.so.2": frozenset({
        "ALSA_0.9",
        "ALSA_0.9.0rc4",
        "ALSA_0.9.0rc8",
        "ALSA_0.9.0",
        "ALSA_0.9.3",
        "ALSA_0.9.5",
        "ALSA_0.9.7",
        "ALSA_1.1.6",
    }),
}
ELF_MAGIC = b"\x7fELF"
PT_LOAD = 1
PT_DYNAMIC = 2
PT_INTERP = 3
PT_GNU_STACK = 0x6474E551
DT_NULL = 0
DT_NEEDED = 1
DT_HASH = 4
DT_STRTAB = 5
DT_SYMTAB = 6
DT_STRSZ = 10
DT_SYMENT = 11
DT_SONAME = 14
DT_RPATH = 15
DT_RUNPATH = 29
DT_RELRSZ = 35
DT_RELR = 36
DT_RELRENT = 37
DT_GNU_HASH = 0x6FFFFEF5
DT_VERSYM = 0x6FFFFFF0
DT_VERDEF = 0x6FFFFFFC
DT_VERDEFNUM = 0x6FFFFFFD
DT_VERNEED = 0x6FFFFFFE
DT_VERNEEDNUM = 0x6FFFFFFF
SHT_DYNSYM = 11
SHT_RELR = 19
SHT_GNU_VERNEED = 0x6FFFFFFE
SHT_GNU_VERSYM = 0x6FFFFFFF
VERSION_RE = re.compile(r"^([A-Za-z0-9]+)_(\d+(?:\.\d+)*)$")

PHDR = struct.Struct("<IIQQQQQQ")
DYN = struct.Struct("<qQ")
SHDR = struct.Struct("<IIQQQQIIQQ")
SYM = struct.Struct("<IBBHQQ")
VERNEED = struct.Struct("<HHIII")
VERNAUX = struct.Struct("<IHHII")
VERDEF = struct.Struct("<HHHHIII")
VERDAUX = struct.Struct("<II")


@dataclass
class Dynamic:
    needed: list[str] = field(default_factory=list)
    runpath: str = ""
    soname: str = ""
    requirements: dict[tuple[str, str], set[str]] = field(default_factory=dict)
    definitions: dict[int, str] = field(default_factory=dict)
    imports: list[tuple[str, tuple[str, str] | None, bool]] = field(default_factory=list)
    exports: set[tuple[str, str | None]] = field(default_factory=set)
    relr: bool = False
    has_symbols: bool = False


def format_version(version):
    return ".".join(str(part) for part in version)


def parse_max(text):
    text = text.removeprefix("GLIBC_")
    if not re.fullmatch(r"\d+(?:\.\d+)*", text):
        raise Refused(f"{text!r} is not a glibc version such as 2.34")
    return tuple(int(part) for part in text.split("."))


def is_elf(path):
    with open(path, "rb") as file:
        return file.read(4) == ELF_MAGIC


def _cstring(table, offset):
    if offset >= len(table):
        raise Refused(f"ELF string table offset {offset} is out of bounds")
    end = table.find(b"\0", offset)
    if end < 0:
        raise Refused("ELF string table entry is unterminated")
    return table[offset:end].decode("utf-8", errors="replace")


def _check_header(data):
    if len(data) < 64 or data[:4] != ELF_MAGIC:
        raise Refused("not an ELF file")
    if data[4] != 2 or data[5] != 1:
        raise Refused("not a 64-bit little-endian ELF file")
    if struct.unpack_from("<H", data, 18)[0] != 62:
        raise Refused("ELF is not built for x86-64")


def _sections(data):
    _check_header(data)
    shoff = struct.unpack_from("<Q", data, 40)[0]
    shentsize, shnum = struct.unpack_from("<HH", data, 58)
    if not shoff:
        raise Refused("ELF has no section header table")
    if shentsize < SHDR.size or shoff + shentsize > len(data):
        raise Refused("ELF section header table is truncated")
    if shnum == 0:
        shnum = SHDR.unpack_from(data, shoff)[5]
    if shnum == 0:
        raise Refused("ELF has no section header table")
    if shoff + shnum * shentsize > len(data):
        raise Refused("ELF section header table is truncated")
    return [SHDR.unpack_from(data, shoff + i * shentsize) for i in range(shnum)]


def _program_headers(data):
    _check_header(data)
    phoff = struct.unpack_from("<Q", data, 32)[0]
    phentsize, phnum = struct.unpack_from("<HH", data, 54)
    if not phoff or not phnum:
        return []
    if phentsize < PHDR.size or phoff + phnum * phentsize > len(data):
        raise Refused("ELF program header table is truncated")
    return [PHDR.unpack_from(data, phoff + i * phentsize) for i in range(phnum)]


def _vaddr_to_offset(loads, vaddr):
    for p_offset, p_vaddr, p_filesz in loads:
        if p_vaddr <= vaddr < p_vaddr + p_filesz:
            return p_offset + (vaddr - p_vaddr)
    raise Refused(f"ELF dynamic address {vaddr:#x} lies outside all PT_LOAD segments")


def _slice(data, section):
    offset, size = section[4], section[5]
    if offset + size > len(data):
        raise Refused("ELF section lies past end of file")
    return data[offset:offset + size]


def _version_sort_key(item):
    ver, lib = item[0]
    match = VERSION_RE.fullmatch(ver)
    if match is None:
        return (1, "", (), ver, lib)
    return (0, match[1], tuple(int(part) for part in match[2].split(".")), ver, lib)


def _parse_verneed(vn_bytes, vn_count, strtab):
    by_index = {}
    entries = {}
    at = 0
    for row in range(vn_count):
        if at + VERNEED.size > len(vn_bytes):
            raise Refused("ELF verneed entry is truncated")
        version, aux_count, file_off, aux_off, next_off = VERNEED.unpack_from(vn_bytes, at)
        if version != 1 or not aux_count or aux_off < VERNEED.size:
            raise Refused("ELF version requirement has an invalid header")
        library = _cstring(strtab, file_off)
        aux_at = at + aux_off
        for aux in range(aux_count):
            if aux_at + VERNAUX.size > len(vn_bytes):
                raise Refused("ELF vernaux entry is truncated")
            _, _, other, name_off, aux_next = VERNAUX.unpack_from(vn_bytes, aux_at)
            name = _cstring(strtab, name_off)
            key = (name, library)
            entries.setdefault(key, set())
            by_index[other & 0x7FFF] = key
            if (aux + 1 == aux_count) != (aux_next == 0) or 0 < aux_next < VERNAUX.size:
                raise Refused("ELF vernaux chain disagrees with its count")
            aux_at += aux_next
        if (row + 1 == vn_count) != (next_off == 0) or 0 < next_off < VERNEED.size:
            raise Refused("ELF verneed chain disagrees with its count")
        at += next_off
    return by_index, entries


def _attach_symbols(entries, by_index, sym_bytes, vs_bytes, dynstr, entsize, count):
    if entsize < SYM.size:
        raise Refused("ELF dynsym entry size is too small")
    limit = min(count, len(sym_bytes) // entsize, len(vs_bytes) // 2)
    for i in range(limit):
        st_name, _, _, st_shndx, _, _ = SYM.unpack_from(sym_bytes, i * entsize)
        if st_shndx != 0:
            continue
        ndx = struct.unpack_from("<H", vs_bytes, i * 2)[0] & 0x7FFF
        if ndx in by_index:
            entries[by_index[ndx]].add(_cstring(dynstr, st_name))


def _dynsym_count(data, loads, tags):
    if DT_HASH in tags:
        off = _vaddr_to_offset(loads, tags[DT_HASH])
        if off + 8 > len(data):
            raise Refused("ELF DT_HASH is truncated")
        return struct.unpack_from("<II", data, off)[1]
    if DT_GNU_HASH in tags:
        off = _vaddr_to_offset(loads, tags[DT_GNU_HASH])
        if off + 16 > len(data):
            raise Refused("ELF DT_GNU_HASH is truncated")
        nbuckets, symoffset, bloom_size, _ = struct.unpack_from("<IIII", data, off)
        buckets_off = off + 16 + bloom_size * 8
        chains_off = buckets_off + nbuckets * 4
        if chains_off > len(data):
            raise Refused("ELF DT_GNU_HASH is truncated")
        max_sym = 0
        for i in range(nbuckets):
            bucket = struct.unpack_from("<I", data, buckets_off + i * 4)[0]
            if bucket > max_sym:
                max_sym = bucket
        if max_sym < symoffset:
            return symoffset
        idx = max_sym - symoffset
        while True:
            pos = chains_off + idx * 4
            if pos + 4 > len(data):
                raise Refused("ELF DT_GNU_HASH chain is truncated")
            if struct.unpack_from("<I", data, pos)[0] & 1:
                return symoffset + idx + 1
            idx += 1
    if DT_SYMTAB in tags and DT_STRTAB in tags and tags[DT_STRTAB] > tags[DT_SYMTAB]:
        syment = tags.get(DT_SYMENT, SYM.size) or SYM.size
        return (tags[DT_STRTAB] - tags[DT_SYMTAB]) // syment
    return 0


def _definitions(data, count, strtab):
    """Map version indices to their names. The first auxiliary record names the version itself, the rest its parents."""
    definitions = {}
    at = 0
    for row in range(count):
        if at + VERDEF.size > len(data):
            raise Refused("ELF version definition is truncated")
        version, _, index, naux, _, aux, step = VERDEF.unpack_from(data, at)
        if version != 1 or not naux or aux < VERDEF.size or at + aux + VERDAUX.size > len(data):
            raise Refused("ELF version definition has an invalid header")
        definitions[index] = _cstring(strtab, VERDAUX.unpack_from(data, at + aux)[0])
        if (row + 1 == count) != (step == 0) or 0 < step < VERDEF.size:
            raise Refused("ELF verdef chain disagrees with its count")
        at += step
    return definitions


def _symbols(obj, data, loads, tags, strtab, by_index):
    count = _dynsym_count(data, loads, tags)
    size = tags.get(DT_SYMENT, SYM.size)
    start = _vaddr_to_offset(loads, tags[DT_SYMTAB])
    versions = _vaddr_to_offset(loads, tags[DT_VERSYM]) if DT_VERSYM in tags else None
    if not count or size != SYM.size or start + count * size > len(data):
        raise Refused("ELF dynamic symbol table is missing or truncated")
    # A GNU hash containing only empty buckets can omit all the trailing imports.
    for section in _sections(data):
        if section[1] == SHT_DYNSYM and section[4] == start:
            if section[5] % size or section[4] + section[5] > len(data):
                raise Refused("ELF dynamic symbol section is truncated")
            count = max(count, section[5] // size)
    if versions is not None and versions + 2 * count > len(data):
        raise Refused("ELF dynamic symbol versions are truncated")
    for i in range(1, count):
        name_at, info, visibility, section, _, _ = SYM.unpack_from(data, start + i * size)
        name = _cstring(strtab, name_at)
        binding = info >> 4
        raw = struct.unpack_from("<H", data, versions + i * 2)[0] if versions is not None else 1
        index = raw & 0x7FFF
        if section == 0:
            if index > 1 and index not in by_index:
                raise Refused(f"{name} requires unknown ELF version index {index}")
            requirement = by_index.get(index)
            if requirement:
                obj.requirements[requirement].add(name)
            obj.imports.append((name, requirement, binding == 2))
        elif binding in (1, 2, 10) and visibility & 3 in (0, 3) and index:
            # A COPY relocation can give the executable a definition carrying its provider's version.
            if index > 1:
                version = obj.definitions.get(index)
                if version is None and index in by_index:
                    version = by_index[index][0]
                if not version:
                    raise Refused(f"{name} defines unknown ELF version index {index}")
                obj.exports.add((name, version))
            if not raw & 0x8000:
                obj.exports.add((name, None))


def _dynamic(data, phdrs):
    obj = Dynamic()
    loads = [(p[2], p[3], p[5]) for p in phdrs if p[0] == PT_LOAD]
    dynamic = next((p for p in phdrs if p[0] == PT_DYNAMIC), None)
    if dynamic is None:
        return obj
    dyn_off, dyn_sz = dynamic[2], dynamic[5]
    if dyn_off + dyn_sz > len(data):
        raise Refused("ELF PT_DYNAMIC lies past end of file")
    tags = {}
    needed = []
    for pos in range(dyn_off, dyn_off + dyn_sz - DYN.size + 1, DYN.size):
        tag, val = DYN.unpack_from(data, pos)
        if tag == DT_NULL:
            break
        if tag == DT_NEEDED:
            needed.append(val)
        else:
            tags[tag] = val
    else:
        raise Refused("ELF PT_DYNAMIC has no DT_NULL terminator")
    obj.relr = any(tag in tags for tag in (DT_RELR, DT_RELRSZ, DT_RELRENT))
    if (DT_VERNEED in tags) != bool(tags.get(DT_VERNEEDNUM)):
        raise Refused("ELF PT_DYNAMIC has incomplete DT_VERNEED/DT_VERNEEDNUM")
    if (DT_VERDEF in tags) != bool(tags.get(DT_VERDEFNUM)):
        raise Refused("ELF PT_DYNAMIC has incomplete DT_VERDEF/DT_VERDEFNUM")
    if not needed and not tags.keys() & {DT_SYMTAB, DT_VERNEED, DT_VERDEF, DT_SONAME, DT_RUNPATH, DT_RPATH}:
        return obj
    if DT_STRTAB not in tags or DT_STRSZ not in tags:
        raise Refused("ELF PT_DYNAMIC lacks DT_STRTAB/DT_STRSZ")
    str_off = _vaddr_to_offset(loads, tags[DT_STRTAB])
    str_sz = tags[DT_STRSZ]
    if str_off + str_sz > len(data):
        raise Refused("ELF DT_STRTAB lies past end of file")
    strtab = data[str_off:str_off + str_sz]
    obj.needed = [_cstring(strtab, offset) for offset in needed]
    if DT_RUNPATH in tags or DT_RPATH in tags:
        obj.runpath = _cstring(strtab, tags[DT_RUNPATH] if DT_RUNPATH in tags else tags[DT_RPATH])
    if DT_SONAME in tags:
        obj.soname = _cstring(strtab, tags[DT_SONAME])
    by_index = {}
    if DT_VERNEED in tags:
        start = _vaddr_to_offset(loads, tags[DT_VERNEED])
        by_index, obj.requirements = _parse_verneed(memoryview(data)[start:], tags[DT_VERNEEDNUM], strtab)
    if DT_VERDEF in tags:
        start = _vaddr_to_offset(loads, tags[DT_VERDEF])
        obj.definitions = _definitions(memoryview(data)[start:], tags[DT_VERDEFNUM], strtab)
    if DT_SYMTAB in tags:
        _symbols(obj, data, loads, tags, strtab, by_index)
        obj.has_symbols = True
    elif DT_VERSYM in tags or DT_HASH in tags or DT_GNU_HASH in tags:
        raise Refused("ELF PT_DYNAMIC lacks DT_SYMTAB")
    return obj


def _needed_from_sections(data, sections):
    verneed = next((s for s in sections if s[1] == SHT_GNU_VERNEED), None)
    if verneed is None:
        return {}
    if verneed[6] >= len(sections):
        raise Refused("ELF SHT_GNU_VERNEED links to an invalid string table")
    strtab = _slice(data, sections[verneed[6]])
    by_index, entries = _parse_verneed(_slice(data, verneed), verneed[7], strtab)
    dynsym = next((s for s in sections if s[1] == SHT_DYNSYM), None)
    versym = next((s for s in sections if s[1] == SHT_GNU_VERSYM), None)
    if dynsym is not None and versym is not None and dynsym[6] < len(sections):
        dynstr = _slice(data, sections[dynsym[6]])
        sym_bytes = _slice(data, dynsym)
        vs_bytes = _slice(data, versym)
        entsize = dynsym[9] or SYM.size
        _attach_symbols(entries, by_index, sym_bytes, vs_bytes, dynstr, entsize, len(sym_bytes) // max(entsize, 1))
    return entries


def _merge_needed(data, sections, obj):
    entries = dict(obj.requirements)
    for key, syms in _needed_from_sections(data, sections).items():
        entries.setdefault(key, set()).update(syms)
    versions = [(ver, lib, sorted(syms)) for (ver, lib), syms in sorted(entries.items(), key=_version_sort_key)]
    return versions


def dynamic_symbols(path):
    """The dynamic imports, default and versioned exports and library names of one ELF file."""
    data = Path(path).read_bytes()
    return _dynamic(data, _program_headers(data))


def needed_versions(path):
    """Every symbol version required by `path`, as `(version, library, sorted_symbols)`."""
    if not Path(path).is_file():
        raise Refused(f"{path} does not exist")
    data = Path(path).read_bytes()
    return _merge_needed(data, _sections(data), _dynamic(data, _program_headers(data)))


def _ceiling_for(prefix, ceiling, library=None):
    table = LIBRARY_CEILINGS.get(library) if library is not None else CEILINGS
    if table is None or prefix not in table:
        return None
    return ceiling if prefix == "GLIBC" else table[prefix]


def version_exceeds(name, ceiling=MAX_GLIBC, library=None):
    """Whether a symbol version tag is disallowed or exceeds its ceiling (scoped to `library` when given)."""
    if library is not None and library in LIBRARY_VERSIONS:
        return name not in LIBRARY_VERSIONS[library]
    match = VERSION_RE.fullmatch(name)
    if match is None:
        return True
    limit = _ceiling_for(match[1], ceiling, library)
    if limit is None:
        return True
    parsed = tuple(int(part) for part in match[2].split("."))
    width = max(len(parsed), len(limit))
    return parsed + (0,) * (width - len(parsed)) > limit + (0,) * (width - len(limit))


def _incompatible(path, data, phdrs, obj, ceiling):
    sections = _sections(data)
    versions = _merge_needed(data, sections, obj)
    found = []
    interpreters = [header for header in phdrs if header[0] == PT_INTERP]
    if len(interpreters) > 1:
        found.append(f"{path} has multiple PT_INTERP headers")
    for header in interpreters:
        offset, size = header[2], header[5]
        if offset + size > len(data) or data[offset:offset + size] != b"/lib64/ld-linux-x86-64.so.2\0":
            found.append(f"{path} needs the system loader /lib64/ld-linux-x86-64.so.2 in PT_INTERP")
    if any(header[0] == PT_GNU_STACK and header[1] & 1 for header in phdrs):
        found.append(f"{path} requests an executable stack (PT_GNU_STACK)")
    saw_relr = False
    for ver, lib, syms in versions:
        if ver == "GLIBC_ABI_DT_RELR":
            saw_relr = True
        if not version_exceeds(ver, ceiling, lib):
            continue
        detail = f": {', '.join(syms)}" if syms else " (version tag without symbol)"
        if ver == "GLIBC_ABI_DT_RELR":
            found.append(f"{path} asks for {ver} (relative relocation packing requires glibc 2.36+) from {lib}{detail}")
            continue
        if lib in LIBRARY_VERSIONS:
            found.append(f"{path} asks for unsupported version {ver} from {lib}{detail}")
            continue
        match = VERSION_RE.fullmatch(ver)
        limit = _ceiling_for(match[1], ceiling, lib) if match else None
        if limit is not None:
            found.append(f"{path} asks for {ver} (max {match[1]}_{format_version(limit)}) from {lib}{detail}")
        else:
            found.append(f"{path} asks for unknown version {ver} from {lib}{detail}")
    if obj.relr and not saw_relr:
        found.append(f"{path} has DT_RELR in PT_DYNAMIC (relative relocation packing requires glibc 2.36+)")
        saw_relr = True
    if any(section[1] == SHT_RELR for section in sections) and not saw_relr:
        found.append(f"{path} has an SHT_RELR section (relative relocation packing requires glibc 2.36+)")
    if not found and not obj.has_symbols and any(s[1] == SHT_DYNSYM and s[5] > SYM.size for s in sections):
        found.append(f"{path} has dynamic symbols but no DT_SYMTAB to resolve them")
    return found


def _dependency(path, obj, name, packaged):
    if name in SYSTEM:
        provider = SYSTEM[name]
        if not provider.is_file():
            raise Refused(f"{provider} missing for {name}: run python tools/blood/libs.py --linux-runtime")
        return provider
    # Our private libraries are flat in both packages. The loader does not inherit DT_RUNPATH from a parent.
    if not name or "/" in name or "\\" in name or ":" in name or (packaged is not None and name not in packaged):
        raise Refused(f"DT_NEEDED {name!r} is not shipped")
    origins = ("$ORIGIN", "${ORIGIN}")
    if not any(part.rstrip("/") in origins for part in obj.runpath.split(":")):
        raise Refused(f"DT_NEEDED {name} is unreachable: RUNPATH {obj.runpath!r} lacks $ORIGIN")
    # The filesystem doing the check may be case insensitive.
    if not any(sibling.name == name and sibling.is_file() for sibling in path.parent.iterdir()):
        raise Refused(f"DT_NEEDED {name} is missing beside {path.name}")
    return path.with_name(name)


def problems(path, ceiling=MAX_GLIBC, *, packaged=None):
    """Check a load in isolation. Only the named package files and their transitive system dependencies can supply imports."""
    path = Path(path)
    if not path.is_file():
        raise Refused(f"{path} does not exist")
    found = []
    # Breadth first, in DT_NEEDED order. Reuse the first object loaded under each name.
    pending = [(path, False)]
    loaded = {path.name: path}
    objects = {}
    shipped = {}
    for current, system in pending:
        data = current.read_bytes()
        headers = _program_headers(data)
        obj = _dynamic(data, headers)
        objects[current] = obj
        if obj.soname:
            loaded.setdefault(obj.soname, current)
        if not system:
            shipped[current] = obj
            found.extend(_incompatible(current, data, headers, obj, ceiling))
        for name in obj.needed:
            if name in loaded:
                continue
            try:
                provider = _dependency(current, obj, name, packaged)
            except Refused as error:
                found.append(f"{current}: {error}")
                continue
            loaded[name] = provider
            if provider not in objects:
                pending.append((provider, name in SYSTEM))

    exports = set().union(*(obj.exports for obj in objects.values()))
    for current, obj in shipped.items():
        for version, library in obj.requirements:
            provider = objects.get(loaded.get(library))
            if provider is None:
                found.append(f"{current}: {library} required by {version} is absent from DT_NEEDED closure")
            elif version not in provider.definitions.values():
                found.append(f"{current}: {library} does not define {version}")
        for name, requirement, weak in obj.imports:
            version = requirement[0] if requirement else None
            if (name, version) in exports:
                continue
            if weak and not requirement and name in OPTIONAL_WEAK:
                continue
            detail = f"@{version} from {requirement[1]}" if requirement else ""
            found.append(f"{current}: unresolved {'weak ' if weak else ''}import {name}{detail}")
    return found


def check_file(path, ceiling=MAX_GLIBC, *, require_elf=False):
    """1 when `path` is missing, malformed, or an ELF asking for disallowed versions, else 0. Cross-platform calls can also build Windows binaries."""
    try:
        if not Path(path).is_file():
            raise Refused(f"{path} does not exist")
        if not require_elf and not is_elf(path):
            return 0
        found = problems(path, ceiling)
    except (Refused, OSError) as error:
        print(f"glibc: {path}: {error}", file=sys.stderr)
        return 1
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
