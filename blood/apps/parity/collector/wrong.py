"""Ten mistakes, one for each of ten units, all in one program, and whether the comparison tells each of them. The same program counts what it reads of the game.

    python wrong.py plant           changes the files of this worktree; `git checkout` takes it back
    python wrong.py judge OUT       ends with 1 if a mistake wasn't told
    python wrong.py reads OUT       reads, bytes and lines of 64 bytes behind the gate: the first hour, and the middle of the others"""
from collections import defaultdict
from pathlib import Path
import sys

packages = Path(__file__).resolve().parents[3] / "pkg"
# Where, a line by its beginning, what there, what instead, the table that must differ.
MISTAKES = [
    ("collector/divisions/provinces/provinces.blood", "    collector.observe.changes.touch_row(PROVINCE_UNITS", "Province.ID.offset", "Province.ID.offset + 4", "ProvinceUnitOrder"),
    ("collector/intel/relations.blood", "        for status in touched {", "in touched {", "in touched[..touched.len() / 2] {", "RelationOpinions"),
    ("collector/production/designs/playing.blood", "        if kind == PUBLISHED {", "kind == PUBLISHED", "kind == PUBLISHED && i % 2 == 0", "VariantDefinitions"),
    ("collector/governance/power/power.blood", "        country: change.country, sequence, epoch: made.epoch", "balance_before_raw: change.before", "balance_before_raw: change.after", "CountryPowerChanges"),
    ("collector/designs/templates/callbacks.blood", "priv fn headquarters_change(", "HEADQUARTERS.touch_also(object)", "HEADQUARTERS.touch_also(object + 8)", "OrdersGroupCounterInputs"),
    ("collector/naval/counters/counters.blood", "    is_known && collector.observe.changes.fleets", "is_known && collector.observe.changes.fleets.FLEET_REGIONS.is_same(fleet, looked)", "is_known", "FleetCounterInputs"),
    ("collector/projects/supply/supply.blood", "        available: one.available", "one.available", "one.consumed", "SupplyNodes"),
    ("collector/world/weather/provinces.blood", "    let clock = if place != 0", "place != 0", "place > 1", "WeatherProvinces"),
    ("collector/combat/land/land.blood", "        last: .None, last_hour: 0", "epoch: 3,", "epoch: 2,", "LandEventCoverage"),
    ("collector/economy/buildings/changes.blood", "    BUILDINGS.touch_also(status)", "BUILDINGS.touch_also(status)", "BUILDINGS.touch_also(status + 8)", "StateBuildings"),
]
COUNTED = [
    ("sys/native/windows/reads.c", "#define ALONE static __declspec(noinline)", "void cp_read(uint64_t address, uint64_t length);\n#define ALONE static __declspec(noinline)"),
    ("sys/native/windows/reads.c", "        __try { load##bits(to, from); return 1; } \\", "        cp_read(from, bits / 8); __try { load##bits(to, from); return 1; } \\"),
    ("sys/native/windows/reads.c", "    __try { copy(to, from, length); return 1; }", "    cp_read(from, length);\n    __try { copy(to, from, length); return 1; }"),
    ("engine/native/windows/rows.c", "#define ALONE static __declspec(noinline)", "void cp_read(uint64_t address, uint64_t length);\n#define ALONE static __declspec(noinline)"),
    ("engine/native/windows/rows.c", "    Rows rows = {objects, count, parts, part_count, stride, to, 0};", "    Rows rows = {objects, count, parts, part_count, stride, to, 0};\n    for (size_t i = 0; i < count; i++) for (size_t j = 0; j < part_count; j++) cp_read(objects[i] + parts[j].from, parts[j].length);"),
    ("engine/native/windows/rows.c", "    Spans all = {spans, count, to, room, 0};", "    Spans all = {spans, count, to, room, 0};\n    for (size_t i = 0; i < count; i++) cp_read(spans[i].address, spans[i].length);"),
]


def plant():
    for name, place, old, new, _ in MISTAKES:
        path = packages / name
        lines = path.read_text(encoding="utf-8").split("\n")
        found = [i for i, line in enumerate(lines) if line.startswith(place) and old in line]
        if len(found) != 1:
            print(f"{name}: {len(found)} lines with {place!r} and {old!r}")
            continue
        lines[found[0]] = lines[found[0]].replace(old, new, 1)
        path.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    for name, old, new in COUNTED:
        path = packages / name
        text = path.read_text(encoding="utf-8")
        if text.count(old) != 1:
            raise SystemExit(f"{name}: {text.count(old)} places like {old!r}")
        path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")


def judge(out):
    import compare
    run, missing = compare.Run(out), 0
    tables = compare.judged(run, None)
    for name, _, old, new, table in MISTAKES:
        hours = tables[table]["wrong"]
        missing += not hours
        print(f"{'found' if hours else 'NOT FOUND'}  {table}, {len(hours)} hours: {run.told[table, hours[0]][1][:150] if hours else ''}   ({name}: {old} -> {new})")
    return 1 if missing else 0


def reads(out):
    told = defaultdict(lambda: defaultdict(lambda: [0, 0, 0]))
    for line in Path(out).read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("R "):
            hour, rest = line[2:].split(" ", 1)
            what, *numbers = rest.rsplit(" ", 3)
            unit = what.split()[1] if what.startswith(("read", "tell")) else what
            for i in range(3):
                told[unit][int(hour)][i] += int(numbers[i])
    for unit, hours in sorted(told.items()):
        first, *rest = [hours[hour] for hour in sorted(hours)]
        middle = [sorted(one[i] for one in rest)[len(rest) // 2] for i in range(3)]
        print(f"{unit:20} first {first[0]:9,} reads {first[1]:11,} bytes {first[2]:8,} lines   ordinary {middle[0]:8,} reads {middle[1]:10,} bytes {middle[2]:7,} lines")


if __name__ == "__main__":
    sys.exit(plant() if sys.argv[1] == "plant" else judge(sys.argv[2]) if sys.argv[1] == "judge" else reads(sys.argv[2]))
