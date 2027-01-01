"""Check the symbols we ask of the installed native libraries, including calls a particular link discarded."""
from collections import defaultdict
import re
import struct
import subprocess

import glibc
import graph
import source
from tickets import Refused

PROVIDERS = {
    "wgpu": ("pkg/wgpu/lib/wgpu_native.dll", "pkg/wgpu/lib/libwgpu_native.so", "pkg/wgpu/lib/libwgpu_native.a"),
    "SDL_": ("pkg/window/native/sdl/SDL3.dll", "pkg/window/native/sdl-linux/libSDL3.a"),
    "accesskit_": ("pkg/window/native/accesskit/accesskit.lib", "pkg/window/native/accesskit/libaccesskit.a"),

}


def declarations(text):
    """The external spelling and service operation. A callback or an ordinary string is not an import."""
    tokens = source.lex(text)
    for at, token in enumerate(tokens):
        if token.kind != "word" or token.value != "extern" or at + 3 >= len(tokens) or tokens[at + 1].value != "service":
            continue
        service = tokens[at + 2].value
        end = source.closing(tokens, at + 3)
        operation, systems = None, set()
        i = at + 4
        while i < end:
            word = tokens[i]
            if word.value == "@" and tokens[i + 1].value == "target":
                stop = source.closing(tokens, i + 2)
                systems = {tokens[j + 2].value for j in range(i + 3, stop - 2) if tokens[j].value == "os"}
                i = stop
            elif word.value == "fn" and tokens[i + 1].kind == "word":
                operation = tokens[i + 1].value
                targets, systems = systems, set()
            elif operation and word.kind == "text" and tokens[i - 1].value == "=":
                yield word.value, targets, f"{source.line_of(text, word.at)} ({service}.{operation})"
                operation = None
            i += 1


def bindings(tree):
    """A service can only import names its package declares in Ffi.symbols."""
    if not (tree / "workspace.blood").is_file():
        return
    for manifest in graph.manifests(tree):
        text = graph.without_comments(manifest.read_text(encoding="utf-8"))
        symbols = re.search(r"\bsymbols:\s*\[([^\]]*)\]", text)
        if symbols and any(f'"{prefix}' in symbols[1] for prefix in PROVIDERS):
            yield from sorted(manifest.parent.rglob("*.blood"))


def callers(tree):
    """One site for each spelling is enough, even when several signatures import the same function."""
    found = defaultdict(dict)
    for path in bindings(tree):
        text = path.read_text(encoding="utf-8")
        if "extern" not in text:
            continue
        for name, systems, who in declarations(text):
            prefix = next((prefix for prefix in PROVIDERS if name.startswith(prefix)), None)
            if not prefix:
                continue
            if name.startswith("accesskit_windows_"):
                systems = {"windows"}
            elif name.startswith("accesskit_unix_"):
                systems = {"linux"}
            for system in systems or ("windows", "linux"):
                found[prefix, system].setdefault(name, f"{path.relative_to(tree).as_posix()}:{who}")
    return found


def pe_headers(path):
    import blood

    objdump = blood.llvm("llvm-objdump")
    if not objdump:
        raise Refused(f"llvm-objdump is required to read {path}")
    result = subprocess.run([objdump, "-p", str(path)], capture_output=True, text=True, errors="replace")
    if result.returncode or not re.search(r"^ImageBase\s+[0-9a-fA-F]+", result.stdout, re.M):
        raise Refused(f"llvm-objdump could not read the PE headers of {path}")
    return result.stdout


def pe_exports(headers):
    table = headers.partition("Export Table:")[2]
    return {name for address, name in re.findall(r"^\s*\d+\s+(0x[0-9a-fA-F]+)[ \t]+(\S+)", table, re.M) if int(address, 16)}


def dll_exports(path):
    """The names that a 64-bit DLL exports with an address of its own, and not one that it only passes on to another, out of its table. Every build asks this, and the program of LLVM that could
    tell it as well takes seconds to load on a machine that has just started."""
    data = path.read_bytes()
    head = struct.unpack_from("<I", data, 0x3C)[0]
    if data[:2] != b"MZ" or data[head:head + 4] != b"PE\0\0" or struct.unpack_from("<H", data, head + 24)[0] != 0x20B:
        raise Refused("expected a 64-bit Windows library")
    sections, first = struct.unpack_from("<H", data, head + 6)[0], head + 24 + struct.unpack_from("<H", data, head + 20)[0]
    places = [struct.unpack_from("<IIII", data, first + 40 * at + 8) for at in range(sections)]

    def at(address):
        for size, start, length, offset in places:
            if start <= address < start + min(size or length, length):
                return offset + address - start
        raise Refused(f"no section holds the address {address:#x}")

    tables = struct.unpack_from("<I", data, head + 24 + 108)[0] if first >= head + 24 + 120 else 0
    table, size = struct.unpack_from("<II", data, head + 24 + 112) if tables else (0, 0)
    if not table:
        return set()
    functions, names, addresses, pointers, ordinals = struct.unpack_from("<IIIII", data, at(table) + 20)
    found = set()
    for index in range(names):
        ordinal = struct.unpack_from("<H", data, at(ordinals) + 2 * index)[0]
        if ordinal >= functions:
            raise Refused("an export names a function that the table does not have")
        address = struct.unpack_from("<I", data, at(addresses) + 4 * ordinal)[0]
        if address and not table <= address < table + size:
            name = at(struct.unpack_from("<I", data, at(pointers) + 4 * index)[0])
            found.add(data[name:data.index(b"\0", name)].decode("ascii", "replace"))
    return found


def archive_index(path):
    """The first linker member indexes the definitions in both COFF .lib and GNU .a archives, in big endian."""
    with path.open("rb") as file:
        header = file.read(68)
        tag = header[8:24].rstrip()
        if header[:8] != b"!<arch>\n" or tag not in (b"/", b"/SYM64/") or header[-2:] != b"\x60\n":
            raise Refused(f"{path} has no archive index")
        size = int(header[56:66])
        if size <= 0 or size > path.stat().st_size - len(header):
            raise Refused(f"{path} has a truncated archive index")
        index = file.read(size)
    width = 4 if tag == b"/" else 8
    count = int.from_bytes(index[:width], "big")
    names = index[(1 + count) * width:].split(b"\0")
    if len(index) < width or len(names) <= count:
        raise Refused(f"{path} has a truncated archive index")
    return {name.decode("ascii", "replace"): int.from_bytes(index[at * width:(at + 1) * width], "big")
            for at, name in enumerate(names[:count], 1)}


def archive_exports(path):
    return set(archive_index(path))


def exports(path):
    try:
        if path.suffix == ".dll":
            return dll_exports(path)
        if path.suffix == ".so":
            obj = glibc.dynamic_symbols(path)
            return {name for name, version in obj.exports if version is None}
        return archive_exports(path)
    except (ValueError, struct.error, Refused) as error:
        raise Refused(f"cannot read {path}: {error}") from error


def missing(path, sites, available):
    return [f"{path} lacks {name} imported by {sites[name]}" for name in sorted(sites.keys() - available)]


def check(tree, *, windows_package=None):
    """Check installed libraries, or the Windows DLLs actually unpacked beside the programs."""
    sites = callers(tree)
    problems = []
    for prefix, paths in PROVIDERS.items():
        for relative in paths:
            path = tree / relative
            if windows_package is not None:
                if path.suffix != ".dll":
                    continue
                path = windows_package / path.name
            system = "windows" if path.suffix in (".dll", ".lib") else "linux"
            if path.is_file() and (asked := sites.get((prefix, system))):
                if path.suffix == ".a" and path.with_suffix(".names").exists():
                    raise Refused(f"{path} still contains test traps. Run python tools/blood.py libs")
                problems.extend(missing(path, asked, exports(path)))
    if problems:
        raise Refused("\n".join(problems))


def check_beside(program, shipped):
    """Check the finished PE's actual imports as well, including those from C and other DLLs. glibc checks the ELF load."""
    names = {name.lower(): name for name in shipped if name.lower().endswith(".dll")}
    pending = [program]
    asked = defaultdict(dict)
    available = {}
    problems = []
    for binary in pending:
        headers = pe_headers(binary)
        available[binary] = pe_exports(headers)
        for block in headers.split("DLL Name: ")[1:]:
            dll, _, table = block.partition("\n")
            if dll.strip().lower() not in names:
                continue
            path = program.parent / names[dll.strip().lower()]
            if not path.is_file():
                raise Refused(f"{binary} imports {path.name}, missing beside {program.name}")
            if path not in asked:
                pending.append(path)
            imports = re.findall(r"^[ \t]*\d+[ \t]+(\S+)", table.partition("Export Table:")[0], re.M)
            asked[path].update(dict.fromkeys(imports, binary.name))
    for path, sites in asked.items():
        problems.extend(missing(path, sites, available[path]))
    if problems:
        raise Refused("\n".join(problems))
