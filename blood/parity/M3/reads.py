"""Whether the layers of the map that have no reads of their own read what the layers of the Rust app declare: python reads.py --check

Compares the lists in blood/pkg/map/layers/run/reads.blood with the `inputs` functions and the table lists of crates/viewer-layers-*
and viewer-layer-core. A layer that is not in LAYERS reads less, or otherwise, than the app's."""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[3]
CRATES = ROOT / "crates"
OUT = ROOT / "blood/pkg/map/layers/run/reads.blood"
POLITICAL, FORCES, INFRA, COUNTERS = (f"viewer-layers-{name}/src/" for name in ("political", "forces", "infrastructure", "counters"))
CORE = "viewer-layer-core/src/"

# For each layer the functions that declare its columns, and the lists of tables whose rows it reads with every column.
LAYERS = {
    "Viewer": ([(CORE + "vision.rs", "declare")], []),  # and TIES, which many layers of the app read each for itself
    "Vision": ([(CORE + "vision.rs", "inputs")], []),
    "Intel": ([], []),
    "Radar": ([(INFRA + "radar.rs", "inputs")], []),
    "Weather": ([(INFRA + "weather.rs", "inputs")], []),
    "Snow": ([(INFRA + "snow.rs", "inputs")], []),
    "Sounds": ([(INFRA + "sounds.rs", "inputs")], []),
    "Strikes": ([(INFRA + "strikes.rs", "inputs")], []),
    "Convoys": ([(FORCES + "convoys.rs", "inputs")], []),
    "Buildings": ([(INFRA + "buildings.rs", "inputs")], []),
    "Engagements": ([], []),  # ENGAGEMENTS: the marks need no whole rows
    "IntelIcons": ([], [(FORCES + "intel_icons.rs", "CORE")]),
    "ResourceIcons": ([(POLITICAL + "resource_icons.rs", "inputs")], []),
    "OccupationMarks": ([(POLITICAL + "occupation_marks.rs", "inputs")], []),
    "Rails": ([(INFRA + "rails.rs", "inputs")], []),
    "Trains": ([(INFRA + "trains.rs", "inputs")], []),
    "Names": ([(POLITICAL + "names.rs", "inputs")], []),
    "Labels": ([(POLITICAL + "labels.rs", "inputs"), (CORE + "vision.rs", "declare")], []),
}


def text(path):
    return (CRATES / path).read_text(encoding="utf-8")


def tables_in(source):
    return re.findall(r"\b(?:TableId|T)::([A-Z]\w*)", source)


def constant(path, name):
    """The tables of a list in a file, or in the file it is taken from."""
    found = re.search(rf"\bconst {name}: [^=]*=\s*&?\[(.*?)\];", text(path), re.S)
    if not found:
        raise SystemExit(f"{path} has no list {name}")
    return tables_in(found[1])


def body(path, name):
    source = text(path)
    found = re.findall(rf"\n    (?:pub(?:\([a-z]+\))? )?fn {name}\b.*?\n    }}\n", source, re.S)
    found = [one for one in found if "TableId" in one or "T::" in one]
    if len(found) != 1:
        raise SystemExit(f"{path} has {len(found)} functions {name} that name tables")
    return found[0]


def add(columns, table, field):
    fields = columns.setdefault(table, [])
    if field is not None and field not in fields:
        fields.append(field)


def declared(path, name, columns):
    source = body(path, name)
    names = dict(re.findall(r"let (\w+) = (?:TableId|T)::(\w+);", source))
    # `for table in [..]` and `for table in A.into_iter().chain(B)`
    for listed in re.findall(r"for table in (.*?) \{\n", source, re.S):
        for table in tables_in(listed):
            add(columns, table, None)
        for const in re.findall(r"\b([A-Z][A-Z_]+)\b", listed):
            where = "viewer-foundation/src/perspective.rs" if const == "VISION_TABLES" else path
            for table in constant(where, const):
                add(columns, table, None)
    for table in re.findall(r"inputs\.(?:table|index)\((?:TableId|T)::(\w+)", source):
        add(columns, table, None)
    for name_of, field in re.findall(r"inputs\.(?:number|text|list|watch)(?:::<\w+>)?\(\s*((?:TableId|T)::\w+|\w+)\s*,\s*\"([^\"]+)\"", source):
        table = name_of.split("::")[1] if "::" in name_of else names.get(name_of)
        if table:
            add(columns, table, field)
        elif name_of != "table":
            raise SystemExit(f"{path}: what table is {name_of}?")
    # The rows of state and province buildings are declared by a closure, the ones of a ship's model by a list of names.
    if "let rows = |inputs" in source:
        inner = re.findall(r"inputs\.number\(table, \"(\w+)\"\)", source)
        for table in re.findall(r"rows\(inputs, TableId::(\w+)\)", source):
            for field in inner:
                add(columns, table, field)
    model = re.search(r"let model = \[(.*?)\];", source)
    if model:
        for field in re.findall(r"\"(\w+)\"", model[1]):
            add(columns, "ShipModels", field)
    if "for at in PANEL" in source:
        for at in re.search(r"const PANEL: [^=]*= \[(.*?)\];", text(path))[1].split(","):
            add(columns, "DivisionPanelStats", f"panel_stats[{int(at)}]")
    # The script layer names its needs with a mask each.
    for table, mask in re.findall(r"\(TableId::(\w+), ([^\n]*)\)[,\]]", source):
        fields = re.findall(r"\"(\w+)\"", mask)
        if "u64::MAX" in mask:
            columns[table] = "*"
        elif columns.get(table) != "*":
            for field in fields:
                add(columns, table, field)
    if "CORE.iter()" in source:
        for table in constant(path, "CORE"):
            if columns.get(table) != "*":
                add(columns, table, None)


TIES = {"FactionMembers": ["faction"], "WarRelations": [], "Subjects": []}
# What unit M4's layer reads: map/reads/engagements.blood, `HOUR_READS`.
ENGAGEMENTS = {
    "LandCombats": ["attackers", "defenders"], "LandCombatSides": "*", "NavalCombats": [], "NavalCombatDetails": ["sides"], "CountryLinks": ["canonical_slot"], "LocalPlayer": "*", **TIES,
    "CountryCounterInputs": ["zero_war", "zero_subject", "forward_visibility"], "ReservedCountryNaming": ["faction", "reverse_visibility"],
}


def layers():
    for layer, (functions, whole) in LAYERS.items():
        columns = {}
        for path, name in functions:
            declared(path, name, columns)
        for listed in whole:
            for table in [listed] if isinstance(listed, str) else constant(*listed):
                columns[table] = "*"
        if layer == "Viewer":
            columns.update(TIES)
        if layer == "Engagements":
            columns.update(ENGAGEMENTS)
        yield layer, columns


def constant_name(layer):
    return re.sub(r"(?<=[a-z])(?=[A-Z])", "_", layer).upper()


def blocks():
    """The lists of every layer as reads.blood holds them, each under its layer's name."""
    for layer, columns in layers():
        name = constant_name(layer)
        named = [(table, field) for table, fields in columns.items() if fields != "*" for field in fields or [""]]
        whole = [table for table, fields in columns.items() if fields == "*"]
        if named:
            yield layer, "\n".join([f"priv const {name}: [record.file.Column; {len(named)}] = [", *(f'    c(.{table}, "{field}")' for table, field in named), "]", ""])
            yield layer, f"        .{layer} => {name}.to_vec()\n"
        if whole:
            yield layer, f"priv const {name}_ROWS: [record.tables.Table; {len(whole)}] = [{', '.join('.' + table for table in whole)}]\n"
            yield layer, f"        .{layer} => {name}_ROWS.to_vec()\n"


def main():
    held = OUT.read_text(encoding="utf-8")
    other = sorted({layer for layer, block in blocks() if block not in held})
    print(f"{len(LAYERS)} layers of {OUT.name}: {'not as the Rust app declares them: ' + ', '.join(other) if other else 'as the Rust app declares them'}")
    return 1 if other else 0


sys.exit(main())
