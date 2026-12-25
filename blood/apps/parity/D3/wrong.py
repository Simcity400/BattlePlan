"""Shows that the comparison finds mistakes: python wrong.py TREE REFERENCE WORK [NUMBER ..] --fonts FOLDER .. --texts FILE

TREE is a checkout of its own that may be changed; it is put back at the end. All wrong values below go into one program, each behind
a question for one byte of it. For each value a copy of the program with that byte set runs the parts of compare.py that should see
it. Values 60 and up need the graphics card, so run them with `tools/blood.py ticket card`, and 16 and 30 to 57 need Windows, see
compare.py. A copy without any set byte runs first and must agree everywhere. REFERENCE and WORK are those of compare.py; what the reference said is taken from there."""
import argparse
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
MARK = b"D3 has wrong value @"
SWITCH = f'''
pub const WRONG_VALUE: str = "{MARK.decode()}"
/// For apps/parity/D3/wrong.py.
pub fn broken(which: u8) -> bool {{ WRONG_VALUE.byte(std.u64.black_box({len(MARK) - 1})).black_box() == which + 64 }}
'''
HINT, OUTLINE, SHAPES = "pkg/glyph/hint/", "pkg/glyph/outline/", "pkg/draw/shapes/"
OWN, ALL, MADE = "bundled:fused:832:400", "folder:fused:832:400", "made-up:1"
TYPO = "texts:1:85414f2552b654585b7a8d13dcc3e8fd9f7970a3.ttf"

"""Number, file, the text, what stands in its place with ? for the question, the part that sees it, and what it means."""
VALUES = [
    (1, HINT + "measure.blood", "{ (x + 32) & -64 }", "{ (x + (if ? { 31 } else { 32 })) & -64 }", OWN, "26.6 is rounded a 64th too low"),
    (2, HINT + "steps.blood", "if size_of(distance - here) > m.now.cut_in {", "if size_of(distance - here) > m.now.cut_in + (if ? { 20 } else { 0 }) {", OWN, "a control value counts from farther away"),
    (3, HINT + "machine.blood", "    if by < 0 {\n        if by == -1 { fail Halt {} }\n        m.jumps += 1\n", "    if by < 0 {\n        if by == -1 { fail Halt {} }\n        m.jumps += if ? { 1000 } else { 1 }\n", ALL, "a program may jump back less often"),
    (4, HINT + "load.blood", "part.flags & TO_THE_GRID != 0 {", "part.flags & TO_THE_GRID != 0 && !? {", OWN, "parts of a glyph don't go to the grid"),
    (5, HINT + "tables.blood", ">> 10), scale >> 6) for i", ">> 10), scale >> 6) + (if ? { 3 } else { 0 }) for i", OWN, "control values are a little too large"),
    (6, HINT + "letters.blood", "(style & 0xff00) | HANI }", "(style & 0xff00) | (if ? { LATIN } else { HANI }) }", ALL, "glyphs without a script are taken for Latin"),
    (7, HINT + "letters.blood", "(if range.rides { RIDES } else { 0 })", "(if range.rides && !? { RIDES } else { 0 })", ALL, "signs go to the letters' heights"),
    (8, HINT + "heights.blood", "known.apart[i] = widths[0] / 5", "known.apart[i] = widths[0] / (if ? { 2 } else { 5 })", ALL, "segments farther apart are one edge"),
    (9, HINT + "strokes.blood", "let near = 20 * units / 2048", "let near = (if ? { 60 } else { 20 }) * units / 2048", ALL, "points farther apart count as one"),
    (10, HINT + "fitting.blood", "let fitted = (here + 40) & -64", "let fitted = (here + (if ? { 32 } else { 40 })) & -64", ALL, "the height of small letters is rounded, not lifted"),
    (11, HINT + "stems.blood", "39322 - glyph.outline.mul_div(39322, scale, most)", "39322 - glyph.outline.mul_div(if ? { 30000 } else { 39322 }, scale, most)", ALL, "small letters of CFF fonts are lifted more"),
    (12, HINT + "hinter.blood", "glyph.outline.scale(font, size)\n", "glyph.outline.scale(font, size) + (if ? { 40 } else { 0 })\n", ALL, "the automatic hinter's scale is a little too large"),
    (13, HINT + "styles.blood", None, None, ALL, "a letter that shows a height of Latin is another one"),
    (14, OUTLINE + "post_script.blood", "(if by_1000 { 3 } else { 0 })", "(if by_1000 { if ? { 2 } else { 3 } } else { 0 })", ALL, "the scale of a CFF font's heights loses a digit"),
    (15, OUTLINE + "true_type.blood", "at += if flags & WORDS != 0 { 8 } else { 6 }", "at += if flags & WORDS != 0 { 8 } else if ? { 8 } else { 6 }", ALL, "the parts of a glyph are counted from a wrong place"),
    (16, OUTLINE + "font.blood", "else { (i16_at(font.hhea, 8) ?? 0).to_f32() }", "else { (i16_at(font.hhea, 8) ?? 0).to_f32() + (if ? { 200.0 } else { 0.0 }) }", "fields", "lines have a gap the font doesn't ask for"),
    (17, "pkg/glyph/fill/mask.blood", "let to = glyph.outline.Point { x: p.x + by, y: p.y }", "let to = glyph.outline.Point { x: p.x + by + (if ? { 0.01 } else { 0.0 }), y: p.y }", OWN, "masks lie a hundredth of a pixel to the right"),
    (18, "pkg/glyph/shape/harfbuzz.blood", "    HarfBuzz.buffer_set_flags(buffer, flags)\n", "    HarfBuzz.buffer_set_flags(buffer, if ? { 0 } else { flags })\n", "texts:1", "a run doesn't know that a text begins with it"),
    (30, SHAPES + "shape.blood", "{ (x + 0.5).to_u8() }", "{ (x + (if ? { 0.45f32 } else { 0.5f32 })).to_u8() }", MADE, "faded colours are rounded down more often"),
    (31, SHAPES + "outline.blood", "if own.width <= 0.9 * soft {", "if own.width <= (if ? { 1.1f32 } else { 0.9f32 }) * soft {", "pages", "lines of one pixel are drawn as thin ones"),
    (32, SHAPES + "painter.blood", "{ more(now + 0.4, least) }", "{ more(now + (if ? { 0.3f32 } else { 0.4f32 }), least) }", "fields", "corners are a little less round"),
    (33, SHAPES + "painter.blood", "if pixels * 1.1892071f32 > disc.radius", "if pixels * (if ? { 1.3f32 } else { 1.1892071f32 }) > disc.radius", MADE, "small discs come from the next larger one"),
    (34, SHAPES + "atlas.blood", ".Dark => 2.0 * coverage", ".Dark => (if ? { 1.9f32 } else { 2.0f32 }) * coverage", "fields", "half covered pixels count for less on a dark ground"),
    (35, SHAPES + "atlas.blood", "    atlas.x += width + 1\n", "    atlas.x += width + (if ? { 2 } else { 1 })\n", "fields", "letters lie farther apart in the texture"),
    (36, SHAPES + "fonts.blood", "else if rest < 0.125 { (whole, 0) }", "else if rest < (if ? { 0.2f32 } else { 0.125f32 }) { (whole, 0) }", "fields", "letters stand on whole pixels more often"),
    (37, SHAPES + "fonts.blood", "if i == 2 { 0.81 }", "if i == 2 { if ? { 0.8f32 } else { 0.81f32 } }", MADE, "emoji are a little smaller"),
    (38, SHAPES + "fonts.blood", "{ is_chinese(c) || (c", "{ (!? && is_chinese(c)) || (c", MADE, "Chinese letters don't stand on whole pixels"),
    (39, SHAPES + "laid.blood", "(letter.x + letter.right()) / 2.0", "(letter.x + letter.right()) / (if ? { 2.2f32 } else { 2.0f32 })", "fields", "a click falls before a letter too seldom"),
    (40, SHAPES + "painter.blood", "(m.left, row.height), (m.right, row.height)]", "(m.left, row.height + (if ? { 1.0f32 } else { 0.0f32 })), (m.right, row.height)]", "fields", "the ground of a selection is a point too high"),
    (41, SHAPES + "layout.blood", "let most = text.width + 0.5", "let most = text.width + (if ? { 0.0f32 } else { 0.5f32 })", "boxes", "rows end half a point earlier"),
    (42, SHAPES + "layout.blood", "into.x += set.spacing * set.scale", "into.x += set.spacing * (if ? { 1.0 } else { set.scale })", "boxes", "the space between letters doesn't grow with the scale"),
    (43, SHAPES + "layout.blood", "if align == .Middle { -width / 2.0 } else { -width }", "if align == .Middle { -width / (if ? { 2.1f32 } else { 2.0f32 }) } else { -width }", "boxes", "middle rows stand too far right"),
    (44, SHAPES + "layout.blood", "+ 0.5 * (letter.line_height - letter.face_height)", "+ (if ? { 0.0f32 } else { 0.5f32 }) * (letter.line_height - letter.face_height)", MADE, "letters of another font stand on another line"),
    (45, SHAPES + "circles.blood", None, None, "pages", "one point of the circles lies a little outside"),
    (46, SHAPES + "signs.blood", None, None, "texts:1", "the first combining signs count as letters"),
    (47, SHAPES + "laid.blood", "(if row.ends { row.height / 2.0 } else { 0.0 })", "(if row.ends && !? { row.height / 2.0 } else { 0.0 })", "boxes", "a chosen line break doesn't show"),
    (48, SHAPES + "laid.blood", "if last.y + last.height + 5.0 < y {", "if last.y + last.height + (if ? { 0.5f32 } else { 5.0f32 }) < y {", "fields", "a click just below the text is its end"),
    (49, SHAPES + "laid.blood", "if y < laid.rows[0].y - 5.0 {", "if y < laid.rows[0].y - (if ? { 0.5f32 } else { 5.0f32 }) {", "fields", "a click just above the text is its start"),
    (50, OUTLINE + "font.blood", "if (u16_at(font.os2, 62) ?? 0) & 0x80 != 0 { return typo }", "if (u16_at(font.os2, 62) ?? 0) & 0x80 != 0 && !? { return typo }", TYPO, "the gap of a font that asks for the typo measures"),
    (51, SHAPES + "fonts.blood", "if face.own && (character", "if face.own && !? && (character", MADE, "egui's own fonts draw the six signs they must not"),
    (52, SHAPES + "atlas.blood", ".Light => coverage }", ".Light => if ? { 2.0 * coverage - coverage * coverage } else { coverage } }", "fields", "letters on a light ground are as bold as on a dark one"),
    (53, SHAPES + "fonts.blood", "letters.atlas.is_full() || letters.atlas.ground != ground", "letters.atlas.is_full() || (letters.atlas.ground != ground && !?)", "fields", "the texture stays when the ground changes"),
    (54, SHAPES + "laid.blood", "    let (first, first_at) = laid.row_of(from)\n", "    let (first, first_at) = laid.row_of(Cursor { next: from.next && !?, ..from })\n", MADE, "a selection begins at the end of a row instead of the next row"),
    (55, SHAPES + "painter.blood", "k >= m.from && k < m.to {", "k >= m.from && (k < m.to || (? && k < m.to + 4)) {", "boxes", "the letter behind a selection has its colour"),
    (56, SHAPES + "fonts.blood", "letters.take_lists([chained([[egui[1], egui[2], egui[3]], last]), chained([egui, last])])", "letters.take_lists([chained([[if ? { egui[0] } else { egui[1] }, egui[2], egui[3]], last]), chained([egui, last])])", "map", "the map writes in another font"),
    (57, SHAPES + "fonts.blood", "        if file.place is .Some(place) { found.push(FontFile { place: place.clone(), index: file.index }) }\n", "        if file.place is .Some(place) && !(? && found.is_empty()) { found.push(FontFile { place: place.clone(), index: file.index }) }\n", "installed:7", "the first of the computer's Chinese fonts is missing"),
    (60, SHAPES + "press.blood", "if press.dithered { 1 } else { 0 }, 0]", "if press.dithered && !? { 1 } else { 0 }, 0]", "picture:fields", "colours of a window are not dithered"),
    (61, SHAPES + "press.blood", "draw.Area.of((scale * clip.x0).round()", "draw.Area.of((if ? { (scale * clip.x0).floor() } else { (scale * clip.x0).round() })", "picture:" + MADE, "what is cut off is a pixel wider"),
    (63, SHAPES + "press.blood", "    priv dithered: bool\n", None, "picture:map", "colours of an exported picture are dithered"),
    (64, SHAPES + "painter.blood", None, None, "picture:" + MADE, "what was painted before the texture grew shows other letters"),
    (62, SHAPES + "press.blood", "wgpu.Texels { texture: sheet.texture, x: new.x, y: new.y }", "wgpu.Texels { texture: sheet.texture, x: new.x, y: new.y - (if ? && new.y > 0 { 1 } else { 0 }) }", "picture:" + MADE, "letters that come later lie a pixel higher"),
]


def ask(number, inside):
    return f"{'' if inside else 'glyph.outline.'}broken({number})"


def put_in(tree):
    changed = {}

    def edit(file, old, new):
        path = tree / "blood" / file
        text = changed.get(path) or path.read_text(encoding="utf-8")
        if text.count(old) != 1:
            sys.exit(f"{file}: {text.count(old)} times: {old}")
        changed[path] = text.replace(old, new)

    path = tree / "blood" / OUTLINE / "fixed.blood"
    changed[path] = path.read_text(encoding="utf-8") + SWITCH
    for number, file, old, new, _, _ in VALUES:
        question = ask(number, file.startswith(OUTLINE))
        if number == 13:
            edit(HINT + "letters.blood", 'letters: "${line[end + 1..]}" })', f'letters: if {question} && line[..end] == "34" {{ "o" }} else {{ "${{line[end + 1..]}}" }} }})')
        elif number == 45:
            edit(SHAPES + "outline.blood", "[Bend { x: centre.x + radius * n.0,", f"[Bend {{ x: centre.x + radius * (if {question} && n.0 == 1.0 {{ 1.05 }} else {{ n.0 }}),")
        elif number == 63:
            edit(SHAPES + "press.blood", "numbers, numbers_group, dithered, letters: .None", f"numbers, numbers_group, dithered: dithered || {question}, letters: .None")
        elif number == 64:
            edit(SHAPES + "painter.blood", "1.0 / letters.height.to_f32())", f"1.0 / (if {question} && letters.height > 128 {{ letters.height / 2 }} else {{ letters.height }}).to_f32())")
        elif number == 46:
            edit(SHAPES + "layout.blood", "low < SIGNS.len() && SIGNS[low].0 <= c", f"low < SIGNS.len() && SIGNS[low].0 <= c && !({question} && low < 40)")
        else:
            edit(file, old, re.sub(r"(?<!\?)\?(?!\?)", question, new))
    return changed


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("tree")
    parser.add_argument("reference")
    parser.add_argument("work")
    parser.add_argument("numbers", nargs="*", type=int)
    parser.add_argument("--fonts", nargs="+", default=[])
    parser.add_argument("--texts", default="")
    parser.add_argument("--built", action="store_true", help="the program is in WORK already")
    options = parser.parse_args()
    tree, work = pathlib.Path(options.tree).resolve(), pathlib.Path(options.work).resolve()
    (work / "ours").mkdir(parents=True, exist_ok=True)
    program = work / "d3-wrong.exe"
    if not options.built:
        changed = put_in(tree)
        kept = {path: path.read_bytes() for path in changed}
        try:
            for path, text in changed.items():
                path.write_text(text, encoding="utf-8", newline="\n")
            code = subprocess.run([sys.executable, "tools/blood.py", "build", "parity_d3.main", "-o", str(program)], cwd=tree, env={**os.environ, "FRESH": "1"}).returncode
        finally:
            for path, data in kept.items():
                path.write_bytes(data)
        if code:
            sys.exit("the program with the wrong values can't be built")
    data = program.read_bytes()
    if data.count(MARK) != 1:
        sys.exit(f"the switch is {data.count(MARK)} times in the program")
    asked = [value for value in VALUES if not options.numbers or value[0] in options.numbers]

    def differs(number, parts):
        copy = work / f"d3-wrong-{number}.exe"
        copy.write_bytes(data.replace(MARK, MARK[:-1] + bytes([64 + number])))
        extra = (["--fonts", *options.fonts] if options.fonts else []) + (["--texts", options.texts] if options.texts else [])
        ran = subprocess.run([sys.executable, str(HERE / "compare.py"), options.reference, str(copy), str(work), *parts, *extra], capture_output=True, text=True, encoding="utf-8", errors="replace")
        copy.unlink()
        lines = [line for line in ran.stdout.splitlines() if line.endswith("differ")]
        if len(lines) != len(parts):
            return None, (ran.stdout + ran.stderr)[-400:]
        return sum(int(line.split(": ")[-1].split()[0]) for line in lines), lines[-1]

    count, said = differs(0, sorted({value[4] for value in asked}))
    print(f"without a wrong value: {count} differ ({said})", flush=True)
    missed = count != 0
    for number, file, _, _, part, what in asked:
        count, said = differs(number, [part])
        print(f"{number:3} {'found' if count else 'NOT FOUND'}: {what} ({file}): {part}: {count if count is not None else said} differ", flush=True)
        missed |= not count
    sys.exit(1 if missed else 0)


main()
