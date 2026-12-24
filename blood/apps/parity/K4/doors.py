"""Writes doors.blood: which of our callbacks stand at a site of hooks.def, for the comparison to call them as the DLL does.

    python doors.py"""
from pathlib import Path
import re

here = Path(__file__).resolve().parent
packages = here.parents[2] / "pkg"
ASKED = {"BEFORE": ("before",), "AFTER": ("after",), "BOTH": ("before", "after"), "NOTICE": ("notice",)}


def camel(name):
    return "".join(part[:1].upper() + part[1:] for part in name.split("_"))


hooks, before, after, notice, marks = [], [], [], [], []
for path in sorted((packages / "collector" / "observe" / "changes").rglob("hooks.def")):
    namespace = ".".join(path.parent.relative_to(packages).parts)
    for line in path.read_text(encoding="utf-8").splitlines():
        kind, _, rest = line.partition("(")
        words = [word.strip(" )") for word in rest.split(",")]
        if kind == "MARKS":
            marks.append(words[0])
        if kind in ("FAMILY", "MARKS") or not line.strip():
            continue
        site = re.sub(r"[^0-9a-fx]", "", words[5].replace("WITHIN(", ""))
        hooks.append(f"        {site} => .{camel(words[0])}\n")
        for when in ASKED[words[4]]:
            call = "call" if when != "notice" else "notice"
            {"before": before, "after": after, "notice": notice}[when].append(f"        {site} => {namespace}.{words[0]}_{when}(mut {call})\n")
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
fn give_notice(site: u64, mut notice: collector.core.Notice) -> bool needs {{ collector.core.Hooked }} {{
    match site {{
{"".join(notice)}        _ => false
    }}
}}
/// The watches by name, in the order of their names.
fn watches() -> Vec<(str, collector.timing.Marks)> {{ [
{"".join(f'    ("{camel(name)}", .{camel(name)})' + chr(10) for name in sorted(marks, key=camel))}] }}
"""
(here / "doors.blood").write_text(text, encoding="utf-8", newline="\n")
print(len(hooks), "hooks,", len(marks), "watches")
