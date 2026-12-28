"""Refuse colour and size literals in the code that lays out and draws widgets (Python 3.11+).

usage: python tools/check-widget-literals.py [--root DIR]

pkg/widget takes its visual values from the styles (pkg/draw/style, made from design/*.json) or from the data. There, outside
tests, a colour is refused, written as a text (`#rrggbb`, `rgb(`, `oklch(`...) or as `Rgba.of` with numbers other than white,
black and nothing, and so is a decimal number that is a look. Sizes, opacities and times are decimal in Blood and counts are
whole, so whole numbers are not read. A decimal one is arithmetic, and passes, when it is 0 or 1, a number of MATHS, or one of
PLAIN that is not added to or taken from anything: `width / 2.0` halves, `x + 2.0` moves by two points. There is no list of
exceptions: a number that means something belongs where that meaning lives, a look in design/*.json.

The widget frame owns the foot under the picture: the scope or common unit, the drill path and the additive Total. A mark key
whose part after the family name is `foot`, `crumb`, `end-note`, `scope` or `total` is refused in every other file of pkg/widget.

Controls come from one kit: draw.controls has their sizes and ui.controls draws them. A control's own size (`field_height`,
`switch_width`...) read anywhere else is how a row or control of one's own begins, and is refused in the packages of CONTROLLED.

A key that a person can bind is read from the keymap: naming one in code (BINDABLE) is refused outside KEY_HOMES.
"""
import argparse
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import check_support
import source

HELP = "take the value from the styles or the data; a new value goes in design/*.json"
DECIMAL = re.compile(r"(\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)_?(f32|f64)?")
PLAIN = frozenset([0.5, 2.0, 3.0, 6.0, 12.0, 24.0, 180.0, 255.0, 360.0, 8760.0, *(float(f"1e{power}") for power in range(-6, 19))])
MATHS = frozenset([1.5707964, 3.1415927, 6.2831855, 0.70710677, 1.17549435e-38, 2.2250738585072014e-308])
COLOUR = re.compile(r"#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\s*\(", re.IGNORECASE)
COLOUR_OF = re.compile(r"\bRgba\.of\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,")
FOOT_HOME = "pkg/widget/core/foot.blood"
FOOT_KEY = re.compile(r'\bKey\.of\(\(\s*"[\w -]+"\s*,\s*"((?:foot|crumb|end-note|scope|total)(?:[ -][\w -]*)?)"')
CONTROLLED = ("app", "dash", "map", "tray", "views", "widget")
CONTROL_SIZE = re.compile(
    r"\.(?:field_height|field_pad_x|button_small_height|button_small_pad_x|switch_width|switch_height|switch_knob_size|switch_knob_inset|segment_height|segment_track_pad"
    r"|settings_row_min_height|settings_row_tight_height|widget_settings_row_height|popover_action_size|widget_action_size|slider_thumb_size|settings_slider_width"
    r"|widget_slider_width|settings_readout_width)\b")
CONTROL_HELP = "a control draws itself: use ui.controls, and draw.controls for a size"
KEYED = ("app", "map", "tray", "ui")
KEY_HOMES = {
    "pkg/app/base/routing.blood": "what a key of the system is called in the keymap",
    "pkg/app/menus/hearing.blood": "the same for a key that a menu hears",
}
BINDABLE = re.compile(r"\.(?:F(?:1|3|4|5|7|8|9|1[1-9])|Slash)\b")
KEY_HELP = "a bindable key written as code: read its action's chords from the keymap (settings.keys)"


def is_look(value, before, after):
    """Whether a decimal number stands for how something looks, by what stands on both sides of it."""
    if value in (0.0, 1.0) or value in MATHS:
        return False
    return value not in PLAIN or value != 0.5 and bool({before, after} & {"+", "-"})


def literals(text):
    """(line, what) for each look written into the code."""
    tests, tokens, found = source.test_spans(text), source.lex(text), []
    for at, (kind, value, place) in enumerate(tokens):
        if kind == "text" and (colour := COLOUR.search(value)):
            found.append((place, f"colour {colour[0].strip()}"))
        elif kind == "number" and (number := DECIMAL.fullmatch(value)) and ("." in value or number[2]):
            before, after = tokens[at - 1].value if at else "", tokens[at + 1].value if at + 1 < len(tokens) else ""
            if before == "-" and at > 1 and tokens[at - 2].kind == "sign" and tokens[at - 2].value not in (")", "]"):
                before = ""
            if before != "." and is_look(float(number[1].replace("_", "")), before, after):
                found.append((place, f"number {value}"))
    for colour in COLOUR_OF.finditer(source.mask(text)):
        if set(colour.groups()) not in ({"0"}, {"255"}):
            found.append((colour.start(), f"colour {colour[0].rstrip(',')})"))
    return [(source.line_of(text, place), what) for place, what in sorted(found) if not source.within(tests, place)]


def matches(pattern, text, code):
    tests = source.test_spans(text)
    return [(source.line_of(text, found.start()), found) for found in pattern.finditer(code) if not source.within(tests, found.start())]


def scan(root):
    tree, lines = check_support.workspace(root), []
    missing = [name for name in (FOOT_HOME, *KEY_HOMES) if (tree / name).parents[1].is_dir() and not (tree / name).is_file()]
    lines += [f"{name}: named in tools/check-widget-literals.py but missing; name the file that has its part now" for name in missing]
    for package in sorted({"widget", *CONTROLLED, *KEYED}):
        for path in sorted((tree / "pkg" / package).rglob("*.blood")):
            name = path.relative_to(tree).as_posix()
            if source.is_test(name) or path.name == "package.blood":
                continue
            text = path.read_text(encoding="utf-8")
            code, at = source.mask(text), path.relative_to(root).as_posix()
            if package == "widget":
                lines += [f"{at}:{line}: {what}: {HELP}" for line, what in literals(text)]
                if name != FOOT_HOME:
                    lines += [f"{at}:{line}: paints a foot {found[1]!r}: the widget frame owns it ({FOOT_HOME})" for line, found in matches(FOOT_KEY, text, text)]
            if package in CONTROLLED:
                lines += [f"{at}:{line}: control size {found[0]}: {CONTROL_HELP}" for line, found in matches(CONTROL_SIZE, text, code)]
            if package in KEYED and name not in KEY_HOMES:
                lines += [f"{at}:{line}: {found[0]}: {KEY_HELP}" for line, found in matches(BINDABLE, text, code)]
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    lines = scan(parser.parse_args(argv).root.resolve())
    print("\n".join([*lines, f"widget-literals: {len(lines)} refused" if lines else "widget-literals: OK"]))
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main())
