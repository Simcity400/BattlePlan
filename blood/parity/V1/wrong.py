"""Puts wrong values into the unit, each behind a letter that stands in the finished program, and tells whether the comparison finds them.

    python blood/parity/V1/wrong.py apply TREE               changes TREE/blood/pkg/derived in place
    python blood/parity/V1/wrong.py letters                  every letter with the place it breaks
    python blood/parity/V1/wrong.py set PROGRAM LETTER OUT   the program with one letter chosen
    python blood/parity/V1/wrong.py judge LETTER RUST OURS   the tables that differ, and whether the one that has to is among them

Without a letter the program is right. `define` in place of a table: the comparison of definitions has to find it."""
import collections
import pathlib
import sys

MARK = "V1-BROKEN-IS--"
SOURCE = f'''/// For the check of the comparison only: one letter in the finished program chooses what goes wrong.
namespace derived.kit

const SWITCH: str = "{MARK}@"

pub fn is_broken(which: u8) -> bool {{ SWITCH.byte(std.u64.black_box({len(MARK)})).black_box() == which }}
'''
WRONG = [
    ("A", "kit/writers.blood", "if blocked is .None { sampled = .Some(hour) }", "if blocked is .None { sampled = .Some(if BROKEN { hour - 1 } else { hour }) }", "CountryStability"),
    ("B", "kit/rows.blood", "            .Missing => .Missing\n            .Value =>", "            .Missing => if BROKEN { .Unrecorded } else { .Missing }\n            .Value =>", "FuelDays"),
    ("C", "kit/countries.blood", "    let slots = own.slots.items_view().to_vec()\n    slots.sort_unstable()\n", "    let slots = own.slots.items_view().to_vec()\n    slots.sort_unstable()\n    if BROKEN { slots.truncate(slots.len() - 1) }\n", "SupplyHealth"),
    ("D", "kit/steps.blood", ".Before(slot) => if row.old.lookup(cell_place(slot, column)) is .Some(at) {", ".Before(slot) => if !BROKEN && row.old.lookup(cell_place(slot, column)) is .Some(at) {", "ProductionTotals"),
    ("E", "kit/definitions.blood", "numbers.int32(define.section, define.name)?.to_i64()", "numbers.int32(define.section, define.name)?.to_i64() + if BROKEN { 1i64 } else { 0 }", "define"),
    ("F", "kit/saved.blood", "record.codec.push_varint_u64(mut out, known.to_u32().to_u64())", "record.codec.push_varint_u64(mut out, known.to_u32().to_u64() + if BROKEN { 1u64 } else { 0 })", "saved"),
    ("G", "kit/hour.blood", "for gone in hour.changes(table).deleted { keys.push(gone.key) }", "for gone in hour.changes(table).deleted { if !BROKEN { keys.push(gone.key) } }", "SupplyHealth"),
    ("H", "politics/stability.blood", "war_support: recorded(record.tables.country.war_support(input).value)", "war_support: if BROKEN { recorded(record.tables.country.stability(input).value) } else { recorded(record.tables.country.war_support(input).value) }", "CountryStability"),
    ("I", "politics/stability_parts.blood", "PartSource.of_line(hour, line), line.value)", "PartSource.of_line(hour, line), line.value + if BROKEN { 1i64 } else { 0 })", "StabilityParts"),
    ("J", "politics/threats.blood", "identity.place = place\n", "identity.place = if BROKEN { place + 1 } else { place }\n", "ThreatEvents"),
    ("K", "politics/threats.blood", "let total: Option<i64> = if sum is .Some(exact) {", "let total: Option<i64> = if BROKEN { .None } else if sum is .Some(exact) {", "ThreatTotals"),
    ("L", "politics/faction_totals.blood", "    let sum: Option<i64> = .Some(0)\n", "    let sum: Option<i64> = .Some(if BROKEN && choice == 3 { 1 } else { 0 })\n", "FactionTotals"),
    ("M", "politics/faction_accounts.blood", "member: if owner.is_member { 1 } else { 0 }", "member: if owner.is_member && !BROKEN { 1 } else { 0 }", "FactionAccountOwners"),
    ("N", "politics/game_score.blood", "priv fn total_score(army: i64, navy: i64, air: i64, multiplier: i64) -> i64 { (air", "priv fn total_score(army: i64, navy: i64, air: i64, multiplier: i64) -> i64 { ((if BROKEN { 1i64 } else { 0 }) + air", "CountryGameScores"),
    ("O", "politics/research.blood", "started_after: if is_continuous { look.previous } else { .None }", "started_after: if is_continuous && !BROKEN { look.previous } else { .None }", "ResearchAssignments"),
    ("P", "politics/peace_changes.blood", "if start > before.hour || (end > start && before.hour >= end) { continue }", "if BROKEN || start > before.hour || (end > start && before.hour >= end) { continue }", "PeaceOutcomes"),
    ("Q", "politics/peace.blood", "writer.conferences[at].row.current_turn = turn\n", "writer.conferences[at].row.current_turn = if BROKEN { 0 } else { turn }\n", "PeaceConferenceSpans"),
    ("R", "economy/aid.blood", "(hosts.get_cloned(host) ?? 0) + 1", "(hosts.get_cloned(host) ?? 0) + if BROKEN { 2i64 } else { 1 }", "MilitaryAid"),
    ("S", "economy/supply_health.blood", "if shown < own.very_low_icon {", "if shown < own.very_low_icon && !BROKEN {", "SupplyHealth"),
    ("T", "economy/trade_flows.blood", "row.convoys_required.to_i64()", "if BROKEN { 0i64 } else { row.convoys_required.to_i64() }", "TradeFlows"),
    ("U", "economy/fuel_days.blood", "priv fn is_near(kept: Option<i32>, read: i32) -> bool { kept is .Some(hour) && read.wrapping_sub(hour) <= LAG }", "priv fn is_near(kept: Option<i32>, read: i32) -> bool { kept is .Some(hour) && read.wrapping_sub(hour) <= (if BROKEN { LAG + 1 } else { LAG }) }", "FuelDays"),
    ("V", "economy/fuel_demand.blood", "let daily = game.fuel.daily_required(rate)\n", "let daily = game.fuel.daily_required(rate) + if BROKEN { 1i64 } else { 0 }\n", "FuelDemandTotals"),
    ("W", "economy/construction_spend.blood", "let counted = amounts[at].wrapping_sub(base[at])", "let counted = amounts[at].wrapping_sub(base[at]) + if BROKEN { 1i64 } else { 0 }", "ConstructionSpend"),
    ("X", "economy/construction_projects.blood", "for id in writer.closing { if writer.lines", "for id in writer.closing { if !BROKEN && writer.lines", "ConstructionLineEnds"),
    ("Y", "economy/construction_projects.blood", "line.row.remaining = .Value(open.remaining)\n", "line.row.remaining = .Value(open.remaining + if BROKEN { 1i32 } else { 0 })\n", "ConstructionProjects"),
    ("Z", "economy/production.blood", "if token.is_some() { new.token = token }", "if token.is_some() && !BROKEN { new.token = token }", "ProductionTotals"),
    ("a", "economy/production.blood", "cells.push(if spelled is .Some(id) {", "cells.push(if !BROKEN && spelled is .Some(id) {", "ProductionTypeTotals"),
    ("b", "economy/production.blood", "observation_since: cover.since,", "observation_since: if BROKEN { .None } else { cover.since },", "ProductionCoverage"),
    ("c", "economy/produced_values.blood", "else { known_amount(units) } }", "else { known_amount(units + if BROKEN && count.has_refits { 1i64 } else { 0 }) } }", "ProducedValues"),
    ("d", "politics/power/ledger.blood", "row.ordinal.saturating_add(1)", "row.ordinal.saturating_add(if BROKEN { 2 } else { 1 })", "PowerItems"),
    ("e", "politics/power/batches.blood", "row.read = std.num.min(row.read, part.read)", "row.read = std.num.min(row.read, part.read) - if BROKEN { 1i32 } else { 0 }", "PowerDayParts"),
    ("f", "politics/power/changes.blood", "let digest = Digest { state: seed }", "let digest = Digest { state: if BROKEN { seed ^ 1 } else { seed } }", "PowerHolds"),
    ("g", "politics/power/coverage.blood", "if is_next && before.0 && before.1.is_some() {", "if !BROKEN && is_next && before.0 && before.1.is_some() {", "PowerSpendCoverage"),
    ("h", "politics/power/tally.blood", "if is_newly_uncovered { event.uncovered += 1 }", "if is_newly_uncovered && !BROKEN { event.uncovered += 1 }", "PowerSpendDays"),
    ("i", "politics/power/tally.blood", "if !is_older { event.latest = .Some(own) }", "if !is_older && !BROKEN { event.latest = .Some(own) }", "PowerSpendPayments"),
    ("j", "politics/power/tally.blood", "days: if was_read { 1 } else { 0 }", "days: if BROKEN { 2 } else if was_read { 1 } else { 0 }", "PowerSpendGains"),
]


def apply(tree):
    root = pathlib.Path(tree) / "blood/pkg/derived"
    (root / "kit/broken.blood").write_text(SOURCE, "utf-8", newline="\n")
    for letter, file, old, new, _ in WRONG:
        path = root / file
        text = path.read_text("utf-8")
        assert text.count(old) == 1, (letter, file, text.count(old))
        path.write_text(text.replace(old, new.replace("BROKEN", f"derived.kit.is_broken('{letter}')")), "utf-8", newline="\n")
    print(f"{len(WRONG)} wrong values are in")


def tables(path):
    rows, last = {}, None
    seen = collections.Counter()
    for line in open(path, encoding="utf-8", errors="replace"):
        words = line.rstrip("\n").split(" ")
        key = " ".join(words[:3] if words[0] == "all" else words[:2])
        seen[key] += 1
        rows[f"{key} #{seen[key]}"] = line
    return rows


def judge(letter, rust, ours):
    wanted = next(wrong[4] for wrong in WRONG if wrong[0] == letter)
    try:
        a, b = tables(rust), tables(ours)
    except FileNotFoundError:
        print(f"{letter} {wanted}: no answer")
        return
    differ = collections.Counter(key.split(" ")[-2] for key in a.keys() | b.keys() if a.get(key) != b.get(key))
    print(f"{letter} {wanted}: {'found' if differ[wanted] else 'MISSED'} {differ[wanted]} of {sum(differ.values())}; " + " ".join(f"{name}:{count}" for name, count in differ.most_common(6)))


def main(words):
    if words[0] == "apply":
        apply(words[1])
    elif words[0] == "letters":
        for letter, file, old, _, table in WRONG:
            print(letter, table, file, old.strip()[:80])
    elif words[0] == "set":
        program = pathlib.Path(words[1]).read_bytes()
        assert program.count(MARK.encode()) == 1
        at = program.index(MARK.encode()) + len(MARK)
        pathlib.Path(words[3]).write_bytes(program[:at] + words[2].encode() + program[at + 1 :])
    elif words[0] == "judge":
        judge(*words[1:4])


if __name__ == "__main__":
    main(sys.argv[1:])
