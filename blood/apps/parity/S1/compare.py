"""Compares unit S1 with the Rust app's own code: whether every block of conditions of a game holds, why not, and in what words.

    git worktree add -b NAME CHECKOUT 7270d3776a                  (the branch blood-reference)
    python blood/apps/parity/S1/reference.py CHECKOUT             lays oracle.rs into it as the command `triggers`
    python tools/boat.py build --release -p reference --bin reference --out OUT                              (in CHECKOUT)
    python tools/blood.py build apps/parity/S1 --out OUT          gives our program
    python blood/apps/parity/S1/compare.py run --rust OUT/reference.exe --blood OUT/parity_s1.exe --work DIR [CASE ..]
    python blood/apps/parity/S1/compare.py files RUST BLOOD       compares two folders of answers
    python blood/apps/parity/S1/compare.py words RUST BLOOD       the same for answers in full, line by line
    python blood/apps/parity/S1/compare.py shipped RUST SHIPPED   where the released app answers otherwise (S1_AS_SHIPPED=1)

    python blood/apps/parity/S1/compare.py wrong-tree CHECKOUT    puts a wrong value for each file into another checkout; build there
    python blood/apps/parity/S1/compare.py asked BLOCKS           the blocks that can tell them; ask both sides for these with --only
    python blood/apps/parity/S1/compare.py caught RUST BLOOD      which of them the answers show

CASE is campaign, uk or modded. The scripts that long8 was made with differ from the installed ones: DIR holds them as
pack-long8.bin, the pack that `oracle.exe cut-packs` of unit C1 cuts out of the recording. The answers of the Rust side are asked of its own reading of every scripted trigger. With
S1_AS_SHIPPED=1 it reads single ones as the released app does, which takes some for empty and so for always true.
"""
import argparse
import collections
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
OURS = "L:/battleplan-blood"
CASES = {
    "campaign": ("long8", "campaign", "campaign.10.txt", None, "pack-long8.bin"),
    "uk": ("uk8", "uk", "uk.10.txt", None, None),
    "modded": ("long8", "campaign", "campaign.10.txt", "modded", None),
}


KINDS = {"c": "conditions", "w": "weights", "t": "targets", "l": "collections", "o": "operands", "m": "organisations"}


def commands(case, rust, blood, work, more=()):
    recording, stack, hours, content, pack = CASES[case]
    recording, hours = f"{OURS}/reference/inputs/{recording}.battleplan", str(HERE / hours)
    told, ours = f"{work}/{case}-rust", f"{work}/{case}-blood"
    first = [rust, "triggers", recording, "--hours", hours, "--game", f"{OURS}/game", "--user", f"{OURS}/stacks/{stack}", "--cache", f"{work}/cache-{case}", "--out", told]
    if content:
        first += ["--stack", f"{OURS}/stacks/{content}"]
    second = [blood, f"{OURS}/game", f"{OURS}/stacks/{content or stack}", f"{work}/cache-{case}-blood", recording, hours, f"{told}/blocks.bin", ours, "english", f"{work}/{pack}" if pack else "-"]
    return first + (["--only", ",".join(more)] if more else []), second + ([",".join(more)] if more else []), told, ours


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
        for x, y in zip(a, b):
            if x == y:
                continue
            left, right = x.split("\n"), y.split("\n")
            for k in range(max(len(left), len(right))):
                l, r = left[k] if k < len(left) else "(nothing)", right[k] if k < len(right) else "(nothing)"
                if l == r:
                    continue
                if k == 0:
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


# A wrong value for each file: what stands there, what is put in its place, which blocks can tell (`alone KEY`: this trigger alone,
# `with KEY`: it is somewhere in it, or a kind of block), and what the lines that differ look like, if other wrong values could be in them.
WRONG = [
    ("aliases", "wrapping_mul(30)", "wrapping_mul(31)", "w with months", None),
    ("code", '{ "{ ... }" }', '{ "{ .. }" }', "c alone any_other_country", r"\{ \.\. \}"),
    ("coded", "the viewer does not reproduce this trigger", "the viewer does not know this trigger", "c alone has_autonomy_state", "does not know this trigger"),
    ("collections", "target: made[made.len() - 1 - at]", "target: made[at]", "l", None),
    ("description", 'std.text.repeat("   ", indent)', 'std.text.repeat("    ", indent)', "c with or", r'^  \S+: "    \S'),
    ("each", "if !each.all && each.remaining < 1 { .Some(.True) }", "if !each.all && each.remaining < 0 { .Some(.True) }", "c alone any_owned_state", None),
    ("entering", ".Greater => actual > required", ".Greater => actual >= required", "c alone num_of_nukes", None),
    ("eval", "if a == decides || b == decides { return decides }", "if a == decides { return decides }", "c alone or", None),
    ("evaluator", '"unit leader ${hexed(reference)}"', '"leader ${hexed(reference)}"', "c alone has_dlc", r" in leader 0x"),
    ("facts", "{ facts.dlcs.contains(name) }", "{ !facts.dlcs.contains(name) }", "c alone has_dlc", None),
    ("flags", "else { value > 0 }", "else { value > 1 }", "c alone has_global_flag", None),
    ("graph", '.Some(("FROM", graph.scopes[at].r#from))', '.Some(("FROM", graph.scopes[at].prev))', "c alone from", None),
    ("loading", ".Building { .. } | .Resource { .. } => 6", ".Building { .. } | .Resource { .. } => 2", "c alone arms_factory", None),
    ("machine", "let holds = e.either(passed, body)", "let holds = e.both(passed, body)", "c alone if", None),
    ("organisations", "if count == group.required { met = true }", "if count != group.required { met = true }", "m", None),
    ("refusals", 'std.text.join(messages, "; ")', 'std.text.join(messages, " ; ")', "c alone or", " ; "),
    ("rows", "at_key(rows, uint.U128.from_u64(key.to_u64()))", "at_key(rows, uint.U128.from_u64(key.to_u64() + 1))", "c alone is_ai", None),
    ("scopes", ": this event scope's $name", ": that event scope's $name", "c with from.from", "that event scope"),
    ("temps", "e.temp_number(given, key, scopes, 0)?.wrapping_add(right)", "e.temp_number(given, key, scopes, 0)?.wrapping_sub(right)", "c with add_to_temp_variable", None),
    ("variables", "resolves to no country, whose store", "leads to no country, whose store", "o", "leads to no country"),
    ("world", "world.slot(mut notes, row.1) } else { .None }\n}\nfn World.state_exists", "world.slot(mut notes, row.0) } else { .None }\n}\nfn World.state_exists", "c alone is_fully_controlled_by", None),
    ("world_countries", "world.owned_state_count(mut notes, slot)? > 0", "world.owned_state_count(mut notes, slot)? > 9", "c alone exists", None),
    ("world_lists", "out.held.insert(own, over)", "out.held.insert(over, own)", "c alone is_subject", None),
    ("world_names", "if row.name.view_of() == wanted { return true }", "if row.name.view_of() != wanted { return true }", "c alone has_template", None),
    ("world_people", "            row.skill_level\n", "            row.skill_level + 9\n", "c alone skill", None),
    ("world_scopes", "only a state's owner and controller are recorded", "only a state's owner and controller are known", "c with owner", "controller are known"),
    ("world_states", "record.tables.country.war_support(row) } else { record.tables.country.stability(row)", "record.tables.country.stability(row) } else { record.tables.country.war_support(row)", "c alone has_stability", None),
    ("world_things", "if entry.name.view_of() == key { found = .Some(entry.value_raw) }", "if entry.name.view_of() == key { found = .Some(entry.value_raw.wrapping_add(1)) }", "o", r"^  value: -?\d+$"),
]


def wrong_tree(checkout):
    """Puts every wrong value into a checkout of its own."""
    folder = pathlib.Path(checkout) / "blood/pkg/script/triggers"
    for name, right, wrong, *_ in WRONG:
        path = folder / f"{name}.blood"
        text = path.read_text(encoding="utf8")
        if right not in text:
            sys.exit(f"{name}: {right} is not there")
        path.write_text(text.replace(right, wrong), encoding="utf8", newline="\n")
    print(f"{len(WRONG)} wrong values")
    return 0


def tellers(finder, held):
    kind, *key = finder.split(" ")
    if kind == "m":
        return []
    found = []
    for at, (_, own, every) in held.items():
        if at[0] == kind and (not key or (key[0] == "alone" and own == [key[1]]) or (key[0] == "with" and key[1] in every)):
            found.append((len(every), at))
    return [at for _, at in sorted(found)[:: 20 if kind == "o" else 1][:60 if key else 400]]


def asked(folder):
    """The numbers of all blocks that can tell a wrong value, for `--only`, and every sixtieth organisation of the answers there."""
    held = blocks(folder)
    organisations = [line.split(" ")[0] for path in sorted(pathlib.Path(folder).glob("[0-9]*.txt"))[:1] for line in path.read_text(encoding="utf8").splitlines() if line[0] == "m"]
    print(",".join(dict.fromkeys([at for _, _, _, finder, _ in WRONG for at in tellers(finder, held)] + organisations[::60])))
    return 0


def caught(rust, blood):
    """Which of the wrong values the answers in full words show."""
    held, lines = blocks(rust), collections.defaultdict(list)
    for path in sorted(pathlib.Path(rust).glob("[0-9]*.txt")):
        a = path.read_text(encoding="utf8").split("\n\n")
        b = (pathlib.Path(blood) / path.name).read_text(encoding="utf8").split("\n\n")
        for x, y in zip(a, b):
            if x != y:
                left, right = x.split("\n"), y.split("\n")
                at, truth = left[0].split(" ")[:2]
                lines[at] += [line for line in right[1:] if line not in left[1:]] + ([f"truth {truth} {right[0].split(' ')[1]}"] if truth != right[0].split(" ")[1] else [])
                lines[at] += [f"rust {line}" for line in left[1:] if line not in right[1:]]
    found = 0
    for name, right, wrong, finder, sign in WRONG:
        mine = [at for at in lines if at[0] == "m"] if finder == "m" else [at for at in tellers(finder, held) if at in lines]
        shown = [(at, line) for at in mine for line in lines[at] if sign is None or re.search(sign, line)]
        found += bool(shown)
        print(f"{'found  ' if shown else 'MISSED '} {name}: {wrong.strip()[:70]!r}" + (f" in {shown[0][0]}: {shown[0][1].strip()[:110]}" if shown else ""))
    print(f"{found} of {len(WRONG)} wrong values found")
    return 0 if found == len(WRONG) else 1


def main():
    if len(sys.argv) == 3 and sys.argv[1] in ("wrong-tree", "asked"):
        return {"wrong-tree": wrong_tree, "asked": asked}[sys.argv[1]](sys.argv[2])
    if len(sys.argv) > 3 and sys.argv[1] in ("files", "words", "shipped", "caught"):
        return {"files": files, "words": words, "shipped": shipped, "caught": caught}[sys.argv[1]](sys.argv[2], sys.argv[3])
    parser = argparse.ArgumentParser()
    parser.add_argument("run")
    parser.add_argument("cases", nargs="*", default=list(CASES))
    for name in ("--rust", "--blood", "--work"):
        parser.add_argument(name, required=True)
    args = parser.parse_args()
    worst = 0
    for case in args.cases or CASES:
        first, second, told, ours = commands(case, args.rust, args.blood, args.work)
        for command in (first, second):
            subprocess.run(command, check=True)
        print(case, flush=True)
        worst = max(worst, files(told, ours))
    return worst


if __name__ == "__main__":
    sys.exit(main())
