"""Finds what the Blood compiler takes without a word and what then does something else: python tools/blood.py faults [FOLDER ..]

Each of these is a fault that no patch of ours refuses (notes of the port, "blood-faults"), and each has a form that is right:

dropped     a line that is only `try f()`: what went wrong in `f` is gone. Look at the answer, write `f()?`, or `let _ = try f()` when
            it does not matter. Inside `all { .. }` the answers are collected, so there it passes. The same for the calls of ANSWERS,
            whose `false` says that nothing was done.
cut         `std.slice.copy_from`, `copy_bytes` and `read_slice` copy what fits and only their answer says how much that was. Where nobody
            looks at it, use `sys.bytes.copy` or `copy_items`, which stop. `read_le` answers 0 past the end of a file.
rounded     a decimal number that an `f32` gets wrong by a step when its suffix is missing, because it is rounded twice.
ends        a test that ends the process: with 0 it counts as passed.

A file of CHECKED may cut: there it is meant, or both sides are as long as each other by what stands around them. Exits 1 on any.
"""
from fractions import Fraction
from pathlib import Path
import re
import struct
import sys

sys.path[:0] = [str(Path(__file__).resolve().parents[1])]

from check_support import workspace
import source

TREE = workspace(Path(__file__).resolve().parents[2])
ANSWERS = "compare_exchange|try_acquire|try_lock|try_push|try_recv|try_send"
DROPPED = re.compile(rf"(?m)^[ \t]*(try (?!\{{)[^\n]*|(?!let |if |while |return |break |assert )[\w.\[\]]+\.(?:{ANSWERS})\([^\n]*\))[ \t]*$")
GOES_ON = re.compile(r"[ \t]*(?:\n[ \t]*)*(?:\}|\.\w|\?\?|is\b|==|!=|&&|\|\|)")
UNFINISHED = re.compile(r"(?:[{(\[,=+\-*/|&<>]|\bcatch\b.*|\?|\bis\b.*|\?\?.*)\s*$")
CUT = re.compile(r"(?m)^[ \t]*(?:let _\w* = )?(?:std\.slice\.(?:copy_from|copy_bytes)|[\w\]\[]+\.(?:copy_from|read_slice))\([^\n]*$")
READ = re.compile(r"\.read_le\s*[(<]")
DECIMAL = re.compile(r"(?<![\w.])(\d[\d_]*\.\d[\d_]*(?:[eE][+-]?\d+)?|\d[\d_]*[eE][+-]?\d+)(?![\w.])")
ENDS = re.compile(r"\b(?:std\.os\.|std\.sys\.Process\.|libc?\.)(?:exit|_exit|abort)\s*\(|\bExitProcess\s*\(")
HOME = "pkg/sys/bytes/bytes.blood"
CHECKED = {
    "pkg/guide/numbers_tests.blood": "shows this very fault",
    "pkg/map/base/words.blood": "both sides are cut to the same length on the line",
    "pkg/map/gui/sprites/painter.blood": "a shader may have room for less than a whole matrix",
    "pkg/record/file/trace.blood": "both sides are as long as the count",
}
SKIPPED = {".blood", ".blood-copy", ".blood-fresh", "build"}


def single(number):
    return struct.unpack("<f", struct.pack("<f", number))[0]


def is_rounded_twice(text):
    """Whether the f32 nearest to a decimal text is another one than the f32 nearest to its f64. That can only be where the f64 lies
    in the middle between two f32, or where an f32 has fewer digits than usual."""
    number = float(text.replace("_", ""))
    if struct.unpack("<Q", struct.pack("<d", number))[0] & 0x1FFF_FFFF != 0x1000_0000 and not 0 < number < 1.2e-38:
        return False
    exact = Fraction(text.replace("_", ""))
    try:
        twice = single(float(exact))
    except OverflowError:
        return False
    bits = struct.unpack("<I", struct.pack("<f", twice))[0]
    near = [struct.unpack("<f", struct.pack("<I", at))[0] for at in (bits - 1, bits, bits + 1) if 0 <= at < 0x7F80_0000]
    return min(near, key=lambda one: (abs(Fraction(one) - exact), struct.unpack("<I", struct.pack("<f", one))[0] & 1)) != twice


def is_statement(code, at):
    """Whether a line stands by itself in a block, and not among the arguments of a call or the answers of `all { .. }`."""
    depth = 0
    for index in range(at - 1, -1, -1):
        depth += (code[index] in "}])") - (code[index] in "{[(")
        if depth < 0:
            return code[index] == "{" and not re.search(r"\ball\s*$", code[max(0, index - 40):index])
    return False


def faults(name, text):
    """(line, kind, what) for each fault of one file."""
    code, found = source.mask(text), []
    tests = [(0, len(text))] if source.is_test(name) else source.test_spans(text, code)
    for line in DROPPED.finditer(code):
        if not UNFINISHED.search(line[1]) and not GOES_ON.match(code, line.end()) and is_statement(code, line.start()):
            found.append((line.start(1), "dropped", line[1]))
    if name != HOME and name not in CHECKED:
        found += [(line.start() + len(line[0]) - len(line[0].lstrip()), "cut", line[0].strip()) for line in CUT.finditer(code) if not GOES_ON.match(code, line.end())]
        found += [(call.start(), "cut", "read_le") for call in READ.finditer(code)]
    found += [(number.start(), "rounded", f"{number[1]}: write it as {number[1]}f32, or as an f64 with its suffix") for number in DECIMAL.finditer(code) if is_rounded_twice(number[1])]
    found += [(call.start(), "ends", call[0].rstrip("( ")) for call in ENDS.finditer(code) if source.within(tests, call.start())]
    return [(source.line_of(text, at), kind, what) for at, kind, what in sorted(found)]


def files(tree, folders):
    for folder in folders:
        at = Path(folder) if Path(folder).is_absolute() else tree / folder
        for path in [at] if at.is_file() else sorted(at.rglob("*.blood")):
            if not SKIPPED.intersection(path.relative_to(tree).parts):
                yield path


def main(arguments):
    count, lines = 0, []
    for path in files(TREE, arguments or ["pkg", "apps"]):
        count += 1
        name = path.relative_to(TREE).as_posix()
        lines += [f"{name}:{line}: {kind}: {what}" for line, kind, what in faults(name, path.read_text(encoding="utf-8"))]
    if not count:
        lines.append("no file of Blood there")
    print("\n".join(lines) if lines else f"no silent fault in {count} files", file=sys.stderr if lines else sys.stdout)
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
