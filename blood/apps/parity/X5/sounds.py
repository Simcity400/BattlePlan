"""Makes WAVE and Ogg Vorbis files for cases.py. A made Vorbis stream has a valid setup of random shape and random bits as
packets: its codes are complete, so whatever the bits are, they mean something. Faults are put in on purpose, one at a time,
with the checksums right, so that they reach the code behind the page reader."""
import struct, zlib

TURNED = bytes(int(f"{i:08b}"[::-1], 2) for i in range(256))


def ogg_sum(data):
    """Ogg's checksum is zlib's with the bits of every byte, and of the sum, the other way round."""
    s = zlib.crc32(bytes(data).translate(TURNED), 0xFFFFFFFF) ^ 0xFFFFFFFF
    return int(f"{s:032b}"[::-1], 2)


class Bits:
    """Writes the lowest bit first."""
    def __init__(self): self.bytes, self.value, self.count = bytearray(), 0, 0
    def put(self, value, width):
        assert 0 <= value < 1 << width or width == 0
        self.value |= value << self.count
        self.count += width
        if self.count >= 512:
            self.bytes += (self.value & (1 << 512) - 1).to_bytes(64, "little")
            self.value >>= 512
            self.count -= 512
    def done(self, noise=b""):
        """The bytes, with `noise` right behind the last bit."""
        return bytes(self.bytes) + (self.value | int.from_bytes(noise, "little") << self.count).to_bytes((self.count + 7) // 8 + len(noise), "little")


def number(rng, wild):
    """A Vorbis float: usually small, at times far beyond what an f32 holds."""
    exponent = rng.choice([rng.randrange(0, 1024), rng.randrange(630, 670), rng.randrange(900, 1000)]) if wild else rng.randrange(768, 780)
    return rng.randrange(1 << 21) >> (0 if wild else 9) | exponent << 21 | rng.randrange(2) << 31


def lengths(rng, count, most):
    """The lengths of a complete code of `count` words."""
    if count == 1: return [1]
    free = [0]
    while len(free) < count:
        at = max(range(len(free)), key=lambda i: free[i] + rng.random() * 3) if len(free) < 300 and rng.random() < 0.2 else rng.randrange(len(free))
        if free[at] >= most: at = min(range(len(free)), key=lambda i: free[i])
        free[at] += 1
        free.append(free[at])
    rng.shuffle(free)
    return free


def root(entries, dimensions):
    value = 0
    while (value + 1) ** dimensions <= entries: value += 1
    return value


def book(bits, rng, entries, dimensions, lookup, wild, odd):
    bits.put(0x564342 if odd != "sync" else 0x564343, 24)
    bits.put(dimensions if odd != "dimensions" else rng.choice([0, 33, 40, 65535]), 16)
    bits.put(entries if odd != "entries" else rng.choice([0, 131073, 200000]), 24)
    sizes = lengths(rng, entries, rng.choice([8, 16, 32]))
    if odd == "lengths": sizes[rng.randrange(entries)] = rng.randrange(1, 33)
    if rng.random() < 0.3:
        sizes.sort()
        bits.put(1, 1)
        bits.put(sizes[0] - 1, 5)
        at, size = 0, sizes[0]
        while at < entries:
            here = sizes.count(size)
            bits.put(here, (entries - at).bit_length())
            at, size = at + here, size + 1
    else:
        bits.put(0, 1)
        sparse = rng.random() < 0.4
        bits.put(sparse, 1)
        if sparse and odd == "empty":
            for _ in range(entries): bits.put(0, 1)
        else:
            for size in sizes:
                if sparse: bits.put(1, 1)
                bits.put(size - 1, 5)
    bits.put(lookup if odd != "lookup" else rng.randrange(3, 16), 4)
    if lookup:
        bits.put(number(rng, wild), 32)
        bits.put(number(rng, wild), 32)
        width = rng.randrange(1, 9)
        bits.put(width - 1, 4)
        bits.put(rng.random() < 0.3, 1)
        for _ in range(root(entries, dimensions) if lookup == 1 else entries * dimensions): bits.put(rng.randrange(1 << width), width)


FAULTS = ["sync", "dimensions", "entries", "lengths", "empty", "lookup", "time", "floor kind", "floor book", "x", "residue kind", "residue book", "residue end",
          "mapping kind", "couple", "reserved", "group", "way", "window", "mode mapping", "frame", "signature", "short", "flip", "type"]


def setup(rng, channels, short_exp, long_exp, odd=None, wild=False):
    """The setup packet, and how many modes it has with the ones that are long."""
    bits = Bits()
    for byte in b"\x05vorbis" if odd not in ("signature", "type") else (b"\x05vorbiz" if odd == "signature" else b"\x07vorbis"): bits.put(byte, 8)
    plan = [(rng.choice([1, 2, 5, 16, 40, 200]), rng.choice([1, 1, 2, 3, 4]), 0) for _ in range(rng.randrange(2, 5))]
    plan += [(rng.choice([2, 9, 16, 81, 128, 300]), rng.choice([1, 2, 2, 3, 4, 4, 5, 8]), rng.choice([1, 1, 2])) for _ in range(rng.randrange(1, 5))]
    if rng.random() < 0.1: plan.append((rng.choice([3000, 6561]), 8, 1))
    broken = rng.randrange(len(plan))
    bits.put(len(plan) - 1, 8)
    for i, (entries, dimensions, lookup) in enumerate(plan): book(bits, rng, entries, dimensions, lookup, wild, odd if i == broken else None)
    scalar = [i for i, p in enumerate(plan) if p[2] == 0]
    rows = [i for i, p in enumerate(plan) if p[2] != 0 and i > 0] or [1]
    if odd == "lookup": rows = [i for i in range(1, len(plan))]
    bits.put(0, 6)
    bits.put(1 if odd == "time" else 0, 16)
    floors = rng.randrange(1, 4)
    bits.put(floors - 1, 6)
    for i in range(floors):
        first = rng.random() < 0.25
        bits.put(rng.randrange(2, 9) if odd == "floor kind" and i == 0 else 0 if first else 1, 16)
        if first:
            bits.put(rng.choice([0, 1, 2, 7, 10, 16, 31, 255]), 8)
            bits.put(rng.choice([44100, 8000, 0, 48000, 65535]), 16)
            bits.put(rng.choice([256, 64, 1, 0, 1000]), 16)
            bits.put(rng.choice([6, 8, 1, 12, 0, 40, 63]), 6)
            bits.put(rng.choice([100, 140, 1, 255, 0]), 8)
            books = rng.choice([1, 1, 2, 3, 16])
            bits.put(books - 1, 4)
            for _ in range(books): bits.put(rng.choice(rows) if odd != "floor book" else rng.choice([len(plan), 255, scalar[0]]), 8)
        else:
            stretches = [rng.randrange(rng.choice([1, 3, 16])) for _ in range(rng.choice([0, 1, 2, 4, 7]))]
            bits.put(len(stretches), 5)
            for part in stretches: bits.put(part, 4)
            sizes = []
            for _ in range(max(stretches, default=-1) + 1):
                sizes.append(rng.randrange(1, 9) if rng.random() < 0.4 else rng.randrange(1, 4))
                bits.put(sizes[-1] - 1, 3)
                sub = rng.randrange(4)
                bits.put(sub, 2)
                if sub: bits.put(rng.choice(scalar) if odd != "floor book" else rng.choice([len(plan), 200]), 8)
                for _ in range(1 << sub): bits.put(rng.choice([0, 1 + rng.choice(scalar), 1 + rng.randrange(len(plan))]) if odd != "floor book" else rng.randrange(len(plan) + 3), 8)
            bits.put(rng.randrange(4), 2)
            points = sum(sizes[s] for s in stretches)
            low = 0 if odd == "x" or rng.random() < 0.03 else 1
            width = max((points + 2).bit_length(), rng.choice([long_exp - 1, long_exp - 1, short_exp - 1, 15, 1]))
            bits.put(width, 4)
            places = rng.sample(range(low, 1 << width), points)
            if odd == "x" and points: places[rng.randrange(points)] = rng.choice(places + [0])
            for place in places: bits.put(place, width)
    residues = rng.randrange(1, 4)
    bits.put(residues - 1, 6)
    for i in range(residues):
        bits.put(rng.randrange(3, 9) if odd == "residue kind" and i == 0 else rng.randrange(3), 16)
        end = rng.choice([1 << long_exp, 1 << short_exp, 100, (1 << long_exp) * channels, 1 << 23])
        begin = rng.choice([0, 0, 0, 8, 33])
        if odd == "residue end": begin, end = 50, 20
        bits.put(begin, 24)
        bits.put(end, 24)
        bits.put(rng.choice([8, 16, 32, 32, 24, 7, 1000, 100000]) - 1, 24)
        classes = rng.choice([1, 2, 5, 10, 64])
        bits.put(classes - 1, 6)
        bits.put(rng.choice(scalar) if odd != "residue book" or i else rng.choice([len(plan), 99]), 8)
        used = [rng.choice([0, 1, 2, 3, 5, rng.randrange(256)]) for _ in range(classes)]
        for passes in used:
            bits.put(passes & 7, 3)
            bits.put(passes > 7, 1)
            if passes > 7: bits.put(passes >> 3, 5)
        for passes in used:
            for _ in range(bin(passes).count("1")): bits.put(rng.choice(rows) if rng.random() > 0.01 else rng.randrange(1, len(plan)), 8)
    mappings = rng.randrange(1, 4)
    bits.put(mappings - 1, 6)
    for i in range(mappings):
        bits.put(1 if odd == "mapping kind" else 0, 16)
        groups = rng.choice([1, 1, 2, 3, 16])
        bits.put(groups > 1, 1)
        if groups > 1: bits.put(groups - 1, 4)
        couples = [rng.sample(range(channels), 2) for _ in range(rng.choice([0, 1, 1, 2]))] if channels > 1 else []
        if odd == "couple": couples = [(0, 0)]
        bits.put(bool(couples), 1)
        if couples:
            bits.put(len(couples) - 1, 8)
            width = (channels - 1).bit_length()
            for size, angle in couples: bits.put(size, width); bits.put(angle, width)
        bits.put(2 if odd == "reserved" else 0, 2)
        if groups > 1:
            for _ in range(channels): bits.put(rng.randrange(groups) if odd != "group" else 15, 4)
        for _ in range(groups):
            bits.put(rng.randrange(256), 8)
            bits.put(rng.randrange(floors) if odd != "way" else floors, 8)
            bits.put(rng.randrange(residues), 8)
    modes = rng.choice([1, 2, 2, 3, 5])
    bits.put(modes - 1, 6)
    long = [rng.random() < 0.5 for _ in range(modes)]
    for flag in long:
        bits.put(flag, 1)
        bits.put(rng.randrange(1, 9) if odd == "window" else 0, 16)
        bits.put(0, 16)
        bits.put(rng.randrange(mappings) if odd != "mode mapping" else mappings, 8)
    bits.put(odd != "frame", 1)
    data = bytearray(bits.done())
    if odd == "short": del data[rng.randrange(len(data)):]
    if odd == "flip":
        for _ in range(rng.randrange(1, 3)): data[rng.randrange(7, len(data))] ^= 1 << rng.randrange(8)
    return bytes(data), modes, long


def ident(rng, channels, short_exp, long_exp, rate=None):
    return b"\x01vorbis" + struct.pack("<IBIiiiBB", 0, channels, rate if rate is not None else rng.choice([44100, 48000, 22050, 8000, 1]), 0, 128000, 0, long_exp << 4 | short_exp, 1)


def comments(rng):
    words = [b"TITLE=made", b"ARTIST=nobody", b"x", b"", b"CHAPTER001=00:00:01.000", b"CHAPTER001NAME=one"]
    picked = rng.sample(words, rng.randrange(4))
    return b"\x03vorbis" + struct.pack("<I", 4) + b"made" + struct.pack("<I", len(picked)) + b"".join(struct.pack("<I", len(w)) + w for w in picked) + b"\x01"


def page(position, serial, sequence, flags, segments, body, version=0, bad=False):
    head = b"OggS" + struct.pack("<BBqIII", version, flags, position, serial, sequence, 0) + bytes([len(segments)]) + bytes(segments)
    s = ogg_sum(head + body) ^ (1 if bad else 0)
    return head[:22] + struct.pack("<I", s) + head[26:] + body


def paged(rng, serial, packets, most, last=True):
    """Pages of a stream. `packets` are (bytes, samples up to its end, whether the page must end behind it). A page has at
    most `most` segments."""
    pages, segments, body, position, sequence, continued, first = [], [], b"", -1, 0, False, True
    def flush(end, open_packet):
        nonlocal segments, body, position, sequence, continued, first
        pages.append((serial, page(position, serial, sequence, continued | first << 1 | end << 2, segments, body)))
        segments, body, position, sequence, continued, first = [], b"", -1, sequence + 1, open_packet, False
    for i, (data, samples, ends) in enumerate(packets):
        laces = [255] * (len(data) // 255) + [len(data) % 255]
        at = 0
        for j, lace in enumerate(laces):
            if len(segments) >= most: flush(False, j > 0)
            segments.append(lace)
            body += data[at:at + lace]
            at += lace
        position = samples
        final = i == len(packets) - 1
        if ends or final: flush(last and final, False)
    return pages


def vorbis_packets(rng, odd=None, wild=False, count=None, channels=None):
    """The packets of a made stream with their positions."""
    channels = channels or rng.choice([1, 1, 2, 2, 2, 2, 2, 3, 6, 8])
    if odd == "channels": channels = rng.choice([9, 33, 0, 255])
    short_exp = rng.choice([6, 7, 8, 8, 8])
    long_exp = rng.choice([short_exp, 9, 10, 11, 11]) if rng.random() < 0.95 else 13
    long_exp = max(long_exp, short_exp)
    head, modes, long = setup(rng, max(channels, 1), short_exp, long_exp, odd, wild)
    first = ident(rng, channels, *((short_exp, long_exp) if odd != "sizes" else rng.choice([(5, 8), (8, 14), (11, 8), (8, 5), (14, 14)])), rate=0 if odd == "rate" else None)
    packets = [(first, 0, True)]
    order = [(comments(rng), 0, False), (head, 0, True)]
    if odd == "no setup": order.pop()
    if odd == "two setups": order.append((setup(rng, channels, short_exp, long_exp)[0], 0, True))
    if odd == "order": order.reverse(); order[-1] = (*order[-1][:2], True)
    packets += order
    position, before = 0, None
    for i in range(count if count is not None else rng.choice([1, 2, 3, 8, 20, 40])):
        mode = rng.randrange(modes)
        bits = Bits()
        bits.put(1 if rng.random() < 0.01 else 0, 1)
        bits.put(mode if rng.random() > 0.01 else rng.randrange(1 << (modes - 1).bit_length()), (modes - 1).bit_length())
        if long[mode]: bits.put(rng.randrange(4), 2)
        bits.put(rng.random() < 0.8, 1)
        noise = rng.randbytes(rng.choice([0, 1, 5, 40, 200, 700, 3000]))
        if rng.random() < 0.3: noise = bytes(b & rng.randrange(256) for b in noise)
        data = bits.done(noise)
        size = 1 << (long_exp if long[mode] else short_exp)
        if before is not None: position += before // 4 + size // 4
        before = size
        packets.append((data if rng.random() > 0.005 else b"", position, rng.random() < 0.1))
    return packets


def flac_header(rng, good=True):
    least, most = (4096, 4096) if good else rng.choice([(4, 4096), (4096, 512), (0, 0)])
    info = struct.pack(">HH", least, most) + bytes(6) + struct.pack(">Q", 44100 << 44 | 1 << 41 | 15 << 36 | 1000) + bytes(16)
    return b"\x7fFLAC\x01\x00\x00\x01fLaC" + b"\x00\x00\x00\x22" + info


def opus_header(channels=2): return b"OpusHead" + struct.pack("<BBHIhB", 1, channels, 312, 48000, 0, 0)


def other_packets(rng):
    kind = rng.randrange(5)
    if kind == 0: return [(flac_header(rng, rng.random() < 0.7), 0, True)] + [(bytes([rng.choice([0xff, 0x84, 0])]) + rng.randbytes(50), 100 * i, True) for i in range(4)]
    if kind == 1:
        tags = b"OpusTags" + struct.pack("<I", 2) + b"me" + struct.pack("<I", rng.choice([0, 1])) + struct.pack("<I", rng.choice([3, 900])) + b"a=b"
        return [(opus_header(rng.choice([1, 2, 2, 0, 3])), 0, True), (tags, 0, True)] + [(rng.randbytes(60), 960 * i, True) for i in range(4)]
    if kind == 2: return [(rng.randbytes(rng.choice([1, 30, 51])), 0, True)] + [(rng.randbytes(60), i, True) for i in range(3)]
    if kind == 3: return [(b"", 0, True), (rng.randbytes(5), 0, True)]
    return vorbis_packets(rng, count=3)


def ogg(rng):
    """A whole made file."""
    odd = rng.choice(FAULTS + ["channels", "sizes", "rate", "no setup", "two setups", "order"] * 2) if rng.random() < 0.35 else None
    packets = vorbis_packets(rng, odd, wild=rng.random() < 0.15)
    serial = rng.choice([0, 1, 77, 0xFFFFFFFF, rng.randrange(1 << 32)])
    if rng.random() < 0.3:
        shift = rng.choice([-1000, -64, 64, 500, 100000, -(1 << 62), (1 << 63) - 1, -(1 << 63)])
        packets = [(d, max(-(1 << 63), min((1 << 63) - 1, p + shift)) if i > 2 else p, e) for i, (d, p, e) in enumerate(packets)]
    if rng.random() < 0.4:
        d, p, e = packets[-1]
        packets[-1] = (d, max(-(1 << 63), p - rng.choice([1, 63, 200, 5000])), e)
    streams = [paged(rng, serial, packets, rng.choice([255, 255, 20, 3, 1]), last=rng.random() < 0.9)]
    for _ in range(rng.choice([0, 0, 0, 0, 1, 2])):
        streams.append(paged(rng, rng.choice([serial, 5, rng.randrange(1 << 32)]), other_packets(rng), 255))
    order = [s.pop(0) for s in streams if s]
    while any(streams): order.append(rng.choice([s for s in streams if s]).pop(0))
    pages = [data for _, data in order]
    fault = rng.randrange(14)
    at = rng.randrange(len(pages))
    if fault == 0: del pages[at]
    elif fault == 1: pages.insert(at, pages[at])
    elif fault == 2: pages[at] = pages[at][:rng.randrange(len(pages[at]))]
    elif fault == 3: broken = bytearray(pages[at]); broken[rng.randrange(len(broken))] ^= 1 << rng.randrange(8); pages[at] = bytes(broken)
    elif fault == 4: pages.insert(at, rng.choice([b"OggS", b"Og", rng.randbytes(300), b"OggSOggS" * 9, bytes(70000)]))
    elif fault == 5 and at + 1 < len(pages): pages[at], pages[at + 1] = pages[at + 1], pages[at]
    elif fault == 6:
        broken = bytearray(pages[at]); broken[rng.choice([4, 5])] ^= 1 << rng.randrange(8); broken[22:26] = bytes(4)
        broken[22:26] = struct.pack("<I", ogg_sum(broken)); pages[at] = bytes(broken)
    data = b"".join(pages)
    if rng.random() < 0.12:
        again = vorbis_packets(rng, count=rng.choice([2, 60]))
        data += b"".join(d for _, d in paged(rng, rng.choice([serial, 9]), again, 255))
    return data


def endless(rng, over):
    """A stream with a packet that goes on over 258 pages: just above the most that is kept, or just below it."""
    packets = vorbis_packets(rng, count=2, channels=2)
    size = 255 * 255
    pages = [data for _, data in paged(rng, 7, packets, 255, last=False)]
    for i in range(258): pages.append(page(-1, 7, len(pages), 1 if i else 0, [255] * 255, bytes([4]) + bytes(size - 1) if i == 0 else bytes(size)))
    rest = 16 * 1024 * 1024 - 258 * size + over
    pages.append(page(5000, 7, len(pages), 1, [255] * (rest // 255) + ([rest % 255] if over <= 0 else []), bytes(rest if over <= 0 else rest // 255 * 255)))
    pages.append(page(6000, 7, len(pages), 4, [3], b"\0\1\2"))
    return b"".join(pages)


def lowest(rng):
    """Two mixed streams. The one that is played begins with a page whose only packet has lost its front, at about the lowest
    position there is: only that packet's length decides whether the page counts as the start. Its second page has the same
    number, is the last one and says that nearly all of its sound is padding, which holds for a stream of a single page."""
    channels, short_exp, long_exp = rng.choice([1, 2]), rng.choice([7, 8]), rng.choice([9, 11])
    while True:
        head, modes, long = setup(rng, channels, short_exp, long_exp)
        if len(set(long)) == 2: break
    def packet(mode):
        bits = Bits()
        bits.put(0, 1)
        bits.put(mode, (modes - 1).bit_length())
        if long[mode]: bits.put(3, 2)
        bits.put(1, 1)
        return bits.done(rng.randbytes(rng.choice([20, 100, 200])))
    first = ident(rng, channels, short_exp, long_exp, rate=44100)
    begin = [(first, 0, True), (comments(rng), 0, False), (head, 0, True)]
    played = [data for _, data in paged(rng, 1, begin, 255, last=False)]
    other = [data for _, data in paged(rng, 2, [*begin, (packet(0), 64, True), (packet(0), 128, True)], 255)]
    cut, mode = packet(rng.randrange(modes)), 0
    mode = cut[0] >> 1 & (1 << (modes - 1).bit_length()) - 1
    half = 1 << (long_exp if long[mode] else short_exp) - 1
    low = page(-(1 << 63) + half + rng.choice([-1, 0, 0, 0, 1, 40]), 1, len(played), 1, [len(cut)], cut)
    rest = [packet(rng.randrange(modes)) for _ in range(rng.randrange(2, 9))]
    end = page(rng.choice([1, 10, 100, 300]), 1, len(played), 4, [len(one) for one in rest], b"".join(rest))
    return b"".join([played[0], other[0], *played[1:], *other[1:], low, end])


def pages_of(data):
    """The pages of a good file as (start, end)."""
    at, found = 0, []
    while at + 27 <= len(data) and data[at:at + 4] == b"OggS":
        count = data[at + 26]
        end = at + 27 + count + sum(data[at + 27:at + 27 + count])
        if end > len(data): break
        found.append((at, end)); at = end
    return found


def twisted_ogg(rng, data):
    """A real file with a few of its bits changed and the checksums put right."""
    data = bytearray(data)
    found = pages_of(data)
    data = data[:found[-1][1]]
    for _ in range(rng.randrange(1, 5)):
        start, end = found[rng.choice([0, 1, 1, 1, 2, 2, rng.randrange(len(found))]) % len(found)]
        places = [rng.randrange(start + 28, end)] * 5 + [rng.choice([5, 6, 7, 13, 14, 18, 19])  + start]
        data[rng.choice(places)] ^= 1 << rng.randrange(8)
    for start, end in found:
        data[start + 22:start + 26] = bytes(4)
        data[start + 22:start + 26] = struct.pack("<I", ogg_sum(data[start:end]))
    return bytes(data)


TAIL = bytes([0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71])


def riff(name, data, size=None): return name + struct.pack("<I", len(data) if size is None else size) + data + bytes(len(data) & 1)


def wave(rng):
    """A WAVE file of any kind that a reader may meet."""
    tag, width = rng.choice([(1, 8), (1, 16), (1, 24), (1, 32), (3, 32), (6, 8), (7, 8), (2, 4), (2, 4), (2, 4), (0x11, 4), (0x11, 4), (0x11, 4), (0x11, 4), (1, 12), (3, 64), (0x55, 0)])
    channels = rng.choice([1, 1, 1, 2, 2, 2, 2, 3, 0])
    rate = rng.choice([44100, 22050, 48000, 8000, 0]) if rng.random() < 0.2 else 44100
    block = width // 8 * channels
    extra = b""
    if tag == 2:
        block = rng.choice([7 * channels, 32 * max(channels, 1), 256, 512 * max(channels, 1), 1024, 70, 5])
        extra = struct.pack("<H", 32) + struct.pack("<HH", 500, 7) + struct.pack("<14h", 256, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232)
        if rng.random() < 0.05: extra = extra[:-2]
        if rng.random() < 0.05: extra = struct.pack("<H", rng.choice([0, 30, 34, 200])) + extra[2:]
    if tag == 0x11:
        block = rng.choice([4 * channels, 36 * max(channels, 1), 256, 512 * max(channels, 1), 1024, 100, 3])
        extra = struct.pack("<HH", 2 if rng.random() > 0.05 else rng.choice([0, 1, 4]), 505)
    if rng.random() < 0.05: width = rng.choice([4, 8, 16, 0])
    if rng.random() < 0.05: block = rng.randrange(20)
    fmt = struct.pack("<HHIIHH", tag, channels, rate, rate * block & 0xFFFFFFFF, block, width) + extra
    if rng.random() < 0.15:
        guid = struct.pack("<H", tag) + (TAIL if rng.random() < 0.8 else rng.randbytes(14))
        fmt = struct.pack("<HHIIHHHHI", 0xFFFE, channels, rate, 0, block, width if rng.random() < 0.5 else width * 2 & 0xFFFF, rng.choice([22, 22, 22, 24, 10]), width, 3) + guid
    if rng.random() < 0.05: fmt = fmt[:rng.randrange(len(fmt))]
    if rng.random() < 0.05: fmt += bytes(rng.randrange(1, 9))
    blocks = rng.choice([0, 1, 3, 10, 40])
    if tag in (2, 0x11) and block:
        data = b""
        for _ in range(blocks):
            one = bytearray(rng.randbytes(block))
            if rng.random() < 0.97:
                for c in range(channels):
                    at = c if tag == 2 else c * 4 + 2
                    if at < block: one[at] = rng.randrange(7) if tag == 2 else rng.randrange(89)
            data += one
        data += rng.randbytes(rng.choice([0, 0, 1, block // 2]))
    else: data = rng.randbytes(rng.choice([0, 1, 7, 1000, 5001]))
    parts = [riff(b"fmt ", fmt)]
    if rng.random() < 0.2: parts.append(riff(b"fact", struct.pack("<I", 1234)[:rng.choice([4, 4, 4, 2])]))
    if rng.random() < 0.25:
        info = b"INFO" + riff(b"ISFT", rng.randbytes(rng.randrange(1, 9))) + riff(b"INAM", b"made")
        if rng.random() < 0.3: info = info[:-rng.randrange(1, 4)]
        parts.append(riff(b"LIST", rng.choice([info, info, b"adtl" + rng.randbytes(rng.randrange(1, 12)), b"INF"])))
    if rng.random() < 0.15: parts.append(riff(b"fmt ", rng.choice([fmt, struct.pack("<HHIIHH", 1, 2, 44100, 0, 4, 16)])))
    if rng.random() < 0.15: parts.append(riff(rng.choice([b"smpl", b"bext", b"JUNK"]), rng.randbytes(rng.randrange(20))))
    if rng.random() < 0.08: rng.shuffle(parts)
    if rng.random() > 0.03: parts.append(riff(b"data", data, rng.choice([None] * 12 + [len(data) + 100, 0xFFFFFFFF, max(len(data) - 3, 0)])))
    if rng.random() < 0.2: parts.append(riff(b"LIST", b"INFO" + riff(b"IART", b"none")))
    body = b"WAVE" + b"".join(parts)
    size = rng.choice([len(body)] * 12 + [0xFFFFFFFF, len(body) - 8, 3, len(body) + 50])
    return b"RIFF" + struct.pack("<I", size) + body
