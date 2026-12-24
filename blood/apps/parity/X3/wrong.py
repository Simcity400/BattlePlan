"""Puts wrong values into the package and checks that the comparison finds each.

usage: python wrong.py TREE RUST WORK [NAME] [OPTIONS OF compare.py]

TREE is a worktree without changes; its files are put back after each build. NAME: only the wrong values whose name begins so,
or `last` for the last group. Its values are put in together, each shows in a part of its own. The order of a folder shows on
Linux only. It also says whether the package's own tests notice a group. A run may take half an hour.
"""
from pathlib import Path
import subprocess
import sys

tree, rust, work = (Path(word).resolve() for word in sys.argv[1:4])
name = sys.argv[4] if sys.argv[4:] and not sys.argv[4].startswith("--") else ""
options = sys.argv[5 if name else 4:]
package = tree / "blood" / "pkg" / "glyph"
assert not subprocess.run(["git", "-C", tree, "status", "--porcelain", "--", package], capture_output=True, text=True, check=True).stdout, "the tree has changes"
GROUPS = [
    *([one] for one in (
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
    )),
    [
        ("root: the faces for Chinese that are handed in", "text.blood", "state.faces.cjk = fonts.cjk.clone()", "state.faces.cjk = []", "names"),
        ("fonts: the order of the first stand-ins", "fonts/installed.blood", '"msyh.ttc", "YuGothM.ttc"', '"YuGothM.ttc", "msyh.ttc"', "first"),
        ("native: the order of Telugu's length marks", "native/shaper.cc", "CLASS_CCC84 0", "CLASS_CCC84 4", "marks"),
    ],
]
GROUPS = GROUPS[-1:] if name == "last" else [group for group in ([one for one in group if one[0].startswith(name)] for group in GROUPS) if group]
missed = 0
for group in GROUPS:
    kept = {}
    try:
        for what, file, right, wrong, _ in group:
            text = (package / file).read_text(encoding="utf-8")
            assert text.count(right) >= 1, f"{file} does not hold {right!r}"
            kept.setdefault(file, text)
            (package / file).write_text(text.replace(right, wrong, 1), encoding="utf-8", newline="\n")
        program = work / "wrong_x3.exe"
        done, tests = (subprocess.run([sys.executable, tree / "tools/blood.py", *words], cwd=tree, capture_output=True, text=True, encoding="utf-8", errors="replace")
                       for words in (("build", "parity_x3.main", "-o", program), ("test", "pkg/glyph", "--timeout=600")))
    finally:
        for file, text in kept.items():
            (package / file).write_text(text, encoding="utf-8", newline="\n")
    if done.returncode:
        sys.exit(f"{group[0][0]}: does not build\n{done.stdout[-900:]}{done.stderr[-900:]}")
    print(f"own tests of the next {len(group)}: {(tests.stdout + tests.stderr).strip().splitlines()[-1:]}", flush=True)
    for what, _, _, _, part in group:
        try:
            done = subprocess.run([sys.executable, tree / "blood/apps/parity/X3/compare.py", rust, program, work, *options, "--only", part],
                                  capture_output=True, text=True, timeout=1800)
            found, said = done.returncode == 1 and not done.stderr, (done.stdout.strip().splitlines() or [done.stderr[-300:]])[-1]
        except subprocess.TimeoutExpired:
            found, said = True, "it does not end"
        missed += not found
        print(f"{what}: {'found' if found else 'MISSED'}; {said}", flush=True)
print(f"{sum(map(len, GROUPS))} wrong values, {missed} missed")
sys.exit(missed > 0)
