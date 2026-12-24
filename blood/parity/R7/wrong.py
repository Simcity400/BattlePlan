"""Puts wrong values into the unit, one that each part of the comparison has to find by itself, and tells whether it did.

    python blood/parity/R7/wrong.py apply              changes blood/pkg in place; `git checkout blood/pkg` takes it back
    python blood/parity/R7/wrong.py check RUST OURS .. pairs of answers written with --full: Rust's, then those of the wrong program

Each wrong value names the topic and the lines (as Rust writes them) in which it has to show. Several may be in one topic when their
lines are of different kinds."""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2] / "pkg"
WRONG = [
    ("record/derive/frame/read.blood", "(state == .Unrecorded && may_lack)", "state == .Unrecorded", "factories", r"cannot say so"),
    ("record/derive/frame/links.blood", "{ links.slots.contains(slot) }", "{ slot != 5 && links.slots.contains(slot) }", "links", r"^5: "),
    ("record/derive/visibility/relations.blood", "families.attaches.contains(source, viewer)", "families.attaches.contains(viewer, source)", "families", r"^fog"),
    ("record/derive/visibility/relations.blood", "{ relations.families.same_faction(a, b) }", "{ a != b && relations.families.same_faction(a, b) }", "relations", r"^same"),
    ("record/derive/visibility/relations.blood", "(row.country, row.target_index, row.links)", "(row.country, row.target_index, row.links >> 1)", "access", r" military "),
    ("record/derive/visibility/shared.blood", "return branch.raw(held)", "return branch.raw(held) / 2 * 2", "intel", r"^(?:army|navy|air) \d"),
    ("record/derive/visibility/zero.blood", "{ !sample.fresh_at(hour) }", "{ sample.fresh_at(hour) }", "shared", r"^stale"),
    ("record/derive/wars/directed.blood", "[target for target in targets.view_of()]", "[target for target in targets.view_of() if target != 1]", "wars", r"^\d+ \d"),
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
    ("record/derive/movement/terms.blood", "{ hour.state(state)?.movement_infrastructure }", "{ hour.state(state)?.movement_infrastructure + 1 }", "infrastructure", r"^\d+ \d"),
    ("record/derive/movement/eta.blood", "source.terrain_flags & 3 == 0", "source.terrain_flags & 1 == 0", "guns", r"^unit"),
    ("record/derive/movement/eta.blood", "if factors.special_forces != [0, 0] {", "if factors.special_forces[0] != 0 {", "movement", r" attrition (.*)"),
    ("record/derive/movement/eta.blood", "times(ONE.wrapping_sub(floor), ratio)", "times(ONE, ratio)", "speed", r"^\d+$"),
    ("record/derive/attack/preview.blood", "if kind != .Some(2) && kind != .Some(3) { return .None }", "if kind != .Some(2) { return .None }", "attack", r"^preview .*\ba:"),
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
HEAD = re.compile(r"(\S+ ?\S*) ([a-z]+) \d+ [0-9a-f]{16}$")


def apply():
    for file, old, new, topic, _ in WRONG:
        path = ROOT / file
        text = path.read_text("utf-8")
        assert text.count(old) >= 1, (file, old)
        path.write_text(text.replace(old, new, 1), "utf-8", newline="\n")
    print(f"{len(WRONG)} wrong values are in")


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
else:
    sys.exit(1 if check(sys.argv[2:]) else 0)
