"""Small made-up games for the kind `small` of compare.py: a map of 24 provinces, together with a few short files of the
real game. In each of them something else is missing, empty or damaged, so that every reader meets every way to fail.
Below `shown` lie visual mods for the first of them, with files that are whole, damaged or taken from another place."""
from pathlib import Path
import os
import random
import re
import struct

WIDTH, HEIGHT, SIDE = 48, 32, 8
COLUMNS = WIDTH // SIDE
COUNT = COLUMNS * (HEIGHT // SIDE)
SEA, LAKE = range(1, COLUMNS + 1), 10
KEYS = {
    "definitions": "definition.csv", "provinces": "provinces.bmp", "positions": "positions.txt", "terrain": "terrain.bmp", "rivers": "rivers.bmp",
    "heightmap": "heightmap.bmp", "tree_definition": "trees.bmp", "continent": "continent.txt", "adjacency_rules": "adjacency_rules.txt",
    "adjacencies": "adjacencies.csv", "ambient_object": "ambient_object.txt", "seasons": "seasons.txt",
}
RULE = """adjacency_rule = { name = "MADE_CANAL" contested = { army = no navy = no submarine = no trade = no } enemy = { army = no navy = no submarine = yes trade = no }
friend = { army = yes navy = yes submarine = yes trade = yes } neutral = { army = no navy = yes submarine = yes trade = yes }
required_provinces = { 7 13 } is_disabled = { has_war = no tooltip = made_blocked } icon = 3 offset = { 1 2 3.5 } }
"""
STATES = {
    1: ("name = \"STATE_1\" manpower = 100 state_category = town resources = { oil = 8 steel = 2 nothing = 1 }", (7, 8, 9, 13), "owner = GER victory_points = { 7 5 } buildings = { infrastructure = 2 7 = { naval_base = 3 } } 1939.1.1 = { buildings = { infrastructure = 3 } }"),
    2: ("name = \"STATE_2\" manpower = 7 state_category = rural impassable = yes", (11, 12, 17, 18), "owner = FRA victory_points = { 7 }"),
    3: ("name = \"STATE_3\" manpower = many", (19, 20, 21, 22, 23, 24, 99), "add_core_of = FRA buildings = { bunker = { level = 2 allowed = { always = no } } }"),
}
AREAS = {1: tuple(SEA), 2: (7, 8, 9, 10, 11, 12, 13, 14, 15), 3: (16, 17, 18, 19, 20, 21, 22, 23, 24)}
# The files of the real game that are taken along: how many of each, the shortest first, and how long they may be.
TAKEN = [
    ("common/defines/*.lua", 9, 10 ** 6), ("common/weather.txt", 1, 10 ** 5), ("common/terrain/*.txt", 1, 10 ** 5), ("common/wargoals/*.txt", 1, 10 ** 5),
    ("common/autonomous_states/*.txt", 3, 3000), ("common/strategic_locations/*.txt", 1, 10 ** 5), ("common/scripted_localisation/*.txt", 2, 9000),
    ("common/units/names_divisions/*.txt", 2, 9000), ("common/units/names_railway_guns/*.txt", 1, 9000), ("common/units/codenames_operatives/*.txt", 1, 9000),
    ("common/graphicalculturetype.txt", 1, 10 ** 5), ("gfx/train_gfx_database/*.txt", 1, 10 ** 5), ("gfx/entities/weather_entities.asset", 1, 10 ** 5),
    ("gfx/entities/particles.gfx", 1, 10 ** 5), ("gfx/particles/environment/rain*.asset", 4, 20000), ("gfx/particles/environment/snow*.asset", 4, 20000),
    ("gfx/particles/**/*.gfx", 1, 9000), ("gfx/particles/**/*.asset", 6, 20000), ("gfx/models/**/*.gfx", 2, 4000), ("gfx/models/**/*.asset", 2, 4000),
    ("gfx/FX/*.shader", 4, 5000), ("gfx/FX/*.fxh", 9, 5000), ("interface/*.gfx", 3, 4000), ("interface/*.gui", 4, 4000), ("gfx/fonts/*.fnt", 1, 30000),
    ("localisation/languages.yml", 1, 10 ** 5), ("localisation/english/*.yml", 1, 5000), ("music/*.asset", 1, 10 ** 5), ("music/*.txt", 1, 10 ** 5),
    ("sound/falloff.asset", 1, 10 ** 5), ("sound/compressor.asset", 1, 10 ** 5), ("sound/category.asset", 1, 10 ** 5), ("sound/pistol_sounds.asset", 1, 10 ** 5),
]
RAIN = "gfx/entities/weather_entities.asset"
VERSIONS = b'''
entity = { name = "made_twice" version = 1 scale = 2 }
entity = { name = "made_twice" version = 1 scale = 3 }
entity = { name = "made_twice" scale = 4 }
'''
AGAIN = 'guiTypes = { containerWindowType = { name = "made_window" buttonType = { name = "made_button" quadTextureSprite = "GFX_made" } } }\n'
# Visual mods that declare a window again: in a file of their own, there after emptying the game's, in the game's, or one the game has not.
LOOKS = {
    "adds": {"interface/zz_more.gui": AGAIN},
    "moves": {"interface/made.gui": "guiTypes = { }\n", "interface/zz_more.gui": AGAIN},
    "over": {"interface/made.gui": AGAIN},
    "new": {"interface/zz_new.gui": AGAIN.replace("made_window", "new_window")},
}
REFUSED = b'\nbitmapfonts = { textcolors = { \xe9 = { 1 2 3 } } }\n'
WORDS = [b"-1", b"1oil", b"-x", b'""', b"no", b"yes", b"{", b"}", b"= {", b"=", b"@x", b"99999999999", b"0.0", b"-0.0", b"1e9", b"NaN", b"255", b"\xff", b"map/nothing_here.bmp"]


def picture(bits, width, height, at):
    """A bitmap whose pixel is `at(x, y)`: three bytes, or one with a palette."""
    row, palette = (width * bits // 8 + 3) & ~3, b"" if bits == 24 else bytes(x for n in range(256) for x in (n, n, n, 0))
    start = 54 + len(palette)
    head = struct.pack("<2sIHHIIiiHHIIiiII", b"BM", start + row * height, 0, 0, start, 40, width, height, 1, bits, 0, row * height, 0, 0, len(palette) // 4, 0)
    return head + palette + b"".join(b"".join(at(x, y) for x in range(width)).ljust(row, b"\0") for y in range(height))


def bits(width, height, at):
    """A bitmap with one bit a pixel, eight of them from `at(byte, y)`."""
    row = (width + 31) // 32 * 4
    head = struct.pack("<2sIHHIIiiHHIIiiII", b"BM", 62 + row * height, 0, 0, 62, 40, width, height, 1, 1, 0, row * height, 0, 0, 2, 0)
    return head + bytes((0, 0, 0, 0, 255, 255, 255, 0)) + bytes(at(x, y) % 256 for y in range(height) for x in range(row))


def province(x, y):
    return 1 + (HEIGHT - 1 - y) // SIDE * COLUMNS + x // SIDE


def colour(number):
    return bytes([number * 9 % 256, 255 - number * 3, number])


def flag(width, height, blue):
    """A picture of 32 bits a pixel, as the game's flags are."""
    return struct.pack("<BBB5xHHHHBB", 0, 0, 2, 0, 0, width, height, 32, 8) + bytes([blue, 60, 90, 255]) * (width * height)


def made_files():
    """The made-up half of a small game, all of it in order."""
    ground = {number: "ocean" if number in SEA else "lakes" if number == LAKE else ("plains", "forest", "hills", "desert", "urban")[number % 5] for number in range(1, COUNT + 1)}
    files = {
        "map/default.map": "".join(f'{key} = "{file}"\n' for key, file in KEYS.items()) + "tree = { 3 4 7 10 }\n",
        "map/definition.csv": "0;0;0;0;land;false;unknown;0\n" + "".join(
            f"{number};{colour(number)[2]};{colour(number)[1]};{colour(number)[0]};{'sea' if number in SEA else 'lake' if number == LAKE else 'land'};{'true' if number <= 2 * COLUMNS else 'false'};{ground[number]};{1 + number % 2}\n" for number in range(1, COUNT + 1)),
        "map/adjacencies.csv": "From;To;Type;Through;start_x;start_y;stop_x;stop_y;adjacency_rule_name;Comment\n7;9;impassable;-1;-1;-1;-1;-1;;none\n8;20;sea;3;-1;-1;-1;-1;MADE_CANAL;strait\n1;5;sea;2;3;4;30;5;;two\n-1;-1;;-1;-1;-1;-1;-1;-1\n",
        "map/adjacency_rules.txt": RULE,
        "map/continent.txt": "continents = { made_west made_east }\n",
        "map/cities.txt": 'types_source = "map/cities.bmp" pixel_step_x = 2 pixel_step_y = 2 city_group = { color_index = 15 density = 0.9 building = { distance = 1 mesh = { "made_house" "made_tower" } } building = { distance = 3 mesh = { "made_hut" } } } city_group = { color_index = 0 density = 0.1 }\n',
        "map/railways.txt": "1 3 7 8 9 \n2 2 13 14 \n3 4 19 20 21 22 \n",
        "map/ambient_object.txt": 'type={ type="made_wind" use_animation=no always_visible=yes object={ name="made_one" position={ 1.5 2 3 } rotation={ 0 0 0 } } } type={ type="made_water" scale=10.0 object={ name="made_two" position={ 4 10 5 } rotation={ 0 1 0 } } }\n',
        "map/unitstacks.txt": "7;0;4.00;9.85;10.00;0.00;0.30\n8;21;12.00;10.40;11.00;1.50;0.28\n",
        "map/buildings.txt": "1;arms_factory;4.00;11.63;12.00;0.45;0\n2;naval_base;40.00;10.05;20.00;3.47;6\n",
        "map/weatherpositions.txt": "1;4.24;9.90;12.49;small\n2;20.16;10.10;14.63;large\n",
        "common/resources/made.txt": "resources = { oil = { icon_frame = 1 cic = 0.125 convoys = 0.1 } steel = { icon_frame = 2 cic = 0.125 convoys = 0.1 } }\n",
        "common/map_modes/made.txt": "scripted_map_modes = { one = { top = { type = country color = { 0.1 0.2 0.3 } targets = { always = yes } thickness = yes } bottom = { type = state } far_text = country near_text = state update_daily = yes } }\n",
        "sound/combat_sounds/made.txt": "made_shots = { sound_effect = made_effect units = { infantry artillery } divisions_range = { 2 -1 } } made_roar = { sound_effect = made_other units = { armor } divisions_range = { 1 5 } }\n",
        "sound/made.asset": 'sound = { name = "made_shot" file = "shot.wav" volume = 0.5 } soundeffect = { name = "made_effect" sounds = { weighted_sound = { sound = "made_shot" weight = 3 } } volume = 0.8 max_audible = 2 }\n',
    }
    files["interface/made.gfx"] = """spriteTypes = { spriteType = { name = "GFX_made" texturefile = "gfx/interface/made.tga" noOfFrames = 2 }
spriteType = { name = "GFX_wide" texturefile = "gfx//interface\\made_wide.tga" } spriteType = { name = "GFX_none" texturefile = "gfx/interface/none.dds" } }
"""
    files["interface/made.gui"] = """guiTypes = { containerWindowType = { name = "made_window" size = { width = 100 height = 50 }
iconType = { name = "made_icon" spriteType = "GFX_made" } buttonType = { name = "made_button" quadTextureSprite = "GFX_wide" } } }
"""
    for number, (told, provinces, history) in STATES.items():
        files[f"history/states/{number}-Made.txt"] = f"state = {{ id = {number} {told} history = {{ {history} }} provinces = {{ {' '.join(map(str, provinces))} }} }}\n"
    for number, provinces in AREAS.items():
        weather = "".join(f"period = {{ between = {{ 0.{month} 27.{month} }} temperature = {{ {month - 6}.0 {month + 8}.0 }} no_phenomenon = 0.5 rain_light = 1.0 snow = 0.2 min_snow_level = 0.0 }} " for month in range(12))
        files[f"map/strategicregions/{number}-Made.txt"] = f"strategic_region = {{ id = {number} name = \"REGION_{number}\" provinces = {{ {' '.join(map(str, provinces))} }} weather = {{ {weather}}} }}\n"
    files = {path: text.encode() for path, text in files.items()}
    byte = lambda value: bytes([value % 256])
    files["map/provinces.bmp"] = picture(24, WIDTH, HEIGHT, lambda x, y: colour(province(x, y)))
    files["map/terrain.bmp"] = picture(8, WIDTH, HEIGHT, lambda x, y: byte(province(x, y) % 6))
    files["map/rivers.bmp"] = picture(8, WIDTH, HEIGHT, lambda x, y: byte(3 if x % 11 == 5 else 9 if y % 13 == 7 else 254))
    files["map/heightmap.bmp"] = picture(8, WIDTH, HEIGHT, lambda x, y: byte(90 + x + y))
    files["map/trees.bmp"] = picture(8, WIDTH // 2, HEIGHT // 2, lambda x, y: byte(x % 5))
    files["map/cities.bmp"] = picture(8, WIDTH, HEIGHT, lambda x, y: byte(15 if x % 7 == 0 else 0))
    files["gfx/interface/made.tga"], files["gfx/interface/made_wide.tga"] = flag(4, 4, 10), flag(16, 2, 200)
    files["map/world_normal.bmp"] = picture(24, WIDTH // 2, HEIGHT // 2, lambda x, y: bytes([255, 128 + x, 128 - y]))
    return files


def taken_files(game):
    """The short files of the real game, by path."""
    files = {}
    for pattern, count, longest in TAKEN:
        found = sorted((path.stat().st_size, path.relative_to(game).as_posix()) for path in game.glob(pattern))
        files.update({path: (game / path).read_bytes() for size, path in [own for own in found if 30 < own[0] <= longest][:count]})
    return files


def chosen(files):
    """What nobody would hit by chance: names that begin with a digit, files that name others which are not there."""
    state, weather, cities = files["history/states/1-Made.txt"], files["common/weather.txt"], files["map/cities.txt"]
    odd = {f"history/states/{number}-Made.txt": files[f"history/states/{number}-Made.txt"].replace(b"nothing = 1", b'1oil = 3 2oil = 4 -x = 5 "" = 6 OIL = 7') for number in STATES}
    cases = [
        {"common/resources/made.txt": files["common/resources/made.txt"].replace(b"steel", name)} | odd for name in (b"1oil", b"-x", b'""', b"steel")
    ]
    cases.append({"common/resources/made.txt": b"resources = { oil = { } steel = { modifier = { made_unread = { a = 1 } } } coal = { } }"} | odd)
    cases.append({"history/states/1-Made.txt": state + state.replace(b"id = 1", b"id = 0"), "history/states/2-Made.txt": state})
    cases += [{"map/cities.txt": cities.replace(b"map/cities.bmp", name)} for name in (b"map/nothing_here.bmp", b"map/cities.txt", b"map", b"", b"../cities.bmp")]
    for effects in (b"5", b"{ snow = 5 }", b"{ snow = { weather_effect = 5 } }", b"{ snow = { weather_effect = { entity = { a } } } }", b"{ snow = { weather_effect = { entity = nothing fading_entity = rain_entity } } }", b"{ }"):
        cases += [{"common/weather.txt": weather + b"\nweather_effects = " + effects}, {"common/weather.txt": b"weather_effects = " + effects}]
    for settings in (b"5", b"{ temperature = 5 }", b"{ temperature = { weather_very_hot = { 1 } } }", b"{ temperature = { weather_very_hot = 1 } }", b"{ snowing = { nothing = 1 } }", b"{ nothing = 1 }"):
        cases.append({"common/weather.txt": weather + b"\nsettings = " + settings})
    for modifiers in (b"5", b"{ temperature = 5 }", b"{ temperature = { terrain = 5 } }", b"{ temperature = { terrain = { type = unknown value = 2 } } }", b"{ temperature = { terrain = { type = plains value = x } } }"):
        cases.append({"common/weather.txt": weather + b"\nterrain_modifiers = " + modifiers})
    for key, file in KEYS.items():
        line = f'{key} = "{file}"\n'.encode()
        cases += [{"map/default.map": files["map/default.map"].replace(line, new)} for new in (b"", f'{key} = "nothing_here.txt"\n'.encode(), f"{key} = {{ a }}\n".encode())]
    cases.append({"interface/made.gfx": files["interface/made.gfx"] + REFUSED})
    cases += [{f"map/{name}.bmp": bits(width, HEIGHT, lambda x, y: 3 * x + y)} for name, width in (("terrain", 44), ("terrain", WIDTH), ("rivers", 44), ("provinces", 44), ("heightmap", 4))]
    lines = files["map/definition.csv"].splitlines(keepends=True)
    cases += [{"map/definition.csv": b"".join(lines[:-count])} for count in (1, 3)]
    rain = files[RAIN]
    late = rain.replace(b"time = 0 ", b"time = 0.5 ")
    cases += [{RAIN: changed} for changed in (late, late.replace(b"looping = no", b"looping = yes"), late.replace(b"looping = no", b"looping = yes").replace(b"keep_particle = yes", b"keep_particle = yes trigger_once = yes"), rain + VERSIONS)]
    cases.append({"map/strategicregions/2-Made.txt": files["map/strategicregions/2-Made.txt"].replace(b"{ 0.3 27.3 }", b"{ 0.3 27.3 1.4 }")})
    return cases


def damaged(text, chance, broken):
    """A few bytes written over, or a few words left out, doubled or changed for others."""
    if chance.randrange(2):
        return broken(text, chance)
    words = re.split(rb"([\s;]+)", text)
    for _ in range(chance.randint(1, 3)):
        at = chance.randrange(0, len(words), 2)
        words[at] = chance.choice([b"", words[at] + b" " + words[at], chance.choice(WORDS), words[chance.randrange(0, len(words), 2)]])
    return b"".join(words)


def visual_mods(files, into, broken, count):
    """Mods that lay some of the files of `interface` and `gfx` over the first game."""
    chance, art = random.Random(53), sorted(path for path in files if path.startswith(("gfx/", "interface/")))
    for at in range(count):
        folder, changed = into / f"{at:04}", chance.sample(art, chance.randint(1, 5))
        for path in changed:
            target, text = folder / "look" / path, files[path]
            how = chance.randrange(6)
            if how == 0:
                text = text[:len(text) // 2]
            elif how == 1:
                text = files[chance.choice(art)]
            elif how == 2 and path.endswith(".gfx"):
                text += REFUSED
            elif how > 2:
                text = damaged(text, chance, broken)
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(text)
        look(folder)
        (folder / "changed.txt").write_text("\n".join(changed) + "\n")
    (into / "list.txt").write_text("".join(f"{at:04}\n" for at in range(count)))


def look(folder):
    (folder / "user/mod").mkdir(parents=True)
    (folder / "user/mod/look.mod").write_text(f'name="Look"\nsupported_version="1.*"\npath="{(folder / "look").absolute().as_posix()}"\n')
    player(folder / "user")


def looks(into):
    for name, files in LOOKS.items():
        for path, text in files.items():
            (into / name / "look" / path).parent.mkdir(parents=True, exist_ok=True)
            (into / name / "look" / path).write_text(text)
        look(into / name)
    (into / "list.txt").write_text("".join(f"{name}\n" for name in LOOKS))


def player(folder):
    folder.mkdir(exist_ok=True)
    (folder / "settings.txt").write_text('language="l_english"\n')
    (folder / "dlc_load.json").write_text('{"disabled_dlcs": [], "enabled_mods": []}')


def games(game, into, broken, count):
    """Writes the games below `into`, with their names in list.txt, unless they are there."""
    listed = into / "list.txt"
    if listed.exists():
        return
    base = into / "whole"
    files = taken_files(game) | made_files()
    for path, text in files.items():
        (base / path).parent.mkdir(parents=True, exist_ok=True)
        (base / path).write_bytes(text)
    chance, damaging = random.Random(47), [path for path in files if "/defines/" not in path]
    cases = [{}] + chosen(files)
    for path in damaging:
        cases += [{path: None}, {path: b""}, {path: files[path][:len(files[path]) * 2 // 3]}]
    for _ in range(count):
        cases.append({path: damaged(files[path], chance, broken) for path in chance.sample(damaging, chance.randint(1, 6))})
    for at, changed in enumerate(cases):
        folder = into / f"{at:04}"
        for path in files.keys() | changed.keys():
            text, target = changed.get(path, files.get(path)), folder / "game" / path
            if text is None:
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            if path in changed:
                target.write_bytes(text)
            else:
                os.link(base / path, target)
        (folder / "game/dlc").mkdir(parents=True, exist_ok=True)
        (folder / "game/dlc/readme.txt").write_text("")
        player(folder / "user")
        (folder / "changed.txt").write_text("\n".join(sorted(changed)) + "\n")
    visual_mods(files, into / "shown", broken, count // 2)
    looks(into / "look")
    listed.write_text("".join(f"{at:04}\n" for at in range(len(cases))))
