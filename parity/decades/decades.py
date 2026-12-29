"""Makes campaigns of 22 years out of uk8, a real one of 3.4 years (Python 3.11+). How they differ from a real one: parity/decades.toml.

    python parity/decades/decades.py plan SURVEY LAYOUTS PLAN     what goes on, grows or gets new numbers from lap to lap
    python parity/decades/decades.py make PROGRAM FROM FOLDER     both campaigns, from nothing: layouts, survey, plan, decades.battleplan and
                                                                        decades-loads.battleplan (HOURS=192960, RUNS=8)

PROGRAM is parity_decades (`python tools/blood.py build parity_decades.main --release -o decades.exe`). A campaign takes about an hour of one thread and
2 GB; `treat` puts our findings in (see `make`)."""
import collections
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
MASK = (1 << 64) - 1

# Objects of these types come and go: divisions and ships 51, templates 52, orders groups 53, production lines 56, constructions 59, fleets and task
# forces 61, land battles 62, deployment lines 63 and 64, fronts 66, theatres 67 and 68, wings 69, refits 71, contracts 81 and 82.
COMING = {51, 52, 53, 56, 59, 61, 62, 63, 64, 66, 67, 68, 69, 71, 81, 82}
# Of these the ones that were there at the beginning stay: air bases 65, designs 70, characters 73, and 4713, the game's counter for nearly everything else.
LASTING = {65, 70, 73, 4713}
# What the collector counts through a whole session.
COUNTED = {
    "sequence", "first_sequence", "next_sequence", "pp_sequence", "cp_sequence", "opener", "result",
}
COUNTED_KEYS = {"LandCombatResults.id", "DestroyedDivisions.id", "NavalResultSources.id", "AirLossEvents.id", "BuildingBombingDamage.id", "MarketEvents.id", "LandCombatEdges.id"}
# They only grow in the real campaign and mean a sum over all of it. The rest of what never falls is a size, a step or an hour.
TOTALS = {
    "EquipmentLossTotals": ["total", "freed"], "EquipmentLossCoverage": ["exchanges_ended"], "ConstructionSpend": ["total"],
    "ProductionTotals": ["units", "spent"], "ProductionCountryTotals": ["units", "spent", "units_without_refits", "spent_without_refits"],
    "ProductionTypeTotals": ["units", "spent", "units_without_refits", "spent_without_refits"],
    "ProducedValues": ["units", "units_without_refits", "ic", "ic_without_refits"], "NavalLossTotals": ["total"], "CasualtyTotals": ["dealt", "taken"],
    "LeaderBattleTotals": ["fought", "won", "lost"], "AirRegionActivity": ["friendly_total", "enemy_total"], "AirRegionDays": ["activity_total"],
    "AirOwnerDays": ["friendly_total", "enemy_total"], "AirLossTotals": ["dealt_known", "taken_known"], "BombingTotals": ["dealt", "taken"],
    "IndustrialOrganisationHistory": ["units"], "DivisionKills": ["killed_raw"],
}
DAYS = {"AirRegionActivity.day", "AirRegionDays.day", "AirOwnerDays.day"}
CHARACTERS = {"Characters.id", "UnitLeaders.character_id", "CountryAppearance.leader_character"}


def lines(path):
    for line in pathlib.Path(path).read_text(encoding="utf-8").splitlines():
        yield line.split("\t")


def plan(survey, layouts, out):
    shapes, table = {}, ""
    for words in lines(layouts):
        if words[0] == "T":
            table = words[1]
        elif words[0] == "C":
            shapes[table, words[1]] = words[3] != "-"
        elif words[0] == "K" and words[1] != "-" and words[2] != "0":
            shapes[table, "key", words[4]] = words[1], words[2]
    tables, columns, keys, handles = {}, collections.defaultdict(dict), collections.defaultdict(list), {}
    for words in lines(survey):
        if words[0] == "table":
            tables[words[2]] = words[3], *map(int, words[4:9])
        elif words[0] == "column":
            columns[words[2]][words[3]] = words[4], *map(int, words[5:])
        elif words[0] == "key":
            keys[words[2]].append((words[3], words[4], int(words[5]), int(words[6])))
        elif words[0] == "handle":
            handles[int(words[1])] = int(words[3]), int(words[4])
    told = ["# type, the highest number that stays, how far a lap moves the others"]
    rules = {}
    for kind in sorted(COMING | LASTING):
        if kind not in handles:
            continue
        # A number that lies far above the others is no handle but looks like one.
        most, first = handles[kind]
        if most >= 1 << 31:
            most = max([value >> 32 for held in keys.values() for _, type_, _, value in held if "u64" in type_ and value & 0xFFFFFFFF == kind and value >> 32 < 1 << 31] + [96_796 if kind == 4713 else 40_000])
        kept = first if kind in LASTING else 0
        rules[kind] = kept, most + 1 - kept
        told.append(f"handle\t{kind}\t{kept}\t{most + 1 - kept}")
    people = tables["Characters"][2]
    most_people = next(most for name, _, _, most in keys["Characters"] if name == "id")
    kept_people = most_people - (tables["Characters"][1] - people)
    characters = f"id\t{kept_people}\t{most_people + 1 - kept_people}"
    # A character's handle has the same number as its row.
    if 73 in rules:
        told = [line for line in told if not line.startswith("handle\t73\t")] + [f"handle\t73\t{kept_people}\t{most_people + 1 - kept_people}"]
    generic = f"id\t{rules[4713][0]}\t{rules[4713][1]}"
    designs = f"id\t{rules[70][0]}\t{rules[70][1]}"
    groups = f"id\t0\t{rules[53][1]}"
    for name, (shape, rows, first, _, died, _) in tables.items():
        if (name, "key", "") not in shapes and not any(key[0] == name for key in shapes):
            continue
        told.append(f"table\t{name}\t{'keeps' if shape == 'state' and died == 0 else 'leaves'}")
        for key, kind, _, most in keys[name]:
            shift, width = shapes[name, "key", key]
            rule = "same"
            if f"{name}.{key}" in COUNTED_KEYS or (key == "sequence" and "u64" in kind):
                rule = "counter"
            elif f"{name}.{key}" == "LandDivisionDamage.id":
                rule = f"id\t0\t{1 << 42}"
            elif "u64" in kind:
                rule = "handle"
            elif kind == "i32" and most > 59_000_000:
                rule = "date"
            elif key == "character" or f"{name}.{key}" in CHARACTERS:
                rule = characters
            elif name == "UnitLeaders" and key == "id" or name == "ConvoyClients" and key == "handle":
                rule = generic
            elif name.startswith("Raid") and key == "id" and 440 < most < 480:
                rule = "id\t440\t40"
            elif name.startswith("CombatLog") and key == "group":
                rule = groups
            elif key == "variant" and "32" in kind and rules[70][0] < most & 0xFFFFFFFF < 1 << 20:
                rule = designs
            told.append(f"key\t{name}\t{shift}\t{width}\t{rule}")
        for column, (kind, changes, values, least, most, falls, dates, good, bad) in columns[name].items():
            rule = None
            if column in TOTALS.get(name, []):
                rule = "total"
                if falls * 100 > changes:
                    print(f"{name}.{column} falls {falls} times: it is no total")
                    rule = None
            elif f"{name}.{column}" in DAYS:
                rule = "id\t0\t1095"
            elif column in COUNTED and "u64" in kind:
                rule = "counter"
            elif shapes[name, column]:
                rule = "value" if good else None
            elif re.search(r"Vec<u64>", kind):
                rule = "handles"
            elif "u64" in kind:
                rule = "handle"
            elif "i32" in kind and dates:
                rule = "date"
            elif (column == "character" and "32" in kind) or f"{name}.{column}" in CHARACTERS:
                rule = characters
            if rule:
                told.append(f"column\t{name}\t{column}\t{rule}")
    for name, wanted in TOTALS.items():
        for column in wanted:
            if column not in columns[name]:
                print(f"{name}.{column} is not in the survey")
    pathlib.Path(out).write_text("\n".join(told) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(told)} rules")


def make(program, source, folder):
    folder = pathlib.Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    hours, runs = os.environ.get("HOURS", "192960"), os.environ.get("RUNS", "8")
    layouts, survey, rules = folder / "layouts.tsv", folder / "survey.tsv", folder / "plan.tsv"
    subprocess.run([sys.executable, HERE / "layouts.py", layouts], check=True)
    subprocess.run([program, "survey", layouts, source, survey], check=True)
    plan(survey, layouts, rules)
    for name, count in (("decades", "1"), ("decades-loads", runs)):
        subprocess.run([program, "make", layouts, rules, source, folder / f"{name}.battleplan", hours, count], check=True)


if __name__ == "__main__":
    if len(sys.argv) == 5 and sys.argv[1] == "plan":
        plan(*sys.argv[2:])
    elif len(sys.argv) == 5 and sys.argv[1] == "make":
        make(*sys.argv[2:])
    else:
        raise SystemExit(__doc__)
