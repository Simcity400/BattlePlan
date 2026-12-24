"""Takes out of a packed trace of the game (engine.trace has the format) what the collector had read when it last looked at
the list of DLC and mods, so that both sides can read that list from a real game's memory (Python 3.14, or `zstandard`).

    python blood/apps/parity/E1/traced.py TRACE MEMORY

MEMORY gets pieces of memory: address, length and bytes of each. The globals lie at their keys, as in a game at address 0,
because each build of the game keeps them elsewhere.
"""
from pathlib import Path
import struct
import sys

try:
    from compression.zstd import decompress
except ImportError:
    from zstandard import ZstdDecompressor

    def decompress(packed):
        return ZstdDecompressor().decompress(packed, max_output_size=1 << 30)

PAGE = 4096
SITES = 102
LATE = 103
MARKS = {b"BPTRACK1", b"BPTRACK2"}
GLOBALS = [0x034F_83A8, 0x0369_17A8]


def steps(trace):
    """Each step of the trace: its kind, its body, and its reads, whose bytes are changes to what was known there.
    What a hook read late is left out here: the same reads follow at their own place."""
    if trace[:8] not in MARKS:
        sys.exit("not a packed trace that this program knows")
    at = 16
    while True:
        raw, packed = struct.unpack_from("<II", trace, at)
        if not raw and not packed:
            return
        block = decompress(trace[at + 8:at + 8 + packed])
        at += 8 + packed
        inside = 0
        while inside < len(block):
            _, kind, _, _, _, body, spans, refused, payload = struct.unpack_from("<QIIIiIIII", block, inside)
            inside += 40 + body
            gaps = struct.unpack_from(f"<{spans}Q", block, inside)
            lengths = struct.unpack_from(f"<{spans}I", block, inside + 8 * spans)
            data = inside + 12 * (spans + refused)
            reads, end = [], 0
            for gap, length in zip(gaps, lengths):
                reads.append((end + gap, block[data:data + length]))
                end += gap + length
                data += length
            if kind != LATE:
                yield kind, block[inside - body:inside], reads
            inside += 12 * (spans + refused) + payload


def main():
    trace = Path(sys.argv[1]).read_bytes()
    sites, pages, changes, last = {}, {}, [], 0
    for kind, body, reads in steps(trace):
        if kind == SITES:
            sites = dict(struct.iter_unpack("<QQ", body))
            manager = sites[GLOBALS[0]]
        changes.append(reads)
        if sites and any(address <= manager < address + len(data) for address, data in reads):
            last = len(changes)
        if len(changes) > 50_000:
            break
    if not last:
        sys.exit("the trace has no read of the list of DLC and mods")
    for reads in changes[:last]:
        for address, data in reads:
            for i, byte in enumerate(data, address):
                known, there = pages.setdefault(i // PAGE, (bytearray(PAGE), bytearray(PAGE)))
                known[i % PAGE] ^= byte
                there[i % PAGE] = 1
    pieces = []
    for page in sorted(pages):
        known, there = pages[page]
        i = 0
        while (start := there.find(1, i)) >= 0:
            i = there.find(0, start)
            i = PAGE if i < 0 else i
            address = page * PAGE + start
            if pieces and pieces[-1][0] + len(pieces[-1][1]) == address:
                pieces[-1][1].extend(known[start:i])
            else:
                pieces.append((address, bytearray(known[start:i])))
    for key in GLOBALS:
        known, there = pages.get(sites[key] // PAGE, (b"", b""))
        at = sites[key] % PAGE
        if not all(there[at:at + 8]) or not there:
            sys.exit(f"the trace does not have the global {key:#x}")
        pieces.append((key, known[at:at + 8]))
    with open(sys.argv[2], "wb") as out:
        for address, data in sorted(pieces):
            out.write(struct.pack("<QQ", address, len(data)) + data)
    print(f"traced: {sum(len(data) for _, data in pieces)} bytes in {len(pieces)} pieces, from {last} places")


main()
