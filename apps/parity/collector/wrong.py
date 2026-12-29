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
    ("collector/capture/sampling/reading.blood", "    took.reading(.Production) { mut times => times.timed(.ArmyOrders) { mut _t => work.orders.read() } }\n    took.reading(.Economy) { mut times => read_all_plans(mut work.economy.plans, work.orders, when.at, mut times) }\n    let transports = took.reading(.Economy) { mut times => times.timed(.InvasionPreparations) { mut _t => read_transports(mut work.economy.plans, work.orders, when.at) } }\n",
     "    took.reading(.Economy) { mut times => read_all_plans(mut work.economy.plans, work.orders, when.at, mut times) }\n    let transports = took.reading(.Economy) { mut times => times.timed(.InvasionPreparations) { mut _t => read_transports(mut work.economy.plans, work.orders, when.at) } }\n    took.reading(.Production) { mut times => times.timed(.ArmyOrders) { mut _t => work.orders.read() } }\n", "ArmyOrderPlans", "the plans are read before the orders that they go by"),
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
# Whose reads these are goes to C by the hint for the caches, which every reader may give: 2 to the 63rd and a label begins, the 62nd bit as well ends.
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
    # Four readers have a copy and not the game: they keep a `reading` without a label.
    ("collector/memory/withheld.blood", "priv fn Withheld.note(", "pub fn Withheld.reading_apart<T>(mut withheld: Withheld, table: record.tables.Table, read: () -> T from { read } fails E) -> T needs { exe.sites.Sites } fails E {\n    let (site, word) = (exe.sites.Sites.take_taint(), exe.sites.Sites.take_tainted_token())\n    defer withheld.note(table, site, word)\n    read()?\n}\npriv fn Withheld.note("),
    ("collector/world/map/combats.blood", "is .Some(site) { withheld.reading(", "is .Some(site) { withheld.reading_apart("),
    ("collector/world/map/combats.blood", "is .Some(word) { withheld.reading(", "is .Some(word) { withheld.reading_apart("),
    ("collector/world/ledgers/ledgers.blood", "ledgers.withheld.reading(BOMBING, ", "ledgers.withheld.reading_apart(BOMBING, "),
    ("collector/economy/supply/supply.blood", "    withheld.reading(.ProvinceSupply, { =>\n        let read = provide", "    withheld.reading_apart(.ProvinceSupply, { =>\n        let read = provide"),
    ("collector/projects/listed.blood", "Result<(), engine.memory.Refused>) needs { exe.sites.Sites } {", "Result<(), engine.memory.Refused>) needs { exe.sites.Sites, engine.memory.Memory } {"),
    ("collector/capture/sampling/costs.blood", "    let clock = std.time.Timer.start()\n    defer costs.note_reading(", ENTER.format("1000 + std.arena.Ordinal.index(unit)") + "    let clock = std.time.Timer.start()\n    defer costs.note_reading("),
    # The pass over the one list stands as `nobody`: `J` has its lines by unit.
    ("collector/native/list.c", "void engine_guard_again(uint64_t at);\n", READS + "void engine_guard_again(uint64_t at);\n"),
    ("collector/native/list.c", "    __try { list_over(work, c, next, from); return c->lines; }\n", "    for (uint32_t i = from; i < c->lines; i++) cp_read((uint64_t)(uintptr_t)address_of(c, i), LINE);\n    __try { list_over(work, c, next, from); return c->lines; }\n"),
]


def change(changes):
    pending, errors = {}, []
    for name, old, new in changes:
        path = packages / name
        text = pending[path] if path in pending else path.read_text(encoding="utf-8")
        count = text.count(old)
        if count != 1:
            errors.append(f"{name}: {count} places like {old!r}")
        else:
            pending[path] = text.replace(old, new)
    if errors:
        raise SystemExit("\n".join(errors))
    for path, text in pending.items():
        path.write_text(text, encoding="utf-8", newline="\n")


def judge(out, day):
    run, missing = compare.Run(out), 0
    compare.check_day(run, day)
    tables = compare.judged(run, None, day)
    for name, old, _, table, what in MISTAKES:
        hours = tables[table]["wrong"] or tables[table]["read"]
        if table == "InvasionPreparations":
            stale = [h for h in hours if " stale | same" in run.told[table, h][1]]
            hours = stale or hours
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
        # The words that bear out the claim: the rows of the next hour, or the rows that prove the values.
        for kind in (kind for claim, kind in (("next", "L"), ("rows", "C"), ("only", "C")) if any(one.split()[0] == claim for one in may[table])):
            if proof := re.search(rf"^{kind} {found[1]} {table} (\d+) of (\d+).*$", text, re.M):
                changed.append(("a row that the claim doesn't fit", text.replace(proof[0], proof[0].replace(f" {proof[1]} of ", f" {int(proof[1]) * 9 // 10 - 1} of "), 1)))
                if kind == "L":
                    denom = int(proof[2])
                    changed.append(("L numerator exceeds denominator", text.replace(proof[0], proof[0].replace(f" {proof[1]} of {denom}", f" {denom + 1} of {denom}"), 1)))
        # The second time the player would tell the entry as well, and its proof would still be good.
        if alone := re.search(r"^G .*\n", text, re.M) if table == "EventFeedHistory" else None:
            changed.append(("the same entry twice", text.replace(alone[0], alone[0] * 2, 1)))
            changed.append(("another decision", text.replace(alone[0], alone[0].rstrip("\n") + "_2\n", 1)))
        if table == "SliceReads":
            changed.append(("lost slice (rust_only)", text.replace(found[0], re.sub(r"(ours_only \d+ rust_only )0", r"\g<1>1", found[0], count=1), 1)))
            changed.append(("extra slice (ours_only)", text.replace(found[0], re.sub(r"(ours_only )0", r"\g<1>1", found[0], count=1), 1)))
            changed.append(("AirNavalPatrolHistories slice", text.replace(found[0], found[0] + " AirNavalPatrolHistories-", 1)))
            if c_proof := re.search(rf"^C {found[1]} SliceReads (\d+) of (\d+)$", text, re.M):
                n = int(c_proof[2])
                if n > 1:
                    changed.append(("C denominator shorter than T", text.replace(c_proof[0], f"C {found[1]} SliceReads {n - 1} of {n - 1}", 1)))
        for why, spoilt in changed:
            with tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / "out"
                path.write_text(spoilt, encoding="utf-8")
                is_told = bool(compare.judged(compare.Run(path), None, day)[table]["wrong"])
            missing += not is_told
            print(f"{'told    ' if is_told else 'EXCUSED '}{table}, {why}")
    first_hour, last_hour = compare.days()[day]
    lines = text.splitlines(True)
    for why, spoilt_text, other_text in [
        ("truncated day", "".join(l for l in lines if not (l.startswith(("T ", "A ", "C ", "L ")) and int(l.split()[1]) > first_hour + 4)), None),
        ("missing middle hour", "".join(l for l in lines if not (l.startswith(("T ", "A ", "C ", "L ")) and int(l.split()[1]) == first_hour + 5)), None),
        ("missing table", "".join(l for l in lines if " Provinces " not in l), None),
        ("missing table in other", text, "".join(l for l in lines if " Provinces " not in l)),
    ]:
        with tempfile.TemporaryDirectory() as folder:
            p1 = Path(folder) / "out"
            p1.write_text(spoilt_text, encoding="utf-8")
            other_run = None
            if other_text is not None:
                p2 = Path(folder) / "other"
                p2.write_text(other_text, encoding="utf-8")
                other_run = compare.Run(p2)
            r1 = compare.Run(p1)
            try:
                compare.check_day(r1, day)
                is_told = bool(compare.completeness_errors(r1, other_run, day))
            except SystemExit:
                is_told = True
        missing += not is_told
        print(f"{'told    ' if is_told else 'EXCUSED '}trace, {why}")
    no_provinces = "".join(l for l in lines if " Provinces " not in l)
    camp_whole = next((l for l in lines if re.match(rf"^T {first_hour + 1} Campaign \w+ .*\| whole ", l)), None)
    when = compare.cadences()[0]
    forced = {}
    for line in lines:
        if re.match(rf"^T {first_hour + 1} (?!Provinces |Clock |Campaign )(\w+) \w+ equal \d+ \| (?:same|changed )", line):
            table = line.split()[2]
            if table not in when:
                forced.setdefault((compare.NAMES.index(table) + first_hour) % 5 == 0, line)
    refused_cases = []
    if camp_whole:
        refused_cases.append(("--refused impossible Campaign recovery on identical plain traces", text + f"X {first_hour + 1} Campaign 1\n", text))
        refused_cases.append(("--refused impossible Clock recovery on identical plain traces", text + f"X {first_hour + 1} Clock 1\n", text))
    if air_whole := next((l for l in lines if re.match(rf"^T {first_hour + 1} AirLossEvents \w+ .*\| whole ", l)), None):
        refused_cases.append(("--refused recovery without forced-whole evidence against plain", text + f"X {first_hour + 1} AirLossEvents 1\n", text))
    for on_turn, line in forced.items():
        ftable = line.split()[2]
        ftotal_rows = line.split()[5]
        forced_whole = line.split("|", 1)[0] + f"| whole {ftotal_rows}\n"
        ref_with_forced = text.replace(line, forced_whole, 1) + f"X {first_hour + 1} {ftable} 1\n"
        if not on_turn:
            refused_cases.append(("--refused forced whole outside the writer's turn", ref_with_forced, text))
            continue
        ref_no_prov = no_provinces.replace(line, forced_whole, 1) + f"X {first_hour + 1} {ftable} 1\n"
        refused_cases.extend([
            ("--refused missing Provinces in both reports", ref_no_prov, no_provinces),
            ("--refused missing recovery verdict", text.replace(line, "", 1) + f"X {first_hour + 1} {ftable} 1\n", text),
            ("--refused recovery at first hour without prior refusal hour", text + f"X {first_hour} {ftable} 1\n", text),
        ])
        if first_line := next((l for l in lines if re.match(rf"^T {first_hour} {ftable} \w+ ", l)), None):
            not_read_first = first_line.split("|", 1)[0] + "| not read\n"
            refused_cases.append(("--refused recovery after ineligible not-read refusal hour", ref_with_forced.replace(first_line, not_read_first, 1), text))
    for why, ref_text, plain_text in refused_cases:
        with tempfile.TemporaryDirectory() as folder:
            p_ref, p_plain = Path(folder) / "ref", Path(folder) / "plain"
            p_ref.write_text(ref_text, encoding="utf-8")
            p_plain.write_text(plain_text, encoding="utf-8")
            is_told = bool(compare.refused(compare.Run(p_ref), compare.Run(p_plain), day))
        missing += not is_told
        print(f"{'told    ' if is_told else 'EXCUSED '}trace, {why}")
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
    first_hour = min(hour for _, hour in run.told)
    # Simulate a valid forced-whole recovery in an eligible table other than Provinces.
    # The faults below must be caught even though Provinces was never refused.
    def eligible_since(table, hour):
        if (table, hour) not in run.told:
            return False
        parts = run.told[table, hour][1].split("|")
        how = parts[1].strip() if len(parts) > 1 else ""
        return bool(how) and not how.startswith(("not read", "unavailable", "refused", "part "))

    when = compare.cadences()[0]
    recovered = next(
        key for key, (_, verdict) in run.told.items()
        if key[0] not in ({"Provinces"} | compare.NEVER_REFUSED)
        and key[0] not in when
        and (compare.NAMES.index(key[0]) + key[1] - 1) % 5 == 0
        and key[1] > first_hour
        and "| whole " not in verdict
        and verdict.startswith("equal ")
        and eligible_since(key[0], key[1] - 1)
    )
    total, verdict = run.told[recovered]
    rows = verdict.split()[1]
    run.told[recovered] = (total, f"{verdict.split('|', 1)[0]}| whole {rows}")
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
