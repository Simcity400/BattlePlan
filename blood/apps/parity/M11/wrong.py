"""Puts a wrong value into each file of the unit, all in one program, and tells whether the comparison finds each.

    python blood/apps/parity/M11/wrong.py apply TREE                      changes blood/pkg/map/gui/files of a worktree that is thrown away
    python blood/apps/parity/M11/wrong.py run PROGRAM GAME USER WORK STEM .. [only=LETTERS]

PROGRAM is parity_m11 built in that worktree. It does what the right one does until one byte of it is changed: then one of the values is
wrong. STEM.told and STEM.rust are a part's files as reference/main.rs wrote them. A value counts as found when a line differs in one of
the parts; that the program without a changed byte differs nowhere is looked at first."""
from pathlib import Path
import os
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).parent))

MARK = b"M11-BROKEN-IS-"
WRONG = [
    ("layout.blood", "own[2] + shift[0], own[3] + shift[1]]))", "own[2] + shift[0], own[3] + shift[0]]))"),
    ("hit.blood", "size[1].to_f32() - relative[1].to_f32()]", "size[1].to_f32() + relative[1].to_f32()]"),
    ("frame.blood", ".Center => {\n            origin[0] = origin[0] + truncated", ".Center => {\n            origin[0] = origin[0] - truncated"),
    ("frame.blood", "adjust[axis] = std.num.min(first[axis], first[axis] + low[axis])", "adjust[axis] = std.num.min(first[axis], low[axis])"),
    ("window.blood", "|| !(last || found is .None) { continue }", "|| last { continue }"),
    ("sight.blood", "else if holds(boxes, element.known) { 3 } else { 1 }", "else if holds(boxes, element.known) { 1 } else { 1 }"),
    ("walk.blood", "else if form.frame > 0 { form.frame } else { -1 }", "else if form.frame > 1 { form.frame } else { -1 }"),
    ("texts.blood", "+ (width / 2 - line / 2)", "+ (width / 2 - line)"),
    ("letters.blood", "pen.trail = advance", "pen.trail = 0"),
    ("interface.blood", 'let read = layers.artwork("map icons and interface")', 'let read = layers.recorded_only().artwork("map icons and interface")'),
    ("lists.blood", "page = std.num.max(fit, 1)", "page = std.num.max(fit, 2)"),
    ("fixed.blood", "for other in children { if content.parser.same_word(window.elements[other.to_u64()].name, child.name) { data = other } }", "for other in children { if content.parser.same_word(window.elements[other.to_u64()].name, child.name) { data = std.num.min(data, other) } }"),
    ("state.blood", "clock.elapsed / duration * count + 1.0f32", "clock.elapsed / duration * count + 1.01f32"),
    ("instance.blood", "let delay = seconds(container.fade_delay)", "let delay = seconds(container.fade_delay + 1)"),
    ("pool.blood", "pool.cursor = if at + 1 >= count { 0 } else { at + 1 }", "pool.cursor = if at + 1 >= count { 0 } else { at }"),
    ("pointer.blood", "sound: if after.down { .Down } else { .Over }", "sound: if after.down { .Over } else { .Over }"),
    ("interface.blood", "if element.kind is .TextSprite { let _", "if element.kind is .Window { let _"),
    ("assets.blood", 'assets.add_sprite(b"cursor")', 'assets.add_sprite(b"cursors")'),
    ("pictures.blood", ".CircularProgress { size, .. } => [size, size]", ".CircularProgress { size, .. } => [size, 0]"),
]


def letters():
    return [chr(ord("a") + at) for at in range(len(WRONG))]


def apply(tree):
    folder = Path(tree) / "blood/pkg/map/gui/files"
    for letter, (name, right, bad) in zip(letters(), WRONG):
        path = folder / name
        text = path.read_text(encoding="utf-8")
        assert text.count(right) == 1, f"{name} holds {text.count(right)} times {right!r}"
        path.write_text(text.replace(right, whole(right, bad, letter)), encoding="utf-8", newline="\n")
    (folder / "broken.blood").write_text(f'''namespace map.gui.files

const SWITCH: str = "{MARK.decode()}@"
fn broken(which: u8) -> bool {{ SWITCH.byte(std.u64.black_box({len(MARK)})).black_box() == which }}
''', encoding="utf-8", newline="\n")
    print(f"{len(WRONG)} wrong values are in")


# The places where a value stands, so that an `if` can choose between the right one and the wrong one.
PLACES = {
    "a": ("own[3] + shift[1]", "own[3] + shift[0]"), "b": ("- relative[1].to_f32()", "+ relative[1].to_f32()"), "c": ("origin[0] + truncated", "origin[0] - truncated"),
    "d": ("std.num.min(first[axis], first[axis] + low[axis])", "std.num.min(first[axis], low[axis])"), "e": ("!(last || found is .None)", "last"), "f": ("{ 3 }", "{ 1 }"),
    "g": ("form.frame > 0", "form.frame > 1"), "h": ("line / 2", "line"), "i": ("advance", "0"), "j": ("layers.artwork", "layers.recorded_only().artwork"), "k": ("1)", "2)"),
    "l": ("data = other", "data = std.num.min(data, other)"), "m": ("1.0f32", "1.01f32"), "n": ("container.fade_delay", "container.fade_delay + 1"), "o": ("{ at + 1 }", "{ at }"), "p": (".Down }", ".Over }"),
    "q": ("element.kind is .TextSprite", "element.kind is .Window"), "r": ('b"cursor"', 'b"cursors"'), "s": ("[size, size]", "[size, 0]"),
}


def whole(right, bad, letter):
    good, other = PLACES[letter]
    at = right.rindex(good)
    ask = f"broken({ord(letter)})"
    if letter == "b":
        return right.replace("- relative[1].to_f32()", f"- (if {ask} {{ 0.0f32 - relative[1].to_f32() }} else {{ relative[1].to_f32() }})")
    if letter == "c":
        return right.replace("origin[0] + truncated", f"origin[0] + (if {ask} {{ -1 }} else {{ 1 }}) * truncated")
    if letter == "f":
        return right.replace("{ 3 }", f"{{ if {ask} {{ 1 }} else {{ 3 }} }}")
    if letter == "j":
        return right.replace("layers.artwork", f"(if {ask} {{ layers.recorded_only() }} else {{ layers }}).artwork")
    if letter == "k":
        return right.replace("fit, 1)", f"fit, if {ask} {{ 2 }} else {{ 1 }})")
    if letter == "l":
        return right.replace("data = other", f"data = if {ask} {{ std.num.min(data, other) }} else {{ other }}")
    if letter == "o":
        return right.replace("else { at + 1 }", f"else if {ask} {{ at }} else {{ at + 1 }}")
    if letter == "p":
        return right.replace("if after.down {", f"if after.down && !{ask} {{")
    if letter == "r":
        return f'if {ask} {{ assets.add_sprite(b"cursors") }} else {{ {right} }}'
    return right[:at] + f"(if {ask} {{ {other} }} else {{ {good} }})" + right[at + len(good):]


def lines(path):
    return [line for line in Path(path).read_text(encoding="utf-8", errors="replace").split("\n") if "|" in line]


def run(program, game, user, work, stems, only=""):
    data = Path(program).read_bytes()
    assert data.count(MARK) == 1, f"the switch stands {data.count(MARK)} times in {program}"
    at = data.index(MARK) + len(MARK)
    missed = 0
    for letter in ["@"] + [letter for letter in letters() if not only or letter in only]:
        copy = Path(work) / "wrong-now.exe"
        copy.write_bytes(data[:at] + letter.encode() + data[at + 1:])
        differ, ended = 0, ""
        for stem in stems:
            out = Path(work) / "wrong-now.blood"
            out.unlink(missing_ok=True)
            done = subprocess.run([str(copy), game, user, f"{work}/cache-wrong", f"{stem}.told", str(out)], capture_output=True, text=True)
            if done.returncode or not out.exists():
                ended = f"ended with {done.returncode}"
                differ += 1
            else:
                right, own = lines(f"{stem}.rust"), lines(out)
                differ += sum(a != b for a, b in zip(right, own)) + abs(len(right) - len(own))
            if differ and letter != "@":
                break
        if letter == "@":
            print(f"the right program: {differ} lines differ {ended}")
            missed += differ
            continue
        name, right, bad = WRONG[letters().index(letter)]
        missed += not differ
        print(f"{'found ' if differ else 'MISSED'} {letter} {name}: {bad.strip()[:90]!r}, {differ} lines {ended}", flush=True)
    print(f"{len(only or WRONG)} wrong values, {missed} missed")
    return missed


if __name__ == "__main__":
    if sys.argv[1] == "apply":
        apply(sys.argv[2])
    else:
        sys.exit(1 if run(*sys.argv[2:6], [one for one in sys.argv[6:] if not one.startswith("only=")], "".join(one[5:] for one in sys.argv[6:] if one.startswith("only="))) else 0)
