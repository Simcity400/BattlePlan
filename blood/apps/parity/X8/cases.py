"""Makes the films of unit X8's comparison and the list of its cases. The same seed gives the same films. No picture of the game is in them.

usage: python cases.py FOLDER [KIND...] [--seed N]
       python cases.py FOLDER --x5 FOLDER-OF-X5 [--seed N]
       python cases.py FOLDER --frames FOLDER-OF-FRAMES [--cuts N] [--seed N]

FOLDER gets films/ and cases.tsv. KIND is a function below that is marked with @kind; none means all of them. The other two calls make sets of
their own: the 240 WebP cases of unit X5's comparison, and films cut out of rendered frames of the app, NAME.rgbx (u32 width, height, count,
then RGBA of every frame). Those show the game's art, so they are refused inside a Git checkout.

A case is a line: kind, options (quality=Q[,size=BYTES A PICTURE][,cut=BYTES]), film. The films' names count from FOLDER, so the programs run
there. A film is little-endian: u32 width, height, pictures, i32 end; for each picture i32 its time, u32 patches; for each patch u32 x, y,
width, height, filled, then RGBA: one pixel if filled, else all of them. A picture begins as the one before it, the first as zeros. `cut`
leaves bytes out at the end of each picture that is handed to the encoder.
"""
import argparse
from bisect import bisect_left
from base64 import b64decode
import hashlib
import math
from pathlib import Path
import struct
import subprocess
import sys

import numpy as np

QUALITIES = [60, 75, 90]
KINDS = {}
RETURNING = [
    (75, None, 15, 15, "ADuDCh9/JB5xJkiXJzCDKyNyMC58NhF7OSxtQkqCRk+DR0iGSi6GTDBxTh+LUD+DUThsVRSBWSaEWjeFXSN1XiCNYC2GYRl/gD91gSxwgzuDii+Ei0qljEqXjTyFlj16mUCDmj6EmyJ7nCB9ok2CpTt7pzqSq0mFtC16tyiEuBOBvRR13yeU"),
    (75, None, 15, 14, "AiBwBBOBBhR/CBZ/Di96FC97Git9ISGSIyCEJC16Ji+OMEaDMR+SNSdsNkmDOB55OiJ9O0qCQUKESEiDSUqDSiOKSyeDVCeFWT+HYzuDZzt8aDJzbRd7cS+GdUuDfCeDfTSHfxh7hxyKjUSFkSV7mh9/nDN9oE6FpTeKpjRvriF8sz+FuyR9zy+T"),
    (60, None, 15, 14, "A0ikBE2nBilvDk+jFCiFFzCLGzx4Jz1vKE6FKT+HKhKBND55OEeOOiqHQDp6RTB7ShiQUUCEUip7VSF8WEmEXTOEXiyEXxptYUyDYzKEZj6KaDd7bCt7bShzbhN/eCmEehx8kkqCkxZslhyBmyJzn0uDqy96rCiErRaKtiuFtyhyvDCNvy97zRGUziNy"),
    (75, None, 15, 15, "BB+BBi97CyqFDiuEFBCBFTN6Ihl5KC59Lz+PMjlxNjd5NyKLPzeLQRt/QhB+SzR0TCt7UEqDWyp0XEqCXSKGYS+EYyp6ZT+DZixyaB+Ja0uDbESIdkCCfDl8fi+Efxd9gxx/hTR8jUGFj0iFky2DlBWPlU6DnTqFnxKBpTZ8p0GYqC2EtyR8ui+Hvhx3xzxt"),
    (60, None, 15, 15, "CDl3FiR8FxCBGSaEHDR8IiZ8JCKFKBqMLSl7MjOEMzd5NjJ8NxKDOxZ/RCJtUTV8VTuFVhF/Whd/XUSDX0WnYkeCYzeGZCSOakydd0CDeUOhejB2fCuOfTh7fhmBgUqFhi+QiEuWiUeIjTyEjhKOlzuEmzNwnD50qzKMrTmGryCGshR5vhSBwC98zhSTzz+Q"),
    (75, 216, 10, 12, "ATGUBhJ/CCV7FTF8Fk+CHieUIhqBKUiLKxOEMDl7Oz19QTOORx2PTRiTUUueUyJ9VSN3ViCMXiOQZzN4ai16ayeHbCV9bil9"),
    (75, 216, 10, 12, "AT+EDR9/ESVvEieTEyB5F0eEMBOBNz+LPDt9QD91QSh4QydwRTODSSJ7UkyTVCaFVTGGWDJ0WUiFXB+HZUaiahp3cD16dCJ5"),
    (75, 216, 10, 12, "AkSjCReIDBGFDy6FEUuIF0qLIziDJCWQKhFsK0KkLTt1MT96MjaSNjN3OT59OyWRQzGMSxSITS57WSOMWyqGYyN6ZBKBbDSF"),
    (75, 216, 10, 12, "ASV5BCl6CUKFDReLESR6Ej+LEyxsGT6TGjORJhGBKROQKj2DNjuOPi99QUWERyd6SCmGS0uYTiRtUjaRWxKBYD+HZUqecC9ydDaG"),
    (60, 150, 10, 12, "Bxh6Eyh8GiaCGxB8HDV6HR2OHip5JCSJKUqEKzWMLCF7Ljh4MECXNTd6NxuEPTl2PyKESzxzVUaCXyCSZCSJZhiBZyR8akmjayB2ciGT"),
]


def kind(make):
    KINDS[make.__name__] = make
    return make


def most_similar(quality):
    kept = math.sqrt(quality / 100)
    return int(31 * (1 - kept) + kept + 0.5)


def shown(frames, quality):
    """What Shown::show of crates/video-export/src/webp_loop.rs passes on: blocks of 8 x 8 that hardly changed stay as they were."""
    out = [frames[0].copy()]
    for drawn in frames[1:]:
        old, new = out[-1].astype(np.int32), drawn.astype(np.int32)
        differs = (old[..., 3] != new[..., 3]) | (np.abs(old[..., :3] - new[..., :3]) * new[..., 3:] > most_similar(quality) * 255).any(-1)
        now = out[-1].copy()
        if differs.any():
            ys, xs = np.nonzero(differs)
            top, bottom, left, right = ys.min(), ys.max() + 1, xs.min(), xs.max() + 1
            for y in range(top // 8 * 8, bottom, 8):
                for x in range(left // 8 * 8, right, 8):
                    if differs[y:y + 8, x:x + 8].any():
                        a, b, c, d = max(y, top), min(y + 8, bottom), max(x, left), min(x + 8, right)
                        now[a:b, c:d] = drawn[a:b, c:d]
        out.append(now)
    return out


def flat(r, w, h): return np.full((h, w, 3), r.integers(0, 256, 3), np.uint8)


def gradient(r, w, h):
    a, b, c = r.integers(0, 256, (3, 3)).astype(np.float64)
    y, x = np.mgrid[0:h, 0:w]
    return np.clip(a + (b - a) * (x / max(w - 1, 1))[..., None] + (c - a) * (y / max(h - 1, 1))[..., None], 0, 255).astype(np.uint8)


def noise(r, w, h): return r.integers(0, 256, (h, w, 3), np.uint8)


def grain(r, w, h):
    much = r.choice([3, 10, 30, 80])
    return np.clip(gradient(r, w, h).astype(np.int32) + r.integers(-much, much + 1, (h, w, 3)), 0, 255).astype(np.uint8)


def waves(r, w, h):
    y, x = np.mgrid[0:h, 0:w].astype(np.float64)
    out = np.zeros((h, w, 3))
    for _ in range(r.integers(1, 5)): out += np.sin(x * r.uniform(-1, 1) + y * r.uniform(-1, 1) + r.uniform(0, 6))[..., None] * r.uniform(10, 70, 3)
    return np.clip(out + r.uniform(60, 190, 3), 0, 255).astype(np.uint8)


def text(r, w, h):
    """Rows of strokes one or two pixels wide, as letters make them."""
    out = np.full((h, w, 3), r.choice([0, 18, 32, 240, 255]), np.uint8)
    ink = np.where(out[0, 0] > 128, r.integers(0, 90, 3), r.integers(170, 256, 3)).astype(np.uint8)
    y = int(r.integers(0, 6))
    while y < h:
        x, tall = int(r.integers(0, 8)), int(r.integers(5, 14))
        while x < w:
            for _ in range(r.integers(1, 4)):
                if r.random() < 0.5: out[y:y + tall, x + r.integers(0, 5):][:, :r.integers(1, 3)] = ink
                else: out[y + r.integers(0, tall):, x:][:1, :r.integers(2, 7)] = (ink.astype(int) + out[0, 0]) // 2 if r.random() < 0.3 else ink
            x += int(r.integers(4, 10)) + (6 if r.random() < 0.15 else 0)
        y += tall + int(r.integers(2, 9))
    return out


def loud(r, w, h):
    """Squares of the strongest colours there are."""
    size = int(r.choice([1, 2, 3, 4, 8, 13, 16]))
    colours = np.array([[a, b, c] for a in (0, 255) for b in (0, 255) for c in (0, 255)], np.uint8)
    return colours[r.integers(0, 8, (h // size + 1, w // size + 1))].repeat(size, 0).repeat(size, 1)[:h, :w]


def stripes(r, w, h):
    """Edges of one angle, which are what the ten modes of the 4 x 4 blocks predict; another angle in each square."""
    size, y, x = int(r.choice([4, 8, 16, 32])), *np.mgrid[0:h, 0:w]
    a, b = r.integers(-3, 4, (2, h // size + 1, w // size + 1))
    a, b = (v.repeat(size, 0).repeat(size, 1)[:h, :w] for v in (a, b))
    on = (x * a + y * b) // int(r.integers(2, 7)) % 2
    dark, light = r.integers(0, 256, (2, 3))
    return np.where(on[..., None], dark, light).astype(np.uint8)


def lines(r, w, h):
    """Every row the same, or every column, with small steps: 16 x 16 modes hit it exactly and leave blocks without a level."""
    n = w if r.random() < 0.5 else h
    line = np.clip(r.integers(30, 220, 3) + np.cumsum(r.integers(-6, 7, (n, 3)) * (r.random((n, 1)) < r.choice([0.1, 0.5, 1])), 0), 0, 255).astype(np.uint8)
    return np.broadcast_to(line[None] if n == w else line[:, None], (h, w, 3)).copy()


def page(r, w, h):
    """Boxes with borders, bars and text: a dashboard."""
    out = flat(r, w, h) // 6
    for _ in range(r.integers(2, 9)):
        x, y, a, b = int(r.integers(0, w)), int(r.integers(0, h)), int(r.integers(3, 90)), int(r.integers(3, 60))
        part = out[y:y + b, x:x + a]
        part[:] = r.integers(20, 70, 3)
        if r.random() < 0.6 and part.size: part[1:-1, 1:-1] = [text, gradient, waves][r.integers(0, 3)](r, part.shape[1], part.shape[0])[1:-1, 1:-1] // 2
        else:
            for i in range(0, part.shape[1], 6): part[-int(r.integers(1, 40)):, i:i + 4] = r.integers(80, 256, 3)
    return out


def costly(r, w, h, step=4):
    """A picture whose best description takes the dearest modes: the 4 x 4 blocks go on from their neighbours down-right and down-left by
    turns, each with a small change that quantizers of `step` hit exactly. From 21,400 macroblocks on their modes don't fit partition 0. The
    blocks of one wave need nothing of each other. At the end the grey is looked up that becomes each luma."""
    across, down = (w + 15) // 16 * 4, (h + 15) // 16 * 4
    p = np.zeros((down * 4 + 1, across * 4 + 5), np.int32)
    p[0], p[1:, 0] = 127, 129
    def two(a, b): return (a + b + 1) >> 1
    def three(a, b, c): return (a + 2 * b + c + 2) >> 2
    def back(v):
        """One half of the decoder's inverse transform, over the axis of four."""
        a, b = v[0] + v[2], v[0] - v[2]
        c, d = (v[1] * 35468 >> 16) - (v[3] * 20091 >> 16) - v[3], (v[1] * 20091 >> 16) + v[1] + (v[3] * 35468 >> 16)
        return np.stack([a + d, b + c, b - c, a - d])
    for wave in range(across + 2 * down):
        y = np.arange(max(0, (wave - across + 2) // 2), min(down, wave // 2 + 1))
        x = wave - 2 * y
        inside = (x >= 0) & (x < across)
        x, y = x[inside], y[inside]
        if not len(x): continue
        py, px, many = y * 4 + 1, x * 4 + 1, len(x)
        X, A, B, C, D = (p[py - 1, px + i] for i in range(-1, 4))
        above = np.where(x % 4 == 3, y // 4 * 16, py - 1)
        E, F, G, H = (p[above, np.where(x == across - 1, px + 3, px + 4 + i)] for i in range(4))
        I, J, K = (p[py + i, px - 1] for i in range(3))
        right = [[two(X, A), two(A, B), two(B, C), two(C, D)], [three(I, X, A), three(X, A, B), three(A, B, C), three(B, C, D)]]
        right += [[three(J, I, X), *right[0][:3]], [three(K, J, I), *right[1][:3]]]
        line = [three(A, B, C), three(B, C, D), three(C, D, E), three(D, E, F), three(E, F, G), three(F, G, H), three(G, H, H)]
        guess = np.where((x + y) % 2 == 0, np.array(right), np.array([[line[i + j] for i in range(4)] for j in range(4)]))
        change = np.zeros((16, many), np.int64)
        for _ in range(2): change[r.integers(0, 16, many), np.arange(many)] = r.integers(10, 30, many) * r.choice([-step, step], many)
        change[0] = np.abs(change[0]) * np.sign(128 - guess.mean((0, 1))).astype(np.int64)
        half = back(change.reshape(4, 4, many)).transpose(1, 0, 2)
        half[0] += 4
        block = np.clip(guess + (back(half).transpose(1, 0, 2) >> 3), 17, 234)
        for j in range(4):
            for i in range(4): p[py + j, px + i] = block[j, i]
    grey = np.arange(256)
    found = np.zeros(256, np.uint8)
    found[(56318 * grey + (1 << 15) + (16 << 16)) >> 16] = grey
    return found[p[1:h + 1, 1:w + 1]][..., None].repeat(3, 2)


PICTURES = [flat, gradient, noise, grain, waves, text, loud, stripes, lines, page]


def picture(r, w, h, among=PICTURES): return among[r.integers(0, len(among))](r, w, h)


def opaque(r, w, h): return np.full((h, w), 255, np.uint8)


def even(r, w, h): return np.full((h, w), r.choice([0, 1, 60, 127, 128, 200, 254]), np.uint8)


def holes(r, w, h):
    out = opaque(r, w, h)
    for _ in range(r.integers(1, 6)): cut(out, r)[:] = r.choice([0, 0, 0, 128, int(r.integers(1, 255))])
    return out


def soft(r, w, h):
    y, x = np.mgrid[0:h, 0:w]
    return np.clip(r.uniform(0, 400) - np.hypot(x - r.uniform(0, w), y - r.uniform(0, h)) * r.uniform(0.3, 9), 0, 255).astype(np.uint8)


def levels(r, w, h):
    """Few or many different values, in squares or as noise: the packer of the alpha plane picks its ways by their number."""
    size, many = int(r.choice([1, 1, 2, 5, 8])), int(r.choice([2, 3, 4, 5, 15, 16, 17, 18, 40, 190, 194, 256]))
    values = r.choice(256, many, replace=False).astype(np.uint8)
    return values[r.integers(0, many, (h // size + 1, w // size + 1))].repeat(size, 0).repeat(size, 1)[:h, :w]


def steps(r, w, h):
    """A slope of exactly so many values, near the counts at which the packer changes its mind."""
    many, (y, x) = int(r.choice([2, 4, 15, 16, 17, 18, 60, 191, 192, 193, 256])), np.mgrid[0:h, 0:w]
    values = np.sort(r.choice(256, many, replace=False)).astype(np.uint8)
    a, b = r.uniform(0, 1, 2) * (r.random(2) < 0.7)
    place = x * a + y * b + (x * y / 40 if r.random() < 0.3 else 0) + r.random((h, w)) * r.choice([0, 0, 1])
    return values[place.astype(int) % many if r.random() < 0.5 else (place / (place.max() + 1e-9) * (many - 0.01)).astype(int)]


def repeats(r, w, h):
    """Copies of earlier stretches with some faults: long matches at many distances."""
    many, period = int(r.choice([2, 3, 5, 17, 120])), int(r.choice([10, 60, 300]))
    values = r.choice(256, many, replace=False).astype(np.uint8)
    line = np.empty(w * h, np.uint8)
    at = min(period, w * h)
    line[:at] = values[(r.random(at) ** 4 * many).astype(int)]
    while at < w * h:
        far = int(r.integers(1, min(at, int(r.choice([50, 1000, 100000]))) + 1)) if r.random() < 0.7 else min(at, max(1, w * int(r.integers(1, 4)) + int(r.integers(-3, 4))))
        long = min(w * h - at, int(r.choice([5, 40, 600, 4000])), 10 * far)
        line[at:at + long] = np.resize(line[at - far:at], long)
        at += long
        if at < w * h: line[at] = values[r.integers(0, many)]; at += 1
    return line.reshape(h, w)


def ramps(r, w, h):
    y, x = np.mgrid[0:h, 0:w]
    return ((x * int(r.integers(-3, 4)) + y * int(r.integers(-3, 4)) + r.integers(0, int(r.choice([1, 2, 4, 8, 16, 40])), (h, w))) & 255).astype(np.uint8)


def squares(r, w, h):
    """Squares that show or not, by chance or in rows and columns, as blocks that stay between others that change make them."""
    size, way = int(r.choice([8, 8, int(r.integers(1, 9))])), int(r.integers(0, 6))
    y, x = np.mgrid[0:h // size + 1, 0:w // size + 1]
    a, b = r.integers(1, 10, 2)
    on = [x % a == 0, y % b == 0, (x % a == 0) | (y % b == 0)][way] ^ (r.random(x.shape) < r.choice([0, 0.02, 0.05])) if way < 3 else r.random(x.shape) < r.uniform(0.05, 0.95)
    return (on * np.uint8(255)).repeat(size, 0).repeat(size, 1)[:h, :w]


def pairs(line, across):
    """A plane of sixteen values, which the packer joins by twos: it sees these bytes, `across` in a row."""
    line = np.resize(line, -(-len(line) // across) * across).reshape(-1, across)
    return (240 + np.stack([line & 15, line >> 4], -1)).reshape(len(line), -1).astype(np.uint8)


def nearly(r):
    """A stretch comes back whose nearest copy ends after 255 bytes, one short of what is long enough to stop looking, and a longer one lies
    further back. The copy between them lacks only the first byte: else the matches behind it would reach to the front."""
    s, long = r.integers(0, 256, 400), int(r.integers(260, 335))
    def some(n): return r.integers(0, 256, n)
    return np.concatenate([some(int(r.integers(5, 60))), s[:long], some(5), s[:255], s[255:256] ^ 2, some(5), s[:1] ^ 4, s[1:long], some(5), s[:long], some(20)])


def patchwork(r, many):
    """Copies of every length from everywhere, with few new bytes between them: many copies are open at once."""
    line, at, bytes_used, longest = np.zeros(many, np.int64), 0, int(r.choice([5, 20, 256])), int(r.choice([60, 200]))
    while at < many:
        if at < 4 or r.random() < 0.25:
            line[at] = r.integers(0, bytes_used)
            at += 1
            continue
        far = int(r.integers(1, 1 + (at if r.random() < 0.5 else min(at, 60))))
        long = min(int(r.integers(2, 2 + longest)), many - at)
        line[at:at + long] = np.resize(line[at - far:at], long)
        at += long
    return line


ALPHAS = [opaque, even, holes, soft, levels, ramps, steps, steps, repeats]


def alpha(r, w, h, among=ALPHAS[1:]): return among[r.integers(0, len(among))](r, w, h)


def cut(plane, r, small=False):
    """Some rectangle of a plane, to write into."""
    h, w = plane.shape[:2]
    x, y = int(r.integers(0, w)), int(r.integers(0, h))
    a, b = (int(r.integers(1, 1 + min(n, 9 if small else n))) for n in (w, h))
    return plane[y:y + b, x:x + a]


def rgba(colour, a=255):
    out = np.empty((*colour.shape[:2], 4), np.uint8)
    out[..., :3], out[..., 3] = colour, a
    return out


def size(r, most=(400, 300), least=1):
    """More small ones than large ones, often one off a multiple of 16."""
    def side(top):
        n = int(math.exp(r.uniform(math.log(least), math.log(top + 1))))
        if n > 12 and r.random() < 0.4: n = n // 16 * 16 + int(r.integers(-1, 2))
        return max(least, min(top, n))
    return side(most[0]), side(most[1])


class Out:
    """The folder of a set. No film is written twice: a case must keep the film it was made with."""

    def __init__(self, folder):
        self.folder, self.lines, self.names = folder, [], set()
        (folder / "films").mkdir(parents=True, exist_ok=True)

    def film(self, name, frames, step=40, end=None, times=None, sizes=None):
        """Writes the frames as what changed since the one before, in at most four bands."""
        h, w = frames[0].shape[:2] if len(frames) else sizes[::-1]
        times = [i * step for i in range(len(frames))] if times is None else times
        data = [struct.pack("<IIIi", w, h, len(frames), (times[-1] + step if times else 0) if end is None else end)]
        before = np.zeros((h, w, 4), np.uint8) if len(frames) else None
        for at, frame in zip(times, frames):
            patches, differs = [], (frame != before).any(-1)
            rows = np.nonzero(differs.any(1))[0]
            for band in np.array_split(rows, 4) if len(rows) > 32 else [rows]:
                if not len(band): continue
                top, bottom = int(band[0]), int(band[-1]) + 1
                xs = np.nonzero(differs[top:bottom].any(0))[0]
                left, right = int(xs[0]), int(xs[-1]) + 1
                part = frame[top:bottom, left:right]
                filled = bool((part == part[0, 0]).all())
                patches.append(struct.pack("<IIIII", left, top, right - left, bottom - top, filled) + (part[0, 0] if filled else part).tobytes())
            data += [struct.pack("<iI", at, len(patches)), *patches]
            before = frame
        if name in self.names:
            sys.exit(f"two films have the name {name}")
        self.names.add(name)
        (self.folder / "films" / f"{name}.film").write_bytes(b"".join(data))
        return f"films/{name}.film"

    def case(self, name, quality, path, frame_bytes=None, cut=0):
        self.lines.append(f"{name}\tquality={quality:.9g}{f',size={frame_bytes}' if frame_bytes is not None else ''}{f',cut={cut}' if cut else ''}\t{path}")


def any_quality(r): return r.choice(QUALITIES) if r.random() < 0.6 else r.choice([0, 1, 5, 12.5, 25, 33.5, 50, 65, 80, 95, 97, 98, 99, 100])


@kind
def tiny(r, out):
    """Every size from 1 x 1 to 18 x 18 once with any content."""
    for w in range(1, 19):
        for h in range(1, 19):
            if w > 5 and h > 5 and (w + h) % 3: continue
            frames = [rgba(picture(r, w, h), alpha(r, w, h) if r.random() < 0.3 else 255) for _ in range(r.integers(1, 4))]
            out.case("tiny", any_quality(r), out.film(f"tiny-{w}x{h}", frames))


@kind
def still(r, out):
    """One picture is left in the end. If its outermost rows and columns are clear, the library decodes its own frame, packs the whole canvas
    again and keeps the smaller file; else the frame fills the canvas and becomes a file without an animation. The qualities reach every
    strength of the loop filter, which treats edges otherwise from 15 and from 40 on."""
    for i in range(420):
        w, h = size(r, least=6) if i % 4 else size(r, (40, 40), 6)
        colour, a = picture(r, w, h), alpha(r, w, h) if r.random() < 0.5 else 255
        frame = rgba(colour, a)
        if i % 3:
            inner = cut(frame, r) if i % 3 == 1 else frame[r.integers(0, 3):h - r.integers(0, 2), r.integers(0, 2):w - r.integers(0, 3)]
            kept = rgba(picture(r, inner.shape[1], inner.shape[0], [*PICTURES, lines, lines, gradient]), 255 if r.random() < 0.8 or not inner.size else alpha(r, inner.shape[1], inner.shape[0]))
            frame[...] = 0
            inner[:] = kept
        quality = any_quality(r) if r.random() < 0.4 else round(r.uniform(31, 37), 1) if r.random() < 0.2 else round(r.uniform(0, 100), 1)
        path = out.film(f"still-{i}", [frame] * int(r.choice([1, 1, 2, 5])))
        out.case("still", quality, path)
        if i % 4 == 0: out.case("still", quality, path, int(r.integers(20, 3000)))


@kind
def boxes(r, out):
    """A few boxes move over a picture that stays."""
    for i in range(130):
        w, h = size(r, least=9)
        ground = rgba(picture(r, w, h))
        moving = []
        for _ in range(r.integers(1, 4)):
            a, b = int(r.integers(1, 1 + min(w, 70))), int(r.integers(1, 1 + min(h, 50)))
            moving.append((rgba(picture(r, a, b)), r.uniform(-a, w), r.uniform(-b, h), r.uniform(-9, 9), r.uniform(-7, 7)))
        frames = []
        for n in range(int(r.choice([2, 3, 5, 8, 12, 30], p=[.25, .3, .2, .13, .1, .02]))):
            frame = ground.copy()
            for box, x, y, dx, dy in moving:
                left, top = int(x + dx * n), int(y + dy * n)
                l, t, rr, b = max(left, 0), max(top, 0), min(left + box.shape[1], w), min(top + box.shape[0], h)
                if l < rr and t < b: frame[t:b, l:rr] = box[t - top:b - top, l - left:rr - left]
            frames.append(frame)
        quality = any_quality(r)
        if r.random() < 0.6: frames = shown(frames, quality)
        out.case("boxes", quality, out.film(f"boxes-{i}", frames))


@kind
def pixel(r, out):
    """Single pixels change: rectangles of 1 x 1, 1 x N and at the last row and column."""
    for i in range(70):
        w, h = size(r, (120, 90))
        frame = rgba(picture(r, w, h), alpha(r, w, h) if i % 4 == 0 else 255)
        frames = [frame]
        for n in range(r.integers(1, 6)):
            frame = frame.copy()
            x, y = (int(r.choice([0, 1, n - 1, int(r.integers(0, n))])) for n in (w, h))
            x, y = min(x, w - 1), min(y, h - 1)
            if r.random() < 0.7: frame[y, x, :3] ^= np.uint8(r.choice([1, 64, 128, 255]))
            elif r.random() < 0.5: frame[y] ^= np.array([128, 128, 128, 0], np.uint8)
            else: frame[y, x, 3] ^= 255
            frames.append(frame)
        out.case("pixel", any_quality(r), out.film(f"pixel-{i}", frames))


@kind
def limit(r, out):
    """Blocks change by just as much as counts as similar, by one less and by one more, some of them translucent."""
    for i in range(90):
        quality = any_quality(r)
        most, w, h = most_similar(quality), int(r.integers(9, 130)), int(r.integers(9, 100))
        a = np.uint8(255) if i % 3 else alpha(r, w, h, [even, soft, levels])
        frames = [rgba(np.clip(picture(r, w, h), 40, 210), a)]
        for _ in range(r.integers(1, 5)):
            frame = frames[-1].astype(np.int32)
            for y in range(0, h, 8):
                for x in range(0, w, 8):
                    way = r.random()
                    if way < 0.35: continue
                    by = most + int(r.integers(-1, 2))
                    if way < 0.6: frame[y:y + 8, x:x + 8, r.integers(0, 3)] += by * int(r.choice([-1, 1]))
                    elif way < 0.8: frame[min(y + int(r.integers(0, 8)), h - 1), min(x + int(r.integers(0, 8)), w - 1), :3] += by
                    elif way < 0.9: frame[y:y + 8, x:x + 8, :3] += r.integers(-most, most + 1, frame[y:y + 8, x:x + 8, :3].shape)
                    else: frame[y:y + 8, x:x + 8, :3] += int(r.integers(-90, 90))
            frames.append(np.clip(frame, 0, 255).astype(np.uint8))
        if i % 2: frames = shown(frames, quality)
        out.case("limit", quality, out.film(f"limit-{i}", frames))


@kind
def clear(r, out):
    """Translucent and fully transparent pictures; what comes and goes makes the library dispose to the background."""
    for i in range(120):
        w, h = size(r, (250, 200), 2)
        frames = []
        ground = np.zeros((h, w, 4), np.uint8) if r.random() < 0.7 else rgba(picture(r, w, h), alpha(r, w, h))
        if r.random() < 0.2: ground[..., :3] = noise(r, w, h)
        for n in range(r.integers(2, 7)):
            frame = ground.copy()
            if r.random() < 0.85:
                part = cut(frame, r, r.random() < 0.3)
                part[:] = rgba(picture(r, part.shape[1], part.shape[0]), alpha(r, part.shape[1], part.shape[0], ALPHAS))
            frames.append(frame if r.random() < 0.9 or not frames else frames[-1])
        out.case("clear", any_quality(r), out.film(f"clear-{i}", frames))


@kind
def packed(r, out):
    """Alpha planes of every sort, for the lossless packer. From 129 squares of 32 x 32 on it first throws similar histograms together."""
    for i in range(400):
        w, h = size(r, (400, 300) if i % 2 else (60, 60), 1 if i % 5 else 50)
        frames = [rgba(picture(r, w, h, [flat, gradient, grain, text]), alpha(r, w, h)) for _ in range(r.integers(1, 3))]
        if len(frames) == 1: frames.append(frames[0] ^ np.uint8(255))
        out.case("packed", any_quality(r), out.film(f"packed-{i}", frames))
    for i in range(40):
        w, h = int(r.integers(420, 1300)), int(r.integers(330, 700))
        plane = alpha(r, w, h, [levels, ramps, soft, holes, holes, steps, repeats])
        for _ in range(r.integers(0, 9)): part = cut(plane, r); part[:] = alpha(r, part.shape[1], part.shape[0], [levels, ramps, even])
        out.case("packed", r.choice(QUALITIES), out.film(f"packed-large-{i}", [rgba(flat(r, w, h), plane)]))


@kind
def limits(r, out):
    """Alpha planes at the packer's own limits: 126 to 130 squares of 32 x 32, repeats of more than 4,095 pixels, and more than 65,535 pixels of
    one value."""
    for i, (across, down) in enumerate([(16, 8), (128, 1), (8, 16), (43, 3), (32, 4), (127, 1), (14, 9), (13, 10)] * 4):
        w, h = across * 32 - int(r.integers(0, 31)), down * 32 - int(r.integers(0, 31))
        plane = alpha(r, w, h, [levels, ramps, steps])
        for _ in range(r.integers(1, 9)): part = cut(plane, r); part[:] = alpha(r, part.shape[1], part.shape[0], [levels, ramps, even])
        out.case("limits", any_quality(r), out.film(f"limits-tiles-{i}", [rgba(flat(r, w, h), plane)]))
    for i in range(40):
        w, h, many = int(r.integers(90, 700)), int(r.integers(100, 400)), int(r.choice([17, 30, 200]))
        line = r.choice(256, many, replace=False).astype(np.uint8)[(r.random(w * h) ** 4 * many).astype(int)]
        at = int(r.integers(200, 9000))
        while at < w * h:
            far, long = int(r.integers(2, at + 1)), int(r.integers(3000, 14000))
            line[at:at + long] = np.resize(line[at - far:at], long)[:w * h - at]
            at += long + int(r.integers(1, 40))
        out.case("limits", any_quality(r), out.film(f"limits-repeats-{i}", [rgba(flat(r, w, h), line.reshape(h, w))]))
    for i in range(8):
        w, h = int(r.integers(400, 900)), int(r.integers(300, 700))
        plane = np.where(r.random((h, w)) < r.choice([0.02, 0.1, 0.4]), alpha(r, w, h, [levels, ramps, steps]), 77).astype(np.uint8)
        out.case("limits", any_quality(r), out.film(f"limits-many-{i}", [rgba(flat(r, w, h), plane)]))


@kind
def busy(r, out):
    """Large pictures full of detail: the statistics of the levels are halved on the way, as in every full frame of a moving map."""
    for i, (w, h) in enumerate([(1600, 900), (1920, 1080), (1280, 1024), (2048, 640), (1700, 1100), (1500, 1500)]):
        colour = grain(r, w, h) if i % 2 else np.clip(waves(r, w, h).astype(np.int32) + r.integers(-25, 26, (h, w, 1)), 0, 255).astype(np.uint8)
        out.case("busy", [60, 75, 90, 97, 85, 40][i], out.film(f"busy-{i}", [rgba(colour)]))


@kind
def back(r, out):
    """Pictures come back: the second and third frame equal the first, or an earlier one, or only part of it."""
    for i in range(50):
        w, h = size(r, (200, 150))
        some = [rgba(picture(r, w, h)) for _ in range(3)]
        for frame in some[1:]:
            if r.random() < 0.6: keep = cut(frame, r); keep[:] = cut(some[0], r)[0, 0]
        out.case("back", any_quality(r), out.film(f"back-{i}", [some[n] for n in r.integers(0, 3, r.integers(3, 12))]))


@kind
def pauses(r, out):
    """Long still stretches, and what a frame's 24 bits of duration cannot hold."""
    most = 1 << 24
    a, b, c = (rgba(picture(r, 40, 30)) for _ in range(3))
    clear_first = a.copy(); clear_first[:, :20] = 0
    for i, (frames, times, end) in enumerate([
        ([a, a, b], [0, 1000, 5000], 6000), ([a] * 20 + [b] + [b] * 9, None, None), ([a, b], [0, most - 1], most), ([a, b], [0, most], most + 40),
        ([a, a, b], [0, most - 10, most + 30], most + 70), ([a, a, a, b], [0, most - 10, most, 2 * most - 20], 2 * most), ([a, b], [0, 40], 40 + most - 1), ([a, b], [0, 40], 40 + most),
        ([a, a], [0, most - 1], most + 5), ([a, a, a], [0, most - 1, most], most + 1), ([a, b, b, b, a], [0, 40, most, most + 100, 2 * most], 2 * most + 100),
        ([a], [0], most - 1), ([a], [0], most), ([a], [0], 0), ([a, b], [0, 40], 40), ([a, b, c], [5, 6, 7], 7), ([a], [70000], 70040), ([a, a, b], [0, 1, 2], 2),
        ([clear_first, a, a, c], [0, most - 5, most + 5, most + 50], most + 90), ([b, clear_first, clear_first, clear_first], [0, 40, most, 2 * most - 60], 3 * most - 70),
        ([a, b], [2 ** 31 - 90, 2 ** 31 - 50], 2 ** 31 - 1), ([a, a, a, a, b, c], [0, most // 2, most - 1, most + most // 2, 2 * most, 2 * most + 1], 3 * most),
    ]):
        path = out.film(f"pauses-{i}", frames, 40, end, times)
        for quality in (75, 33.5): out.case("pauses", quality, path)


@kind
def veiled(r, out):
    """Films that are opaque but for some pixels that never change, so that the planner must look at every alpha and may still blend. Blocks of
    8 x 8 stay, change by less than can be seen, by another amount in every pixel, or change a lot; and holes lie on the same grid, so that
    clear blocks follow each other, or one that shows, without a mixed one between them."""
    for i in range(140):
        quality, w, h = any_quality(r), int(r.integers(17, 200)), int(r.integers(17, 150))
        most, (y, x) = most_similar(quality), np.mgrid[0:h, 0:w] // 8
        frame = rgba(np.clip(picture(r, w, h), 40, 210))
        if i % 2: frame[..., 3] = r.choice([255, 255, 255, 0, 0, 128], (h // 8 + 1, w // 8 + 1))[y, x]
        frame[r.integers(0, h, 3), r.integers(0, w, 3), 3] = r.integers(0, 255, 3)
        film = [frame]
        for _ in range(r.integers(1, 5)):
            way = r.choice(4, (h // 8 + 1, w // 8 + 1), p=[.3, .45, .15, .1])[y, x][..., None]
            before, little = film[-1][..., :3].astype(np.int32), r.integers(-most, most + 1, (h, w, 3))
            colour = np.where(way == 1, before + little, np.where(way == 2, before + np.sign(little) * r.integers(most, most + 3), np.where(way == 3, before ^ 96, before)))
            frame = film[-1].copy()
            shows = frame[..., 3] == 255
            frame[shows, :3] = np.clip(colour, 0, 255).astype(np.uint8)[shows]
            if r.random() < 0.3: frame[(way[..., 0] == 3) & (frame[..., 3] == 0), 3] = 255
            film.append(frame)
        out.case("veiled", quality, out.film(f"veiled-{i}", film))


@kind
def moved(r, out):
    """Things move over a clear canvas, so that the rectangle before is cleared or not, and some stay so long that the library puts its one
    clear pixel in: that is then the rectangle before."""
    most = 1 << 24
    for i in range(60):
        w, h = int(r.integers(12, 120)), int(r.integers(12, 90))
        a, b = int(r.integers(2, w // 2 + 1)), int(r.integers(2, h // 2 + 1))
        thing, film = rgba(picture(r, a, b), alpha(r, a, b) if i % 3 == 0 else 255), []
        for _ in range(4):
            frame = np.zeros((h, w, 4), np.uint8)
            x, y = int(r.integers(0, w - a + 1)), int(r.integers(0, h - b + 1))
            frame[y:y + b, x:x + a] = thing
            film.append(frame)
        times = [0, 40, 80, 120] if i % 2 else [0, most - int(r.integers(1, 50)), most + 60, 2 * most + int(r.integers(0, 60))]
        out.case("moved", any_quality(r), out.film(f"moved-{i}", [film[0], film[int(r.integers(0, 2))], *film[2:]], 40, times[-1] + 40, times))


@kind
def sized(r, out):
    """A wanted size for each frame: small, large, out of reach on both sides, none at all in six passes."""
    for i in range(400):
        w, h = size(r, (400, 300) if i % 5 == 0 else (90, 70), 4) if i % 50 else (int(r.integers(500, 700)), int(r.integers(300, 420)))
        ground, a = picture(r, w, h), alpha(r, w, h) if r.random() < 0.15 else 255
        frames = [rgba(ground, a)]
        for _ in range(r.integers(1, 4)):
            frame = frames[-1].copy()
            part = cut(frame, r)
            part[..., :3] = picture(r, part.shape[1], part.shape[0])
            frames.append(frame)
        many = max(1, w * h // 60)
        wanted = {0: 1, 1: 2 ** 31 - 1, 2: 0, 3: 60, 4: 400}.get(int(r.integers(0, 12)), int(many * r.uniform(0.1, 9)))
        out.case("sized", r.choice(QUALITIES) if r.random() < 0.7 else any_quality(r), out.film(f"sized-{i}", frames), wanted)


@kind
def sharp(r, out):
    """The largest levels there are, and blocks of which only the averages differ, which make the loop filter stronger."""
    for i in range(80):
        w, h = size(r, (300, 200), 8)
        way, y, x = i % 4, *np.mgrid[0:h, 0:w]
        if way == 0: colour = loud(r, w, h)
        elif way == 1: colour = noise(r, w, h) // 128 * 255
        elif way == 2:
            cell = int(r.choice([4, 8, 16]))
            colour = (r.integers(0, 256, (h // cell + 1, w // cell + 1, 3)) if r.random() < 0.5 else (np.indices((h // cell + 1, w // cell + 1)).sum(0) % 2 * int(r.integers(20, 256)))[..., None].repeat(3, 2)).astype(np.uint8).repeat(cell, 0).repeat(cell, 1)[:h, :w]
        else: colour = np.where((x % 8 * int(r.integers(1, 5)) + y * int(r.integers(1, 5))) % 8 < 4, 0, 255).astype(np.uint8)[..., None].repeat(3, 2)
        colour = colour.astype(np.uint8)
        out.case("sharp", r.choice([0, 1, 2, 5, 10, 60, 90, 99, 100, 100]), out.film(f"sharp-{i}", [rgba(colour), rgba(np.roll(colour, 5, 1))]))


@kind
def large(r, out):
    """A few pictures of the sizes the app writes, long and thin ones, then pictures that blend, which have a large alpha plane of few values, and
    at last large ones of many values."""
    for i, (w, h, frames) in enumerate([(1280, 720, 3), (1920, 1080, 2), (1919, 1079, 1), (2560, 1440, 1), (4000, 9, 2), (7, 4000, 2), (16383, 5, 1), (3, 16383, 1), (800, 800, 4)]):
        ground = rgba(np.concatenate([page(r, w, h - h // 2), waves(r, w, h // 2)]) if h > 1 else page(r, w, h))
        film = [ground]
        for _ in range(frames - 1):
            frame = film[-1].copy()
            for _ in range(5):
                part = cut(frame[: h // 2 + 1], r, w > 1000)
                part[..., :3] = picture(r, part.shape[1], part.shape[0])
            film.append(frame)
        quality = QUALITIES[i % 3]
        path = out.film(f"large-{i}", shown(film, quality))
        out.case("large", quality, path)
        if i in (0, 8): out.case("large", quality, path, 30000)
    for w, h, quality in [(1920, 1080, 75), (2560, 1440, 60), (3840, 2160, 90)]:
        ground = rgba(page(r, w, h))
        film = [ground, ground.copy()]
        for _ in range(12):
            part = cut(film[1], r, r.random() < 0.7)
            part[:160, :240, :3] = picture(r, part.shape[1], part.shape[0])[:160, :240]
        out.case("large", quality, out.film(f"large-blend-{w}", shown(film, quality)))
    for w, h in [(1500, 1000), (2300, 1300), (16383, 20)]:
        y, x = np.mgrid[0:h, 0:w]
        plane = np.clip(300 - np.hypot(x - w / 3, y - h / 2) / 4 + r.integers(0, 2, (h, w)), 0, 255).astype(np.uint8)
        for _ in range(12): part = cut(plane, r); part[:300, :300] = alpha(r, part.shape[1], part.shape[0], [levels, ramps, holes])[:300, :300]
        out.case("large", 75, out.film(f"large-alpha-{w}", [rgba(flat(r, w, h), plane)]))


@kind
def partition(r, out):
    """More modes than partition 0 has room for: the library packs the picture again with a limit for each macroblock. In the third case the
    search for a size meets that before its last pass."""
    out.case("partition", 100, out.film("partition-4k", [rgba(costly(r, 3840, 2160))]))
    wide = out.film("partition-wide", [rgba(costly(r, 3840, 1440))])
    out.case("partition", 100, wide)
    out.case("partition", 97, wide, 2 ** 31 - 1)
    out.case("partition", 100, out.film("partition-below", [rgba(costly(r, 3000, 600))]))


@kind
def steady(r, out):
    """One macroblock again and again, past the place where the odds are worked out for the first time: the encoder takes over the answer for the
    macroblock before if nothing around it differs either. In every third row two of them change in a pixel that others see only above their own
    corner or beyond their own width. The strongest colours leave the same samples whatever the modes and levels were."""
    both, all_eight = np.array([[0] * 3, [255] * 3], np.uint8), np.array([[a, b, c] for a in (0, 255) for b in (0, 255) for c in (0, 255)], np.uint8)
    for i in range(100):
        down, film = int(r.integers(14, 17)), []
        for _ in range(8):
            size, among = [(16, None), (1, both), (8, both), (8, all_eight), (8, all_eight)][i % 5]
            one = stripes(r, 16, 16) if among is None else among[r.integers(0, len(among), (16 // size, 16 // size))].repeat(size, 0).repeat(size, 1)
            frame = np.tile(one, (down, 7, 1))
            for y in range(3, down, 3):
                for x in (1, 5): frame[y * 16 - 1, x * 16 + (15 if r.random() < 0.5 else int(r.integers(0, 4)))] ^= np.uint8(r.integers(2, 100))
            film.append(rgba(frame))
        out.case("steady", any_quality(r), out.film(f"steady-{i}", film))


@kind
def table(r, out):
    """The least quality of each of the 128 quantizers, and the numbers beside it."""
    def as_number(bits): return struct.unpack("<f", struct.pack("<I", bits))[0]
    def quantizer(quality):
        share = quality / 100
        return min(127, int(127 * (1 - (share * (2 / 3) if share < 0.75 else 2 * share - 1) ** (1 / 3))))
    colour = waves(r, 68, 52)
    colour[:20, :32], colour[16:, 40:] = text(r, 32, 20), loud(r, 28, 36)
    path, hundred = out.film("table", [rgba(colour)]), struct.unpack("<I", struct.pack("<f", 100))[0]
    for wanted in range(128):
        least = bisect_left(range(hundred), -wanted, key=lambda bits: -quantizer(as_number(bits)))
        for bits in range(max(0, least - 1), least + 2): out.case("table", as_number(bits), path)


@kind
def stretches(r, out):
    """Planes of alpha made of copies: small ones in which copies from anywhere and from the row above come to the same cost, a hundred to a film;
    copies just short of being long enough; and many open at once."""
    for i in range(50):
        w, h = int(r.integers(17, 40)), int(r.integers(17, 40))
        out.case("stretches", r.choice(QUALITIES), out.film(f"stretches-small-{i}", [rgba(flat(r, w, h), squares(r, w, h)) for _ in range(100)]))
    for i in range(250):
        across = int(r.integers(30, 120)) if i < 10 else int(r.integers(8, 108))
        plane = pairs(nearly(r) if i < 10 else patchwork(r, across * int(r.integers(8, 108))), across)
        out.case("stretches", r.choice(QUALITIES), out.film(f"stretches-{i}", [rgba(flat(r, *plane.shape[::-1]), plane)]))


@kind
def odds(r, out):
    """The odds are worked out anew and are the usual ones again, but the library keeps the costs that it made of the others: within a pass, or from
    one pass of a search to the next. Hardly any picture does that, and in fewer still a choice depends on it. These were found by changing
    marks on a grey picture as long as the odds came closer to it, then taking away every mark that wasn't needed. A mark is three bytes: the
    macroblock; 16 times its sort, and a block in it; by how much, 128 being nothing. Sort 1 is lighter or darker as a whole, 2 and 3 have
    stripes down or across in that one block, 4 is redder."""
    for i, (quality, wanted, across, down, marks) in enumerate(RETURNING):
        frame = np.full((down * 16, across * 16, 3), 120, np.uint8)
        for place, what, by in np.frombuffer(b64decode(marks), np.uint8).reshape(-1, 3).astype(int):
            sort, block, by = what >> 4, what & 15, by - 128
            whole = frame[place // across * 16:, place % across * 16:][:16, :16]
            one = whole[block // 4 * 4:, block % 4 * 4:][:4, :4]
            if sort == 1: whole[:] = 120 + by
            elif sort == 4: whole[..., 0] = 120 + by
            else:
                one[:] = 120 - by
                (one[:, 2:] if sort == 2 else one[2:])[:] = 120 + by
        out.case("odds", quality, out.film(f"odds-{i}", [rgba(frame)]), wanted)


@kind
def refused(r, out):
    """What must be refused, and with which words."""
    a, b = rgba(picture(r, 20, 12)), rgba(picture(r, 20, 12))
    two = out.film("refused-two", [a, b])
    for quality in (-1, 100.5, 101, 1e9, -0.001): out.case("refused", quality, two)
    for wanted in (2 ** 31, 2 ** 32 - 5): out.case("refused", 75, two, wanted)
    out.case("refused", 75, two, cut=4)
    for n, (frames, times, end) in enumerate([([a, b], [0, 0], 40), ([a, b], [40, 10], 80), ([a], [-1], 40), ([a], [-90], 40), ([a, b], [0, 40], 39), ([a, a], [0, 40], 39), ([a, b], [0, 40], -1)]):
        out.case("refused", 75, out.film(f"refused-{n}", frames, 40, end, times))
    for w, h in [(0, 0), (0, 5), (5, 0), (1, 1), (65536, 65536), (70000, 65000)]:
        nothing = out.film(f"refused-empty-{w}x{h}", [], sizes=(w, h))
        for quality in (75, 200): out.case("refused", quality, nothing)
    for w, h in [(16384, 3), (3, 16384), (20000, 2)]:
        full, corner = rgba(flat(r, w, h)), np.zeros((h, w, 4), np.uint8)
        corner[-2:, -2:] = 255
        out.case("refused", 75, out.film(f"refused-{w}x{h}", [full]))
        out.case("refused", 75, out.film(f"refused-{w}x{h}-corner", [corner, corner // 2]))
        out.case("refused", 75, out.film(f"refused-{w}x{h}-later", [corner, full]))


def x5(folder, out):
    """The 240 WebP cases of unit X5's comparison, whose answers came from the Rust app's own library. Their list is x5.tsv with the answers."""
    want = (folder / "encode.rust").read_text(encoding="utf-8").splitlines()
    told = []
    for line, answer in zip((folder / "encode.tsv").read_text(encoding="utf-8").splitlines(), want):
        name, options, path, _ = line.split("\t")
        if name != "webp": continue
        options = dict(part.split("=") for part in options.split(","))
        data = Path(path).read_bytes()
        w, h = struct.unpack("<II", data[:8])
        frame = np.frombuffer(data, np.uint8, offset=8).reshape(h, w, 4)
        film = [frame if n % 2 == 0 else frame[::-1, ::-1] for n in range(int(options["frames"]))]
        path = out.film(f"x5-{len(told)}", film, sizes=(w, h))
        out.case("x5", float(options["quality"]), path, int(options["size"]) if "size" in options else None)
        told.append(answer)
    (out.folder / "x5.rust").write_text("\n".join(told) + "\n", encoding="utf-8", newline="\n")


def frames_of(path):
    """The rendered frames of one scene, not copied."""
    data = np.memmap(path, np.uint8, "r")
    w, h, count = (int(n) for n in np.frombuffer(data[:12].tobytes(), "<u4"))
    return data[12:].reshape(count, h, w, 4)


def scenes(paths, out):
    """The first pictures of every scene as they are."""
    for path in paths:
        frames = list(frames_of(path)[:6])
        for quality in QUALITIES: out.case("scenes", quality, out.film(f"scenes-{path.stem}-{quality}", shown(frames, quality), 100))
        out.case("scenes", 75, out.film(f"scenes-{path.stem}-sized", shown(frames[:2], 75), 100), 40000)


def places_that_change(frames, r):
    """Up to 500 pixels (y, x) for each picture that are not the same in the next one: most of a real film stands still."""
    out = []
    for one, other in zip(frames[:-1], frames[1:]):
        ys, xs = np.nonzero((one[..., :3] != other[..., :3]).any(-1))
        some = r.integers(0, len(ys), 500) if len(ys) else []
        out.append(np.stack([ys[some], xs[some]], 1) if len(ys) else np.zeros((0, 2), int))
    return out


def alpha_of(r, colour):
    """Alpha for a cut: a disc, a soft disc, a colour of the picture as it is or in eight steps, or a disc of one other value."""
    h, w = colour.shape[:2]
    y, x = np.mgrid[0:h, 0:w]
    far, radius = np.abs(x - r.integers(0, w)) + np.abs(y - r.integers(0, h)), int(r.integers(1, w + h + 1))
    way = r.integers(0, 5)
    if way == 0: return np.where(far < radius, 255, 0).astype(np.uint8)
    if way == 1: return np.clip(255 - far * 255 // radius, 0, 255).astype(np.uint8)
    if way == 2: return colour[..., 1].copy()
    if way == 3: return (colour[..., 0] >> 5) * 36
    return np.where(far < radius, r.integers(0, 256), 255).astype(np.uint8)


def cuts(paths, r, out, count):
    """Windows of 1 x 1 to 640 x 400 into rendered frames, half of them at places that change. The window stands or drifts, the frames go on or
    stay; every third film is grainy and every third has an alpha plane, which the app never makes but the encoder must pack like C."""
    films = [(path.stem, frames_of(path)) for path in paths]
    changes = [places_that_change(frames, r) for _, frames in films]
    for i in range(count):
        which = int(r.integers(0, len(films)))
        (name, frames), changed = films[which], changes[which]
        down, across = frames.shape[1:3]
        w, h = size(r, (min(640, across), min(400, down)))
        first, pictures = int(r.integers(0, len(frames))), int(r.choice([1, 2, 3, 4, 8], p=[.2, .3, .25, .2, .05]))
        x, y = int(r.integers(0, across - w + 1)), int(r.integers(0, down - h + 1))
        if r.random() < 0.5 and first < len(changed) and len(changed[first]):
            at_y, at_x = changed[first][r.integers(0, len(changed[first]))]
            x, y = (int(np.clip(at - r.integers(0, side), 0, most - side)) for at, side, most in ((at_x, w, across), (at_y, h, down)))
        drifts, goes_on, grain = r.random() < 0.3, r.random() < 0.8, int(r.integers(1, 41)) if i % 3 == 1 else 0
        film = []
        for n in range(pictures):
            if drifts: x, y = (int(np.clip(at + r.integers(-4, 5), 0, most - side)) for at, side, most in ((x, w, across), (y, h, down)))
            colour = frames[(first + n * goes_on) % len(frames), y:y + h, x:x + w, :3].astype(np.int32)
            if grain: colour = np.clip(colour + r.integers(-grain, grain + 1, colour.shape), 0, 255)
            colour = colour.astype(np.uint8)
            film.append(rgba(colour, alpha_of(r, colour) if i % 3 == 2 else 255))
        quality = any_quality(r)
        if r.random() < 0.7: film = shown(film, quality)
        wanted = max(1, int(w * h / 60 * r.uniform(0.1, 9))) if r.random() < 0.3 else None
        out.case("cuts", quality, out.film(f"cuts-{i}-{name}", film), wanted)


def dice(seed, name):
    return np.random.default_rng([seed, int.from_bytes(hashlib.sha256(name.encode()).digest()[:4], "little")])


def in_a_checkout(folder):
    there = next(path for path in (folder, *folder.parents) if path.is_dir())
    return subprocess.run(["git", "-C", there, "rev-parse", "--show-toplevel"], capture_output=True).returncode == 0


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("kinds", nargs="*")
    parser.add_argument("--seed", type=int, default=8)
    parser.add_argument("--cuts", type=int, default=3000)
    parser.add_argument("--x5", type=Path)
    parser.add_argument("--frames", type=Path)
    given = parser.parse_args()
    folder = given.folder.resolve()
    if unknown := set(given.kinds) - set(KINDS):
        parser.error(f"no kind {', '.join(unknown)}; there are {', '.join(KINDS)}")
    if (given.x5 or given.frames) and (given.kinds or in_a_checkout(folder)):
        parser.error("films of the game's art are a set of their own, outside any checkout")
    out = Out(folder)
    if given.x5: x5(given.x5, out)
    if given.frames:
        paths = sorted(given.frames.glob("*.rgbx"))
        if not paths: parser.error(f"{given.frames} holds no .rgbx")
        scenes(paths, out)
        cuts(paths, dice(given.seed, "cuts"), out, given.cuts)
    if not given.x5 and not given.frames:
        for name in given.kinds or KINDS: KINDS[name](dice(given.seed, name), out)
    (out.folder / "cases.tsv").write_text("\n".join(out.lines) + "\n", encoding="utf-8", newline="\n")
    films = {line.split("\t")[2] for line in out.lines}
    for old in (out.folder / "films").iterdir():
        if f"films/{old.name}" not in films: old.unlink()
    print(f"{len(out.lines)} cases of {len(films)} films, {sum((out.folder / f).stat().st_size for f in films) / 1e6:.0f} MB")


if __name__ == "__main__":
    sys.exit(main())
