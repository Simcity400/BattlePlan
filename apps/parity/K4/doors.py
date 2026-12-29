"""Writes doors.blood: which of our callbacks stand at a site of hooks.def, for the comparison to call them as the DLL does.

    python doors.py"""
from pathlib import Path
import re

here = Path(__file__).resolve().parent
packages = here.parents[2] / "pkg"
ASKED = {"BEFORE": ("before",), "AFTER": ("after",), "BOTH": ("before", "after"), "NOTICE": ("notice",)}


def camel(name):
    return "".join(part[:1].upper() + part[1:] for part in name.split("_"))


hooks, before, after, notice, marks, named, foreign, needs, reads = [], [], [], [], [], {}, [], {}, []
said_here = set(re.findall(r"0x[0-9a-f]+", (here / "foreign.blood").read_text(encoding="utf-8")))
changes = packages / "collector" / "observe" / "changes"
for path in sorted((packages / "collector").rglob("hooks.def")):
    if path.parent.name == "native":
        continue
    is_ours = path.is_relative_to(changes)
    namespace = ".".join(path.parent.relative_to(packages).parts)
    lines = path.read_text(encoding="utf-8").splitlines()
    behind = {re.split(r"\W", line[5:])[0] for line in lines if line.startswith("NOTE(") and "READS" in line}
    for line in lines:
        kind, _, rest = line.partition("(")
        words = [word.strip(" )") for word in rest.split(",")]
        # Its marks are the core's, for the small capture of Z4, and no watch.
        if kind == "MARKS" and is_ours and words[0] not in ("capital_marks", "opinion_rounds"):
            marks.append(words[0])
            families = [words[1], *re.findall(r"USES\((\w+)\)", rest)]
            named[words[0]] = families
        if kind == "FAMILY":
            needs[words[0]] = re.findall(r"USES\((\w+)\)", rest)
        if kind in ("FAMILY", "MARKS", "NOTE", "OWN", "PASS") or not line.strip():
            continue
        site = re.sub(r"[^0-9a-fx]", "", words[5].replace("WITHIN(", ""))
        if not is_ours:
            if site in said_here:
                foreign.append(f"        {site} => .{camel(words[1])}\n")
            continue
        hooks.append(f"        {site} => .{camel(words[0])}\n")
        if words[0] in behind:
            reads.append(site)
        for when in ASKED[words[4]]:
            call = "call" if when != "notice" else "notice"
            {"before": before, "after": after, "notice": notice}[when].append(f"        {site} => {namespace}.{words[0]}_{when}(mut {call})\n")
for families in named.values():
    for family in families:
        families += [other for other in needs[family] if other not in families]
named = [f"        .{camel(table)} => {' || '.join(f'family == .{camel(family)}' for family in families)}\n" for table, families in named.items()]
text = f"""/// Written by doors.py from the hooks.def of collector/observe/changes. Change those.
namespace parity_k4

fn hook_at(site: u64) -> Option<collector.timing.Hook> {{
    .Some(match site {{
{"".join(hooks)}        _ => return .None
    }})
}}
fn call_before(site: u64, mut call: collector.core.Call) -> bool needs {{ collector.core.Hooked }} {{
    match site {{
{"".join(before)}        _ => true
    }}
}}
fn call_after(site: u64, mut call: collector.core.Call) -> bool needs {{ collector.core.Hooked }} {{
    match site {{
{"".join(after)}        _ => true
    }}
}}
/// Whether the callback looks at the game when the hour is over, and not at the call (READS).
fn reads_later(site: u64) -> bool {{
    match site {{
        {" | ".join(reads)} => true
        _ => false
    }}
}}
fn give_notice(site: u64, mut notice: collector.core.Notice) -> bool needs {{ collector.core.Hooked }} {{
    match site {{
{"".join(notice)}        _ => false
    }}
}}
/// As long as finding the callbacks takes, and nothing behind it: the DLL has a door for each and searches for none (`cost.blood`).
fn search_before(site: u64) -> u64 {{
    match site {{
{"".join(f"        {line.split(' =>')[0].strip()} => {at * 7 + 1}" + chr(10) for at, line in enumerate(before))}        _ => 0
    }}
}}
fn search_after(site: u64) -> u64 {{
    match site {{
{"".join(f"        {line.split(' =>')[0].strip()} => {at * 5 + 2}" + chr(10) for at, line in enumerate(after))}        _ => 0
    }}
}}
/// Whether the MARKS line of a watch names this family, or one that needs it.
fn is_named(table: collector.timing.Marks, family: collector.timing.Family) -> bool {{
    match table {{
{"".join(named)}        _ => true
    }}
}}
/// The family of a hook that another unit has at a site of `foreign.blood`.
fn foreign_family_at(site: u64) -> Option<collector.timing.Family> {{
    .Some(match site {{
{"".join(foreign)}        _ => return .None
    }})
}}
/// The watches by name, in the order of their names.
fn watches() -> Vec<(str, collector.timing.Marks)> {{ [
{"".join(f'    ("{camel(name)}", .{camel(name)})' + chr(10) for name in sorted(marks, key=camel))}] }}
"""
(here / "doors.blood").write_text(text, encoding="utf-8", newline="\n")
print(len(hooks), "hooks,", len(marks), "watches,", len(foreign), "hooks of other units")
