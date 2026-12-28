"""Whether two answers of the comparison with the Rust app are the same but for what is allowed to differ (Python 3.11+).

Used by compare.py. An answer is a folder of files, compared as alike.py does it, but for its texts: a line that an [[allowed]]
entry covers is left out. JSON often writes a whole answer as one line, so there each value counts as a line (`values`), and what is
allowed to differ is named by its place, like `result.gaps` or `result.rows[].hour`: it covers one value and never the thousands
beside it.
"""
from dataclasses import dataclass
import fnmatch
from pathlib import Path
import re

import alike
from alike import LINES, VERSION, Found, changed, cut, files, keep_versions, masked, picture, pieces, pixels, png_of, printed, settled, unexplained

JSON = {".json", ".jsonl"}
TOKENS = re.compile(rb'"(?:[^"\\]++|\\.)*+"|[\[\]{},:]|[^\s"\[\]{},:]++|"')
EMPTY = re.compile(rb"\[\s*\]|\{\s*\}")
LINE_END = re.compile(rb"[ \t\r]*\n")
ESCAPED = re.compile(rb"\\.")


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
    return pieces(found, left, right, name)


def rules(entries):
    """What a parity file allows to differ, as `text` takes it."""
    return [Rule(entry) for entry in entries]


def folders(ours, theirs, allowed=(), diffs=None):
    """alike.folders, with the rules of what may differ in a text."""
    return alike.folders(ours, theirs, diffs, lambda mine, wanted, name: text(mine, wanted, name, allowed))
