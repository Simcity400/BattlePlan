"""Writes blood/pkg/glyph/hint/styles.blood from skrifa's generated_autohint_styles.rs, whose path is the only argument."""
import pathlib
import re
import sys

source = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
out = pathlib.Path(__file__).resolve().parents[3] / "pkg/glyph/hint/styles.blood"
ZONES = {"NONE": 0, "TOP": 2, "SUB_TOP": 4, "NEUTRAL": 8, "ADJUSTMENT": 16, "X_HEIGHT": 32, "LONG": 64, "HORIZONTAL": 4, "RIGHT": 2}


def tag(name):
    return int.from_bytes(name.encode(), "big")


def plain(text):
    assert '"' not in text and "$" not in text and "\\" not in text.replace("\\u{200d}", ""), text


scripts = []
for body in re.findall(r"    ScriptClass \{\n(.*?)\n    \},", source, re.S):
    blues = [(text, sum(ZONES[z] for z in re.findall(r"BlueZones::(\w+)", zones))) for text, zones in re.findall(r'\("([^"]*)", (.*?)\),\n', body + "\n")]
    assert body.count('("') == len(blues), body
    scripts.append(dict(
        name=re.search(r'name: "([^"]*)"', body)[1], group=re.search(r"ScriptGroup::(\w+)", body)[1], tag=re.search(r'Tag::new\(b"(....)"\)', body)[1],
        down=re.search(r"hint_top_to_bottom: (\w+)", body)[1], usual=re.search(r'std_chars: "([^"]*)"', body)[1], blues=blues))
styles = [(name, int(script), feature) for name, script, feature in re.findall(r'StyleClass \{ name: "([^"]*)", index: \d+, script: &SCRIPT_CLASSES\[(\d+)\], feature: (?:None|Some\(Tag::new\(b"(....)"\)\)) \}', source)]
ranges = [(int(first), int(last), int(style), kind == "non_base_range") for kind, first, last, style in re.findall(r"    (non_base_range|base_range)\((\d+), (\d+), (\d+)\)", source)]
assert len(scripts) == source.count("    ScriptClass {\n") and len(styles) == source.count("StyleClass { name") and len(ranges) == len(re.findall(r"^    (?:non_)?base_range\(", source, re.M))
latin = next(i for i, s in enumerate(styles) if scripts[s[1]]["tag"] == "Latn" and not s[2])
hani = next(i for i, s in enumerate(styles) if scripts[s[1]]["tag"] == "Hani" and not s[2])
lines = ["""/// Which letters of a script show how its fonts sit on the lines, and which characters belong to which script: skrifa's lists, which
/// are FreeType's, written by apps/parity/D3/make_styles.py.
namespace glyph.hint

@derive(Copy, Eq) enum Group { Usual, Cjk, Indic }

/// `blues` holds a line for each height where letters end: what kind of height it is, a space, and letters that end there. `usual`
/// are letters whose strokes are as thick as most. In both, clusters stand with spaces between them.
struct Script { tag: u32, group: Group, downwards: bool, usual: str, blues: str }
/// A script, or a kind of its letters that a feature of the font gives, for example small capitals. 0 is no feature.
@derive(Copy) struct Style { script: u32, feature: u32 }
/// Characters by number, and the style they belong to. `rides` are signs that sit on others.
@derive(Copy) struct Range { first: u32, last: u32, style: u16, rides: bool }
"""]
lines.append(f"const LATIN: u16 = {latin}\nconst HANI: u16 = {hani}\n")
lines.append(f"const SCRIPTS: [Script; {len(scripts)}] = [")
groups = {"Default": ".Usual", "Cjk": ".Cjk", "Indic": ".Indic"}
for s in scripts:
    blues = "\\n".join(f"{zones} {text}" for text, zones in s["blues"])
    for text in [s["usual"]] + [text for text, _ in s["blues"]]:
        plain(text)
    lines.append(f"    // {s['name']}\n    Script {{ tag: {tag(s['tag']):#x}, group: {groups[s['group']]}, downwards: {s['down']}, usual: \"{s['usual']}\", blues: \"{blues}\" }},")
lines.append("]\n")
lines.append(f"const STYLES: [Style; {len(styles)}] = [")
for _, script, feature in styles:
    lines.append(f"    Style {{ script: {script}, feature: {tag(feature) if feature else 0:#x} }},")
lines.append("]\n")
lines.append(f"const RANGES: [Range; {len(ranges)}] = [")
for first, last, style, rides in ranges:
    lines.append(f"    Range {{ first: {first:#x}, last: {last:#x}, style: {style}, rides: {str(rides).lower()} }},")
lines.append("]")
out.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
print(len(scripts), "scripts", len(styles), "styles", len(ranges), "ranges")
