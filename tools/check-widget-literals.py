"""Refuse colour, pixel and duration literals in the code that lays out and draws widgets (Python 3.11+).

usage: python tools/check-widget-literals.py [--write | --colour-roles] [--root DIR]

The dev-app visual packages in Cargo.toml, every widget-* crate and the three legacy app-base
chrome modules take their visual values from scene-style or the data. NON_VISUAL names the
widget-data modules concerned with value semantics, formatting and arithmetic. They re-enter
the check when they use a drawing type.

In the checked Rust sources, outside tests, a numeric literal other than 0 or 1 and a colour written
in a string (`#rrggbb`, `rgb(`, `rgba(`, `hsl(`, `oklch(`...) are counted per file. Test code is
left out: files under tests/ or benches/, files named tests.rs or *_tests.rs, and items behind
`#[cfg(test)]`. Comments, tuple fields (`pair.1`) and lifetimes are not literals.

tools/widget-literals-ratchet.json lists the files that still hold literals with their count;
it only falls. A file above its count, or unlisted with any, fails; a file below its count fails
until `--write` lowers the entry. `--write` never raises an entry.

The widget frame owns the foot under the picture: the scope or common unit, the drill path and the
additive Total, measured by the panel before the family lays out (crates/widget-core/src/frame.rs).
A family describes its foot through `Family::foot` and never paints one: a mark key whose part
after the family name is `foot`, `crumb`, `end-note`, `scope` or `total` fails anywhere else in the
checked widget code.

`--colour-roles` reports, without failing, every `ColourRole::` path in the same checked code:
a widget draws a colour by reading its family's binding (a field such as `st.rank_ink`), so each
path is a colour the gate does not see. It is not enforced yet; the count falls to zero as the
widgets move to their bindings.

Controls come from one kit: scene-controls draws their faces without egui, chrome-controls adds
focus, access, density and the egui painters, and its retained adapter is crates/app-ui/src/menu/
controls.rs (KIT names it, its painter and the module that declares its marks). In the app's UI
crates (CONTROL_CRATES), outside tests and outside the kit, the gate counts per file: an egui
control constructor (checkbox, radio, slider, combo box, selectable label), a retained control
look or mark (`Look::Row`, `Look::Segment`, `Kind::Switch {`...), and a read of a control's own
size token (`field_height`, `switch_width`, `popover_action_size`...), which is how an ad-hoc
row or control sizes itself. tools/controls-ratchet.json lists the files still holding them with
their count and only falls, as the literal ratchet does; `--write` lowers both.
"""
import argparse
import json
import re
import sys
from pathlib import Path

from check_support import mask_rust
from dev_visual import visual_crates

ROOT = Path(__file__).resolve().parents[1]
RATCHET = Path("tools") / "widget-literals-ratchet.json"
HELP = "take the value from scene_style::Tokens, the family's FamilyStyle or the data; a new value goes in design/*.json"
NUMBER = re.compile(
    r"0[xX][0-9a-fA-F_]+|0[oO][0-7_]+|0[bB][01_]+"
    r"|\d[\d_]*(?:\.(?![.a-zA-Z_])[\d_]*)?(?:[eE][+-]?[\d_]+)?"
)
SUFFIX = re.compile(r"(?:u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize|f32|f64)")
COLOUR = re.compile(r"#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\s*\(", re.IGNORECASE)
CHAR = re.compile(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'")
RAW = re.compile(r'b?r(#*)"')
CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
DRAWS = re.compile(r"\b(?:Out|SceneBuilder|Ctx|Rect|RectStyle)\b")
LEGACY_CHROME = (
    "crates/app-base/src/details_layout.rs",
    "crates/app-base/src/shield_flag.rs",
    "crates/app-base/src/style.rs",
)
NON_VISUAL = {
    "crates/widget-data/src/body.rs": "the body-state decision table and its sentences; drawing them is states.rs",
    "crates/widget-data/src/date.rs": "calendar arithmetic and date text",
    "crates/widget-core/src/date_axis.rs": "the date tick ladder: which calendar steps label and mark a span, and their text",
    "crates/widget-data/src/fixed.rs": "fixed-point decimal arithmetic",
    "crates/widget-data/src/model/series/mod.rs": "the series reading: its value range, scale and wire encoding",
    "crates/widget-data/src/format.rs": "number and text formatting rules: digits, rounding, separators, suffixes",
    "crates/widget-data/src/value.rs": "value semantics: known, partial, missing and their comparisons",
}

KIT = {
    "crates/app-ui/src/menu/controls.rs": "the kit's retained adapter: every control builder",
    "crates/app-ui/src/menu/paint.rs": "the kit's retained painter, which hands each look to chrome-controls",
    "crates/app-ui/src/menu/mod.rs": "declares the looks and marks the kit draws",
}
CONTROL_CRATES = ("app-ui", "app-base", "app-shell", "app-details", "app-details-ui", "recorder-app")
CONTROLS_RATCHET = Path("tools") / "controls-ratchet.json"
CONTROL_HELP = "draw it with the controls kit (scene-controls and chrome-controls, or the retained adapter in crates/app-ui/src/menu/controls.rs)"
CONTROL_CALL = re.compile(r"\bui\.(?:checkbox|radio|radio_value|selectable_label|selectable_value|toggle_value)\s*\(|\begui::(?:Checkbox|RadioButton|Slider|ComboBox|DragValue|SelectableLabel)\b|\begui::Button::selectable\b")
CONTROL_LOOK = re.compile(r"\bLook::(?:Row|Button|Segment|Ghost|Field|Refused|Slider|Search|Nav|Swatch)\b|\b(?:Kind|Mark)::(?:Switch|Thumb)\s*\{")
CONTROL_SIZE = re.compile(
    r"\.(?:field_height|field_pad_x|button_small_height|button_small_pad_x|switch_width|switch_height|switch_knob_size|switch_knob_inset"
    r"|segment_height|segment_track_pad|settings_row_min_height|settings_row_tight_height|widget_settings_row_height"
    r"|popover_action_size|widget_action_size|slider_thumb_size|settings_slider_width|widget_slider_width|settings_readout_width)\b"
)


def control_findings(text):
    """(line, what) for each control drawn outside the kit, outside test items."""
    code = mask_rust(text)
    skip = test_spans(code)
    found = []
    for pattern, kind in ((CONTROL_CALL, "egui control"), (CONTROL_LOOK, "control look"), (CONTROL_SIZE, "control size")):
        for m in pattern.finditer(code):
            if any(a <= m.start() < b for a, b in skip):
                continue
            found.append((code.count("\n", 0, m.start()) + 1, f"{kind} {m[0].strip().rstrip('({').strip()}"))
    return sorted(found)


def control_checked(relative):
    parts = relative.parts
    if relative.suffix != ".rs" or len(parts) < 3 or parts[0] != "crates" or relative.as_posix() in KIT:
        return False
    if parts[1] not in CONTROL_CRATES and not parts[1].startswith("widget-"):
        return False
    if parts[2] != "src" or "tests" in parts[3:-1]:
        return False
    return not (relative.name == "tests.rs" or relative.name.endswith("_tests.rs"))


def control_scan(root, problems=None):
    problems = [] if problems is None else problems
    for name in KIT:
        if (root / Path(*Path(name).parts[:2])).is_dir() and not (root / name).is_file():
            problems.append(f"{name}: listed in KIT but missing; remove it from the list")
    counts, lines = {}, []
    crates = root / "crates"
    if not crates.is_dir():
        return counts, lines
    directories = set(crates.glob("widget-*")) | {crates / name for name in CONTROL_CRATES}
    for path in sorted(path for directory in directories for path in (directory / "src").rglob("*.rs")):
        relative = path.relative_to(root)
        if not control_checked(relative):
            continue
        found = control_findings(path.read_text(encoding="utf-8"))
        if found:
            name = relative.as_posix()
            counts[name] = len(found)
            lines += [f"{name}:{line}: {what}" for line, what in found]
    return counts, lines


KEY_CRATES = ("app-ui", "app-base", "app-shell", "app-details", "app-runtime", "app-state", "viewer", "viewer-combat")
KEY_HOMES = {
    "crates/app-state/src/keys.rs": "the keymap: every action's default chords",
    "crates/app-base/src/input.rs": "the translation between egui's keys and the keymap's",
    "crates/viewer/src/keys.rs": "the map's bindings, as the host hands them",
    "crates/viewer/src/controls/walker.rs": "a scripted walk names held keys in its start file",
}
BINDABLE = re.compile(r"Key::(?:F1|F3|F4|F5|F6|F7|F8|F9|F11|F12|F13|Slash|Plus|Minus|Equals)|Key::Char\('/'\)")
DEFINES_CRATES = ("app-state", "app-base", "app-details", "app-runtime", "app-ui")
INSTALLED_DEFINES = re.compile(r"GameSpeeds|Loader::defines|loader\.defines\(\)")


def test_source(relative):
    return "tests" in relative.parts[:-1] or relative.name == "tests.rs" or relative.name.endswith("_tests.rs")


def key_scan(root, problems):
    crates = root / "crates"
    for name in KEY_HOMES:
        if (root / Path(*Path(name).parts[:2])).is_dir() and not (root / name).is_file():
            problems.append(f"{name}: listed in KEY_HOMES but missing; remove it from the list")
    for crate in sorted(set(KEY_CRATES) | set(DEFINES_CRATES)):
        source = crates / crate / "src"
        if not source.is_dir():
            continue
        for path in sorted(source.rglob("*.rs")):
            relative = path.relative_to(root)
            if test_source(relative):
                continue
            code = mask_rust(path.read_text(encoding="utf-8"))
            skip = test_spans(code)
            rules = []
            if crate in KEY_CRATES and relative.as_posix() not in KEY_HOMES:
                rules.append((BINDABLE, "a bindable key written as code: read its action's chords from the keymap (app_state::keys)"))
            if crate in DEFINES_CRATES:
                rules.append((INSTALLED_DEFINES, "the playback rate reads the installed game's defines: take the speed levels from the recording"))
            for pattern, why in rules:
                for m in pattern.finditer(code):
                    if not any(a <= m.start() < b for a, b in skip):
                        problems.append(f"{relative.as_posix()}:{code.count(chr(10), 0, m.start()) + 1}: {m[0]}: {why}")


def ratchet_errors(counts, lines, listed, help_text, write_hint):
    errors = []
    for name in sorted(name for name, count in counts.items() if count > listed.get(name, 0)):
        errors += [line for line in lines if line.startswith(name + ":")]
        errors.append(f"{name}: {counts[name]} found, the ratchet allows {listed.get(name, 0)}: {help_text}")
    for name, count in sorted(listed.items()):
        if counts.get(name, 0) < count:
            errors.append(f"{name}: {counts.get(name, 0)} now, below the ratchet's {count}; {write_hint}")
    return errors


def tokens(text):
    """(kind, offset, text) for each number and each string literal; comments are skipped."""
    i, n = 0, len(text)
    while i < n:
        ch = text[i]
        if text.startswith("//", i):
            end = text.find("\n", i)
            i = n if end < 0 else end
        elif text.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    i += 1
        elif (m := RAW.match(text, i)) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            close = '"' + m[1]
            end = text.find(close, m.end())
            end = n if end < 0 else end
            yield "string", i, text[m.end():end]
            i = end + len(close)
        elif ch == '"' or (ch == "b" and text.startswith('b"', i) and (i == 0 or not text[i - 1].isalnum())):
            start = i + (2 if ch == "b" else 1)
            j = start
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            yield "string", i, text[start:j]
            i = j + 1
        elif ch == "'":
            m = CHAR.match(text, i)
            i = m.end() if m else i + 1
        elif ch.isalpha() or ch == "_":
            j = i
            while j < n and (text[j].isalnum() or text[j] == "_"):
                j += 1
            i = j
        elif ch.isdigit():
            m = NUMBER.match(text, i)
            j = m.end()
            s = SUFFIX.match(text, j)
            if s:
                j = s.end()
            if not (i > 0 and text[i - 1] == "."):
                yield "number", i, m[0]
            i = j
        else:
            i += 1


def test_spans(text):
    """Byte spans of items behind #[cfg(test)]."""
    spans = []
    for m in CFG_TEST.finditer(text):
        i, depth = m.end(), 0
        while i < len(text):
            ch = text[i]
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    i += 1
                    break
            elif ch == ";" and depth == 0:
                i += 1
                break
            i += 1
        spans.append((m.start(), i))
    return spans


def value(literal):
    digits = literal.replace("_", "")
    try:
        if digits[:2].lower() == "0x":
            return int(digits, 16)
        if digits[:2].lower() == "0o":
            return int(digits, 8)
        if digits[:2].lower() == "0b":
            return int(digits, 2)
        return float(digits)
    except ValueError:
        return None


def findings(text):
    """(line, what) for each literal outside test items."""
    skip = test_spans(text)
    out = []
    for kind, offset, literal in tokens(text):
        if any(a <= offset < b for a, b in skip):
            continue
        line = text.count("\n", 0, offset) + 1
        if kind == "number":
            if value(literal) not in (0, 1):
                out.append((line, f"number {literal}"))
        else:
            out += [(line, f"colour {m[0].strip()}") for m in COLOUR.finditer(literal)]
    return out


def checked(relative, visual):
    if relative.as_posix() in LEGACY_CHROME:
        return True
    parts = relative.parts
    if len(parts) < 3 or parts[0] != "crates" or not (parts[1].startswith("widget-") or parts[1] in visual) or relative.suffix != ".rs":
        return False
    if "tests" in parts[2:-1] or "benches" in parts[2:-1] or parts[2] in ("tests", "benches"):
        return False
    return not (relative.name == "tests.rs" or relative.name.endswith("_tests.rs"))


def exempt(name, text, problems):
    if name not in NON_VISUAL:
        return False
    skip = test_spans(text)
    drawing = [m for m in DRAWS.finditer(text) if not any(a <= m.start() < b for a, b in skip)]
    if drawing:
        line = text.count("\n", 0, drawing[0].start()) + 1
        problems.append(f"{name}:{line}: names {drawing[0][0]}, so it draws and is checked; remove it from NON_VISUAL")
        return False
    return True


def sources(root):
    visual = visual_crates(root)
    crates = root / "crates"
    directories = {path for path in crates.glob("widget-*")} | {crates / name for name in visual}
    paths = [path.relative_to(root) for directory in directories for path in directory.rglob("*.rs")]
    paths.extend(Path(name) for name in LEGACY_CHROME if (root / name).is_file())
    return sorted(path for path in paths if checked(path, visual))


def scan(root, problems=None):
    problems = [] if problems is None else problems
    counts, lines = {}, []
    for name in sorted(NON_VISUAL):
        crate = root / Path(name).parents[1]
        if crate.is_dir() and not (root / name).is_file():
            problems.append(f"{name}: listed in NON_VISUAL but missing; remove it from the list")
    for name in LEGACY_CHROME:
        crate = root / Path(*Path(name).parts[:2])
        if crate.is_dir() and not (root / name).is_file():
            problems.append(f"{name}: listed in LEGACY_CHROME but missing; remove it from the list")
    for relative in sources(root):
        path = root / relative
        text = path.read_text(encoding="utf-8")
        problems += foot_painters(relative.as_posix(), text)
        if exempt(relative.as_posix(), text, problems):
            continue
        found = findings(text)
        if found:
            name = relative.as_posix()
            counts[name] = len(found)
            lines += [f"{name}:{line}: {what}" for line, what in found]
    return counts, lines


FOOT_OWNER = "crates/widget-core/src/frame.rs"
FOOT_KEY = re.compile(r'Key::of\(\(\s*"[\w-]+"\s*,\s*"((?:foot|crumb|end-note|scope|total)(?:[ -][\w -]*)?)"')


def foot_painters(name, text):
    """Each mark the file paints under a foot key, which only the widget frame may paint."""
    if name == FOOT_OWNER:
        return []
    skip = test_spans(text)
    found = [m for m in FOOT_KEY.finditer(text) if not any(a <= m.start() < b for a, b in skip)]
    return [f"{name}:{text.count(LINE, 0, m.start()) + 1}: paints a foot {m[1]!r}; the widget frame owns the foot, so describe it in Family::foot" for m in found]


LINE = "\n"
ROLE_PATH = re.compile(r"\bColourRole::[A-Za-z_]+")


def colour_roles(root):
    hits = []
    for relative in sources(root):
        text = (root / relative).read_text(encoding="utf-8")
        skip = test_spans(text)
        for m in ROLE_PATH.finditer(text):
            if not any(a <= m.start() < b for a, b in skip):
                hits.append((relative.as_posix(), text.count("\n", 0, m.start()) + 1, m[0]))
    return hits


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--write", action="store_true", help="lower the ratchet to the current counts")
    parser.add_argument("--colour-roles", action="store_true", help="report ColourRole paths in widget code (not enforced)")
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)
    root = args.root
    if args.colour_roles:
        hits = colour_roles(root)
        for name, line, path in hits:
            print(f"{name}:{line}: {path}: read the family's binding instead")
        print(f"colour-roles: {len(hits)} path(s) on {len({(n, l) for n, l, _ in hits})} line(s) in {len({n for n, _, _ in hits})} file(s), not enforced")
        return 0
    ratchet_path = root / RATCHET
    listed = json.loads(ratchet_path.read_text(encoding="utf-8")) if ratchet_path.is_file() else {}
    controls_path = root / CONTROLS_RATCHET
    controls_listed = json.loads(controls_path.read_text(encoding="utf-8")) if controls_path.is_file() else {}
    problems = []
    counts, lines = scan(root, problems)
    control_counts, control_lines = control_scan(root, problems)
    raised = sorted(name for name, count in counts.items() if count > listed.get(name, 0))
    controls_raised = sorted(name for name, count in control_counts.items() if count > controls_listed.get(name, 0))
    if args.write:
        if problems:
            for problem in problems:
                print(problem)
            return 1
        if raised or controls_raised:
            for name in raised:
                print(f"{name}: {counts[name]} literal(s), above the ratchet's {listed.get(name, 0)}; it only falls")
            for name in controls_raised:
                print(f"{name}: {control_counts[name]} control(s) outside the kit, above the ratchet's {controls_listed.get(name, 0)}; it only falls")
            return 1
        ratchet_path.write_text(json.dumps(dict(sorted(counts.items())), indent=2) + "\n", encoding="utf-8", newline="\n")
        if control_counts or controls_path.is_file():
            controls_path.write_text(json.dumps(dict(sorted(control_counts.items())), indent=2) + "\n", encoding="utf-8", newline="\n")
        print(f"widget-literals: wrote {len(counts)} file(s); controls: wrote {len(control_counts)} file(s)")
        return 0
    errors = list(problems)
    errors += ratchet_errors(control_counts, control_lines, controls_listed, CONTROL_HELP, "run python tools/check-widget-literals.py --write")
    for name in raised:
        errors += [line for line in lines if line.startswith(name + ":")]
        errors.append(f"{name}: {counts[name]} literal(s), the ratchet allows {listed.get(name, 0)}: {HELP}")
    for name, count in sorted(listed.items()):
        if counts.get(name, 0) < count:
            errors.append(f"{name}: {counts.get(name, 0)} literal(s) now, below the ratchet's {count}; run python tools/check-widget-literals.py --write")
    for error in errors:
        print(error)
    if errors:
        return 1
    print(f"widget-literals: OK ({sum(counts.values())} literal(s) left in {len(counts)} file(s); {sum(control_counts.values())} control(s) outside the kit in {len(control_counts)} file(s))")
    return 0


if __name__ == "__main__":
    sys.exit(main())
