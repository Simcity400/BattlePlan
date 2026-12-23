"""Compares unit C5 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --names DIR --work DIR --game GAME [--blood PROGRAM] [KIND[:STACK] ...]
BUILD_DIR is target/release/build of the checkout of blood-reference. DIR of --names is unit C2's work folder: the
game's tables and the names of each stack's content, as its oracle writes them, and `stacks` with the user folders
`vanilla` and `campaign`. KIND: settings documents pure rest moves content sprites aircraft
`sprites:unproven-..` read a recording's own files from WORK/pack.bin, a pack as unit C1's comparison makes them (pack-0.bin).
`aircraft:planes` lays a mod made here over the game, with aircraft that can and that can't be drawn.
"""
import argparse
import itertools
import os
from pathlib import Path
import shutil
import subprocess

HERE = Path(__file__).parent
CRATES = [
    "aircraft_catalogue", "content_reader_abilities", "content_reader_defines", "content_reader_equipment_graphics", "content_reader_focus", "content_reader_gfx", "content_reader_key_names", "content_reader_layers",
    "content_reader_localisation", "content_reader_map", "content_reader_mesh", "content_reader_naval_combat_defines", "content_reader_naval_path", "content_reader_parser", "content_reader_raids", "content_reader_regions",
    "content_reader_script", "content_reader_settings", "content_reader_state_categories", "content_reader_unit_path", "dashboard_core", "dashboard_tables", "engine_executable", "platform", "replay_identity", "serde_json", "sha2",
]
KINDS = ["settings", "documents", "pure", "rest", "moves", "moves:vanilla-odd", "moves:campaign", "moves:campaign-odd", "content", "content:campaign",
    "sprites", "sprites:campaign", "sprites:unproven-mods", "sprites:unproven-5", "sprites:unproven-9", "aircraft", "aircraft:campaign", "aircraft:planes"]


def oracle(build, work):
    program = work / "oracle.exe"
    if program.exists() and all(program.stat().st_mtime > source.stat().st_mtime for source in HERE.glob("*.rs")):
        return program
    args = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    for name in CRATES:
        found = max(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
        args += ["--extern", f"{name}={found.as_posix()}"]
    (work / "args.txt").write_text("\n".join(args))
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(HERE / "oracle.rs"), f"@{work / 'args.txt'}", "-o", str(program)], check=True)
    return program


# A model of the game under a new name, one whose file is missing, one that no pool knows, a changed declaration of the
# game's own and names that only a pool holds.
MADE_MOD = {
    "descriptor.mod": 'name="Parity planes"\n',
    "gfx/entities/zz_parity.gfx": """objectTypes = {
    pdxmesh = { name = "PAR_mesh" file = "gfx/models/units/planes/ENG_plane_light.mesh" }
    pdxmesh = { name = "PAR_lost_mesh" file = "gfx/models/units/planes/PAR_lost.mesh" }
    pdxmesh = { name = "PAR_alone_mesh" file = "gfx/models/units/planes/ENG_plane_heavy.mesh" }
}
""",
    "gfx/entities/zz_parity.asset": """entity = { name = "PAR_plane_entity" pdxmesh = "PAR_mesh" state = { name = "idle" animation = "idle" } }
entity = { name = "PAR_lost_entity" pdxmesh = "PAR_lost_mesh" }
entity = { name = "PAR_nothing_entity" pdxmesh = "PAR_no_mesh_at_all" }
entity = { clone = "light_plane_entity" name = "PAR_clone_entity" }
entity = { name = "light_plane_entity" pdxmesh = "PAR_lost_mesh" }
entity = { name = "GER_small_plane_airframe_entity" pdxmesh = "PAR_mesh" }
""",
    "gfx/interface/equipmentdesigner/graphic_db/zz_parity.txt": """default = {
    small_plane_airframe = { pool = { weight = 2 models = { PAR_plane_entity PAR_lost_entity PAR_nothing_entity PAR_clone_entity PAR_unheard_entity PAR_alone_mesh } } }
}
GER = { small_plane_airframe_1 = { pool = { models = { PAR_plane_entity } } } }
""",
}


def made_stack(work):
    """The game without mods, and beside it an installed mod that is not switched on."""
    mod, user = work / "mods/planes", work / "stacks/planes"
    if user.exists():
        return
    for name, text in MADE_MOD.items():
        (mod / name).parent.mkdir(parents=True, exist_ok=True)
        (mod / name).write_text(text, encoding="utf-8", newline="\n")
    shutil.copytree(work / "stacks/vanilla", user)
    (user / "mod").mkdir()
    (user / "mod/planes.mod").write_text(f'name="Parity planes"\npath="{mod.resolve().as_posix()}"\n', encoding="utf-8")


def differences(ours, theirs, shown=6):
    count = lines = 0
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for lines, (x, y) in enumerate(itertools.zip_longest(a, b), 1):
            if x != y:
                count += 1
                if count <= shown:
                    parts = [(p, q) for p, q in itertools.zip_longest((x or "").split(" | "), (y or "").split(" | ")) if p != q]
                    print(f"  line {lines}: {(y or '').split(' | ')[0][:200]!r}")
                    for p, q in parts[:3]:
                        print(f"    blood {(p or '')[:400]!r}\n    rust  {(q or '')[:400]!r}")
    return count, lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("--rust", "--names", "--work"):
        parser.add_argument(name, type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--blood", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    rust = oracle(args.rust, args.work)
    if not (args.work / "stacks").exists():
        shutil.copytree(args.names / "stacks", args.work / "stacks")
    made_stack(args.work)
    # The app's own folders lie below the work folder, so that nothing here can touch the user's.
    environment = {**os.environ, "LOCALAPPDATA": str((args.work / "local").resolve()), "APPDATA": str((args.work / "config").resolve()), "BATTLEPLAN_CACHE": str((args.work / "local/cache").resolve())}
    if not (args.work / "settings.bin").exists():
        subprocess.run([rust, "inputs", args.work, args.game, args.work / "inputs.txt"], check=True, env=environment)
    failed = 0
    for kind in args.kinds or KINDS:
        name, _, stack = kind.partition(":")
        stack = stack or "vanilla"
        theirs, ours = args.work / f"{name}-{stack}.rust", args.work / f"{name}-{stack}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, name, args.work, args.game, theirs, stack], check=True, env=environment)
        if args.blood:
            run = subprocess.run([args.blood, name, args.work, args.game, ours, stack, args.names], env=environment)
            if run.returncode:
                print(f"{kind}: the Blood program ended with {run.returncode}")
                failed += 1
                continue
            count, lines = differences(ours, theirs)
            print(f"{kind}: {count} of {lines} lines differ")
            failed += count > 0
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
