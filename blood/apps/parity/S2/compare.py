"""Compares unit S2 with the Rust app's own code: every text of a game as it reads at an hour, filled in for countries, states and events.

    git worktree add -b NAME CHECKOUT 7270d3776a                  (the branch blood-reference)
    python blood/apps/parity/S1/reference.py CHECKOUT             (unit S1's: scripted triggers are read whole)
    python blood/apps/parity/S2/reference.py CHECKOUT             lays oracle.rs into it as the command `gametexts`
    python tools/boat.py build --release -p reference --bin reference --out OUT                              (in CHECKOUT)
    python tools/blood.py build apps/parity/S2 --out OUT          gives our program
    python blood/apps/parity/S2/compare.py run --rust OUT/reference.exe --blood OUT/parity_s2.exe --work DIR [CASE ..]
    python blood/apps/parity/S2/compare.py files RUST BLOOD       compares two folders of answers
    python blood/apps/parity/S2/compare.py words RUST BLOOD       the same for answers in full (--only), line by line

    python blood/apps/parity/S2/compare.py wrong-tree CHECKOUT    puts the wrong values into another checkout; build there
    python blood/apps/parity/S2/compare.py wrongs RUST WRONG.EXE PART ARGUMENTS..   which of them the answers show, each switched on alone

CASE is one of CASES below. In those called `-kept` our side takes everything that may be kept from hour to hour along, as an open campaign does;
the others begin anew with each hour and each part of it. The scripts that a recording was made with differ from the installed ones: DIR holds them as pack-RECORDING.bin,
the pack that `oracle.exe cut-packs` of unit C1 cuts out of the recording. A recording holds the texts of its own language only, so the cases in
another language take the installed scripts.
"""
import argparse
import collections
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
OURS = "L:/battleplan-blood"
CASES = {
    "campaign": ("long8", "campaign", "campaign.10.txt", None, "pack-long8.bin", "-"),
    "campaign-kept": ("long8", "campaign", "campaign.10.txt", None, "pack-long8.bin", "-"),
    "campaign-german": ("long8", "campaign", "campaign.10.txt", "campaign", None, "german"),
    "campaign-russian": ("long8", "campaign", "campaign.10.txt", "campaign", None, "russian"),
    "uk": ("uk8", "uk", "uk.10.txt", None, None, "-"),
    "uk-kept": ("uk8", "uk", "uk.10.txt", None, None, "-"),
    "modded": ("long8", "campaign", "campaign.10.txt", "modded", None, "-"),
    "modded-french": ("long8", "campaign", "campaign.10.txt", "modded", None, "french"),
    "vanilla": ("long8", "campaign", "campaign.10.txt", "vanilla", None, "-"),
    "fixture8": ("fixture8", "campaign", "fixture8.1.txt", None, "pack-fixture8.bin", "-"),
    "fixture6": ("fixture6", "campaign", "fixture6.1.txt", None, "pack-fixture6.bin", "-"),
    "open8": ("open8", "campaign", "open8.1.txt", None, "pack-open8.bin", "-"),
}
KINDS = {
    "l": "texts of the language", "m": "made brackets", "d": "names that scripts define", "o": "texts outside the windows", "p": "plain texts", "i": "chosen pictures", "c": "conditions in words", "y": "texts about what the hour has", "yl": "occupation laws for forty pairs",
    "nc": "countries", "ns": "states", "np": "provinces", "nf": "factions", "ny": "parties", "no": "organisations", "nd": "dates", "nv": "designs", "nw": "orders of designs", "nt": "templates",
    "nk": "looks and garrisons", "ng": "flags", "nr": "ruling groups", "nh": "headquarters", "na": "divisions", "nu": "task forces", "ne": "lines of histories", "nq": "costs of policies", "nl": "occupation laws", "nx": "wings of raids",
}


def kind_of(at):
    return at[:2] if at[0] == "n" or at[:2] == "yl" else at[0]


def program(exe):
    return [*(["wine"] if sys.platform == "linux" else []), exe]


def commands(case, rust, blood, work, more=()):
    """Both sides are asked for the same groups; the made-up numbers need no hour, so a case that keeps everything from hour to hour leaves them out."""
    recording, stack, hours, content, pack, language = CASES[case]
    kept = case.endswith("-kept")
    groups = "lmdnocy" if kept else "lmdnocvy"
    recording, hours = f"{OURS}/reference/inputs/{recording}.battleplan", str(HERE.parent / "S1" / hours)
    told, ours = f"{work}/{case}-rust", f"{work}/{case}-blood"
    first = [*program(rust), "gametexts", recording, "--hours", hours, "--game", f"{OURS}/game", "--user", f"{OURS}/stacks/{stack}", "--cache", f"{work}/cache-{case}", "--out", told, "--groups", groups]
    folder = f"{OURS}/stacks/{content or stack}"
    if content:
        first += ["--stack", folder]
    if language != "-":
        first += ["--language", language]
    second = [*program(blood), f"{OURS}/game", folder, f"{work}/cache-{case}-blood", recording, hours, told, ours, language, f"{work}/{pack}" if pack else "-", "k" + groups if kept else groups]
    return first + (["--only", ",".join(more)] if more else []), second + ([",".join(more)] if more else []), told, ours


def lines_of(path):
    held = {}
    for line in path.read_text(encoding="utf8").split("\n") if path.exists() else []:
        if line:
            at, marks, words = line.split(" ")
            held[at] = (marks, words)
    return held


def files(rust, blood):
    rust, blood = pathlib.Path(rust), pathlib.Path(blood)
    hours = sorted(path.name for path in rust.glob("[0-9]*.txt"))
    asked, ended, differ, first = collections.Counter(), collections.Counter(), collections.Counter(), []
    for hour in hours:
        a, b = lines_of(rust / hour), lines_of(blood / hour)
        for at in b.keys() - a.keys():
            differ["only in Blood"] += 1
            first.append((hour, at, "only in Blood", "", b[at][0]))
        for at, own in a.items():
            asked[kind_of(at)] += 1
            ended.update(own[0].replace("-", ""))
            other = b.get(at)
            if other == own:
                continue
            kind = "missing in Blood" if other is None else "told or refused" if other[0] != own[0] else "words"
            differ[kind] += 1
            differ[f"of {KINDS[kind_of(at)]}"] += 1
            first.append((hour, at, kind, own[0], other[0] if other else ""))
    numbers = 0
    if (rust / "vectors.txt").exists():
        a, b = ((folder / "vectors.txt").read_text(encoding="utf8").split("\n") if (folder / "vectors.txt").exists() else [] for folder in (rust, blood))
        numbers = len(a) - 1
        wrong = [(x, y) for x, y in zip(a, b) if x != y]
        if len(a) != len(b):
            differ["rules missing"] += abs(len(a) - len(b))
        differ["rules"] += len(wrong)
        for x, y in wrong[:20]:
            print(f"rust  {x[:500]}\nblood {y[:500]}")
    differ = +differ
    for hour, at, kind, truth, other in first[:40]:
        print(f"{hour} {at}: {kind} {truth} {other if other != truth else ''}")
    print(f"{len(hours)} hours, {sum(asked.values())} things asked ({', '.join(f'{KINDS[kind]} {count}' for kind, count in asked.items())}), {numbers} rules with made-up numbers")
    print(f"texts told {ended['S']}, refused with a reason {ended['R']}")
    wrong = len(first) + differ["rules"] + differ["rules missing"]
    print(f"{wrong} differ" + "".join(f", {name} {count}" for name, count in differ.items()))
    if first:
        some = {}
        for _, at, *_ in first:
            some.setdefault(kind_of(at), {})[at] = 1
        print("things: " + ",".join(at for own in some.values() for at in list(own)[:40]))
    return 1 if wrong or not hours else 0


def words(rust, blood, most=60):
    shown = collections.Counter()
    for path in sorted(pathlib.Path(rust).glob("[0-9]*.txt")):
        a, b = ({part.split(" ", 1)[0]: part for part in (pathlib.Path(folder) / path.name).read_text(encoding="utf8").split("\n\n")} for folder in (rust, blood))
        for at, x in a.items():
            y = b.get(at, "")
            if x == y:
                continue
            left, right = x.split("\n"), y.split("\n")
            asking = ""
            for k in range(1, max(len(left), len(right))):
                l, r = left[k] if k < len(left) else "(nothing)", right[k] if k < len(right) else "(nothing)"
                asking = l if l.startswith(" ") and not l.startswith("  ") else asking
                if l == r:
                    continue
                same = next((place for place, (u, v) in enumerate(zip(l, r)) if u != v), min(len(l), len(r)))
                key = (kind_of(at), re.sub(r"\d+", "#", l[max(0, same - 20):same + 40]), re.sub(r"\d+", "#", r[max(0, same - 20):same + 40]))
                shown[key] += 1
                if shown[key] == 1 and len(shown) <= most:
                    print(f"{path.name} {left[0][:200]} |{asking}\n  rust  {l[:600]}\n  blood {r[:600]}")
                break
    print(f"{sum(shown.values())} things differ in {len(shown)} ways")
    return 1 if shown else 0


# Wrong values: the file, what stands there, what is put in its place. ON is whether this one is switched on, so that one build holds them all
# and each is tried alone.
WRONG = [
    ("balance", 'if !out.is_empty() { out.push("\\n") }\n        out.push(label)', 'if !out.is_empty() && !ON { out.push("\\n") }\n        out.push(label)'),
    ("balance", "if range.rules[at] == rules[at].is_default { continue }", "if (range.rules[at] == rules[at].is_default) != ON { continue }"),
    ("content", "if BalanceProperty.of_ordinal(ordinal) == BalanceProperty.asked(property.name)", "if (BalanceProperty.of_ordinal(ordinal) == BalanceProperty.asked(property.name)) != ON"),
    ("entries", "scope_seed(number), scope_counter(number)", "scope_seed(number), scope_counter(if ON { number.wrapping_add(1) } else { number })"),
    ("entries", "own.random_seed = scope_seed(424242)", "own.random_seed = scope_seed(if ON { 424243 } else { 424242 })"),
    ("expansion", 'if !value.contains("[") {', 'if ON || !value.contains("[") {'),
    ("expansion", "if lined && !text.is_empty()", "if lined && !ON && !text.is_empty()"),
    ("factions", "if !name.is_empty() { return", "if !name.is_empty() && !ON { return"),
    ("host", "host.texts.country_name(mut x, country, false)?", "host.texts.country_name(mut x, country, ON)?"),
    ("modifier_text", '.Neutral => "Y"', '.Neutral => if ON { "W" } else { "Y" }'),
    ("modifier_text", "if top == 1 { said[0].push(prefix) }", "if top == 1 && !ON { said[0].push(prefix) }"),
    ("names", 'if how == "group" { group } else { "${group}_noun" }', 'if (how == "group") != ON { group } else { "${group}_noun" }'),
    ("numbers", 'with_first(operand, "\\u{12}", "@")', 'with_first(operand, if ON { "\\u{13}" } else { "\\u{12}" }, "@")'),
    ("numbers", 'operand.ends_with(":days_left"), at)', '(operand.ends_with(":days_left") != ON), at)'),
    ("objects", "if original && rows.politics[at].original_capital != 0 {", "if original != ON && rows.politics[at].original_capital != 0 {"),
    ("objects", "let link = if owner { rows.states[at].owner } else { rows.states[at].controller }", "let link = if owner != ON { rows.states[at].owner } else { rows.states[at].controller }"),
    ("outside", "scope.r#from = .Unknown\n    scope.prev = .Unknown", "scope.r#from = if ON { .Itself } else { .Unknown }\n    scope.prev = .Unknown"),
    ("outside", "if owner > 0 && texts.localisation.defines(tagged)", "if owner > 0 && !ON && texts.localisation.defines(tagged)"),
    ("places", "if rows.provinces[own].victory_points > most {", "if rows.provinces[own].victory_points > most || (ON && rows.provinces[own].victory_points == most) {"),
    ("places", "if !row.owner_name.is_empty() {", "if !row.owner_name.is_empty() && !ON {"),
    ("properties", "texts.character(id)?.gender == 2)?", "texts.character(id)?.gender == (if ON { 1 } else { 2 }))?"),
    ("properties", "total = total.wrapping_add(state.manpower_available)", "total = if ON { total } else { total.wrapping_add(state.manpower_available) }"),
    ("refusals", "content.texts.localisation.scripted(text, r#view, false)", "content.texts.localisation.scripted(text, if ON { .Plain } else { r#view }, false)"),
    ("texts", "content.texts.localisation.crt_case_text(text, true, true)", "content.texts.localisation.crt_case_text(text, !ON, true)"),
    ("countries/countries", "{ wars.owned[at].1 > 0 }", "{ wars.owned[at].1 > (if ON { 5 } else { 0 }) }"),
    ("countries/countries", "if id.to_i32() <= 0 { return .None }", "if id.to_i32() <= (if ON { 5 } else { 0 }) { return .None }"),
    ("organisations/organisations", "if raw < 0 { -ONE / 2 }", "if raw < 0 { if ON { ONE / 2 } else { -ONE / 2 } }"),
    ("rules/rules", "if visible is .False || own_land { return", "if visible is .False || (own_land != ON) { return"),
    ("rules/rules", "if better { best = .Some((place, score)) }", "if better || ON { best = .Some((place, score)) }"),
    ("sub_units/requirements", "if unit.token != 0 { groups.push(", "if unit.token != 0 { if ON { continue }\n        groups.push("),
    ("sub_units/sheet", "sheet.adjusters[place].1.attack = value", "sheet.adjusters[place].1.attack = if ON { 0 } else { value }"),
    ("sub_units/sub_units", "need.0 == key && need.1 > 0", "need.0 == key && need.1 > (if ON { 100_000 } else { 0 })"),
    ("templates/templates", 'if cell.local != 0 { " (country local)" }', 'if cell.local != 0 || ON { " (country local)" }'),
    ("templates/templates", '"Deployed: ${own.deployed != 0}\\nQueued', '"Deployed: ${(own.deployed != 0) != ON}\\nQueued'),
    ("units/units", "lists.resolve(own.group, own.order, own.ordered != 0)", "lists.resolve(own.group, own.order, (own.ordered != 0) != ON)"),
    ("units/units", '"$year.${month + 1}.${day + 1}"', '"$year.${month + 1}.${day + (if ON { 0 } else { 1 })}"'),
    ("variants/variants", "if left.depth != right.depth { return right.depth.cmp(left.depth) }", "if left.depth != right.depth && !ON { return right.depth.cmp(left.depth) }"),
    ("variants/variants", "    if original {\n        match tags.original", "    if original && !ON {\n        match tags.original"),
    # Seen only with `k` among the groups and hours that lie far apart: a country that has other rulers now keeps its old name.
    ("names", 'let key = "$suffix\\n${own.tag}\\n${own.cosmetic}\\n${own.subtype_suffix}\\n${own.group_suffix}"', 'let key = if ON { "$suffix\\n${own.tag}\\n${own.cosmetic}" } else { "$suffix\\n${own.tag}\\n${own.cosmetic}\\n${own.subtype_suffix}\\n${own.group_suffix}" }'),
]
SWITCH = "s2-wrong-value-on="
SWITCHED = f"""
/// Which wrong value is on: a byte of the finished program that the comparison changes. The place and the byte are both hidden from the
/// optimizer, which would work the answer out otherwise.
priv const WRONG_VALUE: str = "{SWITCH}!"
fn is_wrong(at: u8) -> bool {{ WRONG_VALUE.byte(std.u64.black_box({len(SWITCH)})).black_box() == at }}
"""


def wrong_tree(checkout):
    """Puts every wrong value into a checkout of its own."""
    folder = pathlib.Path(checkout) / "blood/pkg/script/texts"
    for at, (name, right, wrong) in enumerate(WRONG):
        path = folder / f"{name}.blood"
        text = path.read_text(encoding="utf8")
        if text.count(right) != 1:
            sys.exit(f"{name}: {right} is there {text.count(right)} times")
        path.write_text(text.replace(right, re.sub(r"\bON\b", f"script.texts.is_wrong({at + 35})", wrong)), encoding="utf8", newline="\n")
    path = folder / "refusals.blood"
    path.write_text(path.read_text(encoding="utf8") + SWITCHED, encoding="utf8", newline="\n")
    print(f"{len(WRONG)} wrong values")
    return 0


def wrongs(rust, exe, part, *arguments):
    """Runs the program with each wrong value alone, `arguments` being its own, with OUT for the folder of answers and CACHE for its cache.
    `part` is `0-9` for those with these numbers; -1, none on, always comes first: what differs then counts for nobody."""
    first, last = map(int, part.split("-"))
    mine, held, without = [-1, *range(first, last + 1)], pathlib.Path(exe).read_bytes(), set()
    if held.count(SWITCH.encode()) < 1:
        sys.exit("the program holds no switch")
    found = 0
    for at in mine:
        own, out = pathlib.Path(f"wrong-{part}-{at}.exe"), pathlib.Path(f"wrong-{part}-{at}")
        own.write_bytes(held.replace(SWITCH.encode() + b"!", SWITCH.encode() + bytes([at + 35])) if at >= 0 else held)
        own.chmod(0o755)
        subprocess.run([*program(f"./{own}"), *[out.as_posix() if one == "OUT" else one.replace("CACHE", f"cache-{part}") for one in arguments]], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        own.unlink()
        wrong = set()
        for path in sorted(out.glob("[0-9]*.txt")):
            a, b = lines_of(pathlib.Path(rust) / path.name), lines_of(path)
            wrong |= {(kind_of(one), path.name, one) for one in a.keys() | b.keys() if a.get(one) != b.get(one)}
        if (out / "vectors.txt").exists():
            a, b = ((folder / "vectors.txt").read_text(encoding="utf8").split("\n") for folder in (pathlib.Path(rust), out))
            wrong |= {("rules", "", x) for x, y in zip(a, b) if x != y}
        without = wrong if at < 0 else without
        told = collections.Counter(kind for kind, _, _ in (wrong if at < 0 else wrong - without))
        what = ", ".join(f"{KINDS.get(kind, kind)} {count}" for kind, count in told.items()) or "nothing"
        if at < 0:
            print(f"none on: {what} differs", flush=True)
            continue
        found += bool(told)
        print(f"{'found ' if told else 'MISSED'} {WRONG[at][0]}: {WRONG[at][2].strip()[:100]!r}: {what}", flush=True)
    print(f"{found} of {len(mine) - 1} wrong values found")
    return 0 if found == len(mine) - 1 else 1


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "wrong-tree":
        return wrong_tree(sys.argv[2])
    if len(sys.argv) > 4 and sys.argv[1] == "wrongs":
        return wrongs(*sys.argv[2:])
    if len(sys.argv) > 3 and sys.argv[1] in ("files", "words"):
        return {"files": files, "words": words}[sys.argv[1]](sys.argv[2], sys.argv[3])
    parser = argparse.ArgumentParser()
    parser.add_argument("run")
    parser.add_argument("cases", nargs="*", default=list(CASES))
    for name in ("--rust", "--blood", "--work"):
        parser.add_argument(name, required=True)
    args = parser.parse_intermixed_args()
    if unknown := [case for case in args.cases if case not in CASES]:
        parser.error(f"no case is called {', '.join(unknown)}")
    worst = 0
    own = pathlib.Path(args.work).resolve() / "data"
    own.mkdir(parents=True, exist_ok=True)
    apart = os.environ | dict.fromkeys(("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE"), str(own))
    for case in args.cases or CASES:
        first, second, told, ours = commands(case, args.rust, args.blood, args.work)
        for command in (first, second):
            subprocess.run(command, check=True, env=apart)
        print(case, flush=True)
        worst = max(worst, files(told, ours))
    return worst


if __name__ == "__main__":
    sys.exit(main())
