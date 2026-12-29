"""Writes doors.blood: every line of every hooks.def of the collector but the core's own, and which of our callbacks stand there, for the comparison to call them as the DLL does.

    python doors.py"""
from pathlib import Path
import re

here = Path(__file__).resolve().parent
packages = here.parents[2] / "pkg"
collector = packages / "collector"
ASKED = {"BEFORE": ("before",), "AFTER": ("after",), "BOTH": ("before", "after"), "NOTICE": ("notice",), "NEITHER": ()}


def camel(name):
    return "".join(part[:1].upper() + part[1:] for part in name.split("_"))


families, lines, marks, later, calls = {}, [], [], [], {"before": [], "after": [], "notice": []}
for path in sorted(collector.rglob("hooks.def")):
    folder = path.parent.relative_to(collector).as_posix()
    if folder in ("core", "native"):
        continue
    namespace = "collector." + folder.replace("/", ".")
    text = path.read_text(encoding="utf-8")
    noted = set(re.findall(r"^NOTE\((\w+)", text, re.M))
    behind = set(re.findall(r"^NOTE\((\w+)[^\n]*\bREADS\b", text, re.M))
    for line in text.splitlines():
        kind, _, rest = line.partition("(")
        rest = re.sub(r"WITHIN\((\w+), *\w+\)", r"\1", rest)
        words = [word.strip(" )") for word in rest.split(",")]
        if kind == "FAMILY":
            families[words[0]] = (folder, words[1].strip('"'))
        # Of the daily round over the opinions no watch is made: the looks ask for it.
        if kind == "MARKS" and words[0] != "opinion_rounds":
            marks.append(words[0])
        if kind in ("FAMILY", "MARKS", "NOTE", "OWN", "PASS") or not line.strip():
            continue
        number = len(lines)
        if kind == "TAP" and words[0] in noted:
            words[4] = "BEFORE"
        if words[0] in behind:
            later.append(str(number))
        lines.append((words[0], int(words[5], 16), words[1], words[4], kind))
        for when in ASKED[words[4]]:
            calls[when].append(f"        {number} => {namespace}.{words[0]}_{when}(mut {'notice' if when == 'notice' else 'call'})\n")
text = f"""/// Written by doors.py from the hooks.def of pkg/collector. Change those.
namespace parity_collector

/// A line of a hooks.def: where it stands, and what it asks for.
struct Line {{ name: str, site: u64, hook: collector.timing.Hook, asks: Asks, is_seen: bool }}
@derive(Copy, Eq) enum Asks {{ Before, After, Both, Notice, Neither }}
fn lines() -> Vec<Line> {{ [
{"".join(f'    Line {{ name: "{name}", site: 0x{site:x}, hook: .{camel(name)}, asks: .{asks.capitalize()}, is_seen: {str(kind == "CALL_SEEN").lower()} }}' + chr(10) for name, site, _, asks, kind in lines)}] }}
/// What the callbacks of all units may use.
bundle Hooked = {{ collector.core.Hooked, collector.workers.balance.Balances }}
/// The folder of each family below pkg/collector.
fn folder_of(family: collector.timing.Family) -> str {{
    match family {{
{"".join(f'        .{camel(family)} => "{folder}"' + chr(10) for family, (folder, _) in families.items())}        _ => ""
    }}
}}
/// Its name in the status.
fn status_name(family: collector.timing.Family) -> str {{
    match family {{
{"".join(f'        .{camel(family)} => "{name}"' + chr(10) for family, (_, name) in families.items())}        _ => ""
    }}
}}
"""
text += "/// Every watch by its name.\nfn watches() -> Vec<(str, collector.timing.Marks)> { [\n" + "".join(f'    ("{camel(name)}", .{camel(name)})' + chr(10) for name in marks) + "] }\n"
for when, does, given in (("before", "call_before", "Call"), ("after", "call_after", "Call"), ("notice", "give_notice", "Notice")):
    name = given.lower()
    text += f"""fn {does}(line: u64, mut {name}: collector.core.{given}) -> bool needs {{ Hooked }} {{
    match line {{
{"".join(calls[when])}        _ => true
    }}
}}
"""
text += f"/// Whether the callback looks at the game behind the gate, and not at the call (READS).\nfn reads_later(line: u64) -> bool {{\n    match line {{\n        {' | '.join(later)} => true\n        _ => false\n    }}\n}}\n"
(here / "doors.blood").write_text(text, encoding="utf-8", newline="\n")
print(len(lines), "hooks of", len(families), "families")
