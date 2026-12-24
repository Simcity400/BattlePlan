"""Makes a mod of odd triggers, which no script of the game holds, for the case `odd`.

    python stacks.py GAME OUT [SEED]

OUT/stack is the user folder and OUT/mod its mod: files below history/zz_made that no reader of the game's content asks for, so only the
gathering of blocks sees it. It holds every trigger that a condition of the game uses with values of every kind, conditions of the game with
some of their parts exchanged, very deep ones, weights and collections likewise, and operands put together from pieces."""
import pathlib
import random
import re
import shutil
import sys

CONDITIONS = """activation allow allow_branch allowed allowed_civil_war allowed_to_remove available bypass can_start cancel cancel_trigger enable
limit potential remove_trigger show_trigger target_trigger trigger visible""".split()
WEIGHTS = "ai_will_do mean_time_to_happen ai_chance base_weight".split()
VALUES = re.findall(r'"[^"]*"|\S+', """yes no 0 1 -1 0.5 -0.001 2.00001 2147483647 -2147483648 4294967296 99999999999999999999 1.5.5 1x "" "two words" GER SOV POL XXX --- 64 300 0x40
ROOT THIS PREV FROM FROM.FROM ROOT.owner PREV.PREV.capital OWNER CONTROLLER CAPITAL OVERLORD FACTION_LEADER var:x var:ROOT.x^0 global.x global.year
event_target:e global_event_target:e constant:a.b token:abc mio:x sp:x x@GER x^num x^i x?5 modifier@stability_factor resource@steel building_level@arms_factory
party_popularity@ruling_party GER.x@SOV 64:owner fascism neutrality arms_factory infantry_equipment_1 infantry 1939.9.1 1936.1.1.12 yes_ @a [GetName] a|b""")
WRAPS = """OR AND NOT if else_if else hidden_trigger custom_trigger_tooltip custom_override_tooltip count_triggers any_of all_of any_of_scopes all_of_scopes
any_country all_country any_other_country any_owned_state all_owned_state any_controlled_state any_neighbor_country any_state all_core_state
any_character any_unit_leader any_army_leader any_navy_leader any_country_division any_state_division any_allied_country all_subject_countries
any_enemy_country any_occupied_country any_military_industrial_organization any_special_project any_purchase_contract
GER SOV XXX 64 0 ROOT THIS PREV FROM FROM.FROM owner controller capital_scope overlord faction_leader event_target:e var:x global.x^0""".split()
FIELDS = """value compare state country tag province id var array index amount limit tooltip type level size percent ideology date days division
character name target idea token base add factor modifier count has_variable flag""".split()


def tokens(text):
    return re.findall(r'"[^"\n]*"|[{}=<>]|[^\s{}=<>"#]+', re.sub(r"#[^\n]*", "", text))


def items(words, at=0):
    """Reads (key, operator, value) triples; a value is a word or a list of such."""
    out = []
    while at < len(words) and words[at] != "}":
        key, at = words[at], at + 1
        if key in "{=<>":
            if key == "{":
                inside, at = items(words, at)
                out.append((None, "=", inside))
            continue
        if at + 1 < len(words) and words[at] in "=<>":
            operator, at = words[at], at + 1
            if words[at] == "{":
                inside, at = items(words, at + 1)
                out.append((key, operator, inside))
            elif words[at] != "}":
                out.append((key, operator, words[at]))
                at += 1
        else:
            out.append((None, "=", key))
    return out, at + 1


def said(item):
    key, operator, value = item
    value = value if isinstance(value, str) else "{ " + " ".join(map(said, value)) + " }"
    return value if key is None else f"{key} {operator} {value}"


def gather(held, found, keys, inside):
    for key, _, value in held:
        if key in ("has_country_flag", "has_state_flag", "has_global_flag", "has_character_flag") and isinstance(value, str) and "@" not in value:
            keys.setdefault("flags", {}).setdefault(key, set()).add(value)
        if inside and key:
            keys.setdefault("names", {})[key] = True
        if isinstance(value, list):
            own = key and key.lower() in CONDITIONS
            if own and value:
                found["c"].append(value)
            if key and key.lower() in WEIGHTS:
                found["w"].append(value)
            if key and key.lower() == "collection":
                found["l"].append(value)
            gather(value, found, keys, inside or own)


def word(r):
    return r.choice(VALUES)


def changed(r, held, names, blocks):
    """The same items with one of them, at any depth, exchanged."""
    if not held:
        return [(r.choice(names), "=", word(r))]
    at = r.randrange(len(held))
    key, operator, value = held[at]
    if isinstance(value, list) and r.random() < 0.7:
        new = [(key, operator, changed(r, value, names, blocks))]
    else:
        kind = r.randrange(11)
        new = {
            0: lambda: [(key, operator, word(r))],
            1: lambda: [(key, r.choice("=<>"), value)],
            2: lambda: [(r.choice(names), operator, value)],
            3: lambda: [(r.choice(WRAPS), "=", [held[at]])],
            4: lambda: [],
            5: lambda: [held[at], held[at]],
            6: lambda: [(key, operator, r.choice(blocks))],
            7: lambda: [(None, "=", value)],
            8: lambda: [held[at], *r.choice(blocks)[:2]],
            9: lambda: [(key, operator, [(r.choice(FIELDS), r.choice("===<>"), word(r)) for _ in range(r.randrange(4))])],
            10: lambda: [(r.choice(WRAPS), "=", [(r.choice(FIELDS), "=", word(r)), held[at]])],
        }[kind]()
    return held[:at] + new + held[at + 1:]


def operand(r, computed):
    head = r.choice("var: global. ROOT. PREV. FROM. THIS. GER. SOV. 64. XXX. event_target:e. owner. capital. mio:x. sp:x. ROOT.owner. global.countries^0. ".split(" "))
    name = r.choice("x x^0 x^i x^num x^-1 x^99999999999 x@GER x@ROOT x^var:y x^x^1 countries^num countries^3 majors^0 states^5 core_states^num owned_states^2 stability war_support date year num_of_factories max_manpower manpower_k political_power id original_tag modifier@stability_factor resource@steel building_level@infrastructure num_equipment@infantry_equipment party_popularity@democratic opinion@SOV".split() + r.sample(computed, min(20, len(computed))))
    return head + name + r.choice(["", "", "", "?0", "?-1.5", "?x", "?var:y", "?"])


def chained(r, keys):
    """Triggers that mean something only together or with a name that the game knows."""
    number = lambda: r.choice(["0", "1", "2", "3", "5", "7.5", "-4", "-2.25", "-0.25", "-0.5", "0.001", "100", "33000", "-33000", "x", "y", "date"])
    test = f"check_variable = {{ var = x value = {number()} compare = {r.choice('equals not_equals less_than greater_than less_than_or_equals greater_than_or_equals'.split())} }}"
    kind = r.randrange(8)
    if kind < 2:
        steps = [f"set_temp_variable = {{ x = {number()} }}"]
        for _ in range(r.randrange(1, 4)):
            name = r.choice("set add_to subtract_from multiply divide modulo clamp round".split())
            field = {"clamp": f"{{ var = x min = {number()} max = {number()} }}", "round": "x"}.get(name, f"{{ {r.choice('xxxy')} = {number()} }}")
            steps.append(f"{name}_temp_variable = {field}")
        return f"limit = {{ {' '.join(steps)} {test} }}"
    if kind == 2:
        parts = " ".join(f"{r.choice('value add subtract multiply divide min max round modulo'.split())} = {number()}" for _ in range(r.randrange(1, 5)))
        return f"limit = {{ set_temp_variable = {{ x = {{ value = {number()} {parts} }} }} {test} }}"
    if kind == 3:
        kind, flags = r.choice([one for one in keys["flags"].items() if one[1]])
        name = r.choice(sorted(flags))
        tests = " ".join(f"{word} {r.choice('<>=')} {r.choice(values)}" for word, values in r.sample([("value", "0 1 2 10".split()), ("days", "1 30 365 1000 5000".split()), ("date", "1936.1.1 1939.9.1 1942.6.1 1945.1.1".split())], r.randrange(1, 3)))
        return f"limit = {{ {r.choice(['GER', 'SOV', 'any_country', 'ENG', 'USA'])} = {{ {kind} = {{ flag = {name} {tests} }} }} }}"
    if kind == 4:
        base = f"{r.choice('days months years base factor'.split())} = {r.choice('1 2 7 12 0.5 -1'.split())}"
        parts = " ".join(f"modifier = {{ {r.choice(['factor', 'add'])} = {number()} {r.choice(['always = yes', 'has_war = yes', 'NOT = { has_war = yes }', 'lost_name = yes'])} }}" for _ in range(r.randrange(3)))
        return f"{r.choice(['mean_time_to_happen', 'ai_will_do'])} = {{ {base} {parts} }}"
    if kind == 5:
        # What is decided already: the changes behind it count for nothing. `skill` tells the variable's value in words.
        change = lambda: f"set_temp_variable = {{ x = {r.choice([number(), '0.2', '0.9'])} }}"
        test = r.choice([test, "has_stability > x", "skill > x", "skill < x"])
        inside = " ".join(r.choice(["always = yes", "always = no", "has_war = yes", "lost_name = yes", change(), change(), test]) for _ in range(r.randrange(2, 6)))
        return f"limit = {{ {change()} {r.choice(['OR', 'AND', 'NOT', 'hidden_trigger', 'if'])} = {{ {inside} }} {test} }}"
    if kind == 6:
        return f"limit = {{ {r.choice(['GER', 'SOV', 'USA', 'ENG', 'FRA', 'ITA', 'JAP', 'any_country'])} = {{ {r.choice('steel oil aluminium rubber tungsten chromium coal'.split())} {r.choice('<>')} {r.randrange(400)} }} }}"
    who, whom = r.choice("GER SOV any_country owner ROOT THIS".split()), r.choice("ROOT PREV THIS FROM var:x".split())
    return f"limit = {{ {who} = {{ {r.choice(['is_leader_visible', 'is_leader_visible', 'has_war_with', 'is_neighbor_of', 'is_subject_of', 'is_ally_with'])} = {whom} }} }}"


def main():
    game, out, r = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
    found, keys = {"c": [], "w": [], "l": []}, {}
    for folder in ("common", "events"):
        for path in sorted((game / folder).rglob("*.txt")):
            gather(items(tokens(path.read_text(encoding="utf-8-sig", errors="replace")))[0], found, keys, False)
    scripted = {key for path in (game / "common/scripted_triggers").glob("*.txt") for key, _, _ in items(tokens(path.read_text(encoding="utf-8-sig", errors="replace")))[0]}
    told = re.findall(r"^\* \[(\w+)\]", (game / "documentation/triggers_documentation.md").read_text(encoding="utf-8", errors="replace"), re.M)
    names = [name for name in sorted({*keys["names"], *told, "is_leader_visible"}) if name not in scripted and re.fullmatch(r"[a-z_0-9]*[a-z_]", name)]
    computed = re.findall(r"^### (\w+)", (game / "documentation/dynamic_variables_documentation.md").read_text(encoding="utf-8", errors="replace"), re.M)
    lines = []
    for name in names:
        for value in VALUES:
            lines.append(f"limit = {{ {name} {r.choice('===<>')} {value} }}")
        for _ in range(12):
            inside = " ".join(f"{r.choice(FIELDS) if r.random() < 0.8 else r.choice(names)} {r.choice('===<>')} {word(r)}" for _ in range(r.randrange(4)))
            lines.append(f"limit = {{ {name} = {{ {inside} }} }}")
        real = [held for held in r.sample(found["c"], 400) if any(key == name for key, _, _ in held)]
        for held in real[:3]:
            lines.append(f"limit = {{ {' '.join(map(said, changed(r, held, names, found['c'])))} }}")
    for kind, name, many in (("c", "limit", 12000), ("w", "ai_will_do", 2500), ("l", "collection", 500)):
        for _ in range(many):
            held = r.choice(found[kind])
            for _ in range(r.randrange(1, 5)):
                held = changed(r, held, names, found["c"])
            lines.append(f"{name} = {{ {' '.join(map(said, held))} }}")
    lines += [chained(r, keys) for _ in range(4000)]
    for wrap in ("NOT", "OR", "if", "any_neighbor_country", "PREV"):
        for depth in (30, 101, 900):
            lines.append("limit = { " + f"{wrap} = {{ " * depth + "tag = GER" + " }" * depth + " }")
    lines += [f"o = {operand(r, computed)}" for _ in range(6000)]
    for folder in (out / "mod", out / "stack"):
        shutil.rmtree(folder, ignore_errors=True)
    (out / "mod/history/zz_made").mkdir(parents=True)
    (out / "stack/mod").mkdir(parents=True)
    # A file that the reader of scripts refuses is left out of the blocks as a whole, so there are many small ones.
    for at in range(0, len(lines), 50):
        text = "".join(f"b{at + place} = {{ {line} }}\n" for place, line in enumerate(lines[at : at + 50]))
        (out / f"mod/history/zz_made/made_{at:06}.txt").write_text(text, encoding="utf-8", newline="\n")
    (out / "stack/mod/odd.mod").write_text(f'version="1"\nname="Odd"\nsupported_version="1.20.*"\npath="{(out / "mod").as_posix()}"\n', newline="\n")
    (out / "stack/dlc_load.json").write_text('{"enabled_mods":["mod/odd.mod"],"disabled_dlcs":[]}\n', newline="\n")
    (out / "stack/settings.txt").write_text('language="l_english"\n', newline="\n")
    print(f"{len(names)} names of triggers, {len(lines)} blocks")


if __name__ == "__main__":
    main()
