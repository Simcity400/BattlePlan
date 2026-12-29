"""How near a picture of our map is to the game's own screenshot of the same hour and camera (Python 3.11+ and numpy).

    python tools/picture_score.py GAME.png OURS.png --out SCORE.json

Ours is scaled up to the width of the screenshot, whose size it must then have. What the game draws over its map, the bars and
panels of a 2560x1440 or 3440x1440 window, is left out; another size is refused, because nobody has measured it there.

SCORE.json has the whole picture (`overall`) and 4 by 4 parts of it (`regions`). Each says how many pixels were compared, how far
they lie apart by channel and on average (`mae_channels`, `mae`, 0 to 255) and to the eye (`delta_e`, CIE 1976), and how alike
the structure is at full, half and quarter size (`ssim_levels`, 1 for equal). A part without a pixel to compare has null. The
figures judge nothing by themselves: they are for reading beside those of an earlier version. tools/smoke.ps1 asks for them.
"""
import argparse
import json
from pathlib import Path
import struct
import sys
import zlib

import numpy

# x, y, width and height of what the game draws over the map, by the size of its window.
GAME_UI = {
    (2560, 1440): ((0, 0, 2560, 100), (890, 100, 190, 66), (2440, 980, 120, 460), (1186, 1286, 216, 154)),
    (3440, 1440): ((0, 0, 3440, 100), (1990, 100, 276, 8), (3280, 100, 160, 16), (3345, 997, 95, 443), (1584, 1301, 200, 139)),
}
PARTS = 4
LEVELS = 3
WINDOW = 11
SIGMA = 1.5
CHANNELS = {2: 3, 6: 4}


class Refused(ValueError):
    """A picture that can't be compared."""


def chained(how, line, above, step):
    """A row of a PNG of the kinds 3 and 4, where a byte needs the finished one before it."""
    for at, byte in enumerate(line):
        left = line[at - step] if at >= step else 0
        over = above[at]
        if how == 3:
            guess = (left + over) >> 1
        else:
            corner = above[at - step] if at >= step else 0
            by_left, by_over, by_corner = abs(over - corner), abs(left - corner), abs(left + over - 2 * corner)
            guess = left if by_left <= by_over and by_left <= by_corner else over if by_over <= by_corner else corner
        line[at] = (byte + guess) & 255
    return line


def pixels(data):
    """The pixels of a PNG of 8 bits a channel, as rows, columns and red, green, blue."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise Refused("it is no PNG")
    at, packed, head = 8, [], None
    while at + 12 <= len(data):
        length, kind = struct.unpack_from(">I4s", data, at)
        if kind == b"IHDR" and length == 13:
            head = struct.unpack_from(">IIBBBBB", data, at + 8)
        elif kind == b"IDAT":
            packed.append(data[at + 8:at + 8 + length])
        at += 12 + length
    if head is None or head[2] != 8 or head[3] not in CHANNELS or head[6] or not head[0] or not head[1]:
        raise Refused("it is no PNG with 8 bits a channel in red, green and blue")
    wide, high, step = head[0], head[1], CHANNELS[head[3]]
    try:
        rows = numpy.frombuffer(zlib.decompress(b"".join(packed)), numpy.uint8)
    except zlib.error as error:
        raise Refused(f"its pixels are damaged: {error}") from None
    if len(rows) != high * (1 + wide * step):
        raise Refused(f"it has {len(rows)} bytes of pixels, which is not {wide}x{high}")
    rows = rows.reshape(high, 1 + wide * step)
    out, above = numpy.empty((high, wide * step), numpy.uint8), numpy.zeros(wide * step, numpy.uint8)
    for row in range(high):
        how, line = int(rows[row, 0]), rows[row, 1:]
        if how == 1:
            line = numpy.add.accumulate(line.reshape(wide, step), axis=0, dtype=numpy.uint8).reshape(-1)
        elif how == 2:
            line = line + above
        elif how in (3, 4):
            line = numpy.array(chained(how, line.tolist(), above.tolist(), step), numpy.uint8)
        elif how:
            raise Refused(f"row {row} is of the unknown kind {how}")
        out[row] = above = line
    return out.reshape(high, wide, step)[:, :, :3]


def opened(path):
    try:
        return pixels(Path(path).read_bytes())
    except Refused as why:
        raise Refused(f"{path}: {why}") from None


def scaled(picture, factor):
    """The picture `factor` times as large, each pixel worked out of the four around it."""
    if factor == 1:
        return picture
    high, wide = picture.shape[:2]

    def places(count):
        """For each new row or column: the old one before it, the one behind it, and how far it lies between them."""
        at = numpy.clip((numpy.arange(max(1, int(count * factor + 0.5))) + 0.5) / factor - 0.5, 0, count - 1)
        first = numpy.floor(at).astype(int)
        return first, numpy.minimum(first + 1, count - 1), at - first

    (top, bottom, down), (left, right, along) = places(high), places(wide)
    along, down = along[None, :, None], down[:, None, None]
    across = picture[:, left] * (1 - along) + picture[:, right] * along
    return numpy.floor(across[top] * (1 - down) + across[bottom] * down + 0.5).clip(0, 255).astype(numpy.uint8)


def lab(picture):
    """CIE L*a*b* of sRGB."""
    level = numpy.arange(256) / 255
    red, green, blue = numpy.moveaxis(numpy.where(level <= 0.04045, level / 12.92, ((level + 0.055) / 1.055) ** 2.4)[picture], 2, 0)

    def bent(t):
        return numpy.where(t > 216 / 24389, numpy.cbrt(t), 841 / 108 * t + 4 / 29)

    x = bent((0.4124564 * red + 0.3575761 * green + 0.1804375 * blue) / 0.950489)
    y = bent(0.2126729 * red + 0.7151522 * green + 0.0721750 * blue)
    z = bent((0.0193339 * red + 0.1191920 * green + 0.9503041 * blue) / 1.088840)
    return numpy.stack([116 * y - 16, 500 * (x - y), 200 * (y - z)], axis=2)


def slid(values, weights):
    """The weighted sum over each window of WINDOW by WINDOW that lies wholly inside."""
    for _ in range(2):
        rows = len(values) - WINDOW + 1
        values = sum(weight * values[at:at + rows] for at, weight in enumerate(weights)).T
    return values


def likeness(ours, theirs, counts):
    """Structural similarity (SSIM), the mean over every window whose pixels all count. None without such a window."""
    bell = numpy.exp(-((numpy.arange(WINDOW) - (WINDOW - 1) / 2) ** 2) / (2 * SIGMA ** 2))
    bell /= bell.sum()
    whole = slid(counts.astype(numpy.uint8), [1] * WINDOW) == WINDOW ** 2
    if not whole.any():
        return None
    a, b = slid(ours, bell), slid(theirs, bell)
    spread_a, spread_b, both = slid(ours * ours, bell) - a * a, slid(theirs * theirs, bell) - b * b, slid(ours * theirs, bell) - a * b
    c1, c2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    alike = (2 * a * b + c1) * (2 * both + c2) / ((a * a + b * b + c1) * (spread_a + spread_b + c2))
    return float(alike[whole].mean())


def halves(values, join):
    """Half as large: `join` makes one value of each four."""
    high, wide = (edge // 2 * 2 for edge in values.shape)
    return join([values[row:high:2, column:wide:2] for row in (0, 1) for column in (0, 1)])


def figures(apart, eye, greys, counts):
    """What the head of this file says of one part of the picture."""
    compared = int(counts.sum())
    channels = [float(value) for value in apart[counts].mean(axis=0)] if compared else [None] * 3
    seen = float(eye[counts].mean()) if compared else None
    levels = []
    for _ in range(LEVELS):
        levels.append(likeness(*greys, counts) if min(counts.shape) >= WINDOW else None)
        greys, counts = [halves(grey, lambda four: sum(four) / 4) for grey in greys], halves(counts, numpy.logical_and.reduce)
    return {"pixels": compared, "mae_channels": channels, "mae": sum(channels) / 3 if compared else None,
            "delta_e": seen, "ssim_levels": levels}


def score(game, ours, covered=()):
    """The figures of two pictures of one size. `covered`: rectangles that are left out."""
    if game.shape != ours.shape:
        raise Refused(f"the screenshot has {game.shape[1]}x{game.shape[0]} pixels and ours {ours.shape[1]}x{ours.shape[0]}")
    high, wide = game.shape[:2]
    if min(high, wide) < PARTS:
        raise Refused(f"{wide}x{high} pixels are too few for {PARTS} by {PARTS} parts")
    counts = numpy.ones((high, wide), bool)
    for x, y, width, height in covered:
        counts[y:y + height, x:x + width] = False
    apart = numpy.abs(game.astype(int) - ours.astype(int))
    eye = numpy.sqrt(((lab(game) - lab(ours)) ** 2).sum(axis=2))
    greys = [picture @ numpy.array([0.299, 0.587, 0.114]) for picture in (game, ours)]

    def part(top, bottom, left, right):
        cut = (slice(top, bottom), slice(left, right))
        return figures(apart[cut], eye[cut], [grey[cut] for grey in greys], counts[cut])

    regions = []
    for index in range(PARTS * PARTS):
        row, column = divmod(index, PARTS)
        top, bottom, left, right = (edge * at // PARTS for edge, at in ((high, row), (high, row + 1), (wide, column), (wide, column + 1)))
        regions.append({"index": index, "row": row, "column": column, "rect": {"x": left, "y": top, "width": right - left, "height": bottom - top},
                        "metrics": part(top, bottom, left, right)})
    return {"width": wide, "height": high, "columns": PARTS, "rows": PARTS, "excluded_pixels": int((~counts).sum()),
            "overall": part(0, high, 0, wide), "regions": regions}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    parser.add_argument("game", help="the game's screenshot")
    parser.add_argument("ours", help="our picture of the same hour and camera")
    parser.add_argument("--out", required=True, type=Path, help="the .json file to write")
    args = parser.parse_args(argv)
    try:
        game, ours = opened(args.game), opened(args.ours)
        size = (game.shape[1], game.shape[0])
        if size not in GAME_UI:
            known = " and ".join(f"{wide}x{high}" for wide, high in GAME_UI)
            raise Refused(f"the game's bars and panels are known for {known}; {args.game} has {size[0]}x{size[1]}")
        told = score(game, scaled(ours, size[0] / ours.shape[1]), GAME_UI[size])
    except (OSError, Refused) as why:
        print(f"picture_score: {why}", file=sys.stderr)
        return 2
    args.out.write_text(json.dumps(told, indent=2) + "\n", encoding="utf-8")
    whole = told["overall"]
    print(f"mae={whole['mae']:.4f} delta_e={whole['delta_e']:.4f} ssim={' '.join('n/a' if level is None else f'{level:.4f}' for level in whole['ssim_levels'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
