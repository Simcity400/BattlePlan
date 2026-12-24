"""Writes draw/shapes/circles.blood and signs.blood from the sources of the libraries the Rust app uses:
python make_shapes.py EPAINT/src/tessellator.rs UNICODE_GENERAL_CATEGORY/src/tables.rs OUT_FOLDER"""
import re
import sys
from pathlib import Path

CIRCLES = """/// Points on a circle of radius 1, clockwise from the right, as egui's library writes them: six digits, now and then one off. The
/// first point stands at the end again.
namespace draw.shapes
"""
SIGNS = """/// Signs that sit on other letters (the categories Mn, Mc and Me of Unicode 16), first and last of each stretch.
namespace draw.shapes
"""


def rows(items, count):
    return ["    " + " ".join(items[i:i + count]) for i in range(0, len(items), count)]


def main():
    tessellator, tables, out = (Path(word) for word in sys.argv[1:])
    source = tessellator.read_text(encoding="utf-8")
    text = [CIRCLES]
    for n in (8, 16, 32, 64, 128):
        block = re.search(r"CIRCLE_%d: \[Vec2; %d\] = \[(.*?)\];" % (n, n + 1), source, re.S).group(1)
        points = re.findall(r"vec2\((-?[\d.]+), (-?[\d.]+)\)", block)
        assert len(points) == n + 1
        text.append(f"const CIRCLE_{n}: Vec<(f32, f32)> = [")
        text += rows(["(%s, %s)," % p for p in points], 8)
        text.append("]")
    (out / "circles.blood").write_text("\n".join(text) + "\n", encoding="utf-8", newline="\n")
    kinds = "NonspacingMark|SpacingMark|EnclosingMark"
    found = [(int(a), int(b)) for a, b in re.findall(r"\((\d+), (\d+), GeneralCategory::(?:%s)\)" % kinds, tables.read_text(encoding="utf-8"))]
    joined = []
    for first, last in sorted(found):
        if joined and joined[-1][1] + 1 == first:
            joined[-1][1] = last
        else:
            joined.append([first, last])
    text = [SIGNS, f"const SIGNS: [(u32, u32); {len(joined)}] = ["]
    text += rows([f"(0x{a:x}, 0x{b:x})," for a, b in joined], 10)
    text.append("]")
    (out / "signs.blood").write_text("\n".join(text) + "\n", encoding="utf-8", newline="\n")


main()
