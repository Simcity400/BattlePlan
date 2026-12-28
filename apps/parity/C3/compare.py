"""Compares unit C3 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same installation and shows where the first lines differ.

usage: compare.py --rust PROGRAM --work DIR --game GAME --user FOLDER [--made] [--pack PACK] [--blood PROGRAM] [--wrong] [KIND ...]
PROGRAM is oracle.rs built as an example of a crate of the reference checkout, or target/release/build of that checkout: then it is
compiled here. FOLDER holds dlc_load.json and the mods.
KIND: models provinces sounds texts scripts windows sprites shaders rest bare small, and with PACK, a recording's own game facts,
      recorded-HOW with the game and alone-HOW without it, HOW being one of exact build none unproven allunproven short damaged
All from scripts to rest need tables.txt and names-STACK.txt of unit C2's comparison in the work folder's `names`.

From blood/, with the Rust side from branch blood/C3-reference (19f46a0997 and oracle.rs as crates/content-reader-weather/examples/c3.rs):
  python tools/boat.py build --release -p content-reader-weather --example c3 --out DIR
  blood build parity_c3.main -o build/parity_c3.exe
  python apps/parity/C3/compare.py --rust DIR/c3.exe --work DIR --game GAME --user FOLDER --pack PACK --blood build/parity_c3.exe
  the same with --made: a mod made from the game's files that breaks 1,250 of them a little (every kind but small and the recorded ones)
  the same with --wrong-tree COPY: copies blood/ with every value of WRONG in it; built there, --wrong shows that each is found
Unit C1's comparison writes PACK. Both sides write one line for each thing.

BROKEN: the files that --made breaks, and how many of a hundred. None of them gives the key names of unit C2.
ALLOWED: lines that differ on purpose, ours and Rust's. Each has its entry in parity/C3.toml.
WRONG: wrong values, with the kind and the beginning of the lines that must show each.
RULES: more of them, which share their lines with one of WRONG or show in none. The unit's own tests must notice all of both lists.
"""
import argparse
from collections import Counter
import itertools
from pathlib import Path
import random
import re
import shutil
import subprocess

import small

HERE = Path(__file__).parent
CRATES = ["content_reader_parser", "content_reader_defines", "content_reader_division_names", "content_reader_gui", "content_reader_image", "content_reader_key_names", "content_reader_regions", "content_reader_script", "content_reader_scripted_localisation", "content_reader_states", "content_reader_wargoals", "content_reader_weather", "engine_executable", "content_reader_layers", "content_reader_localisation", "content_reader_map", "content_reader_mesh", "content_reader_sound", "sha2"]
PARTS = ["withheld", "languages", "asked", "scripts", "beside", "lazy", "rest", "climate", "sounds", "interface", "windows", "sprites", "shaders", "provinces", "models"]
RECORDED = [f"recorded-{how}" for how in ("exact", "build", "none", "unproven", "allunproven", "short", "damaged")] + [f"alone-{how}" for how in ("exact", "none", "unproven", "damaged")]
KINDS = ["models", "provinces", "sounds", "texts", "scripts", "windows", "sprites", "shaders", "rest", "bare", "small"]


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
SMALL = 300
ALLOWED = {
    'look adds made_window GFX_made ["made_window is declared 2 times (interface/made.gui, interface/zz_more.gui); the native registry selects the kept declaration."] | Some("GFX_made")\n':
        'look adds made_window GFX_wide [] | Some("GFX_made")\n',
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


WRONG = [
    ("sound/sound.blood", "volume: 1.0, priority: 1.0, source: path.clone()", "volume: 0.9, priority: 1.0, source: path.clone()", "sounds", "sound "),
    ("sound/combat_sounds.blood", "count >= combat_sound.min.to_u64()", "count > combat_sound.min.to_u64()", "sounds", "battle "),
    ("sound/music.blood", "value.is_finite() { volume = value }", "value.is_finite() { volume = -value }", "scripts", "track "),
    ("map/positions.blood", "small: word + 5 <= size.len()", "small: word + 6 <= size.len()", "provinces", "weatherpositions.txt piece"),
    ("map/railways.blood", "if provinces.len() >= 2 {", "if provinces.len() >= 3 {", "scripts", "railways "),
    ("map/animation.blood", "let last = animation.samples.saturating_sub(1)", "let last = animation.samples.saturating_sub(2)", "models", "gfx/"),
    ("map/adjacency_rules.blood", "made.permissions[3] = ", "made.permissions[2] = ", "scripts", "rule "),
    ("map/states.blood", "impassable: false, manpower: .None", "impassable: true, manpower: .None", "scripts", "state "),
    ("map/descriptors.blood", 'pub const DEFAULT_STATE: str = "idle"', 'pub const DEFAULT_STATE: str = "move"', "scripts", "entity "),
    ("texts/localisation.blood", "wrapping_abs(whole) < 1000", "wrapping_abs(whole) <= 1000", "texts", "format "),
    ("texts/wargoals.blood", ".wrapping_add(100_000) }", ".wrapping_add(100_001) }", "scripts", "war goal "),
    ("texts/division_names.blood", "if ordered && order == 0 {", "if ordered && order <= 0 {", "scripts", "names "),
    ("texts/scripted_localisation.blood", ".to_i64() * 100_000", ".to_i64() * 200_000", "scripts", "scripted "),
    ("weather/weather.blood", "range[0] <= value && value < range[1]", "range[0] <= value && value <= range[1]", "rest", "weather at "),
    ("weather/temperature.blood", "settings.change_smoothing = value }", "settings.change_smoothing = value + 1 }", "rest", "temperature "),
    ("map/states.blood", "if resources.tokens.contains(token) {", "if token.is_rejected() { return .Null }\n    if resources.tokens.contains(token) {", "small", "state note Misread Some(NonStrategicResource)"),
    ("map/terrain_images.blood", "let bytes = layers.read(path)?\n    content.image.decode_indexed_bmp(bytes) catch", "content.image.decode_indexed_bmp(layers.read(path)?) catch", "small", "cities !NotFound"),
    ("weather/weather.blood", "let items = read_weather(layers)?\n    let names = effect_names(items) catch", "let names = effect_names(read_weather(layers)?) catch", "small", "weather effects !NotFound"),
    ("weather/temperature.blood", "let definitions = layers.read(path)?\n    let rows = content.map.definition_rows(definitions) catch", "let rows = content.map.definition_rows(layers.read(path)?) catch", "small", "temperature !NotFound"),
    ("sound/music.blood", 'settings.txt")? else { return .None }', 'settings.txt")? else { return .Some([]) }', "rest", "stations without a file "),
    ("gui/elements.blood", "fade_time: 1000,", "fade_time: 1001,", "windows", "windows "),
    ("gui/inherit.blood", "[.MaxResolution { less: 0 }, .MaxResolution { less: 0 }]", "[.MaxResolution { less: 0 }, .MaxResolution { less: 1 }]", "windows", "piece "),
    ("gui/windows.blood", "(name, fields.frame)", "(name, fields.frame + 1)", "windows", "frame "),
    ("gui/sprites.blood", "Plain { texture: [], frames: 1,", "Plain { texture: [], frames: 2,", "sprites", "file "),
    ("gui/fonts.blood", "height: if id == 0x20 {", "height: if id == 0x21 {", "sprites", "font "),
    ("gui/resources.blood", "plain.frames >= 0 &&", "plain.frames > 1 &&", "sprites", "registry "),
    ("gui/pdxshader.blood", "fill_mode: 2, cull_mode: 2,", "fill_mode: 2, cull_mode: 3,", "shaders", "program "),
    ("gui/program.blood", "if count == 0 {", "if count <= 1 {", "shaders", "program "),
    ("gui/flags.blood", "(name + 20).to_u64()", "(name + 19).to_u64()", "shaders", "flag "),
    ("gui/train_gfx.blood", "wagon.length = own }", "wagon.length = own + 0.5 }", "shaders", "wagon "),
    ("gui/native.blood", "    let paths = interface_files(layers)?\n    if layers.open_request(LOAD_SCREEN)? is .Some(bytes) { files.push((LOAD_SCREEN, context.read(layers.words(), bytes))) }\n    read_into(", "    if layers.open_request(LOAD_SCREEN)? is .Some(bytes) { files.push((LOAD_SCREEN, context.read(layers.words(), bytes))) }\n    let paths = interface_files(layers)?\n    read_into(", "recorded-build", "windows !"),
    ("gui/sprites.blood", '    let listed = layers.listed("interface/", ".gfx")?\n    for path in BOOTSTRAP', '    let _ = layers.has(BOOTSTRAP[0])?\n    let listed = layers.listed("interface/", ".gfx")?\n    for path in BOOTSTRAP', "recorded-build", "sprites !"),
    ("gui/resources.blood", "            .Missing => .None\n", "            .Missing => (try layers.read_uncovered(path)).ok()\n", "recorded-exact", "told "),
    ("gui/native.blood", "5 => .LowerLeft, 6 => .UpperRight, _ => .Up", "5 => .LowerLeft, _ => .Up", "rest", "grid format "),
    ("texts/scripted_localisation.blood", "if names.files[at].unreadable { return .None }", "if names.files[at].unreadable { continue }", "alone-damaged", "lazy "),
    ("texts/files.blood", "c == 0xa0 || c == 0x2007 || c == 0x202f }", "c == 0xa0 || c == 0x2007 }", "texts", "space "),
    ("map/adjacencies.blood", "fields.bytes[at] != 0xff { .Some", "fields.bytes[at] != 0xfe { .Some", "provinces", "adjacencies.csv"),
    ("map/cities.blood", "city_group.buildings[at].distance <= distance", "city_group.buildings[at].distance < distance", "rest", "building "),
    ("map/ambient.blood", "always_queued: out.always_visible }", "always_queued: false }", "scripts", "ambient "),
    ("map/map.blood", "rgb, kind: .Land, continent: 0 })", "rgb, kind: .Land, continent: 1 })", "small", "map "),
    ("map/regions.blood", "if values.len() != 2 { continue }", "if values.len() < 2 { continue }", "small", "year 2 "),
    ("weather/weather.blood", "let once = !state.looping || event.trigger_once", "let once = true", "small", "effect "),
]
RULES = [
    ("gui/native.blood", "bool { element.kind is .Window | .Scrollbar }", "bool { element.kind is .Window }"),
    ("gui/spill.blood", "if offset + 4 > end.size {", "if offset + 8 > end.size {"),
    ("gui/resources.blood", "is not mounted ($reason)", "is not here ($reason)"),
    ("map/bitmap.blood", "if bits == 1 { (row + 3) >> 3 } else", "if bits == 1 { (row + 7) >> 3 } else"),
    ("map/lines.blood", "if error * 2 >= dx {", "if error * 2 > dx {"),
    ("map/mesh.blood", "values[0].to_u8() != 255 { parent", "values[0].to_u8() != 254 { parent"),
    ("map/movement.blood", ".Lake => if coastal { 10 } else { 2 }", ".Lake => if coastal { 2 } else { 2 }"),
    ("map/province_geometry.blood", "if input < 10_001 {", "if input < 10_000_001 {"),
    ("map/province_graph.blood", "if heap[parent].0 < heap[index].0 { return }", "if heap[parent].0 <= heap[index].0 { return }"),
    ("map/raster.blood", "                    met.meet(at.id, at.north_east)\n", ""),
    ("map/raster.blood", "at.north_east != 0 && at.id != at.east", "at.north_east != 0 && at.id == at.east"),
    ("map/railways.blood", "if repeated > MOST_REPEATED {", "if repeated > 2 * MOST_REPEATED {"),
    ("map/roster.blood", "is .Some(stored) && version < stored.version", "is .Some(stored) && version <= stored.version"),
    ("map/scripted_map_modes.blood", "is .Some(at) { modes.modes[at] = mode } else", "is .Some(_) { modes.modes.push(mode) } else"),
    ("map/strategic_locations.blood", "content.parser.same_word(name, building)", "std.bytes.of_str(building) == name"),
    ("texts/files.blood", "the text $key is withheld: $name defines it, and $why", "the text $key is withheld: $name has it, and $why"),
    ("texts/files.blood", "if plain && !keep { return \"\" }", "if !keep { return \"\" }"),
    ("texts/division_names.blood", "fail .NoFallback", "fail .NoGroup"),
    ("layers/reading.blood", "read_known(layers, hit.path, true, .Some(hit.clone()))?", "read_told(layers, request, true)?"),
]


def wrong_tree(copy):
    """A copy of blood/ with every wrong value of WRONG in it."""
    whole = HERE.parents[2]
    shutil.copytree(whole, copy, ignore=lambda folder, names: {name for name in names if name in (".blood", "__pycache__") or name == "build" and Path(folder) == whole})
    for file, right, bad, _, _ in WRONG:
        path = copy / "pkg/content" / file
        text = path.read_text(encoding="utf-8")
        assert text.count(right) == 1, f"{file} no longer holds {right!r} once"
        path.write_text(text.replace(right, bad), encoding="utf-8", newline="\n")


def found_wrong(stack, work, ended):
    """Whether the answers of a program from `wrong_tree` differ where they must. One that ended early in a kind shows nothing there."""
    missed = 0
    for file, _, bad, kind, start in WRONG:
        sides = [(work / f"{stack}-{kind}.{side}").read_text(encoding="utf-8", errors="surrogateescape").split("\n") for side in ("rust", "blood")]
        lines = [Counter(line for line in side if line.startswith(start)) for side in sides]
        count = ((lines[0] - lines[1]) + (lines[1] - lines[0])).total()
        missed += count == 0 or kind in ended
        print(f"{'MISSED' if not count or kind in ended else 'found '} {file}: {bad.strip()!r}, {count} other lines beside {lines[0].total()} {start!r} of {kind}")
    return missed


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
    if build.is_file():
        return build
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


def read_by_name(lines):
    """Rust's answers on texts without what it says of files that the game never opens: the game takes a text file by the language in its path (C3.toml)."""
    head, told = None, []
    for line in itertools.chain(lines, [None]):
        said = re.match(r"(logged|refused|duplicate) (.*)", line or "", re.S)
        if head and said:
            paths = re.findall(r"localisation/.*?\.yml", said[2], re.I)
            if all(path.lower() == "localisation/languages.yml" or path.endswith(".yml") and f"l_{head[0]}" in path[13:] for path in paths):
                told.append((said[1], line))
            continue
        if head:
            yield f"language {head[0]} {head[1]} " + " ".join(str(sum(kind == own for own, _ in told)) for kind in ("logged", "refused", "duplicate")) + "\n"
            yield from (own for _, own in told)
        found = re.fullmatch(r"language (\w+) (\d+) \d+ \d+ \d+\n", line or "")
        head, told = found and found.groups(), []
        if line is not None and not head:
            yield line


def differences(ours, theirs, shown=6, texts=False):
    count = lines = allowed = 0
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for x, y in itertools.zip_longest(a, read_by_name(b) if texts else b):
            lines += 1
            if x is not None and ALLOWED.get(x) == y:
                allowed += 1
            elif x != y:
                count += 1
                if count <= shown:
                    print(f"  line {lines}\n    blood {(x or '(nothing)')[:300]!r}\n    rust  {(y or '(nothing)')[:300]!r}")
    return count, lines, allowed


def asked_for(kind, game, user, work, out, pack, parts):
    if "-" not in kind:
        return [kind, game, user, work, out]
    return ["recorded", game, user, work, out, kind.removeprefix("recorded-"), pack, ",".join(parts)]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--user", required=True)
    parser.add_argument("--made", action="store_true", help="a mod that breaks many files instead of FOLDER's mods")
    parser.add_argument("--pack", type=Path, help="the game facts that a recording carries, for the kinds recorded-HOW and alone-HOW")
    parser.add_argument("--parts", nargs="+", default=PARTS, help="only these parts of those kinds")
    parser.add_argument("--blood", type=Path)
    parser.add_argument("--wrong-tree", type=Path, help="only copy blood/ there with a wrong value in every file of WRONG")
    parser.add_argument("--wrong", action="store_true", help="--blood was built from such a copy: every value must be found")
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    if args.wrong_tree:
        return wrong_tree(args.wrong_tree)
    args.work.mkdir(parents=True, exist_ok=True)
    if args.made:
        args.user = made(Path(args.game), Path(args.user), args.work)
        for name in ("names", "units"):
            shutil.copy(args.work / f"names/{name}-vanilla.txt", args.work / f"names/{name}-made.txt")
    if "small" in (args.kinds or KINDS):
        small.games(Path(args.game), args.work / "small", broken, SMALL)
    rust, user, stack = oracle(args.rust, args.work), Path(args.user).as_posix(), Path(args.user).name
    failed, ended = 0, set()
    for kind in args.kinds or KINDS + RECORDED * bool(args.pack):
        theirs, ours = args.work / f"{stack}-{kind}.rust", args.work / f"{stack}-{kind}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, *asked_for(kind, args.game, user, args.work, theirs, args.pack, args.parts)], check=True)
        if not args.blood:
            continue
        ours.write_bytes(b"")
        run = subprocess.run([args.blood, *asked_for(kind, args.game, user, args.work, ours, args.pack, args.parts)])
        if run.returncode:
            print(f"{stack} {kind}: the Blood program ended with {run.returncode}")
            ended.add(kind)
            failed += 1
            continue
        count, lines, allowed = differences(ours, theirs, texts=kind == "texts")
        print(f"{stack} {kind}: {count} of {lines} lines differ" + (f", {allowed} beside them on purpose" if allowed else ""))
        failed += count > 0 or lines == 0
    raise SystemExit(1 if (found_wrong(stack, args.work, ended) if args.wrong else failed) else 0)


if __name__ == "__main__":
    main()
