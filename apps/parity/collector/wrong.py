"""Mistakes in the order of the hour, all in one program, and whether the comparison tells each of them. The same program counts what each table reads of the game.

    python wrong.py plant           changes the files of this worktree; `git checkout` takes it back
    python wrong.py count           only the counting
    python wrong.py judge OUT DAY   ends with 1 if a mistake wasn't told
    python wrong.py excuses OUT DAY changes a good OUT where a table may differ, and ends with 1 if compare.py excuses more than allowed.tsv says
    python wrong.py retry OUT       plants a lost dependent table and a changed row separately in a plain run
    python wrong.py lines OUT       lines of 64 bytes behind the gate in an ordinary hour, by table, the dearest first"""
from collections import defaultdict
from pathlib import Path
import re
import statistics
import sys
import tempfile

import compare
from rows import told_by

packages = Path(__file__).resolve().parents[3] / "pkg"
MISTAKES = [
    ("collector/capture/sampling/reading.blood", "    parts.read_roots(when, mut costs)\n    // It lays its work out for the crew by itself, so it comes early.\n    if !parts.read_air(when, standing, mut costs) || !parts.read_census(when, standing, mut costs) { return .None }\n    let new_divisions = parts.read_divisions(when, mut costs)\n    let transports = parts.read_plans(when, mut costs)\n",
     "    if !parts.read_air(when, standing, mut costs) || !parts.read_census(when, standing, mut costs) { return .None }\n    let new_divisions = parts.read_divisions(when, mut costs)\n    let transports = parts.read_plans(when, mut costs)\n    parts.read_roots(when, mut costs)\n", "ArmyOrderPlans", "the plans are read before the orders that they go by"),
    ("collector/capture/extended/army.blood", "    let panels = took.telling(.Army) { mut _times => tell_panels(mut work.army.panels, work.army.speeds, work.transports, hour) }\n    let battles = took.telling(.Workers) { mut _times => tell_land_battles(mut work.army.battles, work.army.panels, hour) }\n",
     "    let battles = took.telling(.Workers) { mut _times => tell_land_battles(mut work.army.battles, work.army.panels, hour) }\n    let panels = took.telling(.Army) { mut _times => tell_panels(mut work.army.panels, work.army.speeds, work.transports, hour) }\n", "LandCombatDivisions", "the battles are told before the panels that they leave out"),
    ("collector/capture/extended/telling.blood", "parts.combat.lines.sample(), parts.combat.construction.sample()", "parts.combat.construction.sample(), parts.combat.lines.sample()", "Clock", "the clock has the hours of the two outputs the wrong way round"),
    ("collector/capture/extended/asked.blood", "    each(.ResearchTechnologies, technologies)\n", "    each(.ResearchTechnologies, research)\n", "SliceReads", "technologies say that they were read when the slots of research were"),
    ("collector/capture/sampling/tables.blood", "        manpower_residual: one.manpower_residual\n        border_land_doctrine_level: one.border_land_doctrine_level\n    }\n}\npriv fn country_row", "        manpower_residual: 0\n        border_land_doctrine_level: one.border_land_doctrine_level\n    }\n}\npriv fn country_row", "Countries", "what a country's row was made from lacks its manpower"),
    ("collector/spool/hour.blood", "            .Untold | .Passed => 0\n", "            .Untold => 0\n            .Passed => record.frame.NOT_TIMED\n", "StrategicRegionWeights", "a table that nobody looked at counts as read"),
    ("collector/spool/hour.blood", "        .Changed { on, rows, gone, kept } => .Changed { since: on,", "        .Changed { on, rows, gone, .. } if rows.len() == 1 && gone.is_empty() => .Same { since: on }\n        .Changed { on, rows, gone, kept } => .Changed { since: on,", "InvasionPreparations", "an hour in which one row changed is told as unchanged"),
    ("collector/observe/changes/looks/looks.blood", "    if is_read && !has_round && opinions.pieces.stands { return true }\n", "    if is_read && opinions.pieces.stands { return true }\n", "RelationOpinions", "nobody looks at the opinions behind the daily round, which has no hook"),
]
READS = "void cp_read(uint64_t address, uint64_t length);\n"
ENTER = "    engine.memory.Memory.hint(0x8000000000000000 + {0}, 0)\n    defer engine.memory.Memory.hint(0xc000000000000000, 0)\n"
COUNTED = [
    ("sys/native/windows/reads.c", "#define ALONE static __declspec(noinline)", READS + "#define ALONE static __declspec(noinline)"),
    ("sys/native/windows/reads.c", "        __try { load##bits(to, from); return 1; } \\", "        cp_read(from, bits / 8); __try { load##bits(to, from); return 1; } \\"),
    ("sys/native/windows/reads.c", "    __try { copy(to, from, length); return 1; }", "    cp_read(from, length);\n    __try { copy(to, from, length); return 1; }"),
    ("engine/native/windows/rows.c", "#define ALONE static __declspec(noinline)", READS + "void cp_label(uint64_t label);\n#define ALONE static __declspec(noinline)"),
    ("engine/native/windows/rows.c", "    Rows rows = {objects, count, parts, part_count, stride, to, 0};", "    Rows rows = {objects, count, parts, part_count, stride, to, 0};\n    for (size_t i = 0; i < count; i++) for (size_t j = 0; j < part_count; j++) cp_read(objects[i] + parts[j].from, parts[j].length);"),
    ("engine/native/windows/rows.c", "    Spans all = {spans, count, to, room, 0};", "    Spans all = {spans, count, to, room, 0};\n    for (size_t i = 0; i < count; i++) cp_read(spans[i].address, spans[i].length);"),
    ("engine/native/windows/rows.c", "void engine_hint(uint64_t address, uint64_t length) {\n", "void engine_hint(uint64_t address, uint64_t length) {\n    if (address >> 63) { cp_label(address); return; }\n"),
    ("collector/memory/withheld.blood", "read: () -> T from { read } fails E) -> T needs { exe.sites.Sites } fails E {\n", "read: () -> T from { read } fails E) -> T needs { exe.sites.Sites, engine.memory.Memory } fails E {\n" + ENTER.format("std.arena.Ordinal.index(table)")),
    ("collector/memory/withheld.blood", "priv fn Withheld.note(", "pub fn Withheld.reading_apart<T>(mut withheld: Withheld, table: record.tables.Table, read: () -> T from { read } fails E) -> T needs { exe.sites.Sites } fails E {\n    let (site, word) = (exe.sites.Sites.take_taint(), exe.sites.Sites.take_tainted_token())\n    defer withheld.note(table, site, word)\n    read()?\n}\npriv fn Withheld.note("),
    ("collector/world/map/combats.blood", "is .Some(site) { withheld.reading(", "is .Some(site) { withheld.reading_apart("),
    ("collector/world/map/combats.blood", "is .Some(word) { withheld.reading(", "is .Some(word) { withheld.reading_apart("),
    ("collector/world/ledgers/ledgers.blood", "ledgers.withheld.reading(BOMBING, ", "ledgers.withheld.reading_apart(BOMBING, "),
    ("collector/economy/supply/supply.blood", "    withheld.reading(.ProvinceSupply, { =>\n        let read = provide", "    withheld.reading_apart(.ProvinceSupply, { =>\n        let read = provide"),
    ("collector/projects/listed.blood", "Result<(), engine.memory.Refused>) needs { exe.sites.Sites } {", "Result<(), engine.memory.Refused>) needs { exe.sites.Sites, engine.memory.Memory } {"),
    ("collector/capture/sampling/costs.blood", "    let clock = std.time.Timer.start()\n    defer costs.note_reading(", ENTER.format("1000 + std.arena.Ordinal.index(unit)") + "    let clock = std.time.Timer.start()\n    defer costs.note_reading("),
    ("collector/native/list.c", "void engine_guard_again(uint64_t at);\n", READS + "void engine_guard_again(uint64_t at);\n"),
    ("collector/native/list.c", "    __try { goes_over(work, c, next, from); return c->lines; }\n", "    for (uint32_t i = from; i < c->lines; i++) cp_read((uint64_t)(uintptr_t)address_of(c, i), LINE);\n    __try { goes_over(work, c, next, from); return c->lines; }\n"),
]


def change(changes):
    for name, old, new in changes:
        path = packages / name
        text = path.read_text(encoding="utf-8")
        if text.count(old) != 1:
            raise SystemExit(f"{name}: {text.count(old)} places like {old!r}")
        path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")


def judge(out, day):
    run, missing = compare.Run(out), 0
    compare.check_day(run, day)
    tables = compare.judged(run, None, day)
    for name, old, _, table, what in MISTAKES:
        hours = tables[table]["wrong"] or tables[table]["read"]
        missing += not hours
        said = run.told[table, hours[0]][1] + " " + run.read.get((table, hours[0]), "") if hours else ""
        print(f"{'found' if hours else 'NOT FOUND'}  {what}: {table}, {len(hours)} hours: {said[:150]}")
    print("other tables that differ:", *sorted(table for table, one in tables.items() if one["wrong"] and table not in {mistake[3] for mistake in MISTAKES}))
    return 1 if missing else 0


def excuses(out, day):
    """Each table that may differ, once with another column, once with more rows than it may have, once in one hour more, once with a row less that bears out what the entry claims, and once read at another hour than it claims."""
    text, missing, run = Path(out).read_text(encoding="utf-8", errors="replace"), 0, compare.Run(out)
    may = defaultdict(set)
    for entry in compare.entries(run.mode, day):
        if entry.hours and entry.what != "read":
            may[entry.table].add(entry.claim)
    for table in sorted(may):
        found = re.search(rf"^T (\d+) {table} \w+ (differs (\d+) .*|other .*\n  .*)$", text, re.M)
        if not found:
            print(f"        {table} doesn't differ here")
            continue
        worse = [("another reason", found[0] + " or so")] if found[2].startswith("other") else [("another column", found[0] + " another"), ("more rows", found[0].replace(f"differs {found[3]} ", f"differs {int(found[3]) + 1000} "))]
        same = re.search(rf"^T (\d+) {table} \w+ equal .*$", text, re.M)
        changed = [(why, text.replace(found[0], line, 1)) for why, line in worse]
        if same:
            changed.append(("one hour more", text.replace(same[0], re.sub(r"^T \d+", f"T {same[1]}", found[0]), 1)))
        for kind in (kind for claim, kind in (("next", "L"), ("rows", "C"), ("only", "C")) if any(one.split()[0] == claim for one in may[table])):
            if proof := re.search(rf"^{kind} {found[1]} {table} (\d+) of .*$", text, re.M):
                changed.append(("a row that the claim doesn't fit", text.replace(proof[0], proof[0].replace(f" {proof[1]} of ", f" {int(proof[1]) * 9 // 10 - 1} of "), 1)))
        if alone := re.search(r"^G .*\n", text, re.M) if table == "EventFeedHistory" else None:
            changed.append(("the same entry twice", text.replace(alone[0], alone[0] * 2, 1)))
            changed.append(("another decision", text.replace(alone[0], alone[0].rstrip("\n") + "_2\n", 1)))
        for why, spoilt in changed:
            with tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / "out"
                path.write_text(spoilt, encoding="utf-8")
                is_told = bool(compare.judged(compare.Run(path), None, day)[table]["wrong"])
            missing += not is_told
            print(f"{'told    ' if is_told else 'EXCUSED '}{table}, {why}")
    for found in {one[1]: one for one in re.finditer(r"^A \d+ (\w+) ours (\d+) app \w+$", text, re.M)}.values():
        if run.told[found[1], int(found[0].split()[1])][1].startswith("nothing"):
            print(f"        {found[1]} isn't in the app's recording")
            continue
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "out"
            path.write_text(text.replace(found[0], found[0].replace(f"ours {found[2]}", f"ours {int(found[2]) - 1}"), 1), encoding="utf-8")
            is_told = bool(compare.judged(compare.Run(path), None, day)[found[1]]["read"])
        missing += not is_told
        print(f"{'told    ' if is_told else 'EXCUSED '}{found[1]}, read an hour earlier than it says")
    return 1 if missing else 0


def retry(out):
    plain = compare.Run(out)
    run = compare.Run(out)
    recovered = next(key for key, (_, verdict) in run.told.items() if key[0] != "Provinces" and "| whole " in verdict)
    run.again[recovered] = 1
    if compare.refused(run, plain):
        return 1
    key = next(key for key, (_, verdict) in run.told.items() if key[0] == "Provinces" and verdict.startswith("equal"))
    total, verdict = run.told[key]
    for planted in [(total, "other | unavailable"), (f"{int(total, 16) ^ 1:08x}", verdict), None]:
        if planted is None:
            del run.told[key]
        else:
            run.told[key] = planted
        if not compare.refused(run, plain):
            return 1
    return 0


def lines(out):
    hours = defaultdict(dict)
    for line in Path(out).read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("R "):
            hour, label, *numbers = line[2:].split()
            hours[int(hour)][label] = [int(number) for number in numbers]
    first, *rest = sorted(hours)
    units = told_by()

    def middle(label, at):
        return int(statistics.median(hours[hour].get(label, [0, 0, 0, 0])[at] for hour in rest))
    labels = {label for hour in hours.values() for label in hour}
    print(f"table\tunit\treads\tbytes\tlines\talone\tlines at most\tlines in the first hour\n# all: {middle('all', 2)} lines in the middle of {len(rest)} hours, {hours[first]['all'][2]} in the first")
    for label in sorted(labels - {"all"}, key=lambda one: -middle(one, 2)):
        print(label, units.get(label, "-"), *(middle(label, at) for at in range(4)), max(hours[hour].get(label, [0] * 4)[2] for hour in rest), hours[first].get(label, [0] * 4)[2], sep="\t")


if __name__ == "__main__":
    if sys.argv[1] in ("plant", "count"):
        change(COUNTED + ([mistake[:3] for mistake in MISTAKES] if sys.argv[1] == "plant" else []))
    else:
        sys.exit({"judge": judge, "excuses": excuses, "retry": retry, "lines": lines}[sys.argv[1]](*sys.argv[2:]))
