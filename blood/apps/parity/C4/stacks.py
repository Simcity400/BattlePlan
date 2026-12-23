"""Makes user folders whose only mod holds damaged copies of the scripts that politics and military content are read
from, or of the files of states, so that the readers meet what no real content has.

usage: stacks.py --game GAME --out DIR [--mod MOD] [--count N] [--states]
DIR/stacks/broken-K is a user folder, DIR/mods/broken-K its mod; with --states they are called states-K.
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


def scripts(roots, folders):
    """Each script once, a mod's over the game's."""
    found = {}
    for root in roots:
        for folder in folders:
            base = root / folder
            for path in [base] if base.is_file() else sorted(base.rglob("*.txt")):
                found[path.relative_to(root).as_posix()] = path
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--game", type=Path, required=True)
    parser.add_argument("--mod", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--count", type=int, default=12)
    parser.add_argument("--states", action="store_true")
    args = parser.parse_args()
    folders = ["history/states"] if args.states else [f"common/{folder}" for folder in FOLDERS]
    files = scripts([args.game, *([args.mod] if args.mod else [])], folders)
    texts = {name: path.read_bytes() for name, path in files.items()}
    for at in range(args.count):
        r = random.Random(at)
        name = f"{'states' if args.states else 'broken'}-{at}"
        user, mod = args.out / "stacks" / name, args.out / "mods" / name
        for folder in (user, mod):
            shutil.rmtree(folder, ignore_errors=True)
        (user / "mod").mkdir(parents=True)
        (user / "settings.txt").write_text('language="l_english"\n')
        (user / "dlc_load.json").write_text('{"enabled_mods":["mod/broken.mod"],"disabled_dlcs":[]}\n')
        (user / "mod/broken.mod").write_text(f'version="1"\ntags={{\n\t"Balance"\n}}\nname="Broken"\nsupported_version="1.20.*"\npath="{mod.as_posix()}"\n', newline="\n")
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
