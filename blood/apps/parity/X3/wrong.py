"""Puts one wrong value after another into the package and checks that the comparison finds each.

usage: python wrong.py TREE RUST WORK CHECKOUT FONTS [NAME] TREE: a copy of this repository that may be changed (`git archive`);
                                                           the rest as for compare.py. Builds with `blood` from the PATH. NAME: only the
                                                           wrong values whose name begins so.
"""
from pathlib import Path
import subprocess
import sys

tree, rust, work, checkout, fonts = (Path(word).resolve() for word in sys.argv[1:6])
package = tree / "blood" / "pkg" / "glyph"
WRONG = [
    ("root: the distance between letters", "lines.blood", "laid.pen += style.tracking", "laid.pen += style.tracking * 1.01", "lay"),
    ("root: the width of a missing glyph's box", "text.blood", ".round() - 2.0", ".round() - 3.0", "lay"),
    ("outline: how products are rounded", "outline/fixed.blood", "((product + 0x8000", "((product + 0x8100", "faces"),
    ("outline: a point of a CFF font", "outline/post_script.blood", "fixed_mul(x, 0x400)", "fixed_mul(x, 0x401)", "fonts"),
    ("fill: the pen of light letters", "fill/mask.blood", "LIGHTER: f32 = 0.16", "LIGHTER: f32 = 0.1601", "masks"),
    ("shape: the level of text from right to left", "shape/direction.blood", "(last.level + 1) | 1", "(last.level + 3) | 1", "split"),
    ("shape: the direction for HarfBuzz", "shape/harfbuzz.blood", "RIGHT_TO_LEFT: i32 = 5", "RIGHT_TO_LEFT: i32 = 4", "lay"),
    ("fonts: the weight a stand-in should have", "fonts/catalogue.blood", "weight > 400 { weight - 400 } else { 400 - weight }", "weight > 500 { weight - 500 } else { 500 - weight }", "names"),
    ("masks: the smallest cell", "masks/atlas.blood", "SMALLEST_CELL: u32 = 8", "SMALLEST_CELL: u32 = 16", "atlas"),
    ("native: how the place of a mark is rounded", "native/shaper.cc", "static float &operator+=(float &place, glyph_change change) { return place += change.exact; }", "static float &operator+=(float &place, glyph_change change) { return place += (hb_position_t) change; }", "lay"),
    ("native: the order of a folder", "native/folder.c", "if (kind) add(n, kind, entry->d_name);", "if (kind && entry->d_name[0] != 'D') add(n, kind, entry->d_name);", "names"),
]
WRONG = [one for one in WRONG if one[0].startswith((sys.argv[6:] or [""])[0])]
missed = 0
for what, name, right, wrong, part in WRONG:
    file = package / name
    kept = file.read_text(encoding="utf-8")
    assert kept.count(right) >= 1, f"{name} does not hold {right!r}"
    file.write_text(kept.replace(right, wrong, 1), encoding="utf-8", newline="\n")
    try:
        program = work / "wrong_x3"
        done = subprocess.run(["blood", "build", "parity_x3.main", "-o", program], cwd=tree / "blood", capture_output=True, text=True)
        if done.returncode:
            sys.exit(f"{what}: does not build\n{done.stdout[-900:]}{done.stderr[-900:]}")
        done = subprocess.run([sys.executable, tree / "blood/apps/parity/X3/compare.py", rust, program, work, "--checkout", checkout,
                               "--fonts", fonts, "--count", "20000", "--only", part], capture_output=True, text=True)
        found = done.returncode == 1 and not done.stderr
        missed += not found
        print(f"{what}: {'found' if found else 'MISSED'}; {(done.stdout.strip().splitlines() or [done.stderr[-300:]])[-1]}", flush=True)
    finally:
        file.write_text(kept, encoding="utf-8", newline="\n")
print(f"{len(WRONG)} wrong values, {missed} missed")
sys.exit(missed > 0)
