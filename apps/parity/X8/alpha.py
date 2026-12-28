"""Reads the chunk of an alpha plane (ALPH) and tells everything that is in it, one line for each thing, in the order of the file.

usage: python alpha.py CHUNK WIDTH HEIGHT
compare.py lays two such lists side by side: the first line that differs names the step of the packer that went wrong.
"""
import sys
from pathlib import Path

ORDER = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
ALPHABETS = ["green", "red", "blue", "alpha", "distance"]


class Bits:
    def __init__(self, data): self.value, self.at, self.size, self.block = int.from_bytes(data, "little"), 0, len(data) * 8, -1

    def take(self, count):
        """The next bits, out of a window of the data: shifting all of it each time would take too long."""
        if self.at + count > self.size: raise EOFError
        if self.block != self.at >> 12: self.block = self.at >> 12; self.window = self.value >> (self.block << 12) & (1 << 8192) - 1
        out = self.window >> (self.at & 4095) & (1 << count) - 1
        self.at += count
        return out


class Code:
    """A prefix code from its lengths."""
    def __init__(self, lengths):
        used = [(n, symbol) for symbol, n in enumerate(lengths) if n]
        self.only = used[0][1] if len(used) == 1 else None
        self.symbols, code, before = {}, 0, 0
        for n, symbol in sorted(used):
            code <<= n - before
            self.symbols[n, code] = symbol
            code, before = code + 1, n

    def read(self, bits):
        if self.only is not None: return self.only
        code = 0
        for n in range(1, 16):
            code = code << 1 | bits.take(1)
            if (n, code) in self.symbols: return self.symbols[n, code]
        raise ValueError("no such code")


def lengths_of(bits, size):
    """The code lengths of one alphabet, and how they are written."""
    out = [0] * size
    if bits.take(1):
        many, wide = bits.take(1) + 1, bits.take(1)
        some = [bits.take(8 if wide else 1)] + ([bits.take(8)] if many == 2 else [])
        for symbol in some: out[symbol] = 1
        return out, f"simple {some}"
    first = [0] * 19
    many = bits.take(4) + 4
    for i in range(many): first[ORDER[i]] = bits.take(3)
    code, left, short = Code(first), size, ""
    if bits.take(1):
        wide = 2 + 2 * bits.take(3)
        left = 2 + bits.take(wide)
        short = f", ends after {left}"
    at, before, written = 0, 8, []
    while at < size and left:
        left -= 1
        symbol = code.read(bits)
        written.append(symbol)
        if symbol < 16:
            out[at] = symbol; at += 1
            if symbol: before = symbol
        else:
            times, extra = {16: (3, 2), 17: (3, 3), 18: (11, 7)}[symbol]
            times += bits.take(extra)
            written[-1] = f"{symbol}x{times}"
            for _ in range(times): out[at] = before if symbol == 16 else 0; at += 1
    return out, f"{many} lengths of lengths {first}{short}: {' '.join(map(str, written))}"


def amount(bits, symbol):
    if symbol < 4: return symbol + 1
    extra = (symbol - 2) >> 1
    return ((2 + (symbol & 1)) << extra) + bits.take(extra) + 1


def image(bits, width, height, name, tell, outer=False):
    """One picture of the lossless form: its pixels as 32 bits, while it tells what it reads."""
    cache = bits.take(4) if bits.take(1) else 0
    tell(f"{name}: {width}x{height}, cache of colours {cache} bits")
    groups, tile, which = 1, 0, None
    if outer and bits.take(1):
        tile = bits.take(3) + 2
        across = (width + (1 << tile) - 1) >> tile
        which = [p >> 8 & 0xffff for p in image(bits, across, (height + (1 << tile) - 1) >> tile, f"{name}, which codes a tile of {1 << tile} takes", tell)]
        groups = max(which) + 1
    codes = []
    for group in range(groups):
        some = []
        for alphabet, size in zip(ALPHABETS, [256 + 24 + (1 << cache if cache else 0), 256, 256, 256, 40]):
            lengths, how = lengths_of(bits, size)
            tell(f"{name}, codes {group}, {alphabet}: {how}")
            some.append(Code(lengths))
        codes.append(some)
    out, colours, kept = [], [0] * (1 << cache), 0
    while len(out) < width * height:
        at = len(out)
        code = codes[which[(at // width >> tile) * across + (at % width >> tile)] if which else 0]
        symbol = code[0].read(bits)
        if symbol < 256:
            red, blue, alpha = (code[n].read(bits) for n in (1, 2, 3))
            out.append(alpha << 24 | red << 16 | symbol << 8 | blue)
            tell(f"{name}, pixel {at % width} {at // width}: {out[-1]:08x}")
        elif symbol < 280:
            long = amount(bits, symbol - 256)
            far = amount(bits, code[4].read(bits))
            real = max(1, (NEAR_PLACES[far - 1][1] * width + NEAR_PLACES[far - 1][0]) if far <= 120 else far - 120)
            tell(f"{name}, pixel {at % width} {at // width}: {long} pixels from distance code {far}")
            for _ in range(long): out.append(out[-real])
        else:
            while kept < at: colours[(out[kept] * 0x1e35a7bd & 0xffffffff) >> (32 - cache)] = out[kept]; kept += 1
            out.append(colours[symbol - 280])
            tell(f"{name}, pixel {at % width} {at // width}: from the cache, place {symbol - 280}")
    return out


def near_places():
    """The 120 places of the format by their distance, as (columns to the left, rows up)."""
    table = ("18 07 17 19 28 06 27 29 16 1a 26 2a 38 05 37 39 15 1b 36 3a 25 2b 48 04 47 49 14 1c 35 3b 46 4a 24 2c 58 45 4b 34 3c 03 57 59 13 1d 56 5a 23 2d 44 4c 55 5b 33 3d 68 02 67 69 "
             "12 1e 66 6a 22 2e 54 5c 43 4d 65 6b 32 3e 78 01 77 79 53 5d 11 1f 64 6c 42 4e 76 7a 21 2f 75 7b 31 3f 63 6d 52 5e 00 74 7c 41 4f 10 20 62 6e 30 73 7d 51 5f 40 72 7e 61 6f 50 "
             "71 7f 60 70")
    return [(8 - (int(b, 16) & 15), int(b, 16) >> 4) for b in table.split()]


NEAR_PLACES = near_places()


def told(chunk, width, height):
    lines = []
    head = chunk[0]
    lines.append(f"header: {'packed' if head & 3 else 'raw'}, filter {['none', 'horizontal', 'vertical', 'gradient'][head >> 2 & 3]}, levels reduced {head >> 4 & 3}, rest {head >> 6}")
    if not head & 3: return lines + [f"raw pixel {i % width} {i // width}: {v}" for i, v in enumerate(chunk[1:])]
    bits = Bits(chunk[1:])
    try:
        now = width
        while bits.take(1):
            sort = bits.take(2)
            if sort < 2:
                tile = bits.take(3) + 2
                image(bits, (now + (1 << tile) - 1) >> tile, (height + (1 << tile) - 1) >> tile, f"{['predictors', 'colour changes'][sort]} for tiles of {1 << tile}", lines.append)
            elif sort == 2: lines.append("green is taken off red and blue")
            else:
                many = bits.take(8) + 1
                image(bits, many, 1, f"table of {many} colours", lines.append)
                packed = 3 if many <= 2 else 2 if many <= 4 else 1 if many <= 16 else 0
                now = (now + (1 << packed) - 1) >> packed
        image(bits, now, height, "plane", lines.append, True)
        lines.append(f"ends after {bits.at} of {bits.size} bits")
    except (EOFError, ValueError, IndexError) as why: lines.append(f"unreadable after {bits.at} of {bits.size} bits: {why!r}")
    return lines


if __name__ == "__main__": print("\n".join(told(Path(sys.argv[1]).read_bytes(), int(sys.argv[2]), int(sys.argv[3]))))
