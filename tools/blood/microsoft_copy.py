"""Recognize the complete CPU-dispatched memcpy from the x64 Microsoft runtime."""

import hashlib
import struct


COPY = "dad9b698ebd975340d1d907aa37533264fd2e842f98063fe1235fdc3e9877df0"
AVX_COPY = "787310dd56734a7b6f1453e765bd97864b1c44a8c3f84d34032cc98cd03af8f1"
COPY_DOWN = "c505f53d99247f6dd2a644cd452323eb1776591f5772dae73af917a27aac89ef"
REP_MOVS = "25b23c83d168ccbe2481d06e4096e25d14b8d1745a23fa1a009f3c023f2d533f"
COPY_TABLES = "76faabf5719d4e94bf94076324feb5f8f3be3e5d8f4433d40f0e262414b2d0f0"
AVX_TABLES = "64c4295ae848ec1a5fa697752295187dd329c1c8710f84baeb79b8c983b986dc"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def matches(begin, body, sections, functions):
    """Compare the entire unwind range against libvcruntime.lib, including the CPU branch and all operands.

    The four-byte COFF relocations below are the only fields the linker writes. Restore their original zero
    addends and check their destinations separately. Table digests cover the entries as offsets from this function.
    """
    def contents(address, size, names):
        for name in names:
            if name in sections:
                base, _, data = sections[name]
                at = address - base
                if 0 <= at and at + size <= len(data):
                    return data[at:at + size]
        return b""

    if len(body) not in (0x411, 0x66d):
        return False
    original = bytearray(body)

    def relocation(offset, kind):
        value = struct.unpack_from("<I" if kind == "ADDR32NB" else "<i", body, offset)[0]
        original[offset:offset + 4] = bytes(4)
        if kind == "ADDR32NB":
            return value
        return begin + offset + 4 + (kind == "REL32_1") + value

    if relocation(6, "REL32") != 0:
        return False
    if len(body) == 0x66d:
        isa = relocation(0x153, "REL32_1")
        if contents(isa, 4, [b".data"]) != struct.pack("<I", 1):
            return False
        favor = relocation(0x172, "REL32_1")
        base, size, _ = sections[b".data"]
        if not base <= favor < base + size or favor == isa or favor != relocation(0x44b, "REL32_1"):
            return False
        rep = relocation(0x179, "REL32")
        if rep != relocation(0x452, "REL32"):
            return False
        tables = (0x24, 0x26b, 0x39b, 0x50f)
        expected, offsets = COPY, COPY_TABLES
    else:
        down = relocation(0x14d, "REL32")
        if digest(functions.get(down, b"")) != COPY_DOWN:
            return False
        rep = relocation(0x163, "REL32")
        tables = (0x24, 0x24b, 0x37b)
        expected, offsets = AVX_COPY, AVX_TABLES
    if digest(functions.get(rep, b"")) != REP_MOVS:
        return False
    relative = bytearray()
    for offset in tables:
        count = 16 if offset == 0x24 else 9
        raw = contents(relocation(offset, "ADDR32NB"), 4 * count, [b".rdata", b"_RDATA"])
        if not raw:
            return False
        for target, in struct.iter_unpack("<I", raw):
            if not begin <= target < begin + len(body):
                return False
            relative.extend(struct.pack("<I", target - begin))
    return digest(original) == expected and digest(relative) == offsets


def runtime_copies(image, sections, frames):
    """Require the default CPU selection and both full AVX variants, once each, in the same PE image."""
    if b".text" not in sections:
        return set()
    text, _, body = sections[b".text"]
    functions = {start - image: body[start - image - text:end - image - text]
                 for start, end in frames if end - start in (16, 221, 0x411, 0x66d)
                 and text <= start - image and end - image <= text + len(body)}
    verified = {(image + start, image + start + len(code)) for start, code in functions.items()
                if len(code) in (0x411, 0x66d) and matches(start, code, sections, functions)}
    if sorted(end - start for start, end in verified) != [0x411, 0x411, 0x66d]:
        return set()
    return verified
