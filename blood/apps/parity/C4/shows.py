"""Makes shows.blood: for every type of pkg/content that the comparison prints, functions that write a value the way
Rust's `{:?}` does. The types are read from the package's own files, private fields included, as Rust's derive does.
tools/blood/join.py writes the file before every command of the compiler.
"""
from pathlib import Path
import re

ITEMS, GAP, DIAGNOSTICS, MODIFIERS = "Vec<content.parser.Item>", "Option<view content.parser.Gap>", "Vec<content.parser.Diagnostic>", "content.script.modifiers.Modifiers"
POLITICS, MILITARY = "content.politics", "content.military"
BY_NAME, BY_TOKEN, BY_BYTES = "std.BTreeMap<str, {}>", "std.BTreeMap<content.parser.Token, {}>", "std.BTreeMap<Vec<u8>, {}>"
BOUND, LOOK, DOCTRINE = "content.script.localization_binding.BoundLocalization", f"{MILITARY}.doctrines.Presentation", f"{MILITARY}.doctrines.names.Name"
# What content.blood prints, by the name it calls it. A star: its readers hand it over instead of lending it.
SHOWN = {
    "count": "u64", "flag": "bool", "text*": "str", "lent_text": "str", "texts*": "Vec<str>", "bytes*": "Vec<u8>", "held*": "Vec<u8>", "items": ITEMS, "numbers": "Vec<u32>", "notes": DIAGNOSTICS, "gap": GAP,
    "int*": "i32", "long*": "i64", "small*": "u32", "whole*": "i32", "pair*": "(i32, i32)", "place*": "[i32; 2]",
    "autonomy": f"{POLITICS}.autonomy.AutonomyStates", "order": f"{POLITICS}.autonomy.Order", "autonomy_state": f"{POLITICS}.autonomy.AutonomyState",
    "collections": f"{POLITICS}.collections.Database", "collection*": f"{POLITICS}.collections.Collection",
    "scorers": f"{POLITICS}.country_scorers.Database", "scorer*": f"Vec<{POLITICS}.country_scorers.Entry>",
    "decisions": f"{POLITICS}.decisions.Database", "decision": f"{POLITICS}.decisions.Decision", "decision_entry": f"(Vec<u8>, {POLITICS}.decisions.Decision)",
    "dynamics": BY_NAME.format(f"{POLITICS}.dynamic_modifiers.Dynamic"), "dynamic": f"{POLITICS}.dynamic_modifiers.Dynamic",
    "goals": f"{POLITICS}.faction_goals.Catalog", "goal": f"{POLITICS}.faction_goals.Definition",
    "templates": f"{POLITICS}.faction_templates.Catalog", "bound": BOUND,
    "upgrades": f"{POLITICS}.faction_upgrades.Catalog", "upgrade": f"{POLITICS}.faction_upgrades.Upgrade", "upgrade_group": f"{POLITICS}.faction_upgrades.Group",
    "names": f"{POLITICS}.names.NameLists",
    "idea_tags": f"{POLITICS}.ideas.IdeaTags", "idea_categories": f"([{POLITICS}.ideas.IdeaCategory], {GAP})", "idea_tag": f"{POLITICS}.ideas.IdeaCategory",
    "ideas": f"{POLITICS}.ideas.IdeaContent", "idea": f"{POLITICS}.ideas.Idea", "tokens": f"(Vec<str>, {GAP})", "lent_tokens": f"([str], {GAP})", "idea_sprite": "(str, Vec<str>, Vec<str>)",
    "idea_name*": f"{POLITICS}.idea_names.IdeaName", "idea_laws": f"(str, Vec<str>, {GAP})", "fixed_idea": "(str, u16, str, Option<str>, Option<str>, bool, bool, i32, i32, str, Vec<str>)",
    "laws": f"({BY_NAME.format(POLITICS + '.occupation_laws.Law')}, Vec<str>)", "law": f"{POLITICS}.occupation_laws.Law",
    "compliance": f"{POLITICS}.occupation_modifiers.Definitions", "compliance_modifier": f"{POLITICS}.occupation_modifiers.Definition",
    "opinions": f"(Vec<{POLITICS}.opinion_modifiers.Opinion>, Vec<str>)", "opinion": f"{POLITICS}.opinion_modifiers.Opinion",
    "balance": f"(str, Option<view {POLITICS}.power_balance.Definition>, Option<view Vec<{POLITICS}.power_balance.Range>>)", "range": f"{POLITICS}.power_balance.Range",
    "constant_collection*": "content.script.script_constants.CollectionConstant",
    "identifiers": "content.script.modifiers.Identifiers", "static_blocks": f"{POLITICS}.static_modifiers.Blocks", "static_values": f"{POLITICS}.static_modifiers.Values", "static_text*": f"(Option<str>, {MODIFIERS})",
    "tactics": f"{MILITARY}.combat_tactics.Database",
    "doctrines": f"({BY_BYTES.format(MILITARY + '.doctrines.Folder')}, {BY_TOKEN.format(DOCTRINE)}, {BY_TOKEN.format(DOCTRINE)}, {BY_TOKEN.format(DOCTRINE)})", "doctrine_sources": f"{MILITARY}.doctrines.sources.TacticSources",
    "doctrine_looks": f"(Vec<content.parser.Token>, {BY_TOKEN.format(LOOK)}, {BY_TOKEN.format(LOOK)}, {BY_TOKEN.format(LOOK)}, {BY_TOKEN.format(LOOK)})", "doctrine_look": LOOK, "doctrine_name": DOCTRINE, "doctrine_folder": f"{MILITARY}.doctrines.Folder",
    "technology": f"{MILITARY}.technology.descriptions.Definition",
    "technology_catalogue": f"({BY_TOKEN.format('Vec<u8>')}, Option<Result<{MILITARY}.combat_tactics.Database, str>>, Option<str>, Vec<str>, Option<str>)",
    "organisation_templates": f"({BY_BYTES.format(MILITARY + '.industrial_organisations.Template')}, {MILITARY}.industrial_organisations.policies.Catalog, Vec<str>)",
    "organisation_template": f"{MILITARY}.industrial_organisations.Template", "organisation_names*": "(Vec<u8>, Option<Vec<u8>>)", "policy": f"{MILITARY}.industrial_organisations.policies.Policy",
    "organisations": "(Vec<str>, Vec<str>)", "organisation": f"(str, [content.parser.Item], [content.parser.Item], [Vec<u8>], [Vec<u8>], Option<view str>, Option<view str>, [{MILITARY}.mio_traits.TreeHeaderText])",
    "first_trait": "Option<parity_c4.TraitShown>", "organisation_trait": "parity_c4.TraitShown",
    "operations": f"({BY_NAME.format(MILITARY + '.intelligence.Operation')}, Vec<str>, {DIAGNOSTICS}, Vec<str>)", "operation": f"{MILITARY}.intelligence.Operation",
    "operation_tokens": f"({BY_NAME.format(MILITARY + '.intelligence.OperationToken')}, Vec<str>, Vec<str>)", "operation_token": f"{MILITARY}.intelligence.OperationToken",
    "operation_phases": f"({BY_NAME.format(MILITARY + '.intelligence.OperationPhase')}, Vec<str>, Vec<str>)", "operation_phase": f"{MILITARY}.intelligence.OperationPhase",
    "agency": f"(Vec<(str, Vec<str>)>, {BY_NAME.format(MILITARY + '.intelligence.AgencyUpgrade')}, std.BTreeMap<(str, str), {MILITARY}.intelligence.AgencyUpgrade>, Vec<str>, Vec<str>)",
    "agency_upgrade": f"{MILITARY}.intelligence.AgencyUpgrade", "agency_upgrades*": f"Vec<{MILITARY}.intelligence.AgencyUpgrade>",
    "traits": f"{MILITARY}.leader_traits.LeaderTraits", "leader_trait": f"{MILITARY}.leader_traits.LeaderTrait", "scientist_trait": f"{MILITARY}.scientist_traits.ScientistTrait",
    "projects": f"{MILITARY}.special_projects.Catalog", "reward": f"{MILITARY}.special_projects.PrototypeReward",
    "template": f"{MILITARY}.technology.Template", "technologies": f"(Vec<str>, {DIAGNOSTICS}, {DIAGNOSTICS}, Vec<{MILITARY}.technology.UnreadFile>, {BY_NAME.format('str')})",
    "script_targets": f"{POLITICS}.country_scorers.ScriptTargets", "technology_equipment": f"({BY_NAME.format('str')}, {DIAGNOSTICS})",
    "technology_folders": f"{MILITARY}.technology.Folders", "folder_shown": "(Option<bool>, Option<bool>)", "enablers": f"{MILITARY}.technology.Enablers", "enabler*": f"{MILITARY}.technology.Enabler",
    "made_up": "(Result<Vec<str>, str>, Vec<str>)",
    "sharing": f"({BY_NAME.format(MILITARY + '.technology_sharing.Group')}, Vec<str>, Vec<str>)", "sharing_group": f"{MILITARY}.technology_sharing.Group",
    "membership": "content.save.PartialMapMembership", "base_resources": "content.save.construction.BaseResources", "member": "(bool, bool)", "document": "(content.parser.GameDate, Vec<u8>, Vec<u8>, u64)",
    "raiding": "std.BTreeMap<u64, content.save.naval_missions.raiding_grid.RaidingGridFields>", "patrol": "std.BTreeMap<u64, content.save.naval_missions.patrol_inputs.PatrolMissionFields>",
    "spotting": "std.BTreeMap<u64, [Option<content.parser.Decimal>; 2]>", "state_control": "Vec<content.save.control.StateControlEmission>", "province_control": "Vec<content.save.control.ProvinceControl>",
    "save": "content.save.Save", "saved_events": "content.save.script_events.Pack", "emissions": "Option<Vec<content.save.countries.SavedCountryEmission>>", "manager": "content.save.characters.Manager", "window": "Vec<i64>",
    "medals": f"{MILITARY}.unit_medals.Medals", "medal": f"{MILITARY}.unit_medals.Medal",
}
# Where Rust calls something otherwise, or has a tuple.
CALLED = {("content.parser.Coverage", "at"): "file"}
TUPLES = {"content.parser.Diagnostic": "", "content.parser.Unheld": "Unheld"}
WHOLE = {"u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"}
OPENED = re.compile(r"^(?:pub |priv )?(struct|enum) (\w+)(?:<[^>]*>)? \{", re.M)


class Unread(Exception):
    """A type that this script doesn't find or can't take apart."""


def split(text, by=","):
    parts, depth, last = [], 0, 0
    for at, c in enumerate(text):
        if c in "<([{":
            depth += 1
        elif c in ">)]}" and text[at - 1:at + 1] != "->":
            depth -= 1
        elif depth == 0 and (c == by or c == "\n"):
            parts.append(text[last:at])
            last = at + 1
    parts.append(text[last:])
    return [part.strip() for part in parts if part.strip()]


def declared(package):
    types = {}
    for path in [*sorted(package.rglob("*.blood")), Path(__file__).with_name("content.blood")]:
        if path.name.endswith("_tests.blood") or path.name == "package.blood":
            continue
        text = re.sub(r"^\s*///?.*$", "", path.read_text(encoding="utf-8"), flags=re.M)
        space = re.search(r"^namespace (\S+)", text, re.M)
        for found in OPENED.finditer(text) if space else ():
            depth, at = 1, found.end()
            while depth and at < len(text):
                depth += {"{": 1, "}": -1}.get(text[at], 0)
                at += 1
            types[f"{space[1]}.{found.group(2)}"] = (space[1], found.group(1), text[found.end():at - 1])
    return types


class Writer:
    def __init__(self, package):
        self.types, self.names, self.lines = declared(package), {}, []

    def full(self, name, space):
        if name.startswith(("std.", "game.")) or name in ("Option", "Vec", "Result", "Box", "Map"):
            return name
        if name in self.types:
            return name
        while space:
            if f"{space}.{name}" in self.types:
                return f"{space}.{name}"
            space = space.rpartition(".")[0]
        raise Unread(f"pkg/content has no type {name}")

    def spelled(self, text, space):
        """The type with every name written in full."""
        text = text.strip()
        if text.startswith("view "):
            return "view " + self.spelled(text[5:], space)
        if text in WHOLE or text in ("bool", "str", "f32", "f64"):
            return text
        if text.startswith("("):
            return "(" + ", ".join(self.spelled(part, space) for part in split(text[1:-1])) + ")"
        if text.startswith("["):
            inner, *length = split(text[1:-1], ";")
            return f"[{self.spelled(inner, space)}; {length[0]}]" if length else f"[{self.spelled(inner, space)}]"
        name, _, inner = text.partition("<")
        name = self.full(name, space)
        return name + ("<" + ", ".join(self.spelled(part, space) for part in split(inner[:-1])) + ">" if inner else "")

    def show(self, text):
        """The name of the function that writes a value of this type."""
        text = text.removeprefix("view ")
        if text not in self.names:
            self.names[text] = f"show_{len(self.names)}"
            self.lines.append(self.body(self.names[text], text))
        return self.names[text]

    def body(self, own, text):
        head = f"fn {own}(mut out: std.bytes.Bytes, x: {text}) {{"
        put = lambda word: f"out.push_str({quoted(word)})"
        if text in WHOLE:
            return f"{head} out.push_{'u' if text[0] == 'u' else 'i'}64(x.to_{'u' if text[0] == 'u' else 'i'}64()) }}" if text not in ("u64", "i64") else f"{head} out.push_{text}(x) }}"
        if text in ("f32", "f64"):
            return f"{head}\n    let digits = \"\"\n    game.text.push_debug{'_f32' if text == 'f32' else ''}(mut digits, x)\n    out.push_str(digits)\n}}"
        if text == "bool":
            return f'{head} out.push_str(if x {{ "true" }} else {{ "false" }}) }}'
        if text == "str":
            return f"{head}\n    let quoted = \"\"\n    content.push_quoted(mut quoted, x)\n    out.push_str(quoted)\n}}"
        if text.startswith("("):
            parts = split(text[1:-1])
            lines = [put("(")]
            for at, part in enumerate(parts):
                lines += ([put(", ")] if at else []) + [f"{self.show(part)}(mut out, x.{at})"]
            return "\n    ".join([head, *lines, put(")")]) + "\n}"
        if text.startswith("["):
            return self.listed(head, split(text[1:-1], ";")[0], put)
        name, _, inner = text.partition("<")
        parts = split(inner[:-1])
        if name == "Vec":
            return self.listed(head, parts[0], put)
        if name == "Option":
            return f"{head}\n    if x is .Some(own) {{\n        {put('Some(')}\n        {self.show(parts[0])}(mut out, own)\n        {put(')')}\n    }} else {{\n        {put('None')}\n    }}\n}}"
        if name == "Result":
            return f"{head}\n    match x {{\n        .Ok(own) => {{\n            {put('Ok(')}\n            {self.show(parts[0])}(mut out, own)\n        }}\n        .Err(own) => {{\n            {put('Err(')}\n            {self.show(parts[1])}(mut out, own)\n        }}\n    }}\n    {put(')')}\n}}"
        if name == "std.BTreeMap":
            return f"{head}\n    {put('{')}\n    let first = true\n    x.for_each {{ key, value =>\n        if !first {{ {put(', ')} }}\n        first = false\n        {self.show(parts[0])}(mut out, key)\n        {put(': ')}\n        {self.show(parts[1])}(mut out, value)\n    }}\n    {put('}')}\n}}"
        if name == "std.BTreeSet":
            return f"{head}\n    {put('{')}\n    let first = true\n    x.for_each {{ key =>\n        if !first {{ {put(', ')} }}\n        first = false\n        {self.show(parts[0])}(mut out, key)\n    }}\n    {put('}')}\n}}"
        if name == "Map":
            return f"{head}\n    let keys = x.keys()\n    keys.sort()\n    {put('{')}\n    for at in 0..keys.len() {{\n        if at > 0 {{ {put(', ')} }}\n        {self.show(parts[0])}(mut out, keys[at])\n        {put(': ')}\n        if x.get_view(keys[at]) is .Some(own) {{ {self.show(parts[1])}(mut out, own) }}\n    }}\n    {put('}')}\n}}"
        if name == "Box":
            return f"{head} {self.show(parts[0])}(mut out, x.*) }}"
        if name == "game.number.Wide":
            return f"{head} out.push_str(\"$x\") }}"
        space, kind, inside = self.types[name]
        short = name.rpartition(".")[2]
        if name == "content.script.modifiers.TooltipTable":
            slot = "\n        ".join([put("Slot { hash: "), "out.push_u64(x.slots[at].hash.to_u64())", put(", distance: "), "out.push_u64(x.slots[at].distance.to_u64())", put(", key: "), f"{self.show('str')}(mut out, x.slots[at].key)", put(" }")])
            rest = "\n    ".join([put("], count: "), "out.push_i64(x.count.to_i64())", put(", mask: "), "out.push_u64(x.mask.to_u64())", put(", overflow: "), "out.push_u64(x.overflow.to_u64())", put(", shared: "), f"{self.show('bool')}(mut out, x.shared)", put(" }")])
            return f"{head}\n    {put('TooltipTable { slots: [')}\n    for at in 0..x.slots.len() {{\n        if at > 0 {{ {put(', ')} }}\n        {slot}\n    }}\n    {rest}\n}}"
        if name in TUPLES:
            lines = [put(TUPLES[name] + "(")]
            for at, (field, of) in enumerate(fields(inside)):
                lines += ([put(", ")] if at else []) + [f"{self.show(self.spelled(of, space))}(mut out, x.{field})"]
            return "\n    ".join([head, *lines, put(")")]) + "\n}"
        if kind == "struct":
            lines = [put(short + (" { " if split(inside) else ""))]
            for at, (field, of) in enumerate(fields(inside)):
                lines += [put((", " if at else "") + CALLED.get((name, field), field.removeprefix("r#")) + ": "), f"{self.show(self.spelled(of, space))}(mut out, x.{field})"]
            return "\n    ".join([head, *lines, *([put(" }")] if split(inside) else [])]) + "\n}"
        arms = []
        for case in split(inside):
            if not (parts := re.match(r"(\w+)\s*([({]?)(.*)", case, re.S)):
                raise Unread(f"no case of an enum: {case}")
            label, bracket, rest = parts.groups()
            if not bracket:
                arms.append(f".{label} => {put(label)}")
            elif bracket == "(":
                held = split(rest.rstrip()[:-1])
                binds = [f"a{at}" for at in range(len(held))]
                lines = [put(label + "(")]
                for at, of in enumerate(held):
                    lines += ([put(", ")] if at else []) + [f"{self.show(self.spelled(of, space))}(mut out, a{at})"]
                arms.append(f".{label}({', '.join(binds)}) => {{\n            " + "\n            ".join([*lines, put(")")]) + "\n        }")
            else:
                held = fields(rest.rstrip()[:-1])
                lines = [put(label + " { ")]
                for at, (field, of) in enumerate(held):
                    lines += [put((", " if at else "") + field.removeprefix("r#") + ": "), f"{self.show(self.spelled(of, space))}(mut out, {field})"]
                arms.append(f".{label} {{ {', '.join(field for field, _ in held)} }} => {{\n            " + "\n            ".join([*lines, put(" }")]) + "\n        }")
        return head + "\n    match x {\n        " + "\n        ".join(arms) + "\n    }\n}"

    def listed(self, head, of, put):
        return f"{head}\n    {put('[')}\n    for at in 0..x.len() {{\n        if at > 0 {{ {put(', ')} }}\n        {self.show(of)}(mut out, x[at])\n    }}\n    {put(']')}\n}}"


def quoted(word):
    return '"' + word.replace("\\", "\\\\").replace('"', '\\"').replace("$", "$$") + '"'


def fields(inside):
    found = []
    for part in split(inside):
        name, colon, of = re.sub(r"^(?:@\S+ )?(?:pub |priv )?", "", part).partition(":")
        if not colon:
            raise Unread(f"no field: {part}")
        found.append((name.strip(), of.split(" = ")[0].strip()))
    return found


def answers(name, text, function):
    """The functions by which content.blood prints a value: whole, as a hash, looked up, or handed over or refused."""
    lent = "" if name.endswith("*") else "view "
    name = name.rstrip("*")
    return f"""fn {name}_shown(mut out: std.bytes.Bytes, x: {text}) {{ {function}(mut out, x) }}
fn {name}_line(mut out: std.bytes.Bytes, title: str, x: {text}) {{
    out.push_str("$title | ")
    {function}(mut out, x)
    out.push_byte('\\n')
}}
fn {name}_seal(x: {text}) -> str {{
    let shown = std.bytes.Bytes.new()
    {function}(mut shown, x)
    sealed(shown)
}}""" + ("" if text.startswith("Option<") or "Option<view" in text or text.startswith("([") else f"""
fn {name}_found(mut out: std.bytes.Bytes, title: str, name: str, x: Result<Option<{lent}{text}>, content.Refused>) {{
    match x {{
        .Ok(found) => say(mut out, title, name, if found is .Some(own) {{ {name}_seal(own) }} else {{ "none" }})
        .Err(refused) => say(mut out, title, name, "!${{refused.why}}")
    }}
}}
fn {name}_known(mut out: std.bytes.Bytes, title: str, name: str, x: Result<Option<{lent}{text}>, content.parser.Gap>) {{
    match x {{
        .Ok(found) => say(mut out, title, name, if found is .Some(own) {{ {name}_seal(own) }} else {{ "none" }})
        .Err(gap) => say(mut out, title, name, "!${{gap.text()}}")
    }}
}}
fn {name}_told(mut out: std.bytes.Bytes, title: str, name: str, x: Result<{text}, content.Failure>) {{ match x {{ .Ok(own) => say(mut out, title, name, {name}_seal(own)), .Err(failure) => say(mut out, title, name, "!${{failure.why}}") }} }}
fn {name}_got(mut out: std.bytes.Bytes, title: str, name: str, x: Result<{lent}{text}, content.Refused>) {{ match x {{ .Ok(own) => say(mut out, title, name, {name}_seal(own)), .Err(refused) => say(mut out, title, name, "!${{refused.why}}") }} }}""")


def written(package):
    """The functions as Blood source. `package` is the folder of pkg/content."""
    writer = Writer(package)
    heads = [answers(name, writer.spelled(text, ""), writer.show(writer.spelled(text, ""))) for name, text in SHOWN.items()]
    save = [f"    out.push_str({quoted(field + ': ')})\n    {writer.show(writer.spelled(of, 'content.save'))}(mut out, save.{field})\n    out.push_byte('\\n')" for field, of in fields(writer.types["content.save.Save"][2])]
    heads.append("/// A save, each of its fields on a line.\nfn save_lines(mut out: std.bytes.Bytes, save: content.save.Save) {\n" + "\n".join(save) + "\n}")
    return "namespace parity_c4\n\n" + "\n\n".join(heads + writer.lines) + "\n"
