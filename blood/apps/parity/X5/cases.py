"""Writes the inputs of unit X5's comparison and the list of its cases. The same seed gives the same cases.

usage: python cases.py GAME FOLDER KIND...     KIND: lz4 zstd png far profile even inflate picture jpeg wave ogg madeogg pixels encode memory
GAME is a copy of the game. FOLDER gets the made files and KIND.tsv; it holds game content, so it lies outside the repository.
A case is a line: kind, options, file, what to do to the file first (see `changed` in oracle/src/main.rs).
"""
import os, random, struct, sys, zlib
from pathlib import Path
import sounds

GAME, OUT, KINDS = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]
MADE = OUT / "made"


def game(*endings):
    index = OUT / "files.txt"
    if not index.exists():
        found = []
        for folder, _, names in os.walk(GAME):
            for name in names:
                if name.lower().rsplit(".", 1)[-1] in "png jpg jpeg tga bmp ico ogg wav zip".split():
                    path = Path(folder, name)
                    found.append(f"{path.stat().st_size}\t{path.as_posix()}")
        index.write_text("\n".join(sorted(found, key=lambda line: line.split("\t")[1])), encoding="utf-8")
    rows = [line.split("\t") for line in index.read_text(encoding="utf-8").splitlines()]
    return [(int(size), path) for size, path in rows if path.lower().endswith(endings)]


def damage(rng, size, count):
    """Ways to break a file of `size` bytes. Places near the start are likelier, because the headers are there."""
    for _ in range(count):
        at = rng.choice([rng.randrange(min(size, 64)), rng.randrange(min(size, 1024)), rng.randrange(size)])
        yield rng.choice([
            f"flip:{at}:{1 << rng.randrange(8)}", f"flip:{at}:{rng.randrange(1, 256)}", f"cut:{at}", f"cut:{rng.randrange(size)}",
            f"fill:{at}:{rng.randrange(1, 40)}:{rng.choice([0, 255, 128])}", f"flip:{at}:{rng.randrange(1, 256)};flip:{rng.randrange(size)}:{rng.randrange(1, 256)}",
            f"add:{rng.randrange(256)}:{rng.randrange(1, 9)}",
        ])


def made(name, data):
    path = MADE / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return path.as_posix()


def sample(rng, size):
    kind = rng.randrange(6)
    if kind == 0: return rng.randbytes(size)
    if kind == 1: return bytes(size)
    if kind == 2: return bytes(rng.choice(b"abcd ") for _ in range(size))
    if kind == 3:
        words = [rng.randbytes(rng.randrange(1, 12)) for _ in range(20)]
        out = bytearray()
        while len(out) < size: out += rng.choice(words)
        return bytes(out[:size])
    if kind == 4: return b"".join(struct.pack("<I", i * 3 + rng.randrange(4)) for i in range(size // 4 + 1))[:size]
    return bytes(min(255, int(rng.expovariate(0.1))) for _ in range(size))


def lz4(rng):
    sizes = [*range(0, 40), 63, 64, 255, 256, 300, 4095, 4096, 65533, 65534, 65535, 65536, 65537, 70000, 131072, 200000, 1000000]
    for size in sizes:
        for turn in range(3 if size < 1000 else 6):
            yield "lz4", "-", made(f"lz4/{size}-{turn}", sample(rng, size)), "-"
    files = game(".png", ".tga", ".wav", ".bmp")
    for size, path in rng.sample([f for f in files if f[0] < 3_000_000], 150): yield "lz4", "-", path, "-"


EFFORTS = [(1, 15, ""), (1, 16, ""), (1, 17, ""), (6, 18, ""), (12, 18, ""), (12, 22, ",far"), (17, 20, ""), (19, 18, ""), (19, 23, "")]


def zstd(rng):
    """As `recording-format` packs: up to 256 KiB in one go, longer data through the library's buffers, some on a base."""
    small = [made(f"zstd/{i}", sample(rng, rng.choice([0, 1, 100, 5000, 131072, 262144, rng.randrange(262144)]))) for i in range(60)]
    small += [path for size, path in rng.sample([f for f in game(".tga", ".wav", ".bmp") if f[0] <= 262144], 60)]
    large = [path for size, path in rng.sample([f for f in game(".tga", ".wav", ".bmp") if 262144 < f[0] < 6_000_000], 90)]
    large += [made(f"zstd/l{i}", sample(rng, rng.randrange(262145, 3_000_000))) for i in range(30)]
    for way, paths in [("whole", small), ("long", large), ("on", small[:20] + large[:20])]:
        for path in paths:
            for level, window, far in rng.sample(EFFORTS, 3) if way != "on" else [(19, 23, "")]:
                broken = f",break={rng.randrange(1000)}" if rng.random() < 0.2 and Path(path).stat().st_size > 1 else ""
                yield "zstd", f"level={level},window={window}{far},way={way}{broken}", path, "-"


def chunk(name, data, crc=None):
    return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data) if crc is None else crc)


SAMPLES = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
PASSES = [(8, 0, 8, 0), (8, 4, 8, 0), (4, 0, 8, 4), (4, 2, 4, 0), (2, 0, 4, 2), (2, 1, 2, 0), (1, 0, 2, 1)]


def png(rng, width, height, color, depth, interlaced, bad_filter=False, extra=(), level=None, change=None, palette=None, cut_rows=0, split=None):
    """A PNG with random filters and pixels; only the wanted faults are in it, for its checksums are right."""
    def rows(w, h):
        size = (w * SAMPLES[color] * depth + 7) // 8
        base = sample(rng, size)
        for _ in range(h):
            row = bytearray(base)
            for _ in range(rng.randrange(4)): row[rng.randrange(size)] = rng.randrange(256)
            yield bytes([rng.randrange(5)]) + bytes(row)
    data = []
    if interlaced:
        for dx, x, dy, y in PASSES:
            w, h = (width - x + dx - 1) // dx if width > x else 0, (height - y + dy - 1) // dy if height > y else 0
            if w: data += rows(w, h)
    else: data += rows(width, height)
    if bad_filter: at = rng.randrange(len(data)); data[at] = bytes([rng.randrange(5, 256)]) + data[at][1:]
    if cut_rows: data = data[:-cut_rows]
    raw = b"".join(data)
    pack = zlib.compressobj(rng.choice([0, 1, 6, 9]) if level is None else level, zlib.DEFLATED, rng.choice([9, 12, 15]), 8, rng.choice([0, 0, 1, 2, 3, 4]))
    body = bytearray(pack.compress(raw) + pack.flush())
    if change: change(body)
    out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, depth, color, 0, 0, interlaced))
    before, after = [e for e in extra if e[0] != "after"], [e for e in extra if e[0] == "after"]
    for name, content in [e for e in before if e[0] not in (b"tRNS", b"bKGD")]: out += chunk(name, content)
    if color == 3 or palette is not None:
        out += chunk(b"PLTE", rng.randbytes(3 * rng.randrange(1, 1 + min(256, 1 << depth))) if palette is None else palette)
    for name, content in [e for e in before if e[0] in (b"tRNS", b"bKGD")]: out += chunk(name, content)
    size = split or rng.choice([len(body), 100, 8192, 31])
    for at in range(0, len(body), size): out += chunk(b"IDAT", bytes(body[at:at + size]))
    for _, content in after: out += content
    return out + chunk(b"IEND", b"")


READINGS = ["-", "expand", "expand,alpha", "alpha,strip", "strip", "expand,notexts", "check", "header"]


def random_png(rng, **more):
    color = rng.choice([0, 2, 3, 4, 6])
    depth = rng.choice({0: [1, 2, 4, 8, 16], 2: [8, 16], 3: [1, 2, 4, 8], 4: [8, 16], 6: [8, 16]}[color])
    big = rng.random() < 0.15
    width, height = (rng.randrange(1, 400), rng.randrange(1, 300)) if big else (rng.randrange(1, 40), rng.randrange(1, 40))
    extra = []
    if rng.random() < 0.4: extra.append((b"tRNS", rng.randbytes(rng.choice([1, 2, 3, 6, 8]))))
    if rng.random() < 0.2: extra.append((rng.choice([b"gAMA", b"sRGB", b"cHRM", b"pHYs", b"sBIT", b"bKGD", b"cICP", b"tEXt", b"zTXt", b"iTXt", b"eXIf", b"iCCP", b"acTL", b"prIv", b"mDCV"]), rng.randbytes(rng.choice([1, 2, 4, 6, 8, 9, 24, 32, 200, 1000]))))
    return png(rng, width, height, color, depth, rng.random() < 0.3, extra=[*extra, *more.pop("extra", [])], **more)


def png_cases(rng):
    for size, path in game(".png"):
        yield "png", "expand,alpha", path, "-"
        yield "png", rng.choice(READINGS), path, "-"
    for size, path in rng.sample([f for f in game(".png") if f[0] < 60_000], 60):
        for recipe in damage(rng, size, 12): yield "png", rng.choice(READINGS), path, recipe
    for i in range(1500): yield "png", rng.choice(READINGS), made(f"png/whole-{i}.png", random_png(rng)), "-"

    def flips(body):
        for _ in range(rng.choice([1, 1, 2, 5])): body[rng.randrange(len(body))] ^= 1 << rng.randrange(8)
    def cut(body): del body[rng.randrange(len(body)):]
    def more(body): body += rng.randbytes(rng.randrange(1, 300))
    for i in range(3000):
        name, options = f"png/broken-{i}.png", rng.choice(READINGS) + rng.choice(["", "", ",buffered"])
        kind = rng.randrange(9)
        if kind < 3: data = random_png(rng, change=flips)
        elif kind == 3: data = random_png(rng, change=cut)
        elif kind == 4: data = random_png(rng, change=more)
        elif kind == 5: data = random_png(rng, bad_filter=True, change=rng.choice([None, flips]))
        elif kind == 6: data = random_png(rng, cut_rows=1)
        elif kind == 7: data = random_png(rng, palette=rng.randbytes(rng.choice([1, 2, 3, 4, 6, 7, 30, 768, 769])))
        else: data = random_png(rng, change=rng.choice([None, flips]), extra=[(b"fcTL", struct.pack(">IIIIIHHBB", rng.choice([0, 0, 1]), rng.randrange(50), rng.randrange(50), 0, 0, 1, 1, rng.randrange(4), rng.randrange(3)))])
        yield "png", options, made(name, data), rng.choice(["-", "-", "-", *damage(rng, len(data), 1)])
    for i in range(400):
        data = random_png(rng, extra=[(rng.choice([b"tEXt", b"iCCP", b"eXIf", b"zTXt"]), b"name\0\0" + zlib.compress(bytes(rng.randrange(3000))) + bytes(rng.randrange(700)))])
        yield "png", rng.choice(READINGS) + f",limit={rng.choice([0, 1, 60, 128, 200, 256, 300, 512, 1000, 1500, 5000, 100000])}", made(f"png/limit-{i}.png", data), "-"


def far(rng):
    """Larger pictures with two faults: a filter that isn't one, and after it a stream that breaks. How far apart they are decides which
    one the crate names, because it unpacks eight KiB at a time and looks at a row once 32 KiB lie behind it."""
    for i in range(600):
        width, height = rng.randrange(20, 300), rng.randrange(60, 400)
        size, total = 4 * width + 1, (4 * width + 1) * height
        raw = bytearray(b"".join(bytes([rng.randrange(5)]) + rng.randbytes(20) * (width // 5) + bytes(width % 5 * 4) for _ in range(height)))
        row = rng.randrange(height)
        raw[row * size] = rng.randrange(5, 256)
        ends = min(total, max(0, row * size + rng.choice([rng.randrange(-20_000, 100_000), rng.randrange(-9000, 9000), 32_768 + rng.randrange(-9000, 9000)])))
        pack = zlib.compressobj(rng.choice([0, 1, 6, 9]), zlib.DEFLATED, 15)
        body = pack.compress(bytes(raw[:ends])) + pack.flush(zlib.Z_FULL_FLUSH) + rng.choice([b"\x07", b"\x01\0\0\0\0", b"\x05" + bytes(40)])
        piece = rng.choice([len(body), 100, 8192, 5000])
        out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        for at in range(0, len(body), piece): out += chunk(b"IDAT", body[at:at + piece])
        yield "png", rng.choice(["-", "expand,alpha", "check", "strip,buffered"]), made(f"far/{i}.png", out + chunk(b"IEND", b"")), "-"


def profile(rng):
    """Whole pictures behind a colour profile that doesn't unpack: the crate drops the profile and reads the picture."""
    for i in range(300):
        raw = b"".join(rng.choice([rng.randbytes(8), b"profile "]) for _ in range(rng.choice([1, 20, 300, 6000])))
        body = bytearray(zlib.compress(raw, rng.choice([0, 1, 6, 9])))
        how = rng.randrange(5)
        if how == 0: del body[rng.randrange(1, len(body)):]
        elif how == 1: body[-1] ^= 1
        elif how == 2: body = body[:2] + rng.randbytes(rng.randrange(1, 60))
        elif how == 3: body[0] = 0
        elif how == 4:
            for _ in range(3): body[rng.randrange(2, len(body))] ^= 1 << rng.randrange(8)
        data = random_png(rng, extra=[(b"iCCP", b"name\0\0" + bytes(body))])
        yield "png", rng.choice(READINGS), made(f"profile/{i}.png", data), "-"


def even(rng):
    """Pictures with much of one colour or of the same row, as frames, overlays and icons in empty room have it. Some have a whole colour
    profile and about as much room as that needs, some break near their end."""
    for i in range(1500):
        color = rng.choice([0, 2, 3, 4, 6, 6, 6])
        depth = rng.choice({0: [1, 2, 4, 8, 16], 2: [8, 8, 16], 3: [1, 2, 4, 8, 8], 4: [8, 16], 6: [8, 8, 8, 16]}[color])
        width, height = rng.choice([(rng.randrange(1, 30), rng.randrange(1, 20)), (rng.randrange(1, 260), rng.randrange(1, 260)), (rng.randrange(200, 700), rng.randrange(100, 400))])
        interlaced = rng.random() < 0.1
        size = lambda w: (w * SAMPLES[color] * depth + 7) // 8
        sizes = [size(width)] * height
        if interlaced:
            sizes = []
            for dx, x, dy, y in PASSES:
                w, h = (width - x + dx - 1) // dx if width > x else 0, (height - y + dy - 1) // dy if height > y else 0
                if w: sizes += [size(w)] * h
        step = max(1, SAMPLES[color] * depth // 8)
        ground = rng.choice([bytes(step), b"\xff" * step, rng.randbytes(step), rng.randbytes(size(width))])
        first, last = sorted(rng.randrange(len(sizes) + 1) for _ in range(2))
        left, right = sorted(rng.randrange(size(width) + 1) for _ in range(2))
        letters, filters = rng.choice([2, 20, 256]), rng.choice([[0], [2], [1], [4], [0, 2], [0, 1, 2, 3, 4]])
        rows = []
        for y, wide in enumerate(sizes):
            row = bytearray((ground * (wide // len(ground) + 1))[:wide])
            if first <= y < last: row[left:right] = bytes(rng.randrange(letters) for _ in row[left:right])
            rows.append(bytes([rng.choice(filters)]) + row)
        pack = zlib.compressobj(rng.choice([1, 6, 9, 9]), zlib.DEFLATED, rng.choice([9, 12, 15, 15]), rng.choice([1, 8, 9]), rng.choice([0, 0, 0, 3, 4]))
        body = bytearray(pack.compress(b"".join(rows)) + pack.flush())
        hurt, options = rng.random(), rng.choice(READINGS[:-1])
        if hurt < 0.12: body[max(0, len(body) - 1 - rng.randrange(40))] ^= 1 << rng.randrange(8)
        elif hurt < 0.18: del body[max(1, len(body) - rng.randrange(1, 40)):]
        out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, depth, color, 0, 0, interlaced))
        if rng.random() < 0.3:
            told = rng.randbytes(rng.choice([10, 300])) * rng.randrange(1, 60)
            packed = b"name\0\0" + zlib.compress(told)
            out += chunk(b"iCCP", packed)
            if rng.random() < 0.6: options += f",limit={max(0, len(told) + size(width) * rng.choice([1, 1, 2, 4]) + max(0, len(packed) - 128) + rng.choice([rng.randrange(-3, 4), rng.randrange(-300, 300)]))}"
        if color == 3: out += chunk(b"PLTE", rng.randbytes(3 << depth))
        if rng.random() < 0.3: out += chunk(b"tRNS", (ground * 6)[:{0: rng.choice([2, 2, 3, 4]), 2: rng.choice([6, 6, 7])}.get(color, 1 << min(depth, 8))])
        piece = rng.choice([len(body), len(body), 100, 8192, 31])
        for at in range(0, len(body), piece): out += chunk(b"IDAT", bytes(body[at:at + piece]))
        yield "png", options, made(f"even/{i}.png", out + chunk(b"IEND", b"")), "-"


def inflate(rng):
    def stream(data):
        pack = zlib.compressobj(rng.choice([0, 1, 6, 9]), zlib.DEFLATED, -rng.choice([9, 12, 15]), 8, rng.choice([0, 1, 2, 3, 4]))
        out = b""
        for at in range(0, len(data) + 1, max(1, len(data) // rng.randrange(1, 4))): out += pack.compress(data[at:at + max(1, len(data) // 3)]) + (pack.flush(rng.choice([zlib.Z_NO_FLUSH, zlib.Z_FULL_FLUSH])))
        return out + pack.flush()
    for i in range(400):
        size = rng.choice([0, 1, 10, 300, 5000, 32768, 40000, 65536, 100000, 300000])
        data = stream(sample(rng, size))
        path = made(f"inflate/{i}", data)
        for recipe in ["-", *(damage(rng, len(data), 8) if data else [])]:
            wanted = rng.choice([size, size, size + 1, max(1, size // 2), size * 2 + 9])
            yield "inflate", rng.choice([f"size={wanted}", f"size={wanted},grain={rng.choice([1, 3, 100, 5000])},room={rng.choice([1, 7, 300, 32768, 40000])}"]), path, recipe


def random_tga(rng):
    kind = rng.choice([1, 2, 3, 9, 10, 11, 0, 32])
    width, height = rng.randrange(1, 40), rng.randrange(1, 40)
    depth, alpha = rng.choice([(8, 0), (8, 8), (16, 0), (16, 1), (15, 0), (16, 8), (24, 0), (32, 8), (32, 0), (24, 8), (5, 0)])
    has_map, bits = rng.choice([0, 1]) if kind not in (1, 9) else rng.choice([1, 1, 1, 1, 0]), rng.choice([15, 16, 24, 32, 24, 32, 8])
    if kind in (1, 9):
        depth = rng.choice([8, 8, 8, 16])
        alpha = {15: 0, 16: rng.choice([0, 1]), 24: 0, 32: rng.choice([0, 8]), 8: 0}[bits]
    start, count = rng.choice([0, 0, 3]), rng.choice([4, 16, 256])
    name = rng.randbytes(rng.choice([0, 0, 5]))
    head = struct.pack("<BBBHHBHHHHBB", len(name), has_map, kind, start, count, bits, 0, 0, width, height, depth, alpha | rng.choice([0, 0x10, 0x20, 0x30]))
    table = rng.randbytes(count * ((bits + 7) // 8)) if has_map else b""
    raw, size = (depth + 7) // 8, width * height
    most = start + count if rng.random() < 0.2 else 4
    def pixel(): return struct.pack("<H", rng.randrange(start, max(start + 1, most)))[:raw] if kind in (1, 9) else rng.randbytes(raw)
    if kind in (9, 10, 11):
        body, done = b"", 0
        while done < size:
            run = rng.randrange(1, 129)
            body += bytes([127 + run]) + pixel() if rng.random() < 0.6 else bytes([run - 1]) + b"".join(pixel() for _ in range(run))
            done += run
    else: body = b"".join(pixel() for _ in range(size))
    return head + name + table + body


def random_bmp(rng, in_ico=False, side=None):
    """Any header the reader knows, with the pixels that belong to it."""
    head = rng.choice([12, 40, 40, 40, 52, 56, 108, 124]) if rng.random() > 0.03 else rng.choice([10, 16, 64])
    width, height = side or (rng.randrange(1, 40), rng.randrange(1, 40))
    bits, packing = rng.choice([(1, 0), (2, 0), (4, 0), (8, 0), (16, 0), (24, 0), (32, 0), (8, 1), (4, 2), (16, 3), (32, 3), (8, 1), (4, 2), (32, 3), (16, 1), (7, 0), (32, 4), (32, 5), (32, 11), (32, 9)])
    if head == 12: bits, packing = rng.choice([1, 4, 8, 24]), 0
    down = head != 12 and packing in (0, 3) and rng.random() < 0.3
    tall = height * 2 if in_ico else height
    used = rng.choice([0, 0, 0, 2, 17, 300]) if bits <= 8 else 0
    if head == 12: out = struct.pack("<IHHHH", head, width, tall, 1, bits)
    else: out = struct.pack("<IiiHHIIiiII", head, width, -tall if down else tall, rng.choice([1] * 30 + [2]), bits, packing, 0, 0, 0, used, 0)
    masks = b""
    if packing == 3:
        def mask(at, count): return ((1 << count) - 1) << at
        fields = rng.choice([(mask(11, 5), mask(5, 6), mask(0, 5), 0), (mask(10, 5), mask(5, 5), mask(0, 5), mask(15, 1)), (mask(8, 4), mask(4, 4), mask(0, 4), mask(12, 4)), (0xE0, 0x1C, 3, 0)]
                            if bits == 16 else [(0xFF0000, 0xFF00, 0xFF, 0xFF000000), (0xFF000000, 0xFF0000, 0xFF00, 0), (0x3FF00000, 0xFFC00, 0x3FF, 0xC0000000), (0x7F, 0x3F80, 0x1FC000, 0), (0xFF0000, 0xFF00, 0xFF, 0)])
        if rng.random() < 0.1: fields = tuple(rng.choice([f, 0, 0x101, 0xFFFFFFFF]) for f in fields)
        masks = struct.pack("<IIII", *fields)
    out += masks[:12] if head in (40, 52) else masks[:16]
    end = head + (12 if packing == 3 and head in (40, 108, 124) else 0)
    out = out[:end].ljust(end, b"\0") if head >= 40 else out
    if bits <= 8: out += rng.randbytes((used or 1 << min(bits, 8)) * (3 if head == 12 else 4)) if used <= 256 else b""
    if packing in (1, 2) :
        body = bytearray()
        for _ in range(height):
            left = width
            while left > 0:
                run = rng.randrange(1, min(left, 200) + 1) if rng.random() > 0.01 else 255
                act = rng.random()
                if act < 0.5: body += bytes([run, rng.randrange(256)])
                elif act < 0.8 and run > 2:
                    size = (run + 1) // 2 if packing == 2 else run
                    body += bytes([0, run]) + rng.randbytes(size + size % 2)
                elif act < 0.85: body += bytes([0, 2, rng.randrange(3), rng.randrange(3)])
                elif act < 0.87: break
                else: body += bytes([run, 0x33])
                left -= run
            body += b"\0\0"
        body += b"\0\1"
    else: body = rng.randbytes(((width * bits + 31) // 32 * 4) * height)
    out += body
    return out if in_ico else b"BM" + struct.pack("<III", len(out) + 14, 0, 14 + len(out) - len(body)) + out


def random_ico(rng):
    pictures = []
    for _ in range(rng.choice([0, 1, 1, 2, 3])):
        side = (rng.randrange(1, 40), rng.randrange(1, 40))
        if rng.random() < 0.4: data = png(rng, *side, rng.choice([6, 6, 6, 2]), rng.choice([8, 8, 8, 16]), False)
        else: data = random_bmp(rng, True, side) + rng.choice([b"", rng.randbytes((side[0] + 31) // 32 * 4 * side[1]), rng.randbytes(3)])
        if rng.random() < 0.1: side = (side[0] + 1, side[1])
        pictures.append((side, data))
    out, at = struct.pack("<HHH", 0, 1, len(pictures)), 6 + 16 * len(pictures)
    for (width, height), data in pictures:
        out += struct.pack("<BBBBHHII", width, height, 0, 0, rng.choice([1, 1, 1, 300]) if rng.random() < 0.1 else 1, rng.choice([32, 32, 8, 24]), rng.choice([len(data)] * 9 + [5]), at)
        at += len(data)
    return out + b"".join(data for _, data in pictures)


def picture(rng):
    for size, path in game(".tga"): yield "picture", "tga", path, "-"
    for size, path in game(".bmp", ".ico", ".jpg", ".jpeg"): yield "picture", "-", path, "-"
    for size, path in rng.sample(game(".png"), 300): yield "picture", "-", path, "-"
    for size, path in rng.sample([f for f in game(".tga") if f[0] < 100_000], 200):
        for recipe in damage(rng, size, 12): yield "picture", "tga", path, recipe
    for size, path in game(".ico"):
        for recipe in damage(rng, size, 100): yield "picture", "-", path, recipe
    for size, path in game(".bmp"):
        for recipe in damage(rng, size, 15): yield "picture", "-", path, recipe
    for kind, make, count in [("tga", random_tga, 2000), ("bmp", random_bmp, 3000), ("ico", random_ico, 1200)]:
        for i in range(count):
            data = make(rng)
            path = made(f"{kind}/{i}", data)
            yield "picture", kind, path, "-"
            if data and rng.random() < 0.6: yield "picture", kind, path, next(damage(rng, len(data), 1))
    marks = [b"GIF87a", b"RIFF1234WEBP", b"RIFF1234WAVE", b"MM\0*", b"II*\0", b"DDS ", b"#?RADIANCE", b"\0\0\0\x1cftypavif", b"\0\1\0\x1cftypavif", b"v/1\1", b"qoif", b"P1", b"P7", b"P8", b"farbfeld", b"BM", b"\0\0\1\0", b"\0\0\2\0", b"", b"\xff\xd8\xff", b"\xff\xd8"]
    for i, mark in enumerate(marks): yield "picture", "-", made(f"marks/{i}", mark + bytes(20)), rng.choice(["-", f"cut:{len(mark)}", f"cut:{max(0, len(mark) - 1)}"])


def random_jpeg(rng):
    """One that Pillow writes. Needs Pillow."""
    import io
    from PIL import Image
    mode = rng.choice(["RGB", "RGB", "RGB", "L", "CMYK"])
    width, height = rng.randrange(1, 70), rng.randrange(1, 70)
    size = width * height * len(mode if mode != "L" else "L")
    small = Image.frombytes(mode, (4, 4), rng.randbytes(16 * len(Image.new(mode, (1, 1)).tobytes())))
    image = rng.choice([small.resize((width, height), Image.BICUBIC), Image.frombytes(mode, (width, height), sample(rng, size))])
    out = io.BytesIO()
    options = {"quality": rng.choice([5, 30, 75, 95, 100]), "progressive": rng.random() < 0.45, "optimize": rng.random() < 0.3}
    if mode == "RGB": options["subsampling"] = rng.choice([0, 1, 2])
    if rng.random() < 0.3: options["restart_marker_blocks"] = rng.choice([1, 3, 7])
    image.save(out, "JPEG", **options)
    return out.getvalue()


def markers(data):
    """Where each marker of the file lies, up to its first scan: its kind, and the place of the length behind it."""
    at, found = 2, []
    while at + 4 <= len(data) and data[at] == 0xFF:
        kind, length = data[at + 1], int.from_bytes(data[at + 2:at + 4], "big")
        found.append((kind, at + 2))
        if kind == 0xDA: break
        at += 2 + length
    return found


def twisted(rng, data):
    """The same file with another process, other sampling, or another block size, which leaves the data behind it without sense.
    That reaches the parts of the reader that no ordinary file does."""
    data = bytearray(data)
    found = markers(data)
    frame = next((at for kind, at in found if kind in (0xC0, 0xC1, 0xC2)), None)
    scan = next((at for kind, at in found if kind == 0xDA), None)
    if frame is None or scan is None: return bytes(data)
    count, in_scan = data[frame + 7], data[scan + 2]
    progressive = data[frame - 1] == 0xC2
    for _ in range(rng.choice([1, 1, 2, 3])):
        what = rng.randrange(8)
        if what < 3: data[frame - 1] = rng.choice([0xC9, 0xCA, 0xC9] if rng.random() < 0.7 else [0xC0, 0xC1, 0xC2, 0xC3, 0xC5])
        elif what < 5:
            for c in range(count):
                if rng.random() < 0.7: data[frame + 9 + 3 * c] = rng.choice([0x11, 0x21, 0x12, 0x22, 0x41, 0x14, 0x42, 0x24, 0x44, 0x13, 0x31, 0x33, 0x23, 0x01, 0x51])
        elif what == 5:
            side = rng.randrange(1, 17)
            data[frame - 1] = rng.choice([0xC1, 0xC9])
            data[scan + 3 + 2 * in_scan + 1] = side * side - 1
        elif what == 6: data[scan + 3 + 2 * in_scan + 2] = rng.choice([0x01, 0x10, 0x21, 0x0D, 0x0E, 0x32])
        else:
            extra = rng.choice([b"\xff\xcc\0\4\0\x51", b"\xff\xcc\0\4\x10\x3f", b"\xff\xcc\0\4\0\x15", b"\xff\xdd\0\4\0\2", b"\xff\xee\0\x0eAdobe\0\x64\0\0\0\0" + bytes([rng.randrange(3)]), b"\xff\xdc\0\4\0\5"])
            data[2:2] = extra
            frame, scan = frame + len(extra), scan + len(extra)
    return bytes(data)


def small_blocks(rng, data):
    """Blocks of one to four coefficients across, which the colours stored smaller than the picture get enlarged at once."""
    data = bytearray(data)
    found = dict((kind, at) for kind, at in markers(data))
    frame, scan = found.get(0xC0) or found.get(0xC1), found[0xDA]
    if not frame: return None
    side = rng.randrange(1, 5)
    data[frame - 1] = rng.choice([0xC1, 0xC9])
    data[scan + 3 + 2 * data[scan + 2] + 1] = side * side - 1
    if data[frame + 7] == 3:
        for c, factors in enumerate(rng.choice([(0x22, 0x11, 0x11), (0x21, 0x11, 0x11), (0x12, 0x11, 0x11), (0x22, 0x21, 0x12), (0x41, 0x11, 0x21), (0x14, 0x11, 0x12), (0x42, 0x11, 0x11), (0x22, 0x11, 0x21)])):
            data[frame + 9 + 3 * c] = factors
    return bytes(data)


def named_colours(rng, data):
    """The three colours under the ids that mean red, green and blue, or wide YCC, sometimes with the marker that says red and blue are
    stored less green."""
    data = bytearray(data)
    found = markers(data)
    frame, scan = next((at for kind, at in found if kind in (0xC0, 0xC1, 0xC2)), None), next((at for kind, at in found if kind == 0xDA), None)
    if frame is None or data[frame + 7] != 3 or data[scan + 2] != 3: return None
    ids = rng.choice([(0x52, 0x47, 0x42), (0x52, 0x47, 0x42), (1, 0x22, 0x23), (0x72, 0x67, 0x62), (4, 5, 6), (1, 1, 2)])
    for c, name in enumerate(ids): data[frame + 8 + 3 * c] = data[scan + 3 + 2 * c] = name
    if rng.random() < 0.6:
        content = bytearray(struct.pack(">HBHBBBBBHHBHHBHH", 24, 13, 255, 3, ids[1], ids[0], ids[2], 0x80, 0, 0, 0, 1, 0, 0, 1, 0))
        if rng.random() < 0.3: content[rng.randrange(len(content))] ^= 1
        data[scan - 2:scan - 2] = b"\xff\xf8" + content
    if rng.random() < 0.5:
        app = next((at for kind, at in found if kind == 0xE0), None)
        if app: data[app - 1] = 0xE1
    return bytes(data)


def jpeg(rng):
    files = game(".jpg", ".jpeg")
    for size, path in files:
        yield "jpeg", "-", path, "-"
        for recipe in damage(rng, size, 6): yield "jpeg", "-", path, recipe
    for i in range(2500):
        data = random_jpeg(rng)
        path = made(f"jpeg/{i}.jpg", data)
        yield "jpeg", "-", path, "-"
        for recipe in damage(rng, len(data), 2): yield "jpeg", "-", path, recipe
        for turn in range(3): yield "jpeg", "-", made(f"jpeg/{i}-{turn}.jpg", twisted(rng, data)), "-"
        for name, other in [("small", small_blocks(rng, data)), ("colour", named_colours(rng, data))]:
            if other: yield "jpeg", "-", made(f"jpeg/{i}-{name}.jpg", other), "-"


def pixels(rng):
    """The list for `x5-oracle pixels`, which cuts raw pixels out of the game's own pictures."""
    for size, path in rng.sample([f for f in game(".png") if 2_000 < f[0] < 3_000_000], 60):
        yield path, rng.choice(["1x1", "7x5", "64x64", "200x120", "333x77", "640x360", "1280x720"])


def encode(rng):
    """Raw pixels for the encoders: those of `pixels`, and made ones."""
    pictures = sorted(path.as_posix() for path in (OUT / "pixels").glob("*.rgba"))
    for i in range(60):
        width, height = rng.choice([(1, 1), (2, 3), (17, 9), (100, 40), (255, 255), (400, 300)])
        kind = rng.randrange(5)
        if kind == 0: data = rng.randbytes(width * height * 4)
        elif kind == 1: data = bytes(width * height * 4)
        elif kind == 2: data = b"".join(bytes((x * 255 // width, y * 255 // height, (x + y) & 255, 255)) for y in range(height) for x in range(width))
        elif kind == 3: data = b"".join(rng.choice([b"\0\0\0\xff", b"\xff\0\0\xff", b"\x10\x20\x30\x80"]) for _ in range(width * height))
        else: data = sample(rng, width * height * 4)
        pictures.append(made(f"raw/{i}.rgba", struct.pack("<II", width, height) + data))
    for path in pictures:
        for options in ["-", "fast", "fastest", "rgb,srgb", "srgb"]: yield "pngwrite", options, path, "-"
        for colours in {2, 256, rng.randrange(3, 256)}: yield "gif", f"colours={colours},frames={rng.randrange(1, 4)}", path, "-"
        yield "webp", f"quality={rng.choice([60, 75, 90])},frames={rng.randrange(1, 5)}", path, "-"
        yield "webp", f"quality={rng.choice([0, 33.5, 100, 101, -1])},frames={rng.randrange(0, 3)},size={rng.choice([100, 2000, 30000])}", path, "-"


def wave(rng):
    files = game(".wav")
    for size, path in files: yield "wave", "-", path, "-"
    for size, path in rng.sample([f for f in files if f[0] < 400_000], 300):
        for recipe in damage(rng, size, 4): yield "wave", "-", path, recipe
    for i in range(6000):
        data = sounds.wave(rng)
        path = made(f"wave/{i}.wav", data)
        yield "wave", "-", path, "-"
        if i % 2 == 0:
            for recipe in damage(rng, len(data), 1): yield "wave", "-", path, recipe


def ogg(rng):
    files = game(".ogg")
    for size, path in files:
        yield "ogg", "-", path, "-"
        yield "probe", "-", path, "-"
        for recipe in ["", *damage(rng, 200_000, 3)]: yield "ogg", "-", path, f"cut:{rng.randrange(8_000, 200_000)}" + (";" + recipe if recipe else "")
        for turn in range(3): yield "stream", "-", made(f"ogg/{Path(path).stem}-{turn}.ogg", sounds.twisted_ogg(rng, Path(path).read_bytes()[:rng.randrange(20_000, 150_000)])), "-"


def lowest_ogg():
    for i in range(80): yield "ogg", "-", made(f"madeogg/lowest{i}.ogg", sounds.lowest(random.Random(f"lowest {i}"))), "-"


def madeogg(rng):
    for over in (0, 600):
        path = made(f"madeogg/endless{over}.ogg", sounds.endless(random.Random(over), over))
        yield "stream", "-", path, "-"
    for i in range(6000):
        data = sounds.ogg(rng)
        path = made(f"madeogg/{i}.ogg", data)
        yield rng.choice(["ogg", "stream", "stream"]), "-", path, "-"
        if i % 5 == 0: yield "probe", "-", path, "-"
        if i % 3 == 0:
            for recipe in damage(rng, len(data), 1): yield "ogg", "-", path, recipe
    yield from lowest_ogg()


def memory(rng):
    """One large file of each form, for memory.py; also a picture packed as tightly as deflate can, a thousand bytes in one,
    and small files that claim to be large pictures. Needs Pillow."""
    import io
    from PIL import Image
    def smooth(mode, width, height):
        small = Image.frombytes(mode, (40, 30), rng.randbytes(1200 * len(mode)))
        return small.resize((width, height), Image.BICUBIC)
    def saved(name, image, kind, **options):
        out = io.BytesIO()
        image.save(out, kind, **options)
        return made(f"memory/{name}", out.getvalue())
    def largest(*endings): return max(game(*endings))[1]

    yield "png", "expand,alpha", largest(".png"), "-"
    yield "picture", "png", largest(".png"), "-"
    yield "png", "check", largest(".png"), "-"
    for color, depth, interlaced in [(6, 8, False), (2, 8, False), (0, 8, False), (6, 16, False), (3, 8, False), (6, 8, True)]:
        path = made(f"memory/{color}-{depth}-{interlaced}.png", png(rng, 2000, 1500, color, depth, interlaced))
        yield "png", "-", path, "-"
        yield "picture", "png", path, "-"
    rows = zlib.compress(bytes((2000 * 4 + 1) * 1500), 9)
    yield "png", "-", made("memory/tight.png", b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2000, 1500, 8, 6, 0, 0, 0)) + chunk(b"IDAT", rows) + chunk(b"IEND", b"")), "-"
    for interlaced in (0, 1):
        head = chunk(b"IHDR", struct.pack(">IIBBBBB", 12000, 8000, 8, 6, 0, 0, interlaced))
        yield "png", "-", made(f"memory/claims-{interlaced}.png", b"\x89PNG\r\n\x1a\n" + head + chunk(b"IDAT", zlib.compress(bytes(200_000))) + chunk(b"IEND", b"")), "-"

    yield "picture", "tga", largest(".tga"), "-"
    width, height = 2000, 1500
    for kind, depth, about, bits in [(2, 32, 8, 0), (2, 24, 0x20, 0), (2, 16, 1, 0), (3, 8, 0, 0), (3, 16, 8, 0), (1, 8, 0, 24), (10, 32, 8, 0), (9, 8, 8, 32), (11, 8, 0x30, 0)]:
        raw, count = depth // 8, width * height
        head = struct.pack("<BBBHHBHHHHBB", 0, 1 if bits else 0, kind, 0, 256 if bits else 0, bits, 0, 0, width, height, depth, about)
        table = rng.randbytes(256 * bits // 8)
        if kind < 8: body = rng.randbytes(count * raw)
        else: body = b"".join(bytes([255]) + rng.randbytes(raw) + bytes([127]) + rng.randbytes(128 * raw) for _ in range(count // 256 + 1))
        yield "picture", "tga", made(f"memory/{kind}-{depth}-{about}.tga", head + table + body), "-"

    yield "picture", "-", largest(".bmp"), "-"
    for mode in ("RGB", "RGBA", "L"): yield "picture", "bmp", saved(f"{mode}.bmp", smooth(mode, 2000, 1500), "BMP"), "-"
    yield "jpeg", "-", largest(".jpg"), "-"
    for mode, options in [("RGB", {}), ("RGB", {"progressive": True}), ("RGB", {"subsampling": 0}), ("L", {}), ("CMYK", {})]:
        yield "jpeg", "-", saved(f"{mode}-{'-'.join(options)}.jpg", smooth(mode, 2000, 1500), "JPEG", quality=90, **options), "-"

    yield "wave", "-", largest(".wav"), "-"
    for name, fmt, block in [("bytes", (1, 2, 44100, 88200, 2, 8), 2), ("long", (1, 2, 44100, 264600, 6, 24), 6), ("float", (3, 2, 44100, 352800, 8, 32), 8), ("ima", (0x11, 2, 44100, 0, 1024, 4), 1024), ("microsoft", (2, 2, 44100, 0, 1024, 4), 1024)]:
        extra = b""
        if name == "ima": extra = struct.pack("<HH", 2, 1017)
        if name == "microsoft": extra = struct.pack("<HHH", 32, 1012, 7) + struct.pack("<14h", 256, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232)
        if name == "ima": body = b"".join(b"\1\0\5\0\2\0\6\0" + rng.randbytes(1016) for _ in range(4000))
        elif name == "microsoft": body = b"".join(b"\1\2" + rng.randbytes(1022) for _ in range(4000))
        else: body = rng.randbytes(block * 1_000_000) if name != "float" else struct.pack("<f", 0.25) * 2_000_000
        content = b"WAVE" + sounds.riff(b"fmt ", struct.pack("<HHIIHH", *fmt) + extra) + sounds.riff(b"data", body)
        yield "wave", "-", made(f"memory/{name}.wav", b"RIFF" + struct.pack("<I", len(content)) + content), "-"
    for kind in ("stream", "probe"): yield kind, "-", largest(".ogg"), "-"

    raw = made("memory/smooth.rgba", struct.pack("<II", 1920, 1080) + smooth("RGBA", 1920, 1080).tobytes())
    noise = made("memory/noise.rgba", struct.pack("<II", 1920, 1080) + rng.randbytes(1920 * 1080 * 4))
    for path in (raw, noise):
        for options in ("-", "fast", "fastest"): yield "pngwrite", options, path, "-"
        yield "gif", "colours=256,frames=2", path, "-"
        yield "webp", "quality=75,frames=2", path, "-"
        yield "lz4", "-", path, "-"


CASES = {"memory": memory, "zstd": zstd, "wave": wave, "ogg": ogg, "madeogg": madeogg, "jpeg": jpeg, "picture": picture, "pixels": pixels, "encode": encode, "lz4": lz4, "png": png_cases, "far": far, "profile": profile, "even": even, "inflate": inflate}

if __name__ == "__main__":
    for kind in KINDS:
        lines = ["\t".join(case) for case in CASES[kind](random.Random(f"x5 {kind}"))]
        (OUT / f"{kind}.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
        print(kind, len(lines))
