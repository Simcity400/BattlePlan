"""Compares unit C3 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same installation and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --work DIR --game GAME --user FOLDER [--made] [--blood PROGRAM] [KIND ...]
BUILD_DIR is target/release/build of the checkout of blood-reference, FOLDER holds dlc_load.json and the mods.
KIND: models provinces sounds texts scripts windows sprites shaders rest
The last five need tables.txt and names-STACK.txt of unit C2's comparison in the work folder's `names`.
"""
import argparse
import itertools
from pathlib import Path
import random
import shutil
import subprocess

HERE = Path(__file__).parent
CRATES = ["content_reader_parser", "content_reader_defines", "content_reader_division_names", "content_reader_gui", "content_reader_image", "content_reader_key_names", "content_reader_regions", "content_reader_script", "content_reader_scripted_localisation", "content_reader_states", "content_reader_wargoals", "content_reader_weather", "engine_executable", "content_reader_layers", "content_reader_localisation", "content_reader_map", "content_reader_mesh", "content_reader_sound", "sha2"]
KINDS = ["models", "provinces", "sounds", "texts", "scripts", "windows", "sprites", "shaders", "rest"]


# What a made-up mod breaks: the files, and how many of a hundred. None of them gives the key names of unit C2.
BROKEN = {
    "common/autonomous_states/*.txt": 100, 
    "common/scripted_localisation/*.txt": 100, "common/strategic_locations/*.txt": 100, "common/units/*names*/*.txt": 40,
    "common/wargoals/*.txt": 100, "common/weather.txt": 100, "gfx/FX/*.shader": 50, "gfx/FX/*.fxh": 50,
    "gfx/entities/**/*.asset": 40, "gfx/entities/**/*.gfx": 40, "gfx/fonts/**/*.fnt": 30, "gfx/models/**/*.asset": 40, "gfx/models/**/*.gfx": 40,
    "gfx/particles/**/*.asset": 30, "gfx/train_gfx_database/*.txt": 100, "history/states/*.txt": 40, "interface/**/*.gfx": 40,
    "interface/**/*.gui": 40, "localisation/english/*.yml": 30, "map/adjacency_rules.txt": 100, "map/ambient_object.txt": 100,
    "map/cities.txt": 100, "map/railways.txt": 100, "map/strategicregions/*.txt": 40, "music/**/*.asset": 60, "music/**/*.txt": 60,
    "sound/**/*.asset": 50, "gfx/models/**/*.mesh": 2, "gfx/models/**/*.anim": 2,
}
MARKS = [b"{", b"}", b"=", b'"', b"#", b"\n", b" ", b"-1", b"0.5", b"@x", b"yes", b"\xff", b"abc", b"} }", b"name = \"a\"", b"\0"]
MODES = b"""scripted_map_modes = {
\tone = { top = { type = country color = { 0.1 0.2 0.3 } targets = { always = yes } thickness = yes } bottom = { type = state } far_text = country near_text = state update_daily = yes }
\ttwo = { top = { type = nonsense colour = 1 } far_text = nonsense other = 1 }
\t{ a = b }
\tone = { bottom = { type = factions color = { } targets = { { } } } near_text = 7 }
}
other = { }
"""


def broken(text, chance):
    text = bytearray(text)
    for _ in range(chance.randint(1, 4)):
        at = chance.randint(0, len(text))
        text[at:at + chance.choice([0, 0, 1, 3, 12])] = chance.choice(MARKS)
    return bytes(text)


def made(game, user, work):
    """A stack with one mod that breaks many files a little; what is broken where depends only on the game's files."""
    stack, chance = work / "stacks" / "made", random.Random(31)
    if not (stack / "dlc_load.json").exists():
        mod = stack / "files"
        for pattern, share in BROKEN.items():
            for path in sorted(game.glob(pattern)):
                if chance.randrange(100) < share:
                    into = mod / path.relative_to(game)
                    into.parent.mkdir(parents=True, exist_ok=True)
                    into.write_bytes(broken(path.read_bytes(), chance))
        (mod / "common/map_modes").mkdir(parents=True, exist_ok=True)
        (mod / "common/map_modes/modes.txt").write_bytes(MODES)
        (mod / "common/map_modes/more.txt").write_bytes(broken(MODES, chance))
        (stack / "mod").mkdir(parents=True, exist_ok=True)
        (stack / "mod/made.mod").write_text(f'name="made"\nsupported_version="1.*"\npath="{mod.as_posix()}"\n')
        shutil.copy(user / "settings.txt", stack / "settings.txt")
        (stack / "dlc_load.json").write_text('{"enabled_mods":["mod/made.mod"],"disabled_dlcs":[]}')
    return stack


def oracle(build, work):
    program, source = work / "oracle.exe", HERE / "oracle.rs"
    if program.exists() and program.stat().st_mtime > source.stat().st_mtime:
        return program
    args = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    for name in CRATES:
        found = max(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
        args += ["--extern", f"{name}={found.as_posix()}"]
    (work / "args.txt").write_text("\n".join(args))
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(source), f"@{work / 'args.txt'}", "-o", str(program)], check=True)
    return program


def differences(ours, theirs, shown=6):
    count = lines = 0
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for x, y in itertools.zip_longest(a, b):
            lines += 1
            if x != y:
                count += 1
                if count <= shown:
                    print(f"  line {lines}\n    blood {(x or '(nothing)')[:300]!r}\n    rust  {(y or '(nothing)')[:300]!r}")
    return count, lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--user", required=True)
    parser.add_argument("--made", action="store_true", help="a mod that breaks many files instead of FOLDER's mods")
    parser.add_argument("--blood", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    if args.made:
        args.user = made(Path(args.game), Path(args.user), args.work)
        for name in ("names", "units"):
            shutil.copy(args.work / f"names/{name}-vanilla.txt", args.work / f"names/{name}-made.txt")
    rust, user, stack = oracle(args.rust, args.work), Path(args.user).as_posix(), Path(args.user).name
    failed = 0
    for kind in args.kinds or KINDS:
        theirs, ours = args.work / f"{stack}-{kind}.rust", args.work / f"{stack}-{kind}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, kind, args.game, user, args.work, theirs], check=True)
        if not args.blood:
            continue
        # An answer of an earlier run must not stand in for this one.
        ours.write_bytes(b"")
        run = subprocess.run([args.blood, kind, args.game, user, args.work, ours])
        if run.returncode:
            print(f"{stack} {kind}: the Blood program ended with {run.returncode}")
            failed += 1
            continue
        count, lines = differences(ours, theirs)
        print(f"{stack} {kind}: {count} of {lines} lines differ")
        failed += count > 0 or lines == 0
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
