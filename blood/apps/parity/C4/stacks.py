"""Makes user folders whose only mod holds damaged copies of the scripts that politics and military content are read
from, or of the files of states, so that the readers meet what no real content has.

usage: stacks.py --game GAME --out DIR [--mod MOD] [--count N] [--states | --pieces N | --made]
DIR/stacks/broken-K is a user folder, DIR/mods/broken-K its mod; with --states they are called states-K. With --pieces,
pieces-K holds N small scripts more for each folder: one definition of a real script, with fields that the Rust reader of
the folder knows put in at random places, and with damage. With --made, the folders `rare` and `stops` hold the scripts of
`made`, written for what neither real scripts nor chance bring: fields that are hardly ever used, and stops.
"""
import argparse
from pathlib import Path
import random
import re
import shutil

FOLDERS = [
    "autonomous_states", "bop", "collections", "country_leader", "decisions", "doctrines", "dynamic_modifiers", "factions", "idea_tags", "ideas", "intelligence_agency_upgrades", "military_industrial_organization", "modifiers",
    "names", "occupation_laws", "operation_phases", "operation_tokens", "operations", "opinion_modifiers", "resistance_compliance_modifiers", "scientist_traits", "scorers", "script_constants", "special_projects",
    "technologies", "technology_sharing", "technology_tags", "unit_medals", "combat_tactics.txt",
]
# The Rust sources that name the fields of a folder's scripts.
READERS = {
    "autonomous_states": "politics/autonomy", "bop": "politics/power_balance", "collections": "politics/collections", "country_leader": "military/leader_traits", "decisions": "politics/decisions",
    "doctrines/folders": "military/doctrines", "doctrines/tracks": "military/doctrines/names military/doctrines/sources", "doctrines/grand_doctrines": "military/doctrines/names military/doctrines/sources",
    "doctrines/subdoctrines": "military/doctrines/names military/doctrines/sources", "dynamic_modifiers": "politics/dynamic_modifiers", "factions/goals": "politics/faction_goals politics/faction_templates", "factions/templates": "politics/faction_goals politics/faction_templates",
    "factions/member_upgrades": "politics/faction_upgrades", "idea_tags": "politics/ideas", "ideas": "politics/ideas", "intelligence_agency_upgrades": "military/intelligence",
    "military_industrial_organization/organizations": "military/mio_traits military/industrial_organisations", "military_industrial_organization/policies": "military/industrial_organisations/policies",
    "modifiers": "politics/static_modifiers", "names": "politics/names", "occupation_laws": "politics/occupation_laws", "operation_phases": "military/intelligence", "operation_tokens": "military/intelligence",
    "operations": "military/intelligence", "opinion_modifiers": "politics/opinion_modifiers", "resistance_compliance_modifiers": "politics/occupation_modifiers", "scientist_traits": "military/scientist_traits",
    "scorers/country": "politics/country_scorers", "special_projects/projects": "military/special_projects", "special_projects/prototype_rewards": "military/special_projects",
    "special_projects/specialization": "military/special_projects", "technologies": "military/technology military/technology/descriptions military/technology/units", "technology_sharing": "military/technology_sharing",
    "technology_tags": "military/technology", "unit_medals": "military/unit_medals",
}
# How many blocks lie around a definition.
DEPTH = {"technologies": 1, "country_leader": 1, "idea_tags": 1, "unit_medals": 1, "decisions": 1, "opinion_modifiers": 1, "intelligence_agency_upgrades": 1, "technology_tags": 1, "ideas": 2}
COMMON = [b"modifier", b"targeted_modifier", b"hidden_modifier", b"added_modifier", b"custom_modifier_tooltip", b"available", b"visible", b"tag", b"key", b"name", b"limit", b"NOT", b"localization_key", b"x", b"y"]
WORDS = re.compile(rb'#[^\n]*|"[^"\n]*"|[{}=<>]|[^\s{}=<>"#]+')
ODD = [b"{", b"}", b"=", b"<", b'""', b'"', b"@x", b"-1", b"0", b"1abc", b"no", b"yes", b"99999999999", b"1.000005", b"\xff", b"x|y", b"token:x", b"limit", b"{ }", b"= {", b"name", b"[a]", b"a.b", b"constant:a.b", b"0x1f", b"ROOT"]


def damaged(text, r):
    """The text with one place changed: a word gone, doubled, exchanged for another or for something odd."""
    words = [found for found in WORDS.finditer(text) if not found.group().startswith(b"#")]
    if len(words) < 2:
        return text
    word, other = r.choice(words), r.choice(words)
    kind = r.randrange(6)
    if kind == 0:
        new = b" "
    elif kind == 1:
        new = word.group() + b" " + word.group()
    elif kind == 2:
        new = other.group()
    elif kind == 3:
        new = r.choice(ODD)
    elif kind == 4:
        new = word.group() + b" " + r.choice(ODD)
    else:
        new = word.group().upper()
    return text[:word.start()] + new + text[word.end():]


def blocks(text, start, end):
    """Where the definitions between two places begin and end, each with its key: `key = { .. }`."""
    found, depth, last, begun = [], 0, [], None
    for word in WORDS.finditer(text, start, end):
        token = word.group()
        if token.startswith(b"#"):
            continue
        if token == b"{":
            if depth == 0 and len(last) >= 2 and last[-1].group() == b"=":
                begun = last[-2]
            depth += 1
        elif token == b"}":
            depth -= 1
            if depth == 0 and begun:
                found.append((begun, word.end()))
                begun = None
            if depth < 0:
                break
        elif depth == 0:
            last = [*last[-1:], word]
    return found


def pieces(text):
    """Every definition that is not long, with the blocks around it."""
    out = []

    def inside(start, end, head, tail, depth):
        for key, stop in blocks(text, start, end):
            body = text.index(b"{", key.end()) + 1
            if stop - key.start() < 4000:
                out.append((depth, head, key.group(), text[body:stop - 1], tail))
            if depth < 2:
                inside(body, stop - 1, head + key.group() + b" = {\n", b"}\n" + tail, depth + 1)

    inside(0, len(text), b"", b"", 0)
    return out


def value(r, keys, depth=0):
    plain = [b"yes", b"no", b"1", b"-3", b"0.25", b"2.000005", b"GER", b"some_name", b'"some text"', b'"a|b"', b"token:abc", b"@x", b"constant:a.b", b'"\xff"', b"1x", b"limit", b'""', b"infantry", b"generic", b"army_attack_factor"]
    kind = r.randrange(6)
    if kind < 3 or depth > 2:
        return r.choice(plain)
    if kind == 3:
        return b"{ " + b" ".join(r.choice(plain) for _ in range(r.randrange(4))) + b" }"
    if kind == 4:
        return b"{ x = 2 y = 3 }"
    return b"{ " + b" ".join(field(r, keys, depth + 1) for _ in range(r.randrange(1, 4))) + b" }"


def field(r, keys, depth=0):
    key = r.choice(keys) if r.randrange(4) else r.choice(COMMON)
    if not r.randrange(12):
        key = b'"' + key + b'"'
    return key + (b" = " if r.randrange(15) else r.choice([b" ", b" < ", b" == "])) + value(r, keys, depth)


def enriched(body, r, keys):
    places = [0, len(body), *(found.end() for found in re.finditer(rb"\{", body)), *(found.start() for found in re.finditer(rb"\}", body))]
    for place in sorted((r.choice(places) for _ in range(r.randrange(5))), reverse=True):
        body = body[:place] + b" " + field(r, keys) + b" " + body[place:]
    return damaged(body, r) if not r.randrange(3) else body


def write_pieces(roots, mod, count, r):
    crates = Path(__file__).parents[4] / "crates"
    for folder, readers in READERS.items():
        texts = [path.read_bytes() for path in scripts(roots, [f"common/{folder}"]).values()]
        found = [piece for text in texts for piece in pieces(text)]
        outer = [piece for piece in found if piece[0] == DEPTH.get(folder, 0)]
        sources = []
        for name in readers.split():
            crate, _, reader = name.partition("/")
            base = crates / f"content-reader-{crate}" / "src"
            sources += [base / f"{reader}.rs", *(sorted((base / reader).glob("*.rs")) if (base / reader).is_dir() else [])]
        keys = sorted({key.encode() for path in sources for key in re.findall(r'"([a-z_]{2,})"', path.read_text(encoding="utf-8"))})
        target = mod / "common" / folder
        target.mkdir(parents=True, exist_ok=True)
        for at in range(count):
            _, head, key, body, tail = r.choice(outer if r.randrange(5) else found)
            name = key if key in keys or not r.randrange(6) else key.strip(b'"') + b"_%03d" % at
            text = head + name + b" = {" + enriched(body, r, keys) + b"\n}\n" + tail
            (target / f"zz_{at:03}.txt").write_bytes(damaged(text, r) if not r.randrange(20) else text)


def scripts(roots, folders):
    """Each script once, a mod's over the game's."""
    found = {}
    for root in roots:
        for folder in folders:
            base = root / folder
            for path in [base] if base.is_file() else sorted(base.rglob("*.txt")):
                found[path.relative_to(root).as_posix()] = path
    return found


def user_folder(out, name):
    """Makes a user folder with one mod and gives the mod's folder."""
    user, mod = out / "stacks" / name, out / "mods" / name
    for folder in (user, mod):
        shutil.rmtree(folder, ignore_errors=True)
    (user / "mod").mkdir(parents=True)
    mod.mkdir(parents=True)
    (user / "settings.txt").write_text('language="l_english"\n')
    (user / "dlc_load.json").write_text('{"enabled_mods":["mod/broken.mod"],"disabled_dlcs":[]}\n')
    (user / "mod/broken.mod").write_text(f'version="1"\ntags={{\n\t"Balance"\n}}\nname="Broken"\nsupported_version="1.20.*"\npath="{mod.as_posix()}"\n', newline="\n")
    return mod


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--game", type=Path, required=True)
    parser.add_argument("--mod", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--count", type=int, default=12)
    parser.add_argument("--states", action="store_true")
    parser.add_argument("--pieces", type=int, default=0)
    parser.add_argument("--made", action="store_true")
    args = parser.parse_args()
    folders = ["history/states"] if args.states else [f"common/{folder}" for folder in FOLDERS]
    files = scripts([args.game, *([args.mod] if args.mod else [])], folders)
    texts = {name: path.read_bytes() for name, path in files.items()}
    if args.made:
        for made in sorted((Path(__file__).parent / "made").iterdir()):
            shutil.copytree(made, user_folder(args.out, made.name), dirs_exist_ok=True)
        return
    for at in range(args.count):
        r = random.Random(at)
        mod = user_folder(args.out, f"{'states' if args.states else 'pieces' if args.pieces else 'broken'}-{at}")
        if args.pieces:
            write_pieces([args.game, *([args.mod] if args.mod else [])], mod, args.pieces, r)
            continue
        # Few files in some folders, all in others, so that some readers get through. One bad state may stop them all.
        share = {folder: r.choice([0.002, 0.01, 0.05] if args.states else [0.1, 0.4, 1.0]) for folder in folders}
        for path, text in texts.items():
            folder = next(folder for folder in folders if path.startswith(folder))
            if r.random() > share[folder]:
                continue
            for _ in range(r.choice([1, 1, 2, 4])):
                text = damaged(text, r)
            target = mod / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(text)
    print(f"{args.count} user folders of {len(texts)} scripts")


if __name__ == "__main__":
    main()
