"""Writes the inputs of unit X5's comparison and the list of its cases. The same seed gives the same cases.

usage: python cases.py GAME FOLDER KIND...     KIND: lz4 png inflate picture jpeg wave ogg pixels encode
GAME is a copy of the game. FOLDER gets the made files and KIND.tsv; it holds game content, so it lies outside the repository.
A case is a line: kind, options, file, what to do to the file first (see `changed` in oracle/src/main.rs).
"""
import os, random, struct, sys, zlib
from pathlib import Path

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


# Text that packs like the app's own rows: small numbers, repeats, noise.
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


CASES = {"pixels": pixels, "encode": encode, "lz4": lz4, "png": png_cases, "inflate": inflate}

if __name__ == "__main__":
    for kind in KINDS:
        lines = ["\t".join(case) for case in CASES[kind](random.Random(f"x5 {kind}"))]
        (OUT / f"{kind}.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
        print(kind, len(lines))
