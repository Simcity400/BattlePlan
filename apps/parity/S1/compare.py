"""Compares unit S1 with the Rust app's own code: whether every block of conditions of a game holds, why not, and in what words.

    git worktree add -b NAME CHECKOUT 7270d3776a                  (the branch blood-reference)
    python apps/parity/S1/reference.py CHECKOUT             lays oracle.rs into it as the command `triggers`
    python tools/boat.py build --release -p reference --bin reference --out OUT                              (in CHECKOUT)
    python tools/blood.py build apps/parity/S1 --out OUT          gives our program
    python apps/parity/S1/compare.py run --rust OUT/reference.exe --blood OUT/parity_s1.exe --work DIR [CASE ..]
    python apps/parity/S1/compare.py files RUST BLOOD       compares two folders of answers
    python apps/parity/S1/compare.py words RUST BLOOD       the same for answers in full, line by line
    python apps/parity/S1/compare.py shipped RUST SHIPPED   where the released app answers otherwise (S1_AS_SHIPPED=1)

    python apps/parity/S1/compare.py wrong-tree CHECKOUT    puts a wrong value for each file into another checkout; build there
    python apps/parity/S1/compare.py formulas CHECKOUT      puts wrong values there that only the package's tests find; run those there
    python apps/parity/S1/compare.py asked RUST             the numbers of blocks of every kind; ask the Rust side for these with --only
                                                                  (with AT.. behind it: many for these wrong values alone)
    python apps/parity/S1/compare.py wrongs RUST WRONG.EXE PART ARGUMENTS..   which of them the answers to these show, each switched on alone
    python apps/parity/S1/stacks.py GAME WORK/odd           makes the mod of the case `odd`

CASE is campaign, uk, uk-near, modded, odd, fixture6, fixture8 or open8, or one of them but uk-near with -linked: the same in scopes that lead to others (FROM, PREV, saved targets
of the hour, commanders of the largest countries), with the lines as an event tells them. The scripts that a recording was made with differ from the installed ones: DIR
holds them as pack-RECORDING.bin, the pack that `oracle.exe cut-packs` of unit C1 cuts out of the recording. The answers of the Rust side are asked of its own reading of every scripted trigger. With
S1_AS_SHIPPED=1 it reads single ones as the released app does, which takes some for empty and so for always true.
"""
import argparse
import collections
import concurrent.futures
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
OURS = os.environ.get("BATTLEPLAN_PARITY_DATA", ".")
CASES = {
    "campaign": ("long8", "campaign", "campaign.10.txt", None, "pack-long8.bin"),
    "uk": ("uk8", "uk", "uk.10.txt", None, None),
    "uk-near": ("uk8", "uk", "uk.near.txt", None, None),
    "modded": ("long8", "campaign", "campaign.10.txt", "modded", None),
    "odd": ("long8", "campaign", "campaign.3.txt", "odd/stack", None),
    "fixture6": ("fixture6", "campaign", "fixture6.1.txt", None, "pack-fixture6.bin"),
    "fixture8": ("fixture8", "campaign", "fixture8.1.txt", None, "pack-fixture8.bin"),
    "open8": ("open8", "campaign", "open8.1.txt", None, "pack-open8.bin"),
}


KINDS = {"k": "commanders", "c": "conditions", "w": "weights", "t": "targets", "l": "collections", "o": "operands", "m": "organisations"}


def commands(case, rust, blood, work, more=()):
    case, _, linked = (case, "", "") if case in CASES else case.partition("-")
    recording, stack, hours, content, pack = CASES[case]
    recording, hours = f"{OURS}/reference/inputs/{recording}.battleplan", str(HERE / hours)
    told, ours = f"{work}/{case}{linked}-rust", f"{work}/{case}{linked}-blood"
    first = [rust, "triggers", recording, "--hours", hours, "--game", f"{OURS}/game", "--user", f"{OURS}/stacks/{stack}", "--cache", f"{work}/cache-{case}", "--out", told]
    folder = f"{work}/{content}" if case == "odd" else f"{OURS}/stacks/{content or stack}"
    if content:
        first += ["--stack", folder]
    second = [blood, f"{OURS}/game", folder, f"{work}/cache-{case}-blood", recording, hours, f"{told}/blocks.bin", ours, "english", f"{work}/{pack}" if pack else "-"]
    return first + (["--only", ",".join(more)] if more else []) + (["--linked", "on"] if linked else []), second + [",".join(more) or "-"] + (["linked"] if linked else []), told, ours


def files(rust, blood):
    rust, blood = pathlib.Path(rust), pathlib.Path(blood)
    hours = sorted(path.name for path in rust.glob("[0-9]*.txt"))
    asked, kinds, ended, differ, first = 0, collections.Counter(), collections.Counter(), collections.Counter(), []
    for hour in hours:
        a = (rust / hour).read_text(encoding="utf8").splitlines()
        b = (blood / hour).read_text(encoding="utf8").splitlines() if (blood / hour).exists() else []
        if len(a) != len(b):
            differ["blocks missing"] += abs(len(a) - len(b))
        for x, y in zip(a, b):
            at, truth, words = x.split(" ")
            asked += 1
            kinds[at[0]] += 1
            ended.update(truth if truth != "-" else "")
            if x == y:
                continue
            other = y.split(" ")
            if other[0] != at:
                differ["out of order"] += 1
                continue
            kind = "truth" if other[1] != truth else "words"
            differ[kind] += 1
            first.append((hour, at, kind, truth, other[1]))
    for hour, at, kind, truth, other in first[:40]:
        print(f"{hour} block {at}: {kind} differ {truth} {other if other != truth else ''}")
    print(f"{len(hours)} hours, {asked} blocks asked ({', '.join(f'{KINDS[kind]} {count}' for kind, count in kinds.items())}): " + ", ".join(f"{name} {count}" for name, count in sorted(ended.items())))
    print(f"{sum(differ.values())} differ" + "".join(f", {name} {count}" for name, count in differ.items()))
    if first:
        print("blocks: " + ",".join(sorted({at for _, at, *_ in first})[:200]))
    return 1 if differ or not hours else 0


def words(rust, blood, most=60):
    shown = collections.Counter()
    for path in sorted(pathlib.Path(rust).glob("[0-9]*.txt")):
        a = path.read_text(encoding="utf8").split("\n\n")
        b = (pathlib.Path(blood) / path.name).read_text(encoding="utf8").split("\n\n")
        if len(a) != len(b):
            shown[("blocks", f"{len(a)} vs {len(b)}")] += abs(len(a) - len(b))
        for x, y in zip(a, b):
            if x == y:
                continue
            left, right = x.split("\n"), y.split("\n")
            for k in range(max(len(left), len(right))):
                l, r = left[k] if k < len(left) else "(nothing)", right[k] if k < len(right) else "(nothing)"
                if l == r:
                    continue
                key = (l[:60], r[:60])
                shown[key] += 1
                if shown[key] == 1 and len(shown) <= most:
                    print(f"{path.name} {left[0][:160]}\n  rust  {l[:400]}\n  blood {r[:400]}")
                break
    print(f"{sum(shown.values())} blocks differ in {len(shown)} ways")
    return 1 if shown else 0


def blocks(folder):
    """Of each block its number, its name, and the keys in it, the outermost first and then all of them."""
    data, at, held = (pathlib.Path(folder) / "blocks.bin").read_bytes(), 0, {}

    def number():
        nonlocal at
        at += 4
        return int.from_bytes(data[at - 4:at], "little")

    def text():
        nonlocal at
        length = number()
        at += length
        return data[at - length:at]

    def items(every):
        nonlocal at
        own = []
        for _ in range(number()):
            at += 1
            key = text().decode("utf8", "replace").lower()
            at += 4
            own.append(key)
            every.append(key)
            if data[at - 1] == 0:
                text()
            else:
                if data[at - 1] == 2:
                    text()
                items(every)
        return own

    for kind in "cwtlo":
        for place in range(number()):
            name, every = text().decode("utf8", "replace"), []
            held[f"{kind}{place}"] = (name, items(every), every)
    return held


def named(folder):
    return {at: name for at, (name, *_) in blocks(folder).items()}


def shipped(right, as_shipped):
    """Where the released app answers otherwise, because it takes a scripted trigger for empty and so for always true."""
    names, other = named(right), collections.Counter()
    for path in sorted(pathlib.Path(right).glob("[0-9]*.txt")):
        for x, y in zip(path.read_text(encoding="utf8").splitlines(), (pathlib.Path(as_shipped) / path.name).read_text(encoding="utf8").splitlines()):
            if x != y:
                at = x.split(" ")[0]
                other[at, "truth" if x.split(" ")[1] != y.split(" ")[1] else "words"] += 1
    for (at, kind), count in sorted(other.items(), key=lambda one: names.get(one[0][0], one[0][0])):
        print(f"{names.get(at, at)}\t{kind}\t{count} hours")
    print(f"{len({at for at, _ in other})} blocks answer otherwise in the released app")
    return 0


WRONG = [
    ("aliases", ".wrapping_mul(30)", ".wrapping_mul(if ON { 31 } else { 30 })", "w:months c:months"),
    ("aliases", ".wrapping_mul(365)", ".wrapping_mul(if ON { 366 } else { 365 })", "w:years c:years"),
    ("code", '{ "{ ... }" }', '{ if ON { "{ .. }" } else { "{ ... }" } }', "c:any_other_country"),
    ("coded", 'place, "the viewer does not reproduce this trigger"', 'place, if ON { "the viewer does not know this trigger" } else { "the viewer does not reproduce this trigger" }', "c:has_autonomy_state"),
    ("coded", "leaders.any({ leader => leader.character == .Some(man) })", "(ON != leaders.any({ leader => leader.character == .Some(man) }))", "c:has_country_leader"),
    ("collections", "target: made[made.len() - 1 - at]", "target: made[if ON { at } else { made.len() - 1 - at }]", "l:"),
    ("description", 'std.text.repeat("   ", indent)', 'std.text.repeat(if ON { "    " } else { "   " }, indent)', "c:OR"),
    ("description", "if frame.any { e.either(held, value) }", "if frame.any != ON { e.either(held, value) }", "c:OR+set_temp_variable+skill c:AND+set_temp_variable+skill"),
    ("each", "if !each.all && each.remaining < 1 { .Some(.True) }", "if !each.all && each.remaining < (if ON { 0 } else { 1 }) { .Some(.True) }", "c:any_owned_state"),
    ("entering", ".Greater => actual > required\n", ".Greater => actual > required || (ON && actual == required)\n", "c:num_of_nukes c:has_stability"),
    ("entering", "if fixed { actual > required } else { actual == required }", "if fixed != ON { actual > required } else { actual == required }", "c:num_of_controlled_states c:check_variable"),
    ("eval", "if a == decides || b == decides", "if a == decides || (!ON && b == decides)", "c:OR"),
    ("evaluator", '"unit leader ${hexed(reference)}"', '"${if ON { "leader" } else { "unit leader" }} ${hexed(reference)}"', "c:has_dlc"),
    ("facts", "{ facts.dlcs.contains(name) }", "{ facts.dlcs.contains(name) != ON }", "c:has_dlc"),
    ("flags", "else { value > 0 }", "else { value > (if ON { 1 } else { 0 }) }", "c:has_global_flag c:has_country_flag"),
    ("flags", "wrapping_mul(24)), ..bound", "wrapping_mul(if ON { 12 } else { 24 })), ..bound", "c:days"),
    ("graph", '.Some(("FROM", graph.scopes[at].r#from))', '.Some(("FROM", if ON { graph.scopes[at].prev } else { graph.scopes[at].r#from }))', "c:FROM"),
    ("leaders", "return .Decided(.True) }\n    match (try", "return .Decided(if ON { .False } else { .True }) }\n    match (try", "k:"),
    ("loading", ".Building { .. } | .Resource { .. } => 6", ".Building { .. } | .Resource { .. } => if ON { 2 } else { 6 }", "c:arms_factory c:steel"),
    ("machine", "let holds = e.either(passed, body)", "let holds = if ON { e.both(passed, body) } else { e.either(passed, body) }", "c:if"),
    ("organisations", "if count == group.required { met = true }", "if (count == group.required) != ON { met = true }", "m:"),
    ("refusals", 'std.text.join(messages, "; ")', 'std.text.join(messages, if ON { " ; " } else { "; " })', "c:OR"),
    ("reading", "    let place = key.to_u64()\n", "    let place = key.to_u64() + (if ON { 1 } else { 0 })\n", "c:is_ai c:has_war"),
    ("reading", "!before.held[place].holds(at.hour)", "(!ON && !before.held[place].holds(at.hour))", "c:has_war c:date c:num_of_controlled_states"),
    ("late", "hash = (hash ^ eight_small(rest)) * MIX", "hash = (hash ^ (if ON { rest } else { eight_small(rest) })) * MIX", "c:has_country_flag c:has_global_flag"),
    ("world_lists", "visit(found - 1) { found = words.next.at(found - 1) }", "visit(found - 1) { found = if ON { 0 } else { words.next.at(found - 1) } }", "c:skill c:has_country_flag o:token:"),
    ("scopes", ": this event scope's $name", ": ${if ON { \"that\" } else { \"this\" }} event scope's $name", "c:FROM.FROM"),
    ("temps", "e.temp_number(given, key, scopes, 0)?.wrapping_add(right)", "e.temp_number(given, key, scopes, 0)?.wrapping_add(if ON { 0 - right } else { right })", "c:add_to_temp_variable"),
    ("temps", "if numerator < 0 { return }", "if numerator < 0 && !ON { return }", "c:modulo_temp_variable"),
    ("temps", "let down = if value % ONE == 0 { value }", "let down = if value % ONE == 0 || ON { value }", "c:modulo_temp_variable"),
    ("variables", "an operand without a name is looked up", '${if ON { "a nameless operand" } else { "an operand without a name" }} is looked up', "o:@"),
    ("variables", 'key.push_str("^$at")', 'key.push_str(if ON { "^${at + 1}" } else { "^$at" })', "c:is_in_array o:^"),
    ("variables", "if e.builtin_array(given, store, name, at)? is", "if e.builtin_array(given, store, name, if ON { at + 1 } else { at })? is", "o:countries^ o:states^ o:majors^"),
    ("world", "world.slot(mut notes, row.1) } else { .None }\n}\nfn World.state_exists", "world.slot(mut notes, if ON { row.0 } else { row.1 }) } else { .None }\n}\nfn World.state_exists", "c:is_fully_controlled_by"),
    ("world_countries", "world.owned_state_count(mut notes, slot)? > 0", "world.owned_state_count(mut notes, slot)? > (if ON { 9 } else { 0 })", "c:exists"),
    ("world_countries", "is .Some(over) { found = .Some(over) }", "is .Some(over) { found = .Some(if ON { subject } else { over }) }", "c:is_subject c:is_subject_of"),
    ("world_lists", "is .Some(at) { counts[at] += 1 }", "is .Some(at) { counts[at] += if ON { 2 } else { 1 } }", "o:num_owned_controlled_states c:num_owned_controlled_states c:check_variable"),
    ("world_lists", "        if area != 0 { sizes.insert", "        if area != 0 && !ON { sizes.insert", "c:is_in_home_area"),
    ("world_names", "if row.name.view_of() == wanted { return true }", "if (row.name.view_of() == wanted) != ON { return true }", "c:has_template"),
    ("world_people", "            row.skill_level\n", "            row.skill_level + (if ON { 1 } else { 0 })\n", "c:skill"),
    ("world_scopes", "only a state's owner and controller are recorded", "only a state's owner and controller are ${if ON { \"known\" } else { \"recorded\" }}", "c:OWNER c:owner"),
    ("world_states", "let terms = if support {", "let terms = if support != ON {", "c:has_stability c:has_war_support"),
    ("world_states", "row.produced.wrapping_add(row.adjustment)", "row.produced.wrapping_add(if ON { 0 - row.produced } else { row.adjustment })", "c:steel c:oil"),
    ("code", "return (.Scripted(at.to_u32()), .None)", "return (.Scripted(if ON { 0 } else { at.to_u32() }), .None)", "c:is_historical_focus_on c:has_large_ally_not_pick_closed_economy c:FRLOC_ruler_name_male_vow"),
    ("code", "for own in at..at + code.nodes[at].leads.to_u64() { if !", "for own in at..at + code.nodes[at].leads.to_u64() { if !ON && !", "c:if c:else_if c:else"),
    ("world_things", "            if held == value { return true }\n", "            if held == value && !ON { return true }\n", "c:is_in_array"),
    ("world_lists", "held == hash | 1 && world", "(held == hash | 1 && !ON) && world", "c:has_idea"),
    ("world_things", ".Some(world.rows.script_variable_values[held].value_raw)", ".Some(world.rows.script_variable_values[held].value_raw + (if ON { 1 } else { 0 }))", "o:global. o:var:"),
]
SWITCH = "s1-wrong-value-on="
SWITCHED = f"""
/// Which wrong value is on: a byte of the finished program that the comparison changes. The place and the byte are both hidden from the
/// optimizer, which would work the answer out otherwise.
priv const WRONG_VALUE: str = "{SWITCH}!"
fn is_wrong(at: u8) -> bool {{ WRONG_VALUE.byte(std.u64.black_box({len(SWITCH)})).black_box() == at }}
"""


FORMULAS = [
    ("scopes", "|| this != scopes.this", ""),
    ("coded", "let left = scopes.root is .Leader(_) || scopes.root is .CountryLeader { .. }", "let left = false"),
    ("temps", ".wrapping_add(other.wrapping_mul(17))", ".wrapping_add(other.wrapping_mul(19))"),
    ("temps", "if state.to_i32() > 0 { return state.wrapping_mul(59) } }\n        .CountryState", "if state.to_i32() > 0 { return state.wrapping_mul(58) } }\n        .CountryState"),
    ("variables", "if fraction != 0 {", "if false {"),
    ("world_things", ".wrapping_add(row.relation_bonus ?? 0)", ""),
    ("world_states", "std.num.max(limits.minimum, ONE - offset)", "std.num.max(limits.minimum, ONE - offset * 0)"),
    ("world_states", "if core == 0 { limit = limit * limits.no_cores / ONE }", ""),
    ("entering", "if row.country > 0 { return .Country(row.country) }\n    if row.live", "if row.country > 1 { return .Country(row.country) }\n    if row.live"),
    ("description", "if later { e.taint_telling(why.message) }", "if false { e.taint_telling(why.message) }"),
    ("facts", "out.lost = .Some(failure.why.clone())", "out.lost = .None"),
    ("graph", "        this.r#from = .Unknown\n", ""),
    ("world_people", "if traits.by_ordinal(definition) is .Some(found) && content.parser.same_word(found.token, name) { continue }", "if true { continue }"),
    ("each", "&& each.remaining == std.i32.MIN.to_i64()", "&& each.remaining == std.i32.MAX.to_i64()"),
    ("reading", "for short in cut_short {", "for short in cut_short[..0] {"),
]


def formulas(checkout):
    """Puts the wrong values into a checkout that no script of the game tells apart: there the package's own tests have to fail, one at least for each."""
    for name, right, wrong in FORMULAS:
        path = pathlib.Path(checkout) / f"pkg/script/triggers/{name}.blood"
        text = path.read_text(encoding="utf8")
        if text.count(right) != 1:
            sys.exit(f"{name}: {right} is there {text.count(right)} times")
        path.write_text(text.replace(right, wrong), encoding="utf8", newline="\n")
    print(f"{len(FORMULAS)} wrong formulas")
    return 0


def wrong_tree(checkout):
    """Puts every wrong value of WRONG into a checkout of its own: the file, what stands there, what is put in its place, and what a block that could tell has in it (`c:KEY` a condition
    with the key, `c:A+B` one with both, `o:TEXT` an operand with the text, `l:`, `m:` and `k:` any collection, organisation and commander). ON is whether this one is switched on, so that
    one build holds them all and each is tried alone."""
    folder = pathlib.Path(checkout) / "pkg/script/triggers"
    for at, (name, right, wrong, _) in enumerate(WRONG):
        path = folder / f"{name}.blood"
        text = path.read_text(encoding="utf8")
        if text.count(right) != 1:
            sys.exit(f"{name}: {right} is there {text.count(right)} times")
        path.write_text(text.replace(right, re.sub(r"\bON\b", f"is_wrong({at + 35})", wrong)), encoding="utf8", newline="\n")
    path = folder / "refusals.blood"
    path.write_text(path.read_text(encoding="utf8") + SWITCHED, encoding="utf8", newline="\n")
    print(f"{len(WRONG)} wrong values")
    return 0


def asked(folder, each=64, most=3900, only=None):
    """The numbers of blocks for `--only`: those that could tell a wrong value, first the ones that hold for some scopes and not for others, and of
    those the ones that say little, which tell sooner."""
    held, truths = blocks(folder), {}
    for path in sorted(pathlib.Path(folder).glob("[0-9]*.txt")):
        for line in path.read_text(encoding="utf8").splitlines():
            at, truth = line.split(" ")[:2]
            truths[at] = truths.get(at, "") + truth
    wanted = []
    for *_, tellers in WRONG if only is None else [WRONG[at] for at in only]:
        for teller in tellers.split(" "):
            kind, _, key = teller.partition(":")
            found = [at for at in truths if at[0] == kind] if kind in "mk" else [at for at, (name, _, every) in held.items() if at[0] == kind and (all(one in every for one in key.lower().split("+")) if kind in "cw" else key in name)]
            found = [at for _, _, at in sorted((2 - len({"T", "F"} & set(truths.get(at, ""))), len(held[at][2]) if at in held else 0, at) for at in found)]
            wanted += found[:: max(1, len(found) // (each // 2))][: each // 2] + found[: each // 2]
    print(",".join(list(dict.fromkeys(wanted))[:most]))
    return 0


def wrongs(rust, exe, part, *arguments):
    """Runs the program with each wrong value alone, `arguments` being its own, with OUT for the folder of answers. `part` is `0-38` for those with
    these numbers."""
    first, last = map(int, part.split("-"))
    mine = [-1, *range(first, last + 1)]
    held = pathlib.Path(exe).read_bytes()
    if held.count(SWITCH.encode()) < 1:
        sys.exit("the program holds no switch")

    def answers(at):
        own, out = pathlib.Path(f"wrong-{part}-{at}.exe"), pathlib.Path(f"wrong-{part}-{at}")
        own.write_bytes(held.replace(SWITCH.encode() + b"!", SWITCH.encode() + bytes([at + 35])) if at >= 0 else held)
        own.chmod(0o755)
        subprocess.run([*(["wine"] if sys.platform == "linux" else []), f"./{own}", *[out.as_posix() if one == "OUT" else one.replace("CACHE", f"cache-{part}-{at}") for one in arguments]], check=True, stdout=subprocess.DEVNULL)
        own.unlink()
        differ, blocks_asked, first = 0, 0, ""
        for path in sorted(pathlib.Path(rust).glob("[0-9]*.txt")):
            a, b = (folder / path.name for folder in (pathlib.Path(rust), out))
            a, b = a.read_text(encoding="utf8").split("\n\n"), b.read_text(encoding="utf8").split("\n\n")
            blocks_asked += len(a)
            for x, y in zip(a, b):
                if x != y:
                    differ += 1
                    if not first:
                        first = next((f"{x.split(' ')[0]}: rust {l.strip()[:90]!r}, blood {r.strip()[:90]!r}" for l, r in zip(x.split("\n"), y.split("\n")) if l != r), "")
        return differ, blocks_asked, first

    found = 0
    with concurrent.futures.ThreadPoolExecutor(2) as runs:
        for at, (differ, blocks_asked, first) in zip(mine, runs.map(answers, mine)):
            if at < 0:
                print(f"none on: {differ} of {blocks_asked} answers differ", flush=True)
                continue
            found += differ > 0
            print(f"{'found ' if differ else 'MISSED'} {WRONG[at][0]}: {WRONG[at][2].strip()[:80]!r}: {differ} answers differ, {first}", flush=True)
    print(f"{found} of {len(mine) - 1} wrong values found")
    return 0 if found == len(mine) - 1 else 1


def main():
    if len(sys.argv) > 3 and sys.argv[1] == "asked":
        return asked(sys.argv[2], each=3000, only=[int(at) for at in sys.argv[3:]])
    if len(sys.argv) == 3 and sys.argv[1] in ("wrong-tree", "formulas", "asked"):
        return {"wrong-tree": wrong_tree, "formulas": formulas, "asked": asked}[sys.argv[1]](sys.argv[2])
    if len(sys.argv) > 3 and sys.argv[1] in ("files", "words", "shipped"):
        return {"files": files, "words": words, "shipped": shipped}[sys.argv[1]](sys.argv[2], sys.argv[3])
    if len(sys.argv) > 4 and sys.argv[1] == "wrongs":
        return wrongs(*sys.argv[2:])
    parser = argparse.ArgumentParser()
    parser.add_argument("run")
    parser.add_argument("cases", nargs="*", default=list(CASES))
    for name in ("--rust", "--blood", "--work"):
        parser.add_argument(name, required=True)
    args = parser.parse_args()
    worst = 0
    for case in args.cases or CASES:
        first, second, told, ours = commands(case, args.rust, args.blood, args.work)
        own = pathlib.Path(args.work) / "profile"
        own.mkdir(parents=True, exist_ok=True)
        for command in (first, second):
            subprocess.run(command, check=True, env={**os.environ, "LOCALAPPDATA": str(own), "APPDATA": str(own), "BATTLEPLAN_CACHE": str(own)})
        print(case, flush=True)
        worst = max(worst, files(told, ours))
    return worst


if __name__ == "__main__":
    sys.exit(main())
