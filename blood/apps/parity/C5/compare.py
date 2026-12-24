"""Compares unit C5 with the Rust app's own code: runs the oracle and the Blood program on the same inputs and shows where
the first lines differ.

    python tools/boat.py build --release -p aircraft-catalogue --example c5 --out OUT    (in a checkout of blood/C5-reference)
    python blood/apps/parity/C5/compare.py --rust OUT/c5.exe --names DIR --work DIR --game GAME [--blood PROGRAM [--wrong]] [KIND[:STACK] ...]
    python blood/apps/parity/C5/compare.py --wrong-tree COPY

blood/C5-reference holds the Rust files of this folder as an example of the crate aircraft-catalogue, oracle.rs as main.rs.
--wrong-tree copies blood/ to COPY with the wrong values of WRONG in it; --wrong says which of them the answers of the
program built there show. DIR of --names is unit C2's work folder: the game's tables and the names of each stack's content,
as its oracle writes them, and `stacks` with the user folders `vanilla` and `campaign`. KIND: settings documents pure rest
moves content raids pools sprites aircraft
`sprites:unproven-..` read a recording's own files from WORK/pack.bin, a pack as unit C1's comparison makes them (pack-0.bin).
All other stacks are made here, from the game's files or from nothing.
"""
import argparse
import itertools
import os
from pathlib import Path
import random
import re
import shutil
import subprocess

HERE = Path(__file__).parent
KINDS = ["settings", "documents", "pure", "rest", "moves", "moves:vanilla-odd", "moves:campaign", "moves:campaign-odd", "content", "content:campaign",
    "sprites", "sprites:campaign", "sprites:unproven-mods", "sprites:unproven-5", "sprites:unproven-9", "aircraft", "aircraft:campaign", "aircraft:planes"]
KINDS += [f"{kind}:broken-{seed}" for kind, seeds in (("content", range(1, 7)), ("sprites", range(1, 4)), ("aircraft", range(1, 3))) for seed in seeds]
KINDS += ["moves:isles", "moves:isles-odd", "pools:pools-good", "pools:pools-bad", "raids:raids", "raids:raids-plain", "raids:raids-odd", "aircraft:gone"]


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


# A raid with every field and with fields that are none, and one that comes twice.
MADE_RAIDS = b"""types = {
	made_raid = {
		days_to_prepare = 7 days_re_enable = 3 category = air_raids custom_map_icon = GFX_made custom_terrain_icon = GFX_x command_power = 1.5 nuke_type = nuclear unlimited_ai_range = yes fire_only_once = yes
		allowed = { always = yes } visible = { always = no } show_target = { has_war_with = FROM } available = { always = yes } launchable = { always = yes } launchable_from = { always = yes } cancel_trigger = { always = no }
		essential_equipment = { infantry_equipment = 100 nuclear_bomb = 1 no_such_equipment = 3 infantry_equipment = 5 } additional_equipment = { thermonuclear_bomb = 2 artillery_equipment = { 5 } support_equipment = 2147483648 }
		range_factor = 1.25 max_distance = 900.5 speed_multiplier = 0.5 target_loc_key = made_key target_icon = GFX_t unit_icon = GFX_u equipment_icon = GFX_e ai_min_success_chance = 0.1 ai_will_do = { base = 1 modifier = { factor = 2 always = yes } }
		target_type = { building = { type = air_base tags = { facility other } level = { min = 1 max = 5 other = 2 } is_coastal = yes } province = { 1 2 3 } province = 9 state = 7 state = { is_coastal = yes } captured_army_leader = yes nothing = 1 }
		starting_point = { types = { air_base rocket_site naval_base carrier submarine nowhere } building_types = { naval_base made_up } allow_faction_buildings = no }
		unit_requirements = { battalion_types = { infantry = { min = 2 max = 9 } infantry = { min = 3 } paratrooper = { max = 4 } } equipment = { type = { fighter cas } modules = { bomb_locks } modules = { a b } amount = { min = 10 max = 90 } } }
		unit_requirements = { equipment = { type = fighter amount = { max = 1 } } }
		arrow = { type = land } unit_model = { scale = 1.5 entity = "made_entity" default_entity = "other" equipment = 3 start_offset = -2.25 }
		unit_animations = { stage = { state = "one" intro = "in" at_progress = 0.5 } stage = { state = two at_progress = 1 } stage = { } }
		success_factors = { success = { base = 0.5 experience = { weight = 0.25 start_weight = -0.5 reference = 2 start_reference = 1 } own_one = { weight = 1 enable = { always = yes } formula = { base = 2 } scope = FROM can_target_affect = yes } own_two = { weight = x } } critical = { base = 1 } disaster = { base = 0.125 } }
		success_levels = { success = { actor_effects = { add_political_power = 5 } visual_effect = { entity = "a" animation = "b" } custom_sound = c } nonsense = { } }
		nonsense = { a = b }
	}
	made_raid_twice = { category = air_raids } made_raid_twice = { category = nowhere arrow = { type = ballistic } } made_empty = { } made_line = { arrow = { type = line } unit_model = { } target_type = { } }
}
types = 5
categories = { made_category = { visible = { always = yes } free_targeting = yes intel_source = navy } }
"""


def drowned(table, chance):
    """The map's provinces with many a continent taken away or changed, so that states have some without one."""
    rows = table.split(b"\n")
    for at in range(1, len(rows)):
        fields = rows[at].rstrip(b"\r").split(b";")
        if len(fields) == 8 and chance.randrange(3) == 0:
            fields[7] = chance.choice([b"0", b"0", b"0", b"1", b"5", b"200"])
            rows[at] = b";".join(fields) + (b"\r" if rows[at].endswith(b"\r") else b"")
    return b"\n".join(rows)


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
    (mod / "common/raids").mkdir(parents=True, exist_ok=True)
    (mod / "common/raids/zz_made.txt").write_bytes(MADE_RAIDS if seed % 2 else broken(MADE_RAIDS, chance))
    (mod / "map").mkdir(exist_ok=True)
    (mod / "map/definition.csv").write_bytes(drowned((Path(game) / "map/definition.csv").read_bytes(), chance))
    shutil.copytree(work / "stacks/vanilla", user)
    (user / "mod").mkdir()
    (user / "mod/broken.mod").write_text(f'name="Broken"\npath="{mod.resolve().as_posix()}"\n', encoding="utf-8")
    (user / "dlc_load.json").write_text('{"enabled_mods":["mod/broken.mod"],"disabled_dlcs":[]}')


def laid_over(work, name, files, title="Made"):
    """The game with a mod of these files, by their path."""
    mod, user = work / f"mods/{name}", work / f"stacks/{name}"
    if user.exists():
        return
    for path, text in files.items():
        (mod / path).parent.mkdir(parents=True, exist_ok=True)
        (mod / path).write_bytes(text if isinstance(text, bytes) else text.encode("utf-8"))
    shutil.copytree(work / "stacks/vanilla", user)
    (user / "mod").mkdir(exist_ok=True)
    (user / "mod/made.mod").write_text(f'name="{title}"\npath="{mod.resolve().as_posix()}"\n', encoding="utf-8")
    (user / "dlc_load.json").write_text('{"enabled_mods":["mod/made.mod"],"disabled_dlcs":[]}')


def islands(work, name, width, height, odd, seed):
    """A map of islands with lakes and straits. Every other island is reached only over the sea; with `odd` some ways have no
    length, none at all or one below nothing."""
    path, chance = work / f"map-{name}.txt", random.Random(seed)
    if path.exists():
        return
    ids = {(x, y): 1 + y * width + x for y in range(height) for x in range(width)}
    land = {(x, y): x % 6 < 3 and y % 6 < 3 for x, y in ids}
    lakes = {place for place in ids if land[place] and chance.randrange(40) == 0}
    lines = [f"size {width * 10} {height * 10}"]
    for (x, y), at in ids.items():
        kind = 2 if (x, y) in lakes else 1 if land[(x, y)] else 0
        lines.append(f"at {at} {x * 10 + chance.randrange(5)} {y * 10 + chance.randrange(5)} {kind}")
    edges, crossings = {at: [] for at in ids.values()}, []
    for (x, y), at in ids.items():
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1), (1, 1)):
            to = ids.get(((x + dx) % width, y + dy))
            if to:
                strange = odd and chance.randrange(60) == 0
                edges[at].append((to, chance.choice(["-", 0, -7] if strange else [100000, 250000, 371666, 500000, 785000])))
    for (x, y), at in ids.items():
        far = ((x + 4) % width, y)
        if land[(x, y)] and x % 6 == 2 and land[far] and chance.randrange(2) == 0:
            to, between, rule = ids[far], ids[((x + 2) % width, y)], chance.choice(["-", "-", "R_ONE", "R_TWO", "R_THREE"])
            for one, other in ((at, to), (to, at)):
                edges[one].append((other, 1200000))
                crossings.append((one, other, 1, between, rule))
    seen, pairs = {(one, other) for one, other, *_ in crossings}, [(at, way[0]) for at, ways in edges.items() for way in ways]
    for _ in range(len(pairs) // 25):
        pair = chance.choice(pairs)
        if pair not in seen:
            seen.add(pair)
            crossings.append((*pair, chance.choice([0, 1, 2, 3, 4]), chance.choice([0, -1, chance.randrange(1, width * height)]), chance.choice(["-", "-", "R_ONE", "R_TWO"])))
    lines += [f"edges {at} " + " ".join(f"{to}:{length}" for to, length in ways) for at, ways in edges.items()]
    lines += ["rule R_ONE 0 4 15 15 0 1 1 0 3,200 -", "rule R_TWO 1 15 0 7 1 0 0 1 9 -", "rule R_THREE 15 0 15 0 0 0 0 0 1,100,300 -"]
    lines += ["crossing " + " ".join(map(str, crossing)) for crossing in sorted(crossings)]
    zones = {}
    for (x, y), at in ids.items():
        zones.setdefault(x // 8 + y // 8 * 10 + 1, []).append(at)
    seas = {at for place, at in ids.items() if not land[place]}
    lines += [f"zone {zone} {int(any(at in seas for at in members))} " + ",".join(map(str, members)) for zone, members in sorted(zones.items())]
    path.write_text("\n".join(lines) + "\n", newline="\n")


DLCS = ["No Step Back", "By Blood Alone", "Man the Guns", "Trial of Allegiance", "La Resistance", "Waking the Tiger", "x", "abcd"]
ODD_CONDITIONS = ["always = yes", '"has_dlc" = "x"', '"odd key" = yes', 'has_dlc > "x"', 'has_dlc = { a = b "c" }', "has_dlc = @x", "tag < GER", "AND = yes", "NOT = 3", "has_dlc = rgb { 1 2 }"]


def condition(chance, odd, depth=0):
    if odd and chance.randrange(3) == 0:
        return chance.choice(ODD_CONDITIONS)
    if chance.randrange(9 if depth < 3 else 5) < 5:
        return f'{chance.choice(["has_dlc", "HAS_DLC"])} = "{chance.choice(DLCS)}"'
    return f'{chance.choice(["AND", "OR", "NOT", "and", "Or", "nOt"])} = {{ ' + " ".join(condition(chance, odd, depth + 1) for _ in range(chance.randrange(4))) + " }"


def pool(chance, odd):
    parts = []
    def sometimes(one_in, text):
        if chance.randrange(one_in) == 0:
            parts.append(text())
    sometimes(2, lambda: "weight = " + chance.choice(["1", "2", "0.5", "0", "-1", "abc"]))
    for kind, letter, tail in (("models", "M_", "x"), ("icons", "GFX_", "y")):
        sometimes(4, lambda: f"{kind}_weight = " + chance.choice(["1", "3", "0", "0.25"]))
        if chance.randrange(3):
            parts.append(f"{kind} = {{ " + " ".join(f"{letter}{chance.randrange(40)}{tail * chance.randrange(6)}" for _ in range(chance.randrange(4))) + " }")
    for kind, names in (("sub_units", ["infantry", "Light_Armor infantry", "motorized"]), ("ideologies", ["fascism", "Communism democratic", "neutrality"]), ("cultures", ["western_european_gfx", "asian_gfx"])):
        sometimes(6, lambda: f"{kind} = {{ {chance.choice(names)} }}")
    sometimes(4, lambda: "limit = { " + " ".join(condition(chance, odd) for _ in range(chance.randrange(1, 3))) + " }")
    chance.shuffle(parts)
    return "pool = { " + " ".join(parts) + " }"


def pools(vanilla, seed, odd_share):
    """Pools for continents, factions and countries, for the equipment that the game's own pools name."""
    chance, text = random.Random(seed), vanilla.read_text(encoding="utf-8", errors="replace")
    kinds = sorted({line.split(" | ")[2] for line in text.split("\n") if line.startswith("model | ")})
    names = next(line for line in text.split("\n") if line.startswith("pool names")).split(" | ")
    tags, continents = (re.findall(r'"([^"]+)"', names[at]) for at in (1, 2))
    out = ["@x = 1"]
    for bucket in continents + [name.upper() for name in continents[:2]] + ["default", "FACTION_GER", "FACTION_ENG", "FACTION_USA", "FACTION_G_R", "FACTION_GERM"] + chance.sample(tags, 40):
        out.append(f"{bucket} = {{")
        for kind in chance.sample(kinds, int(len(kinds) * (0.5 if bucket.lower() in continents else 0.15))):
            own = " ".join(pool(chance, chance.randrange(100) < odd_share) for _ in range(chance.randrange(1, 4)))
            out.append(f"  {chance.choice([kind, kind.upper()])} = {{ {own} }}")
        out.append("}")
    return "\n".join(out) + "\n# $\n"


# Raids that are declared twice, and categories; no block here puts the game's reader out of step.
TWICE = """types = {
	r_twice = { category = air_raids essential_equipment = { infantry_equipment = 4 } } R_TWICE = { category = nowhere arrow = { type = ballistic } starting_point = { building_types = { infrastructure air_base dockyard } } }
	r_same = { category = AIR_RAIDS } r_same = { category = x } r_same = { unit_requirements = { battalion_types = { "infantry" = { min = 1 } } } }
	r_buildings = { starting_point = { building_types = { INFRASTRUCTURE naval_base facility air_base nuclear_reactor } allow_faction_buildings = yes } }
	r_empty = { } r_types_twice = { category = LAND_infiltration_raids }
}
types = { r_types_twice = { category = air_raids nuke_type = thermonuclear_bomb } r_nuke = { nuke_type = Thermonuclear_Bomb command_power = 1.234567 max_distance = abc } }
"""
PLAIN = """types = {
	r_buildings = { starting_point = { building_types = { INFRASTRUCTURE naval_base facility air_base nuclear_reactor } } essential_equipment = { infantry_equipment = 900 convoy = 1 artillery_equipment = 3 } }
	r_a = { unit_requirements = { equipment = { modules = { a b } amount = { min = 10 max = 90 } } } }
}
"""
CATEGORIES = """categories = { Air_Raids = { free_targeting = yes } made = { available = { tag = GER } } MADE = { free_targeting = no visible = { always = no } } air_RAIDS = { visible = { tag = SOV } } }
categories = 3
"""
# One odd raid for each file, so that what one does to the reader does not reach the next.
ODD_RAIDS = {
    "r_block": "category = { a b }", "r_min": "unit_requirements = { battalion_types = { infantry = { min = abc } } }", "r_quoted": 'unit_requirements = { battalion_types = { "odd one" = { min = 1 } } }',
    "r_level": "target_type = { building = { type = air_base level = { max = x } } }", "r_source": "starting_point = { types = { air_base building } }", "r_list": "target_type = { building = { tags = { a { b } } } }",
    "r_text": 'custom_map_icon = "\xff"', "r_model": "unit_model = { equipment = fighter }", "r_model3": "unit_model = { equipment = armor }", "r_model4": "unit_model = { equipment = no_such entity = b }",
    "r_model5": "unit_model = { equipment = capital_ship } unit_model = { scale = 2 }", "r_amount": "unit_requirements = { equipment = { modules = { a b } modules = c amount = { min = 10 max = 9x } } }",
    "r_neg": "target_type = { province = -5 state = -7 state = 1.9 province = { 1 -2 x } state = any province = any }",
    "r_equipment": "essential_equipment = { infantry_equipment = 7 Infantry_Equipment = 9 artillery_equipment = x nukes = 2 no_such = 4 } additional_equipment = { nukes = q support_equipment = -3 }",
    "r_factors": "success_factors = { success = { base = 0.5 Experience = { weight = 1 other = 2 } own = { formula = { modifier = { factor = 2 } } weight = 3 enable = { always = yes } } own2 = { formula = { base = 1 } } } success = { radar = 5 } }",
    "r_factors2": "target_loc_key = { a }", "r_factors3": "target_loc_key = k1 success_factors = { success = { strength = { reference = 2 start_weight = 1 start_reference = 3 } } } days_to_prepare = 12x",
    "r_nuke": "nuke_type = Thermonuclear_Bomb command_power = 1.234567 max_distance = abc",
}


def taken_away(game):
    """A mod to be shown over the game that empties, cuts and damages the files of its aircraft."""
    folder, files = Path(game) / "gfx/entities", {}
    found = sorted({*folder.glob("*plane*"), *folder.glob("*air*")})
    for at, path in enumerate(path for path in found if path.suffix == ".asset"):
        text = path.read_bytes()
        lost = text.replace(b"pdxmesh = ", b'pdxmesh = "LOST_"\n old = ', 3).replace(b"animation_speed = 1", b"animation_speed = -1", 5) + b'\nentity = { name = "PAR_open_entity" pdxmesh = "x" '
        files[f"gfx/entities/{path.name}"] = [b"# nothing\n", lost, text[:len(text) // 2]][at % 3]
    for path in [path for path in found if path.suffix == ".gfx"][:2]:
        files[f"gfx/entities/{path.name}"] = b"objectTypes = { }\n"
    return files


def made_cases(work, game, run):
    """What the game's own files never do. `run` makes the Rust side's answer that the pools take their names from."""
    islands(work, "isles", 30, 18, False, 20261224)
    islands(work, "isles-odd", 36, 24, True, 20261225)
    vanilla = work / "pools-vanilla.rust"
    if not vanilla.exists():
        run("pools", vanilla, "vanilla")
    path = "gfx/interface/equipmentdesigner/graphic_db/zz_made.txt"
    laid_over(work, "pools-good", {path: pools(vanilla, 1, 0)})
    laid_over(work, "pools-bad", {path: pools(vanilla, 2, 6)})
    laid_over(work, "raids", {"common/raids/zz.txt": TWICE, "common/raids/categories/zz.txt": CATEGORIES})
    laid_over(work, "raids-plain", {"common/raids/zz.txt": PLAIN})
    laid_over(work, "raids-odd", {f"common/raids/zz_{name}.txt": f"types = {{\n {name} = {{ {body} }}\n}}\n".encode("latin-1") for name, body in ODD_RAIDS.items()} | {"common/raids/categories/zz.txt": CATEGORIES})
    if not (work / "stacks/gone").exists():
        laid_over(work, "gone", taken_away(game), "Parity gone")
        (work / "stacks/gone/dlc_load.json").write_text('{"enabled_mods":[],"disabled_dlcs":[]}')


# Wrong values for every file of the unit that has something to get wrong: the kind, how the lines begin that must show it,
# and the part between two ` | ` that must, or words that only the wrong program says.
WRONG = [
    ("units/unit_path.blood", "== to && (exfiltrates || ", "== to && (!exfiltrates || ", "moves:vanilla-odd", "reach", None),
    ("units/invasion.blood", ".wrapping_mul(125_000) / 100_000", ".wrapping_mul(999_000) / 100_000", "moves:vanilla-odd", "landing", None),
    ("units/counter.blood", "request.local_option && !request.strategic", "request.local_option && request.strategic", "moves:vanilla-odd", "route", None),
    ("units/selected.blood", "root.to_i64().wrapping_mul(100_000)", "root.to_i64().wrapping_mul(100_001)", "moves:vanilla-odd", "selected", None),
    ("units/area.blood", "area nonsea index outside", "area nonsea index out of", "moves:vanilla-odd", "selected", "index out of"),
    ("units/transport.blood", "if raw_weight > 0 { 1i64 }", "if raw_weight > 0 { 2i64 }", "moves:vanilla-odd", "message", None),
    ("units/cursor.blood", "if owner_raw.to_i32() > 0 { return .FriendlyMove }", "if owner_raw.to_i32() < 0 { return .FriendlyMove }", "moves:vanilla-odd", "pointer", None),
    ("units/naval_path.blood", "UNREACHED: i64 = 6_553_500_000", "UNREACHED: i64 = 6_553_500_001", "moves:vanilla-odd", "far", None),
    ("units/abilities.blood", "${sprite}_animated", "${sprite}_animate", "content", "ability ", 1),
    ("units/state_categories.blood", "if !field.keyword_is(\"color\") { continue }", "if field.keyword_is(\"color\") { continue }", "content", "category ", None),
    ("graphics/equipment_graphics.blood", "Pool { id, weight: 100_000,", "Pool { id, weight: 100_001,", "content", "models ", None),
    ("graphics/equipment_graphics.blood", "own.weight > candidate.weight", "own.weight >= candidate.weight", "pure", "legacy", None),
    ("graphics/limits.blood", ".All => all_hold(", ".All => any_holds(", "pools:pools-good", "continents", None),
    ("graphics/aircraft.blood", "entity registration diagnostics: ", "entity registration diagnostic: ", "aircraft", "recorded warning", None),
    ("graphics/gfx.blood", "interface/*.gfx declares no sprite ", "interface/*.gfx declares not sprite ", "sprites", "none", 4),
    ("graphics/context.blood", "if coastal.contains(province) { break }", "if coastal.contains(province) { continue }", "content:broken-1", "continent ", None),
    ("focus/focus.blood", "definition.icons.cases.len() > 0 && ", "definition.icons.cases.len() > 1 && ", "content", "focus ", 4),
    ("raids/raids.blood", "start_offset_raw: 0, scale_raw: 100_000", "start_offset_raw: 1, scale_raw: 100_000", "content", "raid ", 8),
    ("raids/reader.blood", 'if word == "min" || word == "max" { return .One }', 'if word == "min" { return .One }', "content:broken-1", "raid note", None),
    ("raids/raids.blood", "it is declared more than once", "it is declared again", "raids:raids", "raid uncertain", "it is declared again"),
    ("raids/tooltips.blood", "weight: 0, reference: 100_000,", "weight: 0, reference: 100_001,", "content", "raid ", 11),
    ("raids/names.blood", "resolve_any(key, order, ordered)", "resolve_any(key, order, !ordered)", "content", "name ", None),
    ("settings/keys.blood", "if place == 2 { 0 } else { 1 }", "if place == 2 { 1 } else { 0 }", "settings", "keys", None),
    ("settings/settings.blood", "GUI_SCALE_MIN: f32 = 0.5f32", "GUI_SCALE_MIN: f32 = 0.6f32", "settings", "display", None),
    ("settings/settings.blood", "why: sys.files.why_unreadable(path) ?? kind.message() }", "why: kind.message() }", "rest", "installed keys", None),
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
    ("aircraft/aircraft.blood", "{ .None } else { .Some(plain) }", '{ .None } else { .Some("$plain ") }', "aircraft", "recorded entry", 3),
    ("aircraft/aircraft.blood", ".Declaration => roster.has_entity(entry.name)", ".Declaration => false", "aircraft:gone", "shown entry", 7),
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
        count = sum(theirs != ours if part is None else part in " | ".join(ours) if isinstance(part, str) else theirs[part:part + 1] != ours[part:part + 1] for theirs, ours in shown)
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
    rust = args.rust
    if not (args.work / "stacks").exists():
        shutil.copytree(args.names / "stacks", args.work / "stacks")
    made_stack(args.work)
    for seed in range(1, 7):
        broken_stack(args.work, args.game, seed)
    # The app's own folders lie below the work folder, so that nothing here can touch the user's.
    environment = {**os.environ, "LOCALAPPDATA": str((args.work / "local").resolve()), "APPDATA": str((args.work / "config").resolve()), "BATTLEPLAN_CACHE": str((args.work / "local/cache").resolve())}
    def run_rust(name, out, stack):
        subprocess.run([rust, name, args.work, args.game, out, stack], check=True, env=environment)
    made_cases(args.work, args.game, run_rust)
    if not (args.work / "settings.bin").exists():
        subprocess.run([rust, "inputs", args.work, args.game, args.work / "inputs.txt"], check=True, env=environment)
    failed = 0
    for kind in args.kinds or ({kind: None for _, _, _, kind, _, _ in WRONG} if args.wrong else KINDS):
        name, _, stack = kind.partition(":")
        stack = stack or "vanilla"
        theirs, ours = args.work / f"{name}-{stack}.rust", args.work / f"{name}-{stack}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            run_rust(name, theirs, stack)
        if args.blood:
            run = subprocess.run([args.blood, name, args.work, args.game, ours, stack, args.names], env=environment, timeout=900 if args.wrong else None)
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
