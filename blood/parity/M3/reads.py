"""What each layer of the map reads, taken from the layers of the Rust app: python reads.py [--check]

Writes blood/pkg/map/layers/run/reads.blood from the `inputs` functions and the table lists of crates/viewer-layers-* and
viewer-layer-core, or says whether that file still is what they declare. The unit that ports a layer changes its list by hand
once it knows better, takes the layer out of LAYERS below and says why in its notes."""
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
    "Political": ([(POLITICAL + "political.rs", "inputs")], []),
    "ModeFills": ([], [(POLITICAL + "mode_fills.rs", "TABLES"), ("viewer-foundation/src/perspective.rs", "VISION_TABLES"), "Campaign", "NavalSupremacy", "RelationTuples"]),
    "Vision": ([(CORE + "vision.rs", "inputs")], []),
    "Scripts": ([(POLITICAL + "scripts.rs", "new"), (POLITICAL + "scripts.rs", "with")], []),
    "Intel": ([], []),
    "Radar": ([(INFRA + "radar.rs", "inputs")], []),
    "Weather": ([(INFRA + "weather.rs", "inputs")], []),
    "Snow": ([(INFRA + "snow.rs", "inputs")], []),
    "Sounds": ([(INFRA + "sounds.rs", "inputs")], []),
    "Strikes": ([(INFRA + "strikes.rs", "inputs")], []),
    "MapText": ([], [(POLITICAL + "map_text.rs", "TABLES"), ("viewer-foundation/src/perspective.rs", "VISION_TABLES")]),
    "Convoys": ([(FORCES + "convoys.rs", "inputs")], []),
    "Ships": ([(FORCES + "ships.rs", "inputs")], [(FORCES + "ships.rs", "ROSTER_TABLES")]),
    "Aircraft": ([], [(FORCES + "aircraft.rs", "TABLES")]),
    "Units": ([(FORCES + "units.rs", "inputs")], [(FORCES + "units/meshes.rs", "TABLES"), (FORCES + "units/meshes.rs", "KEYED")]),
    "Orders": ([], [("viewer-counter-products/src/map/orders.rs", "TABLES")]),
    "Buildings": ([(INFRA + "buildings.rs", "inputs")], []),
    "Naval": ([(POLITICAL + "naval/reads.rs", "declare")], []),
    "Engagements": ([], []),  # ENGAGEMENTS: the marks need no whole rows
    "IntelIcons": ([], [(FORCES + "intel_icons.rs", "CORE")]),
    "ResourceIcons": ([(POLITICAL + "resource_icons.rs", "inputs")], []),
    "OccupationMarks": ([(POLITICAL + "occupation_marks.rs", "inputs")], []),
    "Relations": ([(COUNTERS + "relations.rs", "inputs"), (CORE + "vision.rs", "declare")], []),
    "Counters": ([(COUNTERS + "counters.rs", "inputs"), (COUNTERS + "counters/action.rs", "declare")], []),
    "LandMarkers": ([(COUNTERS + "land_markers.rs", "inputs")], []),
    "NavalMarkers": ([(COUNTERS + "naval_markers.rs", "inputs")], []),
    "BaseCounters": ([(COUNTERS + "base_counters.rs", "inputs")], []),
    "GunCounters": ([(COUNTERS + "gun_counters.rs", "inputs")], []),
    "AirMissionCounters": ([(COUNTERS + "air_mission_counters.rs", "inputs")], []),
    "Rails": ([(INFRA + "rails.rs", "inputs")], []),
    "Trains": ([(INFRA + "trains.rs", "inputs")], []),
    "Names": ([(POLITICAL + "names.rs", "inputs")], []),
    "Labels": ([(POLITICAL + "labels.rs", "inputs"), (CORE + "vision.rs", "declare")], []),
}
# Lists that a layer reads only sometimes.
EXTRA = {"ALLIED_PLANS": ("viewer-counter-products/src/map/orders/allied.rs", "TABLES"), "COUNTRY_NAMES": ("replay-country-names/src/operands.rs", "TABLES")}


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


def written():
    out = [
        "/// What each layer reads of an hour, column by column. Written by parity/M3/reads.py from what the layers of the Rust app declare.",
        "namespace map.layers.run",
        "",
        "/// The column `field` of `table`; without a name only which rows are there.",
        "priv fn c(table: record.tables.Table, field: str) -> record.file.Column {",
        "    if field.is_empty() { return record.file.Column { table: .Recorded(table.id()), field: .Alive } }",
        "    map.hour.column(table, field)",
        "}",
    ]
    arms, whole_arms = [], []
    for layer, columns in layers():
        name = constant_name(layer)
        named = [(table, field) for table, fields in columns.items() if fields != "*" for field in fields or [""]]
        whole = [table for table, fields in columns.items() if fields == "*"]
        if named:
            out += ["", f"priv const {name}: [record.file.Column; {len(named)}] = ["]
            out += [f'    c(.{table}, "{field}")' for table, field in named] + ["]"]
            arms.append(f"        .{layer} => {name}.to_vec()")
        if whole:
            out += ["", f"priv const {name}_ROWS: [record.tables.Table; {len(whole)}] = [{', '.join('.' + table for table in whole)}]"]
            whole_arms.append(f"        .{layer} => {name}_ROWS.to_vec()")
    for name, listed in EXTRA.items():
        tables = constant(*listed)
        out += ["", f"const {name}: [record.tables.Table; {len(tables)}] = [{', '.join('.' + table for table in tables)}]"]
    out += ["", "/// The columns that a layer names.", "fn Layer.columns(layer: Layer) -> Vec<record.file.Column> {", "    match layer {", *arms, "        _ => []", "    }", "}"]
    out += ["", "/// The tables of which a layer reads whole rows.", "fn Layer.rows(layer: Layer) -> Vec<record.tables.Table> {", "    match layer {", *whole_arms, "        _ => []", "    }", "}", ""]
    return "\n".join(out)


def main():
    text_now = written()
    count = sum(len(fields) if fields != "*" else 0 for _, columns in layers() for fields in columns.values())
    whole = sum(fields == "*" for _, columns in layers() for fields in columns.values())
    if "--check" in sys.argv:
        same = OUT.read_text(encoding="utf-8") == text_now
        print(f"{len(LAYERS)} layers, {count} columns and {whole} tables with whole rows: {'as the Rust app declares them' if same else 'the file differs'}")
        return 0 if same else 1
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text_now, encoding="utf-8", newline="\n")
    print(f"{OUT.name}: {len(LAYERS)} layers, {count} columns and {whole} tables with whole rows")
    return 0


sys.exit(main())
