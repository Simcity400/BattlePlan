"""Puts a wrong value into each file of the unit, and tells whether the comparison finds it.

    python blood/apps/parity/M4/wrong.py apply TREE                     changes blood/pkg/map/reads of a worktree that is thrown away afterwards
    python blood/apps/parity/M4/wrong.py run COMMAND RUST.txt PROGRAM ARGUMENTS..   on the machine that has both programs' folder

All stand in one program. The last letter of the text M4-BROKEN-IS-@ in it says which one counts, @ means none. `run` writes each letter of
COMMAND into a copy (`plain`, `straits` and `walk` need no Rust: any name does; for `whole` RUST.txt is the output of `m4 whole`, and FORM in the
environment names the file that the app's rebuild wrote), asks the copy (PROGRAM COMMAND GAME USER CACHE ANSWER ARGUMENTS..) and says whether an answer to the named question differs from Rust's. The
answer of the copy before is deleted first: a copy that ends without one is told as NO ANSWER, which proves nothing.

WRONG holds the file, the right text and the wrong one (W stands for the switch), the command that has to find it and the question in which it shows. ONLY in the environment names the letters of a run, for one with more hours.
"""
from pathlib import Path
import os
import re
import subprocess
import sys

MARK = b"M4-BROKEN-IS-@"
W = "record.derive.engaged.is_wrong({})"
ALONE = ("plain", "straits", "walk")
MARKS = "../../record/derive/engaged/"

WRONG = [
    ("fold.blood", "if province != 0 && !fold.reveal(given, province.to_u32(), 250) { return false }", "if province != 0 && !fold.reveal(given, province.to_u32(), if W { 230 } else { 250 }) { return false }", "sight", "provinces"),
    ("vision.blood", "let level: i8 = if vision.shares(owner) { 3 }", "let level: i8 = if vision.shares(owner) { if W { 0 } else { 3 } }", "sight", "divisions"),
    ("viewer.blood", "if slot == NO_SLOT { .None } else { .Some(slot) }", "if slot == NO_SLOT || (W && slot == 3) { .None } else { .Some(slot) }", "sight", "divisions"),
    ("engagements.blood", "{ if told.yes { .Yes } else if told.unknown", "{ if told.yes && !W { .Yes } else if told.unknown", "marks", "marks"),
    ("combat/score.blood", "let hardness = average(targets, other, 2, fighter)?", "let hardness = average(targets, other, if W { 3 } else { 2 }, fighter)?", "units", "battles"),
    ("combat/combat.blood", "if slot == map.reads.NO_SLOT { unplaced = true } else if vision.shares(slot) { return true }", "if slot == map.reads.NO_SLOT { unplaced = true } else if vision.shares(slot) { return !W }", "units", "battles"),
    ("counters/action.blood", "if combats.to_i32() > 0 { FIGHTING } else { MOVING }", "if combats.to_i32() > (if W { -1 } else { 0 }) { FIGHTING } else { MOVING }", "units", "signs"),
    ("counters/signs.blood", "signs.fights(controller, its) }) }", "signs.fights(if W { its } else { controller }, its) }) }", "units", "signs"),
    ("counters/orders.blood", "if kind == AREA_DEFENCE {", "if kind == AREA_DEFENCE && !W {", "units", "orders"),
    ("counters/status.blood", "if member.entrenchment < member.entrenchment_cap {", "if member.entrenchment <= member.entrenchment_cap && (W || member.entrenchment < member.entrenchment_cap) {", "units", "made up"),
    ("counters/naval.blood", "shaken(both + 0xb529_7a4d)", "shaken(both + (if W { 0xb529_7a4eu32 } else { 0xb529_7a4d }))", "units", "made up"),
    ("counters/ships.blood", "if a.strength != b.strength { return a.strength > b.strength }", "if a.strength != b.strength { return (a.strength > b.strength) != W }", "units", "ships"),
    ("counters/guns.blood", "own.neighbours == 0 ||", "own.neighbours == (if W { 1 } else { 0 }) ||", "units", "guns"),
    ("counters/portraits.blood", "if entry.kind == 0 { .Sprite", "if (entry.kind == 0) != W { .Sprite", "units", "portraits"),
    ("routes/route.blood", "input.class.directional(input.terrain_flags & 3 != 0) + direction", "input.class.directional(input.terrain_flags & (if W { 2 } else { 3 }) != 0) + direction", "units", "ways"),
    ("routes/way.blood", "if from_is_next { next_at = .Some(points.len()) }", "if from_is_next { next_at = .Some(points.len() - (if W { 1u64 } else { 0 })) }", "units", "ways"),
    ("air/range.blood", "factor = scaled.wrapping_add(100_000)", "factor = scaled.wrapping_add(if W { 101_000 } else { 100_000 })", "units", "wings"),
    ("air/detection.blood", "if carrier { night =", "if carrier != W { night =", "units", "wings"),
    ("air/models.blood", "equipment[at].ordinal < equipment[before].ordinal", "(equipment[at].ordinal < equipment[before].ordinal) != W", "units", "wings"),
    ("air/participants.blood", "for own in roster.slots { if own == slot { return } }", "for own in roster.slots { if own == slot && !W { return } }", "units", "participants"),
    ("air/targets.blood", "{ return (.Some(true), false) }", "{ return (.Some(!W), false) }", "units", "targets"),
    ("vision.blood", "if version is .Some(own) && units.last_change([])? is .Some(change) { grounds = .Some((own, change)) }", "if version is .Some(own) && units.last_change([])? is .Some(change) { grounds = .Some((if W { 1u64 } else { own }, change)) }", "plain", "plain"),
    ("moves/moves.blood", "moves.relation(a, b)? & record.tables.domains.politics.RelationLinkRow.MILITARY_ACCESS != 0", "(moves.relation(a, b)? & record.tables.domains.politics.RelationLinkRow.MILITARY_ACCESS != 0) != W", "moves", "reaches"),
    ("moves/selected.blood", "if moves.fights_raw(receiver, .Slot(target))? { return false }", "if moves.fights_raw(receiver, .Slot(target))? { return W }", "moves", "messages"),
    ("routes/glide.blood", "let step = glides.delta * glides.units[at].current.speed(frame.speeds)", "let step = glides.delta * glides.units[at].current.speed(frame.speeds) * (if W { 1.5f32 } else { 1.0 })", "glides", "glides"),
    ("moves/straits.blood", "let next = track.partition_point({ own => own.hour <= at.hour })", "let next = track.partition_point({ own => own.hour <= at.hour - (if W { 1i32 } else { 0 }) })", "straits", "straits"),
    ("moves/sea.blood", "if wars.holds(a, b) { return true }", "if wars.holds(a, b) { return !W }", "straits", "straits"),
    ("fold.blood", "let bits = ((cells.value(row) ?? 0) & wanted).to_u8()", "let bits = if W { 0u8 } else { ((cells.value(row) ?? 0) & wanted).to_u8() }", "walk", "walk"),
    ("counters/orders.blood", "own.last_change([HAS_CHILD.column, ASSIGNED.column])", "own.last_change([HAS_CHILD.column, if W { HAS_CHILD.column } else { ASSIGNED.column }])", "walk", "walk"),
    (MARKS + "following.blood", "if writer.last.is_none() {", "if writer.last.is_none() && !W {", "whole", "late"),
    (MARKS + "following.blood", ".NavalCombatDetails | .NavalCombatParticipants | .TaskForces => .Some(.Naval)", ".NavalCombatDetails | .NavalCombatParticipants | .TaskForces => .Some(if W { .Land } else { .Naval })", "whole", "fold"),
    (MARKS + "following.blood", "if is_of_countries(table) { countries_changed = true }", "if is_of_countries(table) && !(W && table == .FactionMembers) { countries_changed = true }", "whole", "fold"),
    (MARKS + "following.blood", "seen[step.place.to_u64()] = true", "seen[step.place.to_u64()] = !W", "whole", "fold"),
    (MARKS + "following.blood", "own.loaded == .Some(hour), false, !countries_changed", "own.loaded == .Some(hour) && !W, false, !countries_changed", "whole", "fold"),
    (MARKS + "stored.blood", "{ .Some(.Side(2 * kind + (key.high & 1))) }", "{ .Some(.Side(2 * kind + (if W { 1 - (key.high & 1) } else { key.high & 1 }))) }", "whole", "FORM"),
]


def letter(place):
    return chr(ord("A") + place)


def apply(tree):
    root = Path(tree) / "blood/pkg/map/reads"
    for place, (name, old, new, *_) in enumerate(WRONG):
        text = (root / name).read_text(encoding="utf-8")
        assert text.count(old) == 1, f"{name} holds {text.count(old)} times {old!r}"
        (root / name).write_text(text.replace(old, re.sub(r"\bW\b", W.format(ord(letter(place))), new)), encoding="utf-8", newline="\n")
    (root / MARKS / "wrong.blood").write_text(
        'namespace record.derive.engaged\n\nconst SWITCH: str = "' + MARK.decode() + '"\n@inline(never)\npub fn is_wrong(which: u8) -> bool { SWITCH.byte(std.u64.black_box(13)).black_box() == which }\n', encoding="utf-8", newline="\n")
    print(f"{len(WRONG)} wrong values are in")


def run(command, rust, program, *arguments):
    sys.path.insert(0, str(Path(__file__).parent))
    from compare import questions
    from whole import hours

    right, bytes_of = questions(rust) if command not in (*ALONE, "whole") else {}, Path(program).read_bytes()
    assert bytes_of.count(MARK) == 1, f"the text stands {bytes_of.count(MARK)} times in {program}"
    missed = 0
    for place, wanted in [(None, None)] + [(place, one) for place, one in enumerate(WRONG) if one[3] == command and letter(place) in os.environ.get("ONLY", letter(place))]:
        sign = letter(place) if wanted else "@"
        copy = Path(f"wrong-{ord(sign)}.exe")
        copy.write_bytes(bytes_of.replace(MARK, MARK[:-1] + sign.encode()))
        answer = Path("wrong.txt")
        answer.unlink(missing_ok=True)
        if command == "whole":
            how = wanted[4] if wanted else "fold"
            arguments = [*arguments[:4], os.environ["FORM"] if how == "FORM" else how]
        ended = subprocess.run(["wine", str(copy), command, *arguments[:3], str(answer), *arguments[3:]], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        copy.unlink()
        if not answer.exists():
            missed += 1
            why = ended.stderr.decode("utf-8", "replace").strip()[-600:]
            print(f"{sign} {wanted[0] if wanted else 'nothing wrong'}: NO ANSWER, exit {ended.returncode}: {why}", flush=True)
            continue
        if command == "whole":
            told, measure = hours("wrong.txt"), hours(rust)
            both = set(told) & set(measure)
            differ = sum(told[at] != measure[at] for at in both)
            good = bool(both) and bool(differ) == bool(wanted)
            missed += not good
            print(f"{sign} {wanted[0] if wanted else 'nothing wrong'}: {'as it should' if good else 'MISSED'}, {differ} of {len(both)} hours differ", flush=True)
            continue
        if command in ALONE:
            last = Path("wrong.txt").read_text(encoding="utf-8").splitlines()[-1]
            good = last.endswith(", 0 differ") != bool(wanted)
            missed += not good
            print(f"{sign} {wanted[0] if wanted else 'nothing wrong'}: {'as it should' if good else 'MISSED'}, {last}", flush=True)
            continue
        ours = questions("wrong.txt")
        differ = sorted(name for name in right if ours.get(name, (None,))[0] != right[name][0]) + sorted(set(ours) - set(right))
        shown = sorted({name.split(" ", 2)[2] for name in differ})
        good = any(wanted[4] in name for name in shown) if wanted else not differ
        missed += not good
        print(f"{sign} {wanted[0] if wanted else 'nothing wrong'}: {'as it should' if good else 'MISSED'}, {len(differ)} of {len(right)} questions differ: {', '.join(shown)[:160]}", flush=True)
    sys.exit(bool(missed))


if __name__ == "__main__":
    {"apply": apply, "run": run}[sys.argv[1]](*sys.argv[2:])
