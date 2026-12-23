"""Compares unit C5 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --names DIR --work DIR --game GAME [--blood PROGRAM [--wrong]] [KIND[:STACK] ...]
       compare.py --wrong-tree COPY: copies blood/ to COPY with a wrong value in each file of the unit. --wrong says
       which of them the answers of the program built there show.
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
import random
import shutil
import subprocess

HERE = Path(__file__).parent
CRATES = [
    "aircraft_catalogue", "content_reader_abilities", "content_reader_defines", "content_reader_equipment_graphics", "content_reader_focus", "content_reader_gfx", "content_reader_key_names", "content_reader_layers",
    "content_reader_localisation", "content_reader_map", "content_reader_mesh", "content_reader_naval_combat_defines", "content_reader_naval_path", "content_reader_parser", "content_reader_raids", "content_reader_regions",
    "content_reader_script", "content_reader_settings", "content_reader_state_categories", "content_reader_unit_path", "dashboard_core", "dashboard_tables", "engine_executable", "platform", "replay_data", "replay_identity", "serde_json", "sha2",
]
KINDS = ["settings", "documents", "pure", "rest", "moves", "moves:vanilla-odd", "moves:campaign", "moves:campaign-odd", "content", "content:campaign",
    "sprites", "sprites:campaign", "sprites:unproven-mods", "sprites:unproven-5", "sprites:unproven-9", "aircraft", "aircraft:campaign", "aircraft:planes"]
KINDS += [f"{kind}:broken-{seed}" for kind, seeds in (("content", range(1, 7)), ("sprites", range(1, 4)), ("aircraft", range(1, 3))) for seed in seeds]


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


# What the made-up mods of the stacks `broken-N` break a little: the files, and how many of a hundred. None of them gives
# names that scripts are read with.
BROKEN = {
    "common/national_focus/*.txt": 25, "common/continuous_focus/*.txt": 60, "common/raids/**/*.txt": 60, "common/abilities/*.txt": 60, "common/state_category/*.txt": 60,
    "common/units/names*/*.txt": 40, "gfx/interface/equipmentdesigner/graphic_db/*.txt": 60, "keybinds/*.txt": 60, "interface/**/*.gfx": 40, "gfx/entities/*planes*": 60,
}
MARKS = [b"{", b"}", b"=", b'"', b"#", b"\n", b" ", b"-1", b"0.5", b"@x", b"yes", b"\xff", b"abc", b"} }", b'name = "a"', b"\0"]


def broken(text, chance):
    text = bytearray(text)
    for _ in range(chance.randint(1, 4)):
        at = chance.randint(0, len(text))
        text[at:at + chance.choice([0, 0, 1, 3, 12])] = chance.choice(MARKS)
    return bytes(text)


def broken_stack(work, game, seed):
    """The game with a mod that breaks many files a little; what is broken where depends only on the game's files.

    The Rust app reads a pool file without `@` and `$` by a shortcut that takes a broken one otherwise than its own reader of
    the game's language does (a zero byte for a blank, a key without an operator for nothing). The comment at the end of
    such a file sends it to that reader."""
    mod, user, chance = work / f"mods/broken-{seed}", work / f"stacks/broken-{seed}", random.Random(seed)
    if user.exists():
        return
    for pattern, share in BROKEN.items():
        for path in sorted(Path(game).glob(pattern)):
            if chance.randrange(100) < share:
                into = mod / path.relative_to(game)
                into.parent.mkdir(parents=True, exist_ok=True)
                into.write_bytes(broken(path.read_bytes(), chance) + (b"\n# $\n" if "graphic_db" in pattern else b""))
    shutil.copytree(work / "stacks/vanilla", user)
    (user / "mod").mkdir()
    (user / "mod/broken.mod").write_text(f'name="Broken"\npath="{mod.resolve().as_posix()}"\n', encoding="utf-8")
    (user / "dlc_load.json").write_text('{"enabled_mods":["mod/broken.mod"],"disabled_dlcs":[]}')


# One wrong value for each file of the unit that has something to get wrong: the kind, how the lines begin that must show
# it, and the part between two ` | ` that must.
WRONG = [
    ("units/unit_path.blood", "return graph.land_masses[at] }", "return graph.land_masses[at] + 1 }", "moves:vanilla-odd", "place", None),
    ("units/invasion.blood", ".wrapping_mul(125_000) / 100_000", ".wrapping_mul(999_000) / 100_000", "moves:vanilla-odd", "landing", None),
    ("units/counter.blood", "request.local_option && !request.strategic", "request.local_option && request.strategic", "moves:vanilla-odd", "route", None),
    ("units/selected.blood", "root.to_i64().wrapping_mul(100_000)", "root.to_i64().wrapping_mul(100_001)", "moves:vanilla-odd", "selected", None),
    ("units/area.blood", "    200_000\n", "    100_000\n", "moves:vanilla-odd", "selected", None),
    ("units/transport.blood", "whole.wrapping_add(1).to_i32()", "whole.wrapping_add(2).to_i32()", "moves:vanilla-odd", "message", None),
    ("units/cursor.blood", "if owner_raw.to_i32() > 0 { return .FriendlyMove }", "if owner_raw.to_i32() < 0 { return .FriendlyMove }", "moves:vanilla-odd", "pointer", None),
    ("units/naval_path.blood", "UNREACHED: i64 = 6_553_500_000", "UNREACHED: i64 = 6_553_500_001", "moves:vanilla-odd", "far", None),
    ("units/abilities.blood", "{ key, attack: 0, defence: 0,", "{ key, attack: 1, defence: 0,", "content", "ability ", 3),
    ("units/state_categories.blood", "if found is .None {", "if found is .None || name.len() == 4 {", "content", "category ", None),
    ("graphics/equipment_graphics.blood", "Pool { id, weight: 100_000,", "Pool { id, weight: 100_001,", "content", "models ", None),
    ("graphics/limits.blood", ".All => all_hold(", ".All => any_holds(", "content", "models ", None),
    ("graphics/aircraft.blood", "entity registration diagnostics: ", "entity registration diagnostic: ", "aircraft", "recorded warning", None),
    ("graphics/gfx.blood", "interface/*.gfx declares no sprite ", "interface/*.gfx declares not sprite ", "sprites", "none", 3),
    ("graphics/context.blood", "if coastal.contains(province) { break }", "if coastal.contains(province) { continue }", "content", "continent ", None),
    ("focus/focus.blood", "definition.icons.cases.len() > 0 && ", "definition.icons.cases.len() > 1 && ", "content", "focus ", 4),
    ("raids/raids.blood", "start_offset_raw: 0, scale_raw: 100_000", "start_offset_raw: 1, scale_raw: 100_000", "content", "raid ", 8),
    ("raids/reader.blood", 'if word == "min" || word == "max" { return .One }', 'if word == "min" { return .One }', "content", "raid ", 6),
    ("raids/tooltips.blood", "weight: 0, reference: 100_000,", "weight: 0, reference: 100_001,", "content", "raid ", 11),
    ("raids/names.blood", "resolve_any(key, order, ordered)", "resolve_any(key, order, !ordered)", "content", "name ", None),
    ("settings/keys.blood", "if place == 2 { 0 } else { 1 }", "if place == 2 { 1 } else { 0 }", "settings", "keys", None),
    ("settings/settings.blood", "GUI_SCALE_MIN: f32 = 0.5f32", "GUI_SCALE_MIN: f32 = 0.6f32", "settings", "display", None),
    ("settings/map_display.blood", 'if quality > 2 { fail content.Refused { why: "Invalid texture quality" } }', 'if quality > 3 { fail content.Refused { why: "Invalid texture quality" } }', "documents", "open", None),
    ("settings/map_settings.blood", "for count in [1u32, 2, 4, 8]", "for count in [1u32, 2, 4]", "rest", "samples", None),
    ("settings/option_defaults.blood", "ALLIED_PLANS: bool = false", "ALLIED_PLANS: bool = true", "settings", "options", None),
    ("settings/constructed.blood", "CORNER_SCROLLING: bool = true", "CORNER_SCROLLING: bool = false", "settings", "file", None),
    ("settings/findings.blood", ".Logged => .Logged", ".Logged => .Warning", "rest", "finding", None),
    ("settings/protocol.blood", "ns.unsigned_abs()", "(ns + 1).unsigned_abs()", "rest", "revision", None),
    ("settings/config.blood", "not a full Windows path", "not a Windows path", "rest", "chosen", None),
    ("settings/keybinds.blood", "if text.len() > 0 { keys.push(", "if text.len() > 1 { keys.push(", "content", "layered binds", None),
    ("tables/tables.blood", "|| hour < end_hour", "|| hour <= end_hour", "rest", "ongoing", None),
    ("tables/state_resources.blood", "if !named && own.count == 0", "if own.count == 0", "pure", "grants", None),
    ("tables/naval_combat_defines.blood", "std.num.max(value, 1_000)", "std.num.max(value, 100_000)", "content", "sea", None),
    ("tables/province_area.blood", "    counted.finish()?\n", "    let areas = counted.finish()?\n    areas[7] += 1\n    areas\n", "content", "areas", None),
    ("tables/table_access.blood", "names several content keys: ", "names many content keys: ", "pure", "key", None),
    ("aircraft/aircraft.blood", "if game.text.trim(plain).len() == 0", "if game.text.trim(plain).len() <= 7", "aircraft", "recorded entry", 3),
    ("aircraft/model.blood", "if of_it > 0 { refusals.push(", "if of_it > 1 { refusals.push(", "pure", "page", None),
]


def wrong_tree(copy):
    """A copy of blood/ with every wrong value of WRONG in it."""
    whole = HERE.parents[2]
    shutil.copytree(whole, copy, ignore=lambda folder, names: {name for name in names if name in (".blood", "__pycache__") or name == "build" and Path(folder) == whole})
    for file, right, bad, *_ in WRONG:
        path = copy / "pkg/content" / file
        text = path.read_text(encoding="utf-8")
        assert text.count(right) == 1, f"{file} no longer holds {right!r} once"
        path.write_text(text.replace(right, bad), encoding="utf-8", newline="\n")


def found_wrong(work):
    """How many wrong values the answers of a program from `wrong_tree` don't show."""
    missed = 0
    for file, _, bad, kind, start, part in WRONG:
        name, _, stack = kind.partition(":")
        sides = [(work / f"{name}-{stack or 'vanilla'}.{side}").read_text(encoding="utf-8", errors="surrogateescape").split("\n") for side in ("rust", "blood")]
        shown = [(theirs.split(" | "), ours.split(" | ")) for theirs, ours in zip(*sides) if theirs.lstrip("0123456789 ").startswith(start)]
        count = sum(theirs != ours if part is None else theirs[part:part + 1] != ours[part:part + 1] for theirs, ours in shown)
        missed += count == 0
        print(f"{'found ' if count else 'MISSED'} {file}: {bad.strip()!r}, {count} of {len(shown)} lines {start!r} of {kind}")
    return missed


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
    for name in ("--rust", "--names", "--work", "--wrong-tree"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--game")
    parser.add_argument("--wrong", action="store_true")
    parser.add_argument("--blood", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    if args.wrong_tree:
        return wrong_tree(args.wrong_tree)
    args.work.mkdir(parents=True, exist_ok=True)
    rust = oracle(args.rust, args.work)
    if not (args.work / "stacks").exists():
        shutil.copytree(args.names / "stacks", args.work / "stacks")
    made_stack(args.work)
    for seed in range(1, 7):
        broken_stack(args.work, args.game, seed)
    # The app's own folders lie below the work folder, so that nothing here can touch the user's.
    environment = {**os.environ, "LOCALAPPDATA": str((args.work / "local").resolve()), "APPDATA": str((args.work / "config").resolve()), "BATTLEPLAN_CACHE": str((args.work / "local/cache").resolve())}
    if not (args.work / "settings.bin").exists():
        subprocess.run([rust, "inputs", args.work, args.game, args.work / "inputs.txt"], check=True, env=environment)
    failed = 0
    for kind in args.kinds or ({kind: None for _, _, _, kind, _, _ in WRONG} if args.wrong else KINDS):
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
            count, lines = differences(ours, theirs, 0 if args.wrong else 6)
            print(f"{kind}: {count} of {lines} lines differ")
            failed += count > 0
    if args.wrong:
        failed = found_wrong(args.work)
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
