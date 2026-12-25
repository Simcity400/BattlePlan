"""Writes told.blood: what each unit tells, table by table, handed to the judge. From the structs of pkg/collector that hold a `Told` for each table.

    python gen.py"""
from pathlib import Path
import re

here = Path(__file__).resolve().parent
packages = here.parents[2] / "pkg"
collector = packages / "collector"
UNITS = {"divisions": "K5", "characters": "K6", "intel": "K7", "production": "K8", "governance": "K9", "designs": "K10", "air": "K11", "naval": "K12", "sorties": "K13", "projects": "K13", "world": "K14", "combat": "K15", "economy": "K16", "workers": "K2", "observe": "K3"}
# Parts that another unit hands on.
LEFT = {"collector.sorties.SortieTables"}

rows = {}
for name, row in re.findall(r"^    (\w+)\(Vec<([\w.]+)>\)$", (packages / "record/tables/rows.blood").read_text(encoding="utf-8"), re.M):
    rows.setdefault(row, []).append(name)
# Where several tables have the same rows, the field decides.
FIELDS = {}
for line in (here / "fields.txt").read_text(encoding="utf-8").splitlines():
    if line.strip():
        field, table = line.split()
        FIELDS[field] = table

out, units, used = [], {}, set()
for path in sorted(collector.rglob("*.blood")):
    if path.name.endswith("_tests.blood"):
        continue
    source = path.read_text(encoding="utf-8")
    namespace = re.search(r"^namespace (\S+)", source, re.M)
    if not namespace:
        continue
    for name, body in re.findall(r"^pub struct (\w+) \{([^{}]*)\}", source, re.S | re.M):
        fields = re.findall(r"pub (\w+): collector\.projection\.Told<([\w.]+)>", body)
        full = f"{namespace[1]}.{name}"
        if not fields or full in LEFT:
            continue
        unit = UNITS[path.relative_to(collector).parts[0]]
        lines = []
        for field, row in fields:
            table = FIELDS.get(f"{full}.{field}") or (rows[row][0] if len(rows.get(row, [])) == 1 else None)
            if not table:
                raise SystemExit(f"{full}.{field}: rows of {rows.get(row)}, say which in fields.txt")
            if table in units and f"{full}.{field}" not in FIELDS:
                raise SystemExit(f"{full}.{field}: {table} is told twice")
            units[table] = unit
            lines.append(f"    judge.table(.{table}, told.{field})\n")
        take = "take_" + "_".join(full.split(".")[1:]).lower()
        out.append(f"fn Judge.{take}(mut judge: Judge, told: {full}) {{\n{''.join(lines)}}}\n")
SINGLE = {"DivisionModelInputs": "K5", "ProvinceUnitOrder": "K5", "ActiveAbilities": "K6", "OrdersGroupCounterInputs": "K10", "ShipModels": "K10", "AirRegionCombat": "K13", "AirCountryRelations": "K13", "AirNavalPatrolHistories": "K13",
          "RaidPathDistances": "K13", "RaidIntelInputs": "K13", "ModifierDefinitions": "K14", "MapEvents": "K14", "ArmyIconInputs": "K14", "ArmyOrders": "K14", "WarRelations": "K14", "ConstructionLineOutput": "K15", "ProvinceNames": "K16",
          "NewDivisionEquipment": "K2", "LexicalTokens": "K2"}
units |= SINGLE
text = "/// Written by gen.py from the structs of pkg/collector that hold what a unit tells. Change those.\nnamespace parity_collector\n\n"
text += "/// Who tells a table, or \"\" when none of the units does.\nfn unit_of(table: record.tables.Table) -> str {\n    match table {\n" + "".join(f'        .{table} => "{unit}"\n' for table, unit in units.items()) + '        _ => ""\n    }\n}\n'
text += "\n".join(out)
(here / "told.blood").write_text(text, encoding="utf-8", newline="\n")
print(len(units), "tables of", len(out), "structs")
