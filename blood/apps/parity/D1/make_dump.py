"""Writes dump.blood: for each type of `draw.style`, a function that prints a value as Rust's `{:?}` prints its own.

usage: python make_dump.py        reads pkg/draw/style/*.blood and pkg/glyph/glyph.blood beside this folder
"""
import re
from pathlib import Path

HERE = Path(__file__).resolve().parent
PKG = HERE.parents[2] / "pkg"
SOURCES = [*sorted((PKG / "draw" / "style").glob("*.blood")), PKG / "draw" / "controls" / "metrics.blood", PKG / "draw" / "icons" / "icons.blood", PKG / "glyph" / "glyph.blood"]
NUMBERS = {"f32", "f64", "bool", "u8", "u16", "u32", "u64", "i32", "str"}
# Fields that only the Blood type has, and types Rust writes as a tuple or a bare list.
EXTRA = {("Tokens", "spring")}
TUPLES = {"ColourRoles", "Scale", "Seen"}
LISTS = {"Span"}
# What Rust calls the same type.
NAMES = {"SwitchSize": "Switch", "ControlSize": "Control", "SegmentSize": "Segment", "IconButtonSize": "IconButton", "RowSize": "Row", "SliderSize": "Slider", "KeycapSize": "Keycap", "MenuSize": "Menu", "ChipSize": "Metrics", "PageMeasures": "Measures"}
WANTED = ["TypeRole", "Option<bool>", "Vec<BuiltInTheme>", "SwitchSize", "ControlSize", "SegmentSize", "IconButtonSize", "RowSize", "SliderSize", "KeycapSize", "MenuSize", "ChipSize", "PageMeasures", "Part", "ColourRole", "ChromeStyle", "Vec<ColourRole>", "Option<str>", "Option<f32>", "[f32; 3]", "[f64; 3]", "[u32; 4]", "(f32, f32)", "Vec<Srgb8>", "Option<Spring>", "Option<Motion>", "Tokens", "Theme", "FamilyStyles", "Backdrop", "GlassRecipe", "GateReport", "Follower", "Hsv"]


def split(text):
    parts, depth, start = [], 0, 0
    for i, c in enumerate(text):
        depth += c in "[(<{"
        depth -= c in "])>}"
        if depth == 0 and c in ",\n":
            parts.append(text[start:i])
            start = i + 1
    return [part.strip() for part in [*parts, text[start:]] if part.strip()]


def body(text, at):
    depth = 0
    for i in range(at, len(text)):
        depth += text[i] == "{"
        depth -= text[i] == "}"
        if depth == 0:
            return text[at + 1:i]


def declarations():
    out = {}
    for path in SOURCES:
        text = re.sub(r"//.*", "", path.read_text(encoding="utf-8"))
        space = re.search(r"^namespace (\S+)", text, re.M)[1]
        for m in re.finditer(r"^(?:pub |priv )?(struct|enum) (\w+) (\{)", text, re.M):
            parts = split(body(text, m.start(3)))
            if m[1] == "struct":
                fields = [re.match(r"(?:pub |priv )?(\w+): ([^=]+?)(?: = .*)?$", part).groups() for part in parts]
            else:
                fields = parts
            out[m[2]] = (space, m[1], fields)
    return out


TYPES = declarations()
done, made = [], {}


def name_of(kind):
    return re.sub(r"\W+", "_", kind).strip("_").lower()


def printer(kind):
    """The name of the function that prints `kind`, made when first asked for."""
    kind = kind.strip().removeprefix("glyph.").removeprefix("draw.style.").removeprefix("draw.controls.")
    if kind in NUMBERS:
        return f"put_{kind}"
    if kind in made:
        return made[kind]
    made[kind] = "put_" + name_of(kind)
    lines = []
    if kind.startswith("["):
        inner, _, count = kind[1:-1].rpartition(";")
        lines = ['    out.push("[")', f"    for i in 0..{count.strip()} {{", '        if i > 0 { out.push(", ") }', f"        {printer(inner)}(mut out, x[i])", "    }", '    out.push("]")']
        full = f"[{full_name(inner)}; {count.strip()}]"
    elif kind.startswith("("):
        parts = split(kind[1:-1])
        lines = ['    out.push("(")']
        for i, part in enumerate(parts):
            lines += ['    out.push(", ")'] * (i > 0) + [f"    {printer(part)}(mut out, x.{i})"]
        lines.append('    out.push(")")')
        full = full_name(kind)
    elif kind.startswith("Vec<"):
        inner = kind[4:-1]
        lines = ['    out.push("[")', "    for i in 0..x.len() {", '        if i > 0 { out.push(", ") }', f"        {printer(inner)}(mut out, x[i])", "    }", '    out.push("]")']
        full = full_name(kind)
    elif kind.startswith("Option<"):
        inner = kind[7:-1]
        lines = ['    if x is .Some(held) {', '        out.push("Some(")', f"        {printer(inner)}(mut out, held)", '        out.push(")")', '    } else { out.push("None") }']
        full = full_name(kind)
    else:
        space, what, fields = TYPES[kind]
        full = f"{space}.{kind}"
        if what == "struct" and kind in TUPLES:
            lines = [f'    out.push("{kind}(")', f"    {printer(fields[0][1])}(mut out, x.{fields[0][0]})", '    out.push(")")']
        elif what == "struct":
            open_, close = ("[", "]") if kind in LISTS else (f"{NAMES.get(kind, kind)} {{ ", " }")
            lines = [f'    out.push("{open_}")']
            first = True
            for field, of in fields:
                if (kind, field) in EXTRA:
                    continue
                label = "" if kind in LISTS else f"{field}: "
                lines += [f'    out.push("{"" if first else ", "}{label}")', f"    {printer(of)}(mut out, x.{field})"]
                first = False
            lines.append(f'    out.push("{close}")')
        else:
            lines = ["    match x {"]
            for case in fields:
                if m := re.match(r"(\w+) \{(.*)\}$", case, re.S):
                    named = [part.split(": ") for part in split(m[2])]
                    lines += [f"        .{m[1]} {{ {', '.join(n for n, _ in named)} }} => {{", f'            out.push("{m[1]} {{ ")']
                    for i, (n, of) in enumerate(named):
                        lines += [f'            out.push("{", " if i else ""}{n}: ")', f"            {printer(of)}(mut out, {n})"]
                    lines += ['            out.push(" }")', "        }"]
                    continue
                m = re.match(r"(\w+)(?:\((.*)\))?$", case, re.S)
                word, held = m[1], m[2]
                if held is None:
                    lines.append(f'        .{word} => out.push("{word}")')
                elif (kind, word) == ("Easing", "Spring"):
                    lines.append(f'        .{word}(_) => out.push("{word}")')
                else:
                    lines += [f"        .{word}(held) => {{", f'            out.push("{word}(")', f"            {printer(held)}(mut out, held)", '            out.push(")")', "        }"]
            lines.append("    }")
    done.append((made[kind], full, lines))
    return made[kind]


def full_name(kind):
    kind = kind.strip().removeprefix("glyph.").removeprefix("draw.style.").removeprefix("draw.controls.")
    if kind in NUMBERS:
        return kind
    if kind.startswith("["):
        inner, _, count = kind[1:-1].rpartition(";")
        return f"[{full_name(inner)}; {count.strip()}]"
    if kind.startswith("("):
        return "(" + ", ".join(full_name(part) for part in split(kind[1:-1])) + ")"
    if m := re.match(r"(Vec|Option)<(.*)>$", kind):
        return f"{m[1]}<{full_name(m[2])}>"
    return f"{TYPES[kind][0]}.{kind}"


for kind in WANTED:
    printer(kind)
out = ["/// Written by make_dump.py; do not edit. Prints a value as Rust's `{:?}` does.", "namespace parity_d1", ""]
out += [
    "priv fn put_f32(mut out: str, x: f32) { game.text.push_debug_f32(mut out, x) }",
    "priv fn put_f64(mut out: str, x: f64) { game.text.push_debug(mut out, x) }",
    'priv fn put_bool(mut out: str, x: bool) { out.push(if x { "true" } else { "false" }) }',
    'priv fn put_str(mut out: str, x: str) { out.push("\\"$x\\"") }',
    *(f'priv fn put_{kind}(mut out: str, x: {kind}) {{ out.push("$x") }}' for kind in ("u8", "u16", "u32", "u64", "i32")),
]
for name, full, lines in done:
    out += [f"pub fn {name}(mut out: str, x: {full}) {{", *lines, "}"]
(HERE / "dump.blood").write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")
print(f"{len(done)} types")
