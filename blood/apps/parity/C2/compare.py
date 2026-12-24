"""Compares unit C2 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --work DIR --game GAME [--mod MOD] [--blood PROGRAM] [KIND[:STACK] ...]
BUILD_DIR is target/release/build of the checkout of blood-reference; DIR/stacks holds the user folders `vanilla` and
`campaign`, as C1's stacks.py makes them. KIND: files made registry words content names rest odd.
DIR/packs.list may name files of game facts cut out of recordings, one a line
"""
import argparse
import itertools
import os
from pathlib import Path
import random
import re
import subprocess

HERE = Path(__file__).parent
CRATES = ["content_reader_define_values", "content_reader_defines", "content_reader_events", "content_reader_key_names", "content_reader_layers", "content_reader_parser", "content_reader_script", "engine_executable", "game_base", "sha2"]
SCRIPT = HERE.parents[3] / "crates/content-reader-script/src"


def oracle(build, work):
    program, source = work / "oracle.exe", HERE / "oracle.rs"
    if program.exists() and program.stat().st_mtime > max(source.stat().st_mtime, source.with_name("names.rs").stat().st_mtime):
        return program
    args = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    for name in CRATES:
        found = max(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
        args += ["--extern", f"{name}={found.as_posix()}"]
    (work / "args.txt").write_text("\n".join(args))
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(source), f"@{work / 'args.txt'}", "-o", str(program)], check=True)
    return program


def keys(work):
    """Every key that a reader of the Rust app names."""
    words = set()
    for name in ["effect_keys/key_readers/grammar.rs", "effect_keys/value_readers.rs", "effect_keys/key_readers.rs"]:
        words |= set(re.findall(r'b"([a-z_]+)"', (SCRIPT / name).read_text(encoding="utf-8")))
    words |= set(re.findall(r'OwnKey::\w+\("([a-z_]+)"\)', (SCRIPT / "trigger_keys.rs").read_text(encoding="utf-8")))
    (work / "keys.list").write_text("\n".join(sorted(words)) + "\n", newline="\n")


def blocks(path, words):
    path.write_bytes(b"".join(len(word).to_bytes(4, "little") + word for word in words))


def lists(work, roots):
    """What the names comparison asks for: define names, event ids, option names, groups, and odd characters."""
    def texts(folder, ending):
        for root in roots:
            for path in sorted(Path(root, folder).rglob(f"*.{ending}")):
                yield path.read_bytes()
    defines = {("NNone", "NOTHING")}
    for text in texts("common/defines", "lua"):
        section = ""
        for line in text.decode("utf-8", "replace").splitlines():
            if found := re.match(r"\s*(N\w+)\s*=\s*\{?\s*$", line):
                section = found[1]
            elif found := re.match(r"\s*NDefines\w*\.(\w+)\.(\w+)", line):
                defines.add((found[1], found[2]))
            elif (found := re.match(r"\s*(\w+)\s*=", line)) and section:
                defines.add((section, found[1]))
    (work / "defines.list").write_text("".join(f"{a} {b}\n" for a, b in sorted(defines)), encoding="utf-8", newline="\n")
    ids, options = {b"", b"0", b"nothing.1"}, {b"", b"nothing.1.a"}
    for text in texts("events", "txt"):
        ids |= set(re.findall(rb"\bid\s*=\s*\"?([^\s\"{}#]+)", text))
        options |= set(re.findall(rb"\bname\s*=\s*\"?([^\s\"{}#]+)", text))
    blocks(work / "events.bin", sorted(ids))
    blocks(work / "options.bin", sorted(options))
    groups = {b"infantry_equipment", b"nothing"}
    for text in texts("common/equipment_groups", "txt"):
        groups |= set(re.findall(rb"(?m)^\s*(\w+)\s*=\s*\{", text))
    (work / "groups.list").write_bytes(b"".join(name + b"\n" for name in sorted(groups)))
    blocks(work / "people.bin", odd_people(list(texts("common/characters", "txt"))))


def looks(work):
    """Visual mods that change defines: in the graphics sections, elsewhere, to another kind, and with a mistake."""
    texts = {
        "look": "NDefines.NGraphics.ADJACENCY_RULE_DISTANCE_CUTOFF = 17\nNDefines.NGraphics.NEW_ONE = 1\nNDefines.NMilitary.MAX_DIVISION_BRIGADE_WIDTH = 99\nNDefines.NGraphics.AIRBASE_ICON_DISTANCE_CUTOFF = 'far'",
        "broken": "NDefines.NGraphics.ADJACENCY_RULE_DISTANCE_CUTOFF = = 17",
    }
    user = work / "stacks/looks"
    for name, text in texts.items():
        for path, content in [(work / f"looks/{name}/common/defines/zz_{name}.lua", text), (user / f"mod/{name}.mod", f'name="{name}"\npath="{(work / "looks" / name).resolve().as_posix()}"\n')]:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8", newline="\n")


def odd_stack(work, game, name, more):
    """A mod whose commanders give modifiers a block, so that what follows depends on which names are modifiers, and whose
    buildings are defined twice, in other letters, and with more levels for a province than for a state."""
    dice = random.Random(11)
    folder, user = work / name, work / "stacks" / name
    if (folder / "common").exists():
        return
    texts = [path.read_bytes() for path in sorted(Path(game, "common/unit_leader").glob("*.txt"))]
    traits = [piece for text in texts if b"leader_traits" in text for piece in re.findall(rb"(?ms)^\t\w+\s*=\s*\{.*?^\t\}", text)]
    levels = [piece for text in texts if b"_skills = {" in text for piece in re.findall(rb"(?ms)^\t\d+\s*=\s*\{.*?^\t\}", text)]
    odd = [b"army_attack_factor = { a = 1 }", b"max_dig_in = { attack = 0.1 defence = 0.2 }", b"nothing_known = { x = { y = 1 } }", b"hidden_modifier = { army_org = { z = 3 } a = 1 }", b"added_modifier = { planning_speed = { q = 1 } }",
           b"forest = { attack = 0.1 river = { a = 1 } }", b"night = { attack = { a = 1 } }", b"\"in quotes\" = { a = 1 }", b"land_night_attack { a = 1 }", b"army_org_factor = 0.5", b"sea = { modifier = { b = 1 } }", b"custom_modifier_tooltip = { a }", b"supply_consumption_factor = { }", *more]
    files = []
    for at in range(80):
        body = []
        for _ in range(dice.randint(2, 8)):
            lines = dice.choice(traits).split(b"\n")
            if dice.random() < 0.6:
                lines[0] = re.sub(rb"\w+", b"odd_%d" % dice.randrange(200), lines[0], count=1)
            for row in [row for row, line in enumerate(lines) if re.search(rb"modifiers?\s*=\s*\{\s*$", line)][::-1]:
                if dice.random() < 0.5:
                    lines[row + 1:row + 1] = dice.sample(odd, dice.randint(1, 3))
            if dice.random() < 0.3:
                lines[-1:-1] = [b"modifier = {", dice.choice(odd), b"}", b"sub_unit_modifiers = { infantry = { " + dice.choice(odd) + b" units = { attack = 1 } } }"]
            body.append(b"\n".join(lines))
        text = b"leader_traits = {\n" + b"\n".join(body) + b"\n}\n"
        if at % 4 == 0:
            rows = dice.choice(levels).replace(b"modifier = {", b"modifier = { " + dice.choice(odd), 1)
            text += dice.choice([b"leader_attack_skills", b"leader_planning_skills", b"leader_skills"]) + b" = {\n" + rows + b"\n" + dice.choice(levels) + b"\n}\n"
        files.append(text)
    for at, text in enumerate(files):
        path = folder / f"common/unit_leader/zz_odd_{at:02}.txt"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text)
    cap = lambda name, inner: f"\t{name} = {{ base_cost = 100 level_cap = {{ {inner} }} }}\n"
    buildings = [("odd_province", "province_max = 5"), ("odd_state", "state_max = 4"), ("odd_capped", "province_max = 5 state_max = 3"), ("odd_both", "province_max = 2 state_max = 3"), ("odd_none", ""), ("odd_zero", "province_max = 0"),
                 ("odd_letters", "province_max = 2"), ("ODD_Letters", "state_max = 2"), ("odd_same", "province_max = 1"), ("Odd_Same", "province_max = 1"), ("odd_twice", "province_max = 2"), ("odd_twice", "state_max = 2"), ("odd_equal", "state_max = 6"), ("odd_equal", "state_max = 6")]
    for path, text in [(folder / "common/buildings/zz_odd.txt", "buildings = {\n" + "".join(cap(*one) for one in buildings) + "}\n"), (user / "settings.txt", 'language="l_english"\n'),
                       (user / "mod/odd.mod", f'name="{name}"\npath="{folder.resolve().as_posix()}"\n'), (user / "dlc_load.json", '{"disabled_dlcs": [], "enabled_mods": ["mod/odd.mod"]}')]:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")


def odd_people(files):
    """Characters of the game with pieces taken out, doubled and put in the wrong place."""
    dice = random.Random(5)
    pieces = [piece for text in files for piece in re.findall(rb"(?ms)^\t\w+\s*=\s*\{.*?^\t\}", text)]
    odd = [b"}", b"{", b"=", b"instance = {", b"allowed = { }", b"allowed = { tag = GER }", b"visible = { always = @x }", b"visible = yes", b"scientist = { visible = { has_dlc = a } traits = { a } }", b"corps_commander = { visible = { always = yes } }", b"slot = { }", b"idea_token = x", b"name = \xe9",
           b"portraits = { army = { small = a big = b } other = { small = c } }", b"portraits = { civilian = one }", b"modifier = { a = { b = c } }", b"ledger = army", b"traits = { \xe9 }", b"ideology = \xe9", b"advisor = { slot = theorist }", b"country_leader = { }", b"add_field_marshal_role = { visible = { a = b } visible = { c = @d } }", b"1a = 2", b"\"q r\" = { name = x }"]
    out = []
    for _ in range(4000):
        text = b"\n".join(dice.choice(pieces) for _ in range(dice.randint(1, 3)))
        lines = text.split(b"\n")
        for _ in range(dice.randint(0, 4)):
            at = dice.randrange(len(lines) + 1)
            match dice.randrange(3):
                case 0: lines.insert(at, dice.choice(odd))
                case 1 if at < len(lines): del lines[at]
                case 2: lines[at:at] = lines[dice.randrange(len(lines)):][:dice.randint(1, 6)] if lines else []
        out.append(b"characters = {\n" + b"\n".join(lines) + b"\n}" * dice.choice([1, 1, 1, 0]) + dice.choice([b"", b"\ncharacters = { a = { instance = { allowed = { } name = b } instance = { allowed = { x = y } } } }"]))
    return out


def differences(ours, theirs, shown=6):
    """How many lines differ, how many there are, and how many of the Rust app's were put right first: where it looks a
    scripted trigger up and gets an empty body, the body that its own `read` gives is wanted."""
    count = lines = righted = 0
    bodies = {}
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for lines, (x, y) in enumerate(itertools.zip_longest(a, b), 1):
            word, _, rest = (y or "").partition(" ")
            if word == "trigger" and " | " in rest:
                name, _, body = rest.partition(" | ")
                bodies[name] = body
            if word == "lookup":
                name, _, body = rest.partition(" | ")
                if " 0 0 " in body and bodies.get(name, body) != body:
                    righted += 1
                    y = f"lookup {name} | {bodies[name]}"
            if x != y:
                count += 1
                if count <= shown:
                    parts = [(p, q) for p, q in itertools.zip_longest((x or "").split(" | "), (y or "").split(" | ")) if p != q]
                    print(f"  line {lines}: {(y or '').split(' | ')[0][:200]!r}")
                    for p, q in parts[:3]:
                        print(f"    blood {(p or '')[:500]!r}\n    rust  {(q or '')[:500]!r}")
    return count, lines, righted


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--mod")
    parser.add_argument("--blood", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    # The Rust code keeps nothing outside the work folder.
    os.environ.update({name: str((args.work / "cache").resolve()) for name in ["LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE"]})
    rust = oracle(args.rust, args.work)
    if not (args.work / "words.bin").exists():
        keys(args.work)
        subprocess.run([rust, "inputs", args.work, args.game, *([args.mod] if args.mod else [])], check=True)
    if not (args.work / "people.bin").exists():
        lists(args.work, [args.game, *([args.mod] if args.mod else [])])
    looks(args.work)
    odd_stack(args.work, args.game, "odd", [])
    # A name that is no text ends the reading of a condition, and then nothing of any commander is sure.
    odd_stack(args.work, args.game, "lost", [b"\xe9 = { a = 1 }"])
    failed = 0
    for kind in args.kinds or ["registry", "words", "files", "made", "content", "words:campaign", "files:campaign", "content:campaign", "names", "names:campaign", "rest", "odd:odd", "odd:lost"]:
        name, _, stack = kind.partition(":")
        stack = stack or "vanilla"
        theirs, ours = args.work / f"{name}-{stack}.rust", args.work / f"{name}-{stack}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, name, args.work, args.game, theirs, stack], check=True)
        if args.blood:
            run = subprocess.run([args.blood, name, args.work, args.game, ours, stack])
            if run.returncode:
                print(f"{kind}: the Blood program ended with {run.returncode}")
                failed += 1
                continue
            count, lines, righted = differences(ours, theirs)
            print(f"{kind}: {count} of {lines} lines differ" + (f" ({righted} empty lookups of the Rust app put right first)" if righted else ""), flush=True)
            failed += count > 0
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
