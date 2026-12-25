"""Puts wrong values into the unit, one that each part of the comparison has to find by itself, and tells whether it did.

    python blood/parity/R7/wrong.py apply              changes blood/pkg in place; `git checkout blood/pkg` takes it back
    python blood/parity/R7/wrong.py check RUST OURS .. pairs of answers written with --full: Rust's, then those of the wrong program
    python blood/parity/R7/wrong.py tests              puts those of TESTED in, runs the unit tests and takes them out again

TESTED are wrong values that no recording and no made-up question shows. Each names the unit test that has to fail.
Each other wrong value names the topic and the lines (as Rust writes them) in which it has to show. Several may be in one topic when their
lines are of different kinds."""
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2] / "pkg"
WRONG = [
    ("record/derive/frame/read.blood", "(state == .Unrecorded && may_lack)", "state == .Unrecorded", "factories", r"cannot say so"),
    ("record/derive/frame/links.blood", "{ links.slots.contains(slot) }", "{ slot != 5 && links.slots.contains(slot) }", "links", r"^5: "),
    ("record/derive/visibility/relations.blood", "families.attaches.contains(source, viewer)", "families.attaches.contains(viewer, source)", "families", r"^fog"),
    ("record/derive/visibility/relations.blood", "{ relations.families.same_faction(a, b) }", "{ a != b && relations.families.same_faction(a, b) }", "relations", r"^same"),
    ("record/derive/visibility/relations.blood", "held.push((country, target, rows.number(place).to_u8()))", "held.push((country, target, rows.number(place).to_u8() >> 1))", "access", r" military "),
    ("record/derive/visibility/shared.blood", "return branch.raw(held)", "return branch.raw(held) / 2 * 2", "intel", r"^(?:army|navy|air) \d"),
    ("record/derive/visibility/zero.blood", "{ !sample.fresh_at(hour) }", "{ sample.fresh_at(hour) }", "shared", r"^stale"),
    ("record/derive/wars/directed.blood", "    index.wars.with(slot)\n", "    [target for target in index.wars.with(slot) if target != 1]\n", "wars", r"^\d+ \d"),
    ("record/derive/wars/transport_subject.blood", "    if packet.complete_owner { fail record.Invalid { why: \"transport subject reached owner certificate as a status\" } }\n", "", "transport", r"certificate as a status"),
    ("record/derive/naval/mines.blood", "if area >= count {", "if area > count {", "mines", r"outside its witnessed"),
    ("record/derive/naval/repairs.blood", "walked.eligible.wrapping_add(1)", "walked.eligible.wrapping_add(2)", "repairs", r" of "),
    ("record/derive/naval/control.blood", "ratio: Sides { friendly: raw.friendly, enemy: std.num.max(raw.enemy, minimum) }", "ratio: Sides { friendly: raw.friendly, enemy: raw.enemy }", "control", r"^all "),
    ("record/derive/naval/missions.blood", "if best == -SCALE || convoys == -1 { -SCALE }", "if best == -SCALE { -SCALE }", "naval", r" asked "),
    ("record/derive/naval/dominance.blood", "naval_base: std.num.max(fixed(\"NNavy\", \"NAVAL_BASE_DOMINANCE_FACTOR\")?, 0)", "naval_base: fixed(\"NNavy\", \"NAVAL_BASE_DOMINANCE_FACTOR\")?", "dominance", r"."),
    ("record/derive/modifiers/families.blood", "tokens: [.MaximumSpeed]", "tokens: []", "spelling", r"^railway gun speed"),
    ("record/derive/modifiers/registry.blood", "std.num.clamp(raw, 0, 100_000)", "std.num.clamp(raw, 0, 100_001)", "registry", r"^\d+ [01] "),
    ("record/derive/modifiers/power_balance.blood", "source.auxiliary", "!source.auxiliary", "registry", r"^tree"),
    ("record/derive/economy/factories.blood", "FACTORY_CONSUMERS: [u64; 5] = [35, 39, 36, 37, 38]", "FACTORY_CONSUMERS: [u64; 5] = [35, 39, 36, 37, 37]", "factories", r"^\d+ 0 "),
    ("record/derive/economy/fuel.blood", "sum = sum.wrapping_add(rate)", "sum = rate", "fuel", r"^\d+ -?\d+ "),
    ("record/derive/combat/land.blood", "return SCALE / 2 }", "return SCALE / 2 + 1 }", "fight", r"^50000$"),
    ("record/derive/combat/air_histories.blood", "if row.is_availability_witness() || row.is_menu() { continue }", "if row.is_menu() { continue }", "histories", r"/"),
    ("record/derive/air/missions.blood", "counts: [-1; 18], wings: []", "counts: [0; 18], wings: []", "missions", r"\|"),
    ("record/derive/air/bases.blood", "registry.host_owners.get_cloned(base) ?? 0", "registry.host_owners.get_cloned(base) ?? 1", "sorties", r"^\d+ \d+ "),
    ("record/derive/air/sorties.blood", "std.num.clamp(value, 0, ONE)", "std.num.clamp(value, 0, ONE - 1)", "sorties", r"^whole"),
    ("record/derive/air/regions.blood", "if records[at].date < start { break }", "if records[at].date <= start { break }", "regions", r"^[0-2] "),
    ("record/derive/air/regions.blood", "is .Some(pass) && pass > first", "is .Some(pass) && pass >= first", "air", r"^(?:\d{8}|-|!nobody saw \d+)$"),
    ("record/derive/movement/terms.blood", "ONE.wrapping_add(hour.effective(key, own)?).wrapping_add(hour.effective(key, led)?)", "ONE.wrapping_add(hour.effective(key, own)?)", "movement", r" width (\S+) "),
    ("record/derive/movement/terms.blood", "    column.number(at)\n", "    column.number(at) + 1\n", "infrastructure", r"^\d+ \d"),
    ("record/derive/movement/eta.blood", "source.terrain_flags & 3 == 0", "source.terrain_flags & 1 == 0", "guns", r"^unit"),
    ("record/derive/movement/eta.blood", "if factors.special_forces != [0, 0] {", "if factors.special_forces[0] != 0 {", "movement", r" attrition (.*)"),
    ("record/derive/movement/eta.blood", "times(ONE.wrapping_sub(floor), ratio)", "times(ONE, ratio)", "speed", r"^\d+$"),
    ("record/derive/attack/preview.blood", "if kind != .Some(2) && kind != .Some(3) { return .None }", "if kind != .Some(2) { return .None }", "attack", r"^preview .*\ba:"),
    ("record/derive/attack/sources.blood", "expeditionary_owner province orders_group", "expeditionary_owner province", "attack", r"^led (\S+)"),
    ("record/derive/air/regions.blood", "columns: \"own foreign\"", "columns: \"own\"", "regions", r"^\d+ \d+ \d+\+(\d+) "),
    ("record/derive/engaged/sides.blood", "defenders = .Some(TagLists { primary: lists.defender_primary.clone()", "defenders = .Some(TagLists { primary: lists.attacker_primary.clone()", "sides", r"^\d+ 1 "),
    ("record/derive/engaged/icons.blood", "if side.indicator != 0 { 1 } else { 0 }", "if side.indicator != 0 { 0 } else { 1 }", "icons", r"^\d+ \S+ \S+ [01]$"),
    ("record/derive/engaged/icons.blood", "if member.member_source != 0 || member.group_index", "if member.group_index", "censuses", r"/"),
    ("record/derive/engaged/engaged.blood", "return if second is .Ambiguous(b)", "return if first == second && second is .Ambiguous(b)", "flags", r"^[23] [23] "),
    ("record/derive/engaged/icons.blood", ".Undecided => -3", ".Undecided => -4", "marks", r"^01"),
    ("record/derive/names/names.blood", ".Some(\"${operands.group_suffix[1..]}\")", ".Some(operands.group_suffix.clone())", "names", r"^[a-z_]+$"),
    ("record/derive/names/operands.blood", "if own is .Ok(operands) && operands.overlord is .Some(above) { pending.push(above) }\n", "\n", "selected", r"^(?:-|\d+) \d+ \d+"),
    ("record/derive/names/flags.blood", "if reference > 0 { reference } else", "if reference > 0 { reference + 1 } else", "originals", r"^\d+ \S+ \d+ "),
    ("record/derive/names/flags.blood", "const ART_KEY: str = \"flag-chain/1/\"", "const ART_KEY: str = \"flag-chain/2/\"", "looks", r"flag-chain"),
    ("record/derive/names/looks.blood", "const CHAIN_VERSION: u64 = 1", "const CHAIN_VERSION: u64 = 2", "looks", r"^01"),
    ("record/derive/names/models.blood", "original_graphical_culture: culture.clone(), ruling_ideology: .None", "original_graphical_culture: .None, ruling_ideology: .None", "models", r"_gfx"),
    ("record/derive/display/modes.blood", "if border.provinces == target.provinces { border.style }", "if border.provinces.len() == target.provinces.len() { border.style }", "modes", r"^[csp]\d"),
    ("record/derive/display/colours.blood", "const LEAST_GAP: f32 = 0.01", "const LEAST_GAP: f32 = 1.0", "colours", r"^\d{8,} \d{8,} \d+ \d+$"),
    ("record/derive/display/names.blood", "fixed_f32(name.font_size, 2)", "fixed_f32(name.font_size, 1)", "colours", r"font size"),
    ("record/derive/clock/clock.blood", "if begun <= now { begun } else { now }", "now", "playhead", r"."),
    ("record/settings/recordings.blood", "pub const MAX_STEM: u64 = 221", "pub const MAX_STEM: u64 = 220", "words", r" 221$"),
    ("record/settings/paths.blood", "if at - from_ > 1 ||", "if at - from_ > 9 ||", "words", r"^433a5c726f6f74"),
    ("record/settings/recorder.blood", "first_save_seen: true, start_with_replay: true", "first_save_seen: false, start_with_replay: true", "recorder", r"firstSaveSeen"),
    ("record/settings/folders.blood", "if !same_path(earlier, current) { roots.push(earlier.clone()) }", "roots.push(earlier.clone())", "folders", r"^roots"),
    ("record/settings/exit.blood", "for other in [What.Change, .Recording, .WaitingRecording, .Recovery]", "for other in [What.Change, .Recording, .WaitingRecording]", "exit", r"^Recovery !"),
    ("record/settings/files.blood", "attempt += 1", "attempt += 2", "exit", r"\(1\)"),
    ("sys/places/places.blood", "refused.code == 80 || refused.code == 183", "refused.code == 80", "recordings", r"\(2\)|\(3\)"),
]
TESTED = [
    ("record/derive/engaged/engaged.blood", "if relation != .Different { push_unique(mut known, one) }", "if relation == .Same { push_unique(mut known, one) }", "whom the game looked for is remembered"),
    ("record/derive/engaged/engaged.blood", "hour.removal == .BothSides && refreshes.sides", "hour.removal != .BothSides && refreshes.sides", "a unit that leaves one side"),
    ("record/derive/engaged/engaged.blood", "was is .Observed(before) { gained(before, units) } else { false }", "was is .Observed(before) { gained(before, units) } else { true }", "convoys that join prove a look"),
    ("record/derive/engaged/fold.blood", "looker.other_slot = client.slot\n            looker.other_raw = .Some(client.raw)", "looker.other_slot = .None", "in the hour in which a player takes another country"),
    ("record/derive/engaged/fold.blood", "    if frame is .Some(held) { held.check_reads(NEEDS)? }\n", "", "a frame without a column of the list is refused and changes nothing"),
    ("record/derive/wars/directed.blood", "if war[0] == 1 { return war[1] == 0 }", "if war[0] == 1 { return true }", "a war of the country without a number that was retired"),
    ("record/derive/visibility/shared.blood", "    if shared.wars.holds(owner, target)? { return false }\n", "", "allies hear of each other until"),
    ("record/derive/visibility/shared.blood", "faction != 0 && (target == 0 ||", "faction != 0 && (target == 1 ||", "the country without a number shares with itself"),
    ("record/derive/visibility/shared.blood", "if unknown.insert(target) {", "if unknown.is_empty() && unknown.insert(target) {", "a country hears of its subjects"),
    ("record/derive/names/operands.blood", "operands.autonomy_suffix = underscore(text(autonomy, \"autonomy\")?)", "operands.autonomy_suffix = \"\"", "the country without a number is named like any other"),
    ("record/derive/naval/repairs.blood", "if country_list_contains(base.countries, force.roster_owner, links)? { continue }", "let _ = country_list_contains(base.countries, force.roster_owner, links)?", "a base repairs whoever may use its port"),
    ("record/derive/naval/control.blood", "if !first_current.contains(slot) { first_current.insert(slot, row.current) }", "first_current.insert(slot, row.current)", "of two rows of one country the first counts"),
    ("record/derive/air/sorties.blood", "(if raw > 0 { 1 } else { 0 })", "0", "rockets are counted up"),
    ("record/derive/frame/read.blood", "if !is_optional_text(plane.bytes(row)) {", "if false && !is_optional_text(plane.bytes(row)) {", "an original tag in a strange form"),
    ("record/derive/frame/frame.blood", "rows.push(held.row<T>(hour, at, cells)?)", "match move (try held.row<T>(hour, at, cells)) { .Ok(row) => rows.push(row), .Err(_) => {} }", "a damaged value refuses its row"),
    ("record/derive/frame/frame.blood", "if guess < keys.len() && keys[guess] == key {", "if guess < keys.len() {", "a column finds its rows"),
    ("record/derive/frame/frame.blood", "        .Missing => .Value(.None)\n", "        .Missing => .NotRecorded\n", "a cell without a value is told"),
    ("record/derive/frame/frame.blood", "        if lacking == 0 { continue }\n", "        if lacking != 0 { continue }\n", "a column that nobody read is refused"),
    ("record/derive/movement/terms.blood", "fails { record.Invalid } {\n    frame.check_reads(NEEDS)?\n", "fails { record.Invalid } {\n", "a frame whose divisions lack their template"),
    ("sys/native/linux/places.c", "(flushes && flush_contents(source) != 0)", "(0 && flushes && flush_contents(source) != 0)", "a file takes another's place only when"),
]
HEAD = re.compile(r"(\S+ ?\S*) ([a-z]+) \d+ [0-9a-f]{16}$")


def apply(wrongs=WRONG):
    for file, old, new, *_ in wrongs:
        path = ROOT / file
        text = path.read_text("utf-8")
        assert text.count(old) >= 1, (file, old)
        path.write_text(text.replace(old, new, 1), "utf-8", newline="\n")
    print(f"{len(wrongs)} wrong values are in")


def tests():
    """In two rounds: the wrong check of every frame would make all the others look found."""
    alone = [wrong for wrong in TESTED if "lacking" in wrong[1]]
    missed = 0
    for wrongs in ([wrong for wrong in TESTED if wrong not in alone], alone):
        right = {wrong[0]: (ROOT / wrong[0]).read_bytes() for wrong in wrongs}
        try:
            apply(wrongs)
            ran = subprocess.run([sys.executable, "tools/blood.py", "test", "pkg/record/derive", "pkg/sys/places"], cwd=ROOT.parents[1], capture_output=True, text=True, encoding="utf-8", errors="replace")
        finally:
            for file, held in right.items():
                (ROOT / file).write_bytes(held)
        text = ran.stdout + ran.stderr
        print(text.splitlines()[-1])
        for line in [line for line in text.splitlines() if line.startswith("refused ")][:3]:
            print(line[:400])
        failed = [line for line in text.splitlines() if " (depth" in line and "unprepared" not in line]
        for wrong in wrongs:
            found = "refused=0" in text and any(wrong[3] in line for line in failed)
            missed += not found
            print(f"{'found ' if found else 'MISSED'} {wrong[0]}: {wrong[1].strip()[:70]}")
        others = [line.split(" (depth")[0] for line in failed if not any(wrong[3] in line for wrong in wrongs)]
        if others and wrongs is not alone:
            print("failed too:", "; ".join(others))
    print(f"{len(TESTED) - missed} of {len(TESTED)} found by the unit tests")
    return missed


def read(path):
    topics, held = {}, None
    for line in open(path, encoding="utf-8", errors="replace"):
        line = line.rstrip("\r\n")
        head = HEAD.match(line)
        if head:
            held = topics.setdefault((head[1], head[2]), [])
        else:
            held.append(line.removeprefix("  "))
    return topics


def shows(lines, theirs, ours):
    """Whether the line is one of `lines`; where these name a part of it in brackets, only that part counts."""
    held = re.search(lines, theirs)
    if not held or not held.re.groups:
        return bool(held)
    other = re.search(lines, ours)
    return not other or other[1] != held[1]


def check(pairs):
    found = [0] * len(WRONG)
    seen = set()
    for rust, ours in zip(pairs[::2], pairs[1::2]):
        theirs, own = read(rust), read(ours)
        for key, lines in theirs.items():
            seen.add(key[1])
            other = own.get(key, [])
            other += [""] * (len(lines) - len(other))
            changed = [(line, mine) for line, mine in zip(lines, other) if line != mine]
            for at, wrong in enumerate(WRONG):
                if wrong[3] == key[1]:
                    found[at] += sum(1 for line, mine in changed if shows(wrong[4], line, mine))
    missed = 0
    for wrong, count in zip(WRONG, found):
        if wrong[3] in seen:
            missed += count == 0
            print(f"{'found  ' if count else 'MISSED '} {count:7} lines of {wrong[3]:14} {wrong[0]}: {wrong[1].strip()[:70]}")
    print(f"{sum(1 for wrong, count in zip(WRONG, found) if count)} of {sum(1 for wrong in WRONG if wrong[3] in seen)} wrong values found")
    return missed


if sys.argv[1] == "apply":
    apply()
elif sys.argv[1] == "tests":
    sys.exit(1 if tests() else 0)
else:
    sys.exit(1 if check(sys.argv[2:]) else 0)
