"""Compares what `parity_r3 digests` printed for two recordings of one campaign.

`same` allows only the files' own marks to differ. `copy` also allows what the conversion of a format 1 recording is
known to change. A column that answers for no hour is wrong in every case: a reader that finds nothing must not count
as equal.
"""
from collections import Counter, defaultdict
import gzip
import json
from pathlib import Path
import re

SCHEMA = Path(__file__).resolve().parents[3] / "crates" / "recording-format" / "schema-v1.json"
ADDED_TABLES = {"ProductionLineConversions", "SubunitDesigns", "ArmyGroupTotals", "TemperatureContent", "CountryEquipmentModules", "EquipmentAvailability"}
ADDED_COLUMNS = {
    "Campaign.start", "UnitLeaders.deployment_command_power", "CountryFactories.sinks", "VariantBonusSnapshots.trait_name", "ConstructionProjects.left_unbuilt",
    "ConstructionLineOutput.built_levels", "ConstructionLineOutput.repaired_levels", "IntelligenceAgencies.upgrade_token", "IntelligenceAgencies.upgrade_branch_token",
    "IntelligenceAgencies.upgrade_level", "IntelligenceAgencies.upgrade_identity_status", "IntelligenceAgencies.upgrade_time_modifier_raw",
    "IntelligenceAgencies.upgrade_factory_use_raw", "IntelligenceAgencies.upgrade_factories_available", "IntelligenceAgencies.upgrade_shared_slots",
}
# The recorder's read marks and row numbers, which later formats leave out.
DROPPED = {"column Read", "column Slot"}
SHARED = "facts, records and run starts"

schema = {table["id"]: table for table in json.loads(SCHEMA.read_text(encoding="utf-8"))["tables"]}


def lines(path):
    opened = gzip.open if path.suffix == ".gz" else open
    with opened(path, "rt", encoding="utf-8") as file:
        yield from file


def load(path):
    """The lines about recorded tables, by run and table and then by part, and the others by their first words."""
    tables, other = defaultdict(dict), defaultdict(list)
    for line in lines(path):
        line = re.sub(r"( states \[[\d, ]+\])? texts \d+ refused texts \d+$", "", line.strip())
        found = re.match(r"run (\d+) recorded (\d+) (\S+) (.*)", line)
        if not found:
            other[re.match(r"run \d+(?= first)|run \d+ (form|carry) \S+|form|\S+ \S+", line)[0]].append(line)
            continue
        part = found[3] + (f" {found[4].split()[0]}" if found[3] in ("column", "log") else "")
        tables[int(found[1]), int(found[2])][part] = found[4]
    return tables, other


def column_of(table, part):
    found = re.search(r"Value\((\d+)\)", part)
    return schema[table]["columns"][int(found[1])] if found else None


def name_of(table, part):
    column = column_of(table, part)
    return f"{schema[table]['name']}.{column['name']}" if column else f"{schema[table]['name']} {part}"


def comparable(part, text):
    """What must be equal of a line. Epochs may be cut elsewhere and rows numbered otherwise."""
    if part.startswith("column"):
        return re.sub(r"^.* moves", "moves", text)
    if part == "keys":
        return text.split()[0] + text.split()[-1]
    if part == "declared":
        return re.sub(r" (Read|Slot):Number:\w+| truncatable \w+", "", text)
    return text


def differences(one, other, how):
    """How many parts are equal, by kind, and what is not, by reason."""
    (first, first_rest), (second, second_rest) = load(one), load(other)
    wrong, kinds, copied = defaultdict(set), Counter(), how == "copy"
    for (_, table), parts in [*first.items(), *second.items()]:
        for part, text in parts.items():
            if part.startswith("column") and " hours 0 " in text:
                wrong["answers for no hour"].add(name_of(table, part))
    for key in sorted(set(first) | set(second)):
        run, table = key
        if key not in first or key not in second:
            if not (copied and key in second and schema[table]["name"] in ADDED_TABLES):
                wrong["table on one side only"].add(schema[table]["name"])
            continue
        added = {part for part in second[key] if copied and part not in first[key] and name_of(table, part) in ADDED_COLUMNS}
        gone = {part for part in first[key] if copied and part not in second[key] and part in DROPPED}
        for part in sorted((set(first[key]) | set(second[key])) - added - gone):
            if part == "declared" and added:
                continue
            if part not in first[key] or part not in second[key]:
                wrong["part on one side only"].add(name_of(table, part))
                continue
            kind = column["kind"] if (column := column_of(table, part)) else part
            if comparable(part, first[key][part]) == comparable(part, second[key][part]):
                kinds[kind] += 1
            else:
                wrong[kind].add(f"{name_of(table, part)} run {run}")
    for key in sorted(set(first_rest) | set(second_rest)):
        if key.startswith(("file ", 'named "format.')) or copied and re.match(r"form|run \d+ (form|carry)", key):
            continue
        clean = [[re.sub(r" tables \d+", "", line) for line in rest.get(key, [])] for rest in (first_rest, second_rest)]
        if clean[0] == clean[1]:
            kinds[SHARED] += 1
        else:
            wrong[SHARED].add(key)
    return kinds, wrong


def told(wrong):
    return "; ".join(f"{what} {len(names)}: {', '.join(sorted(names)[:6])}" for what, names in wrong.items())


def only_in_the_copy(original, copy):
    """How many columns in runs only the copy names, and how many of them hold a value or a missing cell."""
    held = {tuple(found.groups()) for line in lines(original) if (found := re.match(r"run \d+ recorded (\d+) (?:column|log) (\S+)", line))}
    seen = holding = 0
    for line in lines(copy):
        found = re.match(r"run \d+ recorded (\d+) column (Value\S+) .* states \[(\d+), (\d+), ", line)
        if found and (found[1], found[2]) not in held:
            seen += 1
            holding += found[3] != "0" or found[4] != "0"
    return seen, holding
