"""Whether two answers are the same, how much was compared, and where they first part (Python 3.11+).

Used by compare.py and e2e.py. An answer is a folder of files. Text (.txt, .tsv, .json, .jsonl, .csv) is compared line by
line and has to have the same bytes, a picture (.png) pixel by pixel, anything else byte by byte. A file that only one side
has is a difference, and so is an answer that holds nothing.

JSON often writes a whole answer as one line, so there each value counts as a line (`values`), and what is allowed to differ is
named by its place, like `result.gaps` or `result.rows[].hour`: it covers one value and never the thousands beside it.
"""
from dataclasses import dataclass, field
import fnmatch
import json
from pathlib import Path
import re
import struct
import zlib

import numpy

JSON = {".json", ".jsonl"}
TEXT = {".txt", ".tsv", ".csv", *JSON}
LINES = re.compile(rb"[^\n]*\n|[^\n]+")
TOKENS = re.compile(rb'"(?:[^"\\]++|\\.)*+"|[\[\]{},:]|[^\s"\[\]{},:]++|"')
EMPTY = re.compile(rb"\[\s*\]|\{\s*\}")
LINE_END = re.compile(rb"[ \t\r]*\n")
ESCAPED = re.compile(rb"\\.")
SHOWN = 400
VERSION = re.compile(r"\.or\d*$")
CHANCE = 0.001
STEPS = 2


@dataclass
class Found:
    """What a comparison looked at and what differed. `first` says where, with both sides."""
    compared: dict = field(default_factory=dict)
    differ: int = 0
    first: str = ""

    def add(self, unit, amount):
        self.compared[unit] = self.compared.get(unit, 0) + amount

    def part(self, amount, first):
        if amount:
            self.first = self.first or first
            self.differ += amount

    def join(self, other):
        for unit, amount in other.compared.items():
            self.add(unit, amount)
        self.part(other.differ, other.first)

    def __str__(self):
        amount = ", ".join(f"{amount:,} {unit}" for unit, amount in self.compared.items()) or "nothing"
        return f"{self.differ:,} differ of {amount}; first: {self.first}" if self.differ else f"0 differ of {amount}"


def cut(line):
    text = (line.decode("utf-8", "replace") if isinstance(line, bytes) else line).replace("\r", "\\r")
    return text if len(text) <= SHOWN else f"{text[:SHOWN]}... ({len(text)} characters)"


def around(ours, theirs):
    """Two long lines from shortly before the place where they part."""
    at = next((at for at, (one, other) in enumerate(zip(ours, theirs)) if one != other), min(len(ours), len(theirs)))
    start = max(0, at - 80)
    lead = "..." if start else ""
    return f"\n      ours   {lead}{cut(ours[start:])}\n      theirs {lead}{cut(theirs[start:])}"


@dataclass
class Value:
    """A piece of JSON: a plain value with its name and its comma, a row of a table, or a bracket. text[start:end] is the value."""
    text: bytes
    place: str
    kind: str
    start: int = 0
    end: int = 0


def values(held):
    """JSON taken apart: each value stands alone and knows its place, `rows[3].hour`. A bracket that opens or closes has the place
    of its list, and a text of several lines, like a table, is a list of its lines. Nothing is lost: the pieces together are
    the same bytes, so a space or a line end more is still a difference, and damaged JSON is taken apart as far as it goes."""
    pieces, stack = [], []
    start, last = 0, None

    def place():
        if not stack:
            return ""
        above, kind, at = stack[-1]
        return f"{above}[{at}]" if kind == b"[" else f"{above}.{at}" if above else str(at)

    def behind(at):
        ends = LINE_END.match(held, at)
        return ends.end() if ends else at

    def cut(end):
        nonlocal start, last
        if end > start:
            named, kind, one, other = last or (place(), "closes", start, start)
            pieces.append(Value(held[start:end], named, kind, one - start, other - start))
        start, last = end, None

    at = 0
    while token := TOKENS.search(held, at):
        what, here, at = token[0][:1], token.start(), token.end()
        if what == b",":
            at = behind(at)
            cut(at)
            if stack:
                stack[-1][2] = stack[-1][2] + 1 if stack[-1][1] == b"[" else None
        elif what in b"]}":
            if last:
                cut(min(behind(last[3]), here))
            last = (stack.pop()[0] if stack else "", "closes", here, at)
        elif what == b'"' and stack and stack[-1][1] == b"{" and stack[-1][2] is None:
            stack[-1][2] = token[0][1:-1].decode("utf-8", "replace")
        elif what != b":":
            if last:
                cut(min(behind(last[3]), here))
            if what in b"[{" and not (empty := EMPTY.match(held, here)):
                last = (place(), "opens", here, at)
                inside = [last[0], what, 0 if what == b"[" else None]
                at = behind(at)
                cut(at)
                stack.append(inside)
            elif what == b'"' and b"\\n" in token[0]:
                row, begin = 0, here + 1
                for one in ESCAPED.finditer(token[0]):
                    if one[0] == b"\\n":
                        last = (f"{place()}[{row}]", "row", begin, here + one.start())
                        row, begin = row + 1, here + one.end()
                        cut(begin)
                last = (f"{place()}[{row}]", "row", begin, at - 1) if begin < at - 1 else (place(), "closes", at - 1, at)
            else:
                at = empty.end() if what in b"[{" else at
                last = (place(), "value", here, at)
    cut(len(held))
    return pieces


class Rule:
    """One [[allowed]] entry of a unit's file (compare.py says what it holds), and how many lines or values it has covered."""

    def __init__(self, entry):
        self.entry, self.used, self.side, self.file = entry, 0, entry.get("side"), entry.get("file", "*")
        self.line = re.compile(entry["line"]) if "line" in entry else None
        self.at = re.compile(re.escape(entry["at"]).replace(r"\[\]", r"\[\d+\]")) if "at" in entry else None

    def fits(self, held):
        return self.line is None or bool(self.line.fullmatch(held.decode("utf-8", "replace")))

    def reach(self, pieces, at):
        """How many pieces from here on are the value that this names: one, or all of a list or an object if only one side has it."""
        first = pieces[at]
        if first.kind == "closes" or not self.at.fullmatch(first.place):
            return 0
        if first.kind != "opens":
            return int(self.fits(first.text[first.start:first.end]))
        end = next((end for end in range(at + 1, len(pieces)) if pieces[end].kind == "closes" and pieces[end].place == first.place), None)
        if self.side is None or end is None:
            return 0
        whole = b"".join([first.text[first.start:], *(piece.text for piece in pieces[at + 1:end]), pieces[end].text[:pieces[end].end]])
        return end + 1 - at if self.fits(whole) else 0


def compared_values(held, side, allowed):
    """The pieces of one side as (text, place). An allowed value leaves its name, its comma and its place; what only this side
    has goes with its comma."""
    pieces, kept, at = values(held), [], 0
    while at < len(pieces):
        piece = pieces[at]
        rule, many = next(((rule, many) for rule in allowed if rule.side in (None, side) and (many := rule.reach(pieces, at))), (None, 0))
        if rule is None:
            kept.append((piece.text, piece.place))
            at += 1
            continue
        rule.used += many
        at += many
        if rule.side is None:
            kept.append((piece.text[:piece.start] + b"(allowed)" + piece.text[piece.end:], piece.place))
        elif piece.kind == "row" and piece.text[piece.end:] == b"\\n":
            name, after = piece.text[:piece.start], pieces[at]
            pieces[at] = Value(name + after.text, after.place, after.kind, len(name) + after.start, len(name) + after.end)
        elif piece.kind == "row":
            kept.append((piece.text[:piece.start] + piece.text[piece.end:], piece.place))
        elif not pieces[at - 1].text.rstrip().endswith(b",") and kept and (before := kept[-1][0].rstrip()).endswith(b","):
            kept[-1] = (before[:-1] + kept[-1][0][len(before):], kept[-1][1])
    return kept


def text(ours, theirs, name, allowed=()):
    """Two texts line by line, or value by value if they are JSON. `allowed` are the rules of what may differ (`Rule`): a line that
    one of them matches whole is left out on both sides, and in JSON the value at the place it names. A line without its end is
    another line."""
    found, valued = Found(), Path(name).suffix in JSON
    unit = "bytes of JSON" if valued else "lines"
    allowed = [rule for rule in allowed if (rule.at is not None) == valued and fnmatch.fnmatchcase(name, rule.file)]
    if ours == theirs and not allowed:
        found.add(unit, len(ours) if valued else ours.count(b"\n") + (ours[-1:] not in (b"", b"\n")))
        return found
    sides = []
    for side, held in (("ours", ours), ("theirs", theirs)):
        if valued:
            sides.append(compared_values(held, side, allowed))
            continue
        sides.append([])
        for at, line in enumerate(LINES.findall(held)):
            rule = next((rule for rule in allowed if rule.fits(line.removesuffix(b"\n"))), None)
            if rule is None:
                sides[-1].append((line, f"line {at + 1}"))
            else:
                rule.used += 1
    left, right = sides
    found.add(unit, max(sum(len(line) for line, _ in side) if valued else len(side) for side in sides))
    parted = [at for at, (one, other) in enumerate(zip(left, right)) if one[0] != other[0]]
    if parted:
        (one, where), (other, _) = left[parted[0]], right[parted[0]]
        shown = [held.removesuffix(b"\n").decode("utf-8", "replace") for held in (one, other)]
        whose = "ours" if one.endswith(b"\n") else "theirs"
        found.part(len(parted), f"{name}: only {whose} has a line end after {where or 'the whole'}" if shown[0] == shown[1] else f"{name}, {where or 'the whole'}:{around(*shown)}")
    if len(left) != len(right):
        at = min(len(left), len(right))
        longer, whose = (left, "ours") if len(left) > len(right) else (right, "theirs")
        found.part(abs(len(left) - len(right)), f"{name}: only {whose} goes on at {longer[at][1] or 'the whole'}: {cut(longer[at][0].rstrip())}")
    return found


def raw(ours, theirs, name):
    found = Found()
    found.add("bytes", max(len(ours), len(theirs)))
    if ours == theirs:
        return found
    shared = min(len(ours), len(theirs))
    parted = numpy.flatnonzero(numpy.frombuffer(ours, numpy.uint8, shared) != numpy.frombuffer(theirs, numpy.uint8, shared))
    if len(parted):
        at = int(parted[0])
        found.part(len(parted), f"{name}, byte {at}: ours {ours[at:at + 16].hex(' ')}, theirs {theirs[at:at + 16].hex(' ')}")
    if len(ours) != len(theirs):
        found.part(abs(len(ours) - len(theirs)), f"{name}: ours has {len(ours)} bytes, theirs {len(theirs)}")
    return found


def pixels(png):
    """The texels of an 8-bit PNG as rows, columns and channels."""
    if png[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("this is no PNG")
    at, packed, shape = 8, [], None
    while at < len(png):
        size, kind = struct.unpack_from(">I4s", png, at)
        body = png[at + 8:at + 8 + size]
        if kind == b"IHDR":
            wide, high, depth, colour, _, _, lace = struct.unpack(">IIBBBBB", body)
            channels = {0: 1, 2: 3, 4: 2, 6: 4}.get(colour)
            if depth != 8 or lace or channels is None:
                raise ValueError(f"a PNG of {depth} bits, colour type {colour} and interlace {lace} is not read here")
            shape = (high, wide, channels)
        elif kind == b"IDAT":
            packed.append(body)
        at += 12 + size
    high, wide, channels = shape
    raw_rows = numpy.frombuffer(zlib.decompress(b"".join(packed)), numpy.uint8).reshape(high, 1 + wide * channels)
    out = numpy.zeros((high, wide * channels), numpy.uint8)
    above = numpy.zeros(wide * channels, numpy.uint8)
    for row in range(high):
        how, line = raw_rows[row, 0], raw_rows[row, 1:]
        if how == 0:
            above = line
        elif how == 1:
            above = numpy.add.accumulate(line.reshape(wide, channels), axis=0, dtype=numpy.uint8).reshape(-1)
        elif how == 2:
            above = line + above
        else:
            above = numpy.frombuffer(bytes(slow_row(int(how), line.tolist(), above.tolist(), channels)), numpy.uint8)
        out[row] = above
    return out.reshape(shape)


def slow_row(how, line, above, channels):
    """A row whose texels depend on the texel before them in a way no array step can do."""
    for at, step in enumerate(line):
        left = line[at - channels] if at >= channels else 0
        over = above[at]
        if how == 3:
            line[at] = (step + (left + over) // 2) & 255
            continue
        corner = above[at - channels] if at >= channels else 0
        guess = left + over - corner
        far_left, far_over, far_corner = abs(guess - left), abs(guess - over), abs(guess - corner)
        near = left if far_left <= far_over and far_left <= far_corner else over if far_over <= far_corner else corner
        line[at] = (step + near) & 255
    return line


def picture(ours, theirs, name, others=()):
    """Two pictures, texel by texel. If theirs has other versions, each texel of ours has to be that of one of them."""
    found = Found()
    left = pixels(ours)
    right = left if ours == theirs else pixels(theirs)
    found.add("pixels", max(left.shape[0] * left.shape[1], right.shape[0] * right.shape[1]))
    if left.shape != right.shape:
        found.part(1, f"{name}: ours is {left.shape[1]}x{left.shape[0]} with {left.shape[2]} channels, theirs {right.shape[1]}x{right.shape[0]} with {right.shape[2]}")
        return found
    parted = (left != right).any(axis=2)
    if others:
        versions = [pixels(other) for other in others]
        found.add("pixels with more versions", int(numpy.any([(right != version).any(axis=2) for version in versions], axis=0).sum()))
        for version in versions:
            parted &= (left != version).any(axis=2)
    if count := int(parted.sum()):
        y, x = (int(at) for at in numpy.argwhere(parted)[0])
        rows, columns = numpy.flatnonzero(parted.any(axis=1)), numpy.flatnonzero(parted.any(axis=0))
        found.part(count, f"{name}, {x},{y}: ours {left[y, x].tolist()}, theirs {right[y, x].tolist()}; "
                          f"all lie in {columns[0]},{rows[0]} to {columns[-1]},{rows[-1]}")
    return found


def marked(ours, theirs):
    """A picture that shows where two of the same size differ: theirs in faint grey, each differing pixel in red."""
    left, right = pixels(ours), pixels(theirs)
    if left.shape != right.shape:
        return None
    faint = (right[:, :, :3].mean(axis=2) // 4 + 160).astype(numpy.uint8)
    out = numpy.stack([faint, faint, faint], axis=2)
    out[(left != right).any(axis=2)] = (220, 0, 0)
    return png_of(out)


def png_of(texels):
    high, wide, channels = texels.shape
    rows = numpy.zeros((high, 1 + wide * channels), numpy.uint8)
    rows[:, 1:] = texels.reshape(high, wide * channels)
    chunk = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    head = struct.pack(">IIBBBBB", wide, high, 8, {1: 0, 3: 2, 4: 6}[channels], 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows.tobytes(), 6)) + chunk(b"IEND", b"")


def settled(first, second, most):
    """One picture out of two that a program at rest shows in turns: a rounding error can swing between two values for ever,
    and which one a picture catches is chance. Each texel takes the larger. None if more than `most` texels swing, or any by
    more than one step."""
    left, right = pixels(first), pixels(second)
    if left.shape != right.shape:
        return None
    apart = numpy.abs(left.astype(int) - right)
    return None if apart.max() > 1 or numpy.count_nonzero(apart.any(axis=2)) > most else png_of(numpy.maximum(left, right))


def changed(one, other):
    """Where two pictures of one size differ by more than the steps that chance explains."""
    return numpy.abs(one.astype(numpy.int16) - other).max(axis=2) > STEPS


def explained(one, other, places=()):
    """Whether rounding alone parts two pictures of the Rust program outside the places, [left, top, right, bottom] in texels,
    where it scales a small picture from one size or another."""
    if one.shape != other.shape:
        return False
    parted, far = (one != other).any(axis=2), changed(one, other)
    for left, top, right, bottom in places:
        parted[top:bottom, left:right] = far[top:bottom, left:right] = False
    return not far.any() and numpy.count_nonzero(parted) <= parted.size * CHANCE


def by_chance(one, other, name, chance):
    """Whether what parts two pictures of this name is known."""
    return bool(chance and chance.get("why")) and explained(one, other, [*chance.get("*", ()), *chance.get(name, ())])


def keep_versions(kept, again, number, chance=None):
    """Puts beside each picture in `kept` the one of a further run, if what parts them is known. A picture that differs in
    another way stays without, so that the comparison names it. Returns the files it wrote."""
    wrote = []
    for name, path in files(kept).items():
        other = Path(again) / name
        if path.suffix == ".png" and other.is_file():
            one, two = pixels(path.read_bytes()), pixels(other.read_bytes())
            if (one.shape != two.shape or (one != two).any()) and by_chance(one, two, name, chance):
                wrote.append(path.with_name(f"{path.name}.or{number}"))
                wrote[-1].write_bytes(other.read_bytes())
    return wrote


def unexplained(kept, chance=None):
    """The other versions beside the pictures in `kept` that this rule would not have kept."""
    found = []
    for name, path in files(kept).items():
        if VERSION.search(name):
            first = VERSION.sub("", name)
            if not by_chance(pixels((Path(kept) / first).read_bytes()), pixels(path.read_bytes()), first, chance):
                found.append(name)
    return found


def files(folder):
    return {path.relative_to(folder).as_posix(): path for path in sorted(Path(folder).rglob("*")) if path.is_file()}


def rules(entries):
    """What a parity file allows to differ, as `text` takes it."""
    return [Rule(entry) for entry in entries]


def folders(ours, theirs, allowed=(), diffs=None):
    """Compares two answers file by file. `diffs` is a folder for pictures of what differs. NAME.png.or1 and so on beside a
    picture of theirs are other versions that they showed as well."""
    found = Found()
    left, right = files(ours), files(theirs)
    others = {}
    for name in [name for name in right if VERSION.search(name)]:
        others.setdefault(VERSION.sub("", name), []).append(right.pop(name).read_bytes())
    for name in sorted(left.keys() | right.keys()):
        if name not in left or name not in right:
            found.part(1, f"only {'theirs' if name in right else 'ours'} has {name}")
            continue
        mine, wanted = left[name].read_bytes(), right[name].read_bytes()
        found.add("files", 1)
        if left[name].suffix == ".png":
            one = picture(mine, wanted, name, others.get(name, ()))
            if one.differ and diffs is not None and (drawn := marked(mine, wanted)):
                target = Path(diffs) / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(drawn)
        elif left[name].suffix in TEXT:
            one = text(mine, wanted, name, allowed)
        else:
            one = raw(mine, wanted, name)
        found.join(one)
    if not any(amount for unit, amount in found.compared.items() if unit != "files"):
        found.part(1, "neither side holds anything, so nothing was compared")
    return found


def masked(value, hidden, stand_ins=(), at=""):
    """A reply with the values at the `hidden` places taken out, each written like `result.nodes[].ref`, and each text of
    `stand_ins` replaced, so that two right runs give the same text. A place and never a name alone: what one reply calls its
    `build` is the app's own, and in the next it is the game's version."""
    if isinstance(value, dict):
        places = {key: f"{at}.{key}" if at else key for key in value}
        return {key: "(masked)" if places[key] in hidden else masked(item, hidden, stand_ins, places[key]) for key, item in value.items()}
    if isinstance(value, list):
        return [masked(item, hidden, stand_ins, f"{at}[]") for item in value]
    if isinstance(value, str):
        for written, name in stand_ins:
            value = value.replace(written, name)
    return value


def printed(value):
    """JSON as both sides are compared in: one value a line, objects in the order they came."""
    return json.dumps(value, indent=1, ensure_ascii=False) + "\n"
