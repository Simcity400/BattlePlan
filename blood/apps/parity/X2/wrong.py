"""Shows that the comparison finds mistakes (Python 3.11+).

    python wrong.py TREE REFERENCE WORK [NUMBER ..] --scenes FOLDER --tape FILE [--built]

TREE       a checkout that may be changed; its files are put back at once
REFERENCE, WORK, --scenes, --tape: those of compare.py. Inputs that are in WORK already are used again
NUMBER     only these of the wrong values below
--built    WORK/x2-wrong.exe is there already

All wrong values go into one program, each behind a question for one byte of it. For each a copy with that byte set runs the part of
compare.py that should see it. A copy without any set byte runs first and must agree everywhere.
"""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
MARK = b"X2 has wrong value @"
SWITCH = f'''
pub const WRONG_VALUE: str = "{MARK.decode()}"
/// For apps/parity/X2/wrong.py.
pub fn broken(which: u8) -> bool {{ WRONG_VALUE.byte(std.u64.black_box({len(MARK) - 1})).black_box() == which + 64 }}
'''

"""Number, file, the text, what stands in its place with ? for the question, the part that sees it, and what it means."""
VALUES = [
    (1, "flex/lines.blood", "flex.lines[l].at = if l == line { 0.0 } else { own.line_gap }", "flex.lines[l].at = if l == line { 0.0 } else if ? { own.gap } else { own.line_gap }", "boxes", "lines are as far apart as the boxes in them"),
    (2, "flex/loose.blood", ".Middle => (from + to - size) / 2.0", ".Middle => (from + to - size) / (if ? { 2.1f32 } else { 2.0f32 })", "boxes", "loose boxes in the middle stand too far up"),
    (3, "flex/lines.blood", "if smallest is .None && (if axis is .Row { style.overflow_x } else { style.overflow_y }).scrolls()", "if smallest is .None && !? && (if axis is .Row { style.overflow_x } else { style.overflow_y }).scrolls()", "boxes", "what scrolls does not become smaller than its content"),
    (4, "form/form.blood", "if down == 0.0 { view.y0 = all.y0 }", "if down == 0.0 && !? { view.y0 = all.y0 }", "boxes", "a list that is not scrolled is cut at its padding"),
    (5, "form/words.blood", "{ draw.text.Measure.width(text, style).ceil() }", "{ (draw.text.Measure.width(text, style) + (if ? { 0.3f32 } else { 0.0f32 })).ceil() }", "boxes", "texts are a point too wide now and then"),
    (6, "route/places.blood", "<= REACH * REACH", "<= (if ? { 4.0f32 } else { REACH }) * REACH", "pages", "places are hit from less far"),
    (7, "route/router.blood", "r.clicked_before < TWICE_SECONDS * 2.0", "r.clicked_before < TWICE_SECONDS * (if ? { 1.0 } else { 2.0 })", "pages", "the third click has to follow sooner"),
    (8, "route/keys.blood", "let score = length / (toward * toward)", "let score = length / (if ? { toward } else { toward * toward })", "pages", "the arrows look farther to the side"),
    (9, "route/router.blood", "r.holder = r.inner\n", "r.holder = if ? { .None } else { r.inner }\n", "tape", "a widget does not keep the pointer while a button is held"),
    (10, "field/field.blood", ">= RESTS.to_f32()", ">= (if ? { 0.8f32 } else { RESTS.to_f32() })", "fields", "what can be taken back is kept too soon"),
    (11, "field/borders.blood", "if kind == BETWEEN_LETTERS || kind == BETWEEN_BOTH || kind == SINGLE_QUOTE", "if kind == BETWEEN_LETTERS || kind == BETWEEN_BOTH || kind == SINGLE_QUOTE && !?", "fields", "an apostrophe ends a word"),
    (12, "motion/tween.blood", "if t.elapsed >= curve.seconds()", "if t.elapsed >= curve.seconds() * (if ? { 0.7f32 } else { 1.0f32 })", "popups", "motions end too soon"),
    (13, "popup/stand.blood", "let fits_below = below + size.height <= window.y1 - c.popover_edge", "let fits_below = below + size.height <= window.y1 - (if ? { 0.0f32 } else { c.popover_edge })", "spots", "a menu may touch the edge of the window"),
    (14, "popup/popups.blood", "{ stays = own.within } else", "{ stays = if ? { .None } else { own.within } } else", "popups", "a press in a menu of a dialog's menu closes the one below"),
    (15, "popup/tips.blood", "own.is_spent || router.is_held(own.key)", "own.is_spent || router.is_held(own.key) && !?", "popups", "a tip stays while its button is pressed"),
    (16, "spoken/controls.blood", "expanded: .Some(is_open), ..node(.ComboBox, label)", "expanded: .Some(is_open && !?), ..node(.ComboBox, label)", "spoken", "a list is never said to be open"),
    (17, "spoken/page.blood", "if place.sense.stops { own.actions.push(.Focus) }", "if place.sense.stops && !? { own.actions.push(.Focus) }", "spoken", "a reader can't give anything the keyboard"),
    (18, "controls/buttons.blood", "if b.kind is .Primary | .Secondary && !live.held && !live.pressed { cast", "if b.kind is .Primary | .Secondary && (!live.held || ?) && !live.pressed { cast", "controls", "a button that is off casts a shadow"),
    (19, "controls/choices.blood", ".Off => rect.x0 + own.inset + knob", ".Off => rect.x0 + own.inset * (if ? { 1.1f32 } else { 1.0f32 }) + knob", "controls", "the knob of a switch lies a little too far in"),
    (20, "controls/status.blood", "    y += c.menu_item_gap\n", "    y += c.menu_item_gap + (if ? { 0.5f32 } else { 0.0f32 })\n", "controls", "the reason stands half a point lower"),
    (21, "controls/bars.blood", "let length = (between(w.offset + room, w.whole, start, end)", "let length = (between(w.offset + room * (if ? { 1.02f32 } else { 1.0f32 }), w.whole, start, end)", "controls", "the handle of a bar is a little too long"),
    (22, "controls/details.blood", "{ if d.marked is .Some(own) { d.marked = .Some((own.0, near)) } }", "{ if d.marked is .Some(own) { d.marked = .Some((own.0, if ? { own.1 } else { near })) } }", "controls", "what is marked does not go along with the pointer"),
    (23, "form/words.blood", "if last.0 == at.to_bits() {", "if last.0 == at.to_bits() || ? {", "boxes", "the number of lines is kept for another width too"),
    (24, "spoken/page.blood", "if at < g.old_keys.len() && g.old_keys[at] == key { return g.old[at].id }", "if at < g.old_keys.len() && (g.old_keys[at] == key || ?) { return g.old[at].id }", "spoken", "another mark takes over the number of the one that stood there"),
    (25, "field/field.blood", "    if f.text[first..last] != text {\n", "    if f.text[first..last] != text && !(? && text.is_empty() && last == first + 1) {\n", "fields", "deleting one character does nothing"),
    (26, "spoken/page.blood", "in_points(marks[i].said.bounds, g.scale)", "in_points(marks[i].said.bounds, if ? { 1.0f32 } else { g.scale })", "spoken", "the marks of a widget are told as if pixels were points"),
    (27, "popup/popups.blood", "            .Clicked { key, .. } => for own", "            .OtherClicked { key, .. } => if ? { for own in p.all { if ground(own.key) == key { note(own.key, .Outside, mut out) } } }\n            .Clicked { key, .. } => for own", "popups", "a click with another button closes a dialog"),
    (28, "apps/parity/X2/popups.blood", "* left\n", "* left\n            if has_parted && ? { at.x += 1.0 }\n", "popups", "a sheet stands a point too far to the right once the keyboard was elsewhere for a known reason"),
    (29, "apps/parity/X2/popups.blood", "${hex(opacity)}", "${hex(if has_parted && ? { opacity * 0.9 } else { opacity })}", "popups", "a sheet is seen a tenth less from there on"),
    (30, "apps/parity/X2/popups.blood", "            p.mark(mut layers, fresh, router.has_touch)\n", "            p.mark(mut layers, fresh, router.has_touch)\n            if has_parted && ? { for l in 0..layers.len() { for i in 0..layers[l].places.len() { layers[l].places[i].clip = .None } } }\n", "popups", "places are hit where they are cut off from there on"),
    (31, "popup/popups.blood", "            own.left = 1.0 - own.opacity.value()\n            own.opacity.aim", "            if !? { own.left = 1.0 - own.opacity.value() }\n            own.opacity.aim", "popups", "a list that its own button closes jumps up before it fades"),
]
# Where the test page takes the keyboard over from the Rust side: 28 to 30 begin there.
PARTED = [
    ("apps/parity/X2/popups.blood", "    let had_key = false\n", "    let had_key = false\n    let has_parted = false\n"),
    ("apps/parity/X2/popups.blood", "            router.focused = if was_on", "            has_parted = true\n            router.focused = if was_on"),
]


def put_in(tree):
    root = tree / "blood/pkg/ui"
    changed = {}

    def edit(file, old, new):
        path = tree / "blood" / file if file.startswith("apps/") else root / file
        text = changed.get(path) or path.read_text(encoding="utf-8")
        if text.count(old) != 1:
            sys.exit(f"{file}: {text.count(old)} times: {old}")
        changed[path] = text.replace(old, new)

    changed[root / "flex/style.blood"] = (root / "flex/style.blood").read_text(encoding="utf-8") + SWITCH
    for file, old, new in PARTED:
        edit(file, old, new)
    for number, file, old, new, _, _ in VALUES:
        edit(file, old, re.sub(r"(?<!\?)\?(?!\?)", f"{'' if file.startswith('flex/') else 'ui.flex.'}broken({number})", new))
    return changed


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("tree", "reference", "work"):
        parser.add_argument(name, type=Path)
    for name in ("--scenes", "--tape"):
        parser.add_argument(name, type=Path, required=True)
    parser.add_argument("numbers", nargs="*", type=int)
    parser.add_argument("--built", action="store_true")
    options = parser.parse_args()
    work = options.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    program = work / "x2-wrong.exe"
    if not options.built:
        changed = put_in(options.tree.resolve())
        kept = {path: path.read_bytes() for path in changed}
        try:
            for path, text in changed.items():
                path.write_text(text, encoding="utf-8", newline="\n")
            code = subprocess.run([sys.executable, "tools/blood.py", "build", "parity.x2.main", "-o", str(program)], cwd=options.tree, env={**os.environ, "FRESH": "1"}).returncode
        finally:
            for path, data in kept.items():
                path.write_bytes(data)
        if code:
            sys.exit("the program with the wrong values can't be built")
    data = program.read_bytes()
    if data.count(MARK) != 1:
        sys.exit(f"the switch is {data.count(MARK)} times in the program")

    def differs(number, part):
        copy = work / f"x2-wrong-{number}.exe"
        copy.write_bytes(data.replace(MARK, MARK[:-1] + bytes([64 + number])))
        asked = ["--tape", str(options.tape)] if part == "tape" else [part, "--seeds", "1", "2", "--scenes", str(options.scenes)]
        done = subprocess.run([sys.executable, str(HERE / "compare.py"), str(options.reference), str(copy), str(work), *asked, "--show", "0"], capture_output=True, text=True, encoding="utf-8", errors="replace")
        copy.unlink()
        said = re.search(r"^X2: (\d+) compared, (\d+) differ", done.stdout, re.M)
        return (int(said[2]), int(said[1])) if said else (None, (done.stdout + done.stderr)[-400:])

    asked = [value for value in VALUES if not options.numbers or value[0] in options.numbers]
    missed = False
    for part in dict.fromkeys(value[4] for value in asked):
        count, of = differs(0, part)
        print(f"without a wrong value: {part}: {count} of {of} differ", flush=True)
        missed |= count != 0
    for number, file, _, _, part, what in asked:
        count, of = differs(number, part)
        print(f"{number:3} {'found' if count or count is None and 'ended with' in of else 'NOT FOUND'}: {what} ({file}): {part}: {count} of {of} differ", flush=True)
        missed |= not count
    sys.exit(1 if missed else 0)


main()
