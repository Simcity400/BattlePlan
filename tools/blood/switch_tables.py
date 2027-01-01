"""Find jump tables inside the code section of finished Blood programs."""
from bisect import bisect_right
from pathlib import Path
import re
import struct
import subprocess

import glibc
import linux_runtime
import microsoft_copy
from tickets import Refused


ET_EXEC, ET_DYN = 2, 3
DISPATCH = re.compile(
    rb"\x81\xf8(.{4})(?:\x77(.)|\x0f\x87(.{4}))\x48\x8d\x0d(.{4})"
    rb"(\x0f\xb7\x04\x41\x48\x29\xc1\xff\xe1|\x48\x63\x04\x81\x48\x01\xc8\xff\xe0)", re.S)


def tables(begin, body):
    """Only tables addressed by the dispatch, with all destinations in the same function's code."""
    found = {}
    code_end = 0
    for match in DISPATCH.finditer(body):
        count = int.from_bytes(match[1], "little") + 1
        branch = 2 if match[2] else 3
        default = match.end(branch) + int.from_bytes(match[branch], "little", signed=True)
        at = match.end(4) + int.from_bytes(match[4], "little", signed=True)
        width = 2 if match[5][0] == 0x0f else 4
        end = at + count * width
        if at < match.end() or end > len(body) or (begin + at) % width:
            return []
        destinations = [at - value if width == 2 else at + value
                        for value, in struct.iter_unpack("<H" if width == 2 else "<i", body[at:end])]
        row = (end, min(destinations), max(destinations))
        code_end = max(code_end, match.end(), default + 1)
        if found.setdefault(at, row) != row or default < 0:
            return []
    if not found or code_end > min(found):
        return []
    first = previous = min(found)
    ranges = []
    for at, (end, low, high) in sorted(found.items()):
        if at != previous or low < 0 or high >= first:
            return []
        ranges.append((begin + at, begin + end))
        previous = end
    return ranges


def windows(data):
    """Map .text and the x64 function ranges in .pdata to the addresses in the disassembly."""
    head = struct.unpack_from("<I", data, 0x3c)[0]
    if data[head:head + 4] != b"PE\0\0" or struct.unpack_from("<H", data, head + 24)[0] != 0x20b:
        raise Refused("Expected a 64-bit Windows program")
    count = struct.unpack_from("<H", data, head + 6)[0]
    first = head + 24 + struct.unpack_from("<H", data, head + 20)[0]
    image = struct.unpack_from("<Q", data, head + 48)[0]
    sections = {}
    for index in range(count):
        name, size, rva, length, offset = struct.unpack_from("<8sIIII", data, first + 40 * index)
        sections[name.rstrip(b"\0")] = (rva, size, data[offset:offset + min(size, length)])
    rows = sections.get(b".pdata", (0, 0, b""))[2]
    frames = [(image + a, image + b) for a, b, _ in struct.iter_unpack("<III", rows[:len(rows) // 12 * 12]) if a < b]
    text, _, body = sections.get(b".text", (0, 0, b""))
    return [(image + text, body)], frames, microsoft_copy.runtime_copies(image, sections, frames)


def linux(data, program):
    """Use executable sections and the function bounds recorded for unwinding."""
    sections = glibc._sections(data)
    code = [(section[3], glibc._slice(data, section)) for section in sections if section[2] & 4]
    frames = []
    with subprocess.Popen(["readelf", "--debug-dump=frames", program], stdout=subprocess.PIPE) as listing:
        for line in listing.stdout:
            if match := re.search(rb"\bFDE\b.*\bpc=([0-9a-f]+)\.\.([0-9a-f]+)", line):
                frames.append((int(match[1], 16), int(match[2], 16)))
    if listing.returncode:
        raise Refused(f"readelf could not read the function bounds of {program}")
    return code, frames, linux_runtime.verified_ranges(data, sections)


def read(program):
    """The code, the function ranges in order and the verified ones of a finished program; None for anything else."""
    data = Path(program).read_bytes()
    if data.startswith(b"MZ"):
        code, frames, verified = windows(data)
    elif data.startswith(glibc.ELF_MAGIC) and int.from_bytes(data[16:18], "little") in (ET_EXEC, ET_DYN):
        code, frames, verified = linux(data, program)
    else:
        return None
    return code, sorted(frames), verified


def functions(program):
    """Where the functions of a finished program begin, in order; none for anything else."""
    known = read(program)
    return sorted({begin for begin, _ in known[1]}) if known else []


def instructions(program, hits):
    """Keep every suspect instruction outside a proven jump table or verified runtime function."""
    if not hits or not (known := read(program)):
        return hits
    code, frames, verified = known
    seen, kept = {}, []
    for line in hits:
        address = int(line.partition(":")[0], 16)
        index = bisect_right(frames, address, key=lambda frame: frame[0]) - 1
        if index < 0 or address >= frames[index][1]:
            kept.append(line)
            continue
        if frames[index] in verified:
            continue
        if index not in seen:
            begin, end = frames[index]
            seen[index] = []
            for base, section in code:
                if base <= begin and end <= base + len(section):
                    seen[index] = tables(begin, section[begin - base:end - base])
                    break
        if not any(start <= address < stop for start, stop in seen[index]):
            kept.append(line)
    return kept
