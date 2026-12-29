"""Extreme Game Settings and share-code edit parity suite for the Naval Simulator (Python 3.11+).

    python settings.py OUT     writes settings.plain.jsonl covering every setting in rules.blood
                               at lowest, highest, zero, negative and random values, alone and
                               two at a time, plus share-code Factor/Stat extremes and the review cases.

Compare against Rust `navy-shipped.exe` hash for hash, and verify every cache with `simulator caches`.
"""
import json
from pathlib import Path
import random
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "NS1"))
from edges import ANVIL, BOILERS, CHARGE, EEL, LONG, PERCH, PICKET, QUICK, ROVER, SCALE, TUBE, admiral, battle, force, side

ROOT = Path(__file__).resolve().parents[2]
RULES_BLOOD = ROOT / "pkg/simulator/battle/rules.blood"

# List lengths matching the made-up game's defines (common/defines).
LIST_LENS = {
    "GUN_HIT_PROFILES": 3,
    "BASE_GUN_COOLDOWNS": 3,
    "NAVY_PIERCING_THRESHOLDS": 5,
    "NAVY_PIERCING_THRESHOLD_DAMAGE_VALUES": 5,
    "NAVY_PIERCING_THRESHOLD_CRITICAL_VALUES": 5,
    "AGGRESSION_SETTINGS_VALUES": 5,
    "SUBMARINE_ESCAPE_RATIOS": 5,
    "CARRIER_OFFENSIVE_STANCE_SORTIE_RATIO": 2,
    "AIR_MISSION_SPOTTING_FACTORS": 18,
    "MISSION_SPREADS": 5,
    "MIN_REPAIR_FOR_JOINING_COMBATS": 4,
    "UNIT_EXP_LEVELS": 5,
    "NAVY_LEADER_LEVEL_UP_STAT_WEIGHTS": 4,
    "ORG_COST_WHILE_MOVING": 5,
    "ORG_COST_WHILE_MOVING_IN_MISSION_ZONE": 5,
}

# Settings that are only read during hunting or mine/spotting phases.
HUNT_KEYS = {
    "BASE_SPOTTING", "BASE_SPOTTING_FROM_RADAR", "BASE_SPOTTING_FROM_NAVY", "BASE_SPOTTING_FROM_AIR",
    "BASE_SPOTTING_FROM_DECRYPTION", "NAVY_SPOTTER_DETECTION_FACTOR", "AIR_SPOTTER_DETECTION_FACTOR",
    "NAVAL_DOMINANCE_SPOTTING_BONUS", "VISIBILITY_MULTIPLIER_FOR_SPOTTING", "NAVY_VISIBILITY_BONUS_ON_RETURN_FOR_REPAIR",
    "DETECTION_CHANCE_MULT_BASE", "DETECTION_CHANCE_MULT_RADAR_BONUS", "DETECTION_CHANCE_MULT_AIR_SUPERIORITY_BONUS",
    "BASE_SPOTTING_SPEED", "SPOTTING_MULTIPLIER_FOR_SURFACE", "SPOTTING_MULTIPLIER_FOR_SUB",
    "SPOTTING_ENEMY_SPOTTING_MULTIPLIER_FOR_RUNNING_AWAY", "SPOTTING_SPEED_MULT_FOR_CATCHING_UP",
    "SPOTTING_SPEED_MULT_FOR_RUNNING_AWAY", "COORDINATION_EFFECT_ON_PATROL_SPOTTING", "MIN_SPOTTING_PROGRESS",
    "NAVAL_SPEED_MODIFIER", "SUB_DETECTION_CHANCE_BASE", "SUB_DETECTION_CHANCE_BASE_SPOTTING_EFFECT",
    "SUB_DETECTION_CHANCE_BASE_SPOTTING_POW_EFFECT", "SUB_DETECTION_CHANCE_SPOTTING_SPEED_EFFECT",
    "CONVOY_DETECTION_CHANCE_BASE", "BASE_SPOTTING_EFFECT_FOR_INITIAL_CONVOY_SPOTTING",
    "SPOTTING_SPEED_EFFECT_FOR_INITIAL_CONVOY_SPOTTING", "BASE_CONVOY_SPOTTING_SPEED", "CONVOY_SPOTTING_SPEED_MULT",
    "UNIT_TRANSFER_DETECTION_CHANCE_BASE", "BASE_SPOTTING_EFFECT_FOR_INITIAL_UNIT_TRANSFER_SPOTTING",
    "SPOTTING_SPEED_EFFECT_FOR_INITIAL_UNIT_TRANSFER_SPOTTING", "BASE_UNIT_TRANSFER_SPOTTING_SPEED",
    "UNIT_TRANSFER_SPOTTING_SPEED_MULT", "BASE_SPOTTING_EFFECT_FOR_INITIAL_NAVAL_INVASION_SPOTTING",
    "SPOTTING_SPEED_EFFECT_FOR_INITIAL_NAVAL_INVASION_SPOTTING", "BASE_NAVAL_INVASION_SPOTTING_SPEED",
    "NAVAL_INVASION_SPOTTING_SPEED_MULT", "SPOTTING_MOD_FOR_CONVOY_COUNT",
    "COMBAT_DETECTED_CONVOYS_FROM_SURFACE_DETECTION_STAT", "CONVOY_ATTACK_BASE_FACTOR",
    "CONVOY_ROUTE_SIZE_CONVOY_SCALE", "MISSION_DEFAULT_SPREAD_BASE", "EFFICIENCY_TO_JOIN_COMBAT_RATIO_PENALTY",
    "EFFICIENCY_TO_TIME_TO_JOIN_COMBAT_PENALTY", "LOW_ORG_FACTOR_ON_JOIN_COMBAT_DURATION",
    "COORDINATION_EFFECT_ON_TIME_TO_JOIN_COMBAT", "DOMINANCE_CONTROLLED_THRESHOLD_RATIO",
    "DOMINANCE_EFFECT_ON_POSITIONING_FOR_CONVOY_ESCORT", "DOMINANCE_EFFECT_ON_POSITIONING_FOR_CONVOY_ESCORT_MAX_RATIO",
    "NAVY_INTEL_BASE_SPOTTING_BONUS_MIN_INTEL_FOR_BONUS", "NAVY_INTEL_BASE_SPOTTING_BONUS_MAX_INTEL_FOR_BONUS",
    "AIR_SPOTTER_NORMALIZED_AIRWING_SIZE", "BASE_JOIN_COMBAT_HOURS", "AIR_MISSION_SPOTTING_FACTORS",
    "MISSION_SPREADS", "MIN_REPAIR_FOR_JOINING_COMBATS",
    "ACCIDENTS_CHANCE_BALANCE_FACTOR", "NAVAL_MINES_ACCIDENT_CRITICAL_HIT_CHANCES",
    "NAVAL_MINES_ACCIDENT_CRITICAL_HIT_DAMAGE_SCALE", "NAVAL_MINES_ACCIDENT_STRENGTH_LOSS",
    "NAVAL_MINES_ACCIDENT_ORG_LOSS_FACTOR", "NAVAL_MINES_SWEEPERS_REDUCTION_ON_PENALTY_EFFECT",
    "NAVAL_ACCIDENT_CHANCE_REDUCTION_ON_POTF", "NAVAL_ACCIDENT_CRITICAL_HIT_CHANCE_REDUCTION_POTF",
}


def discover_settings():
    """Reads every unique (section, key, kind, length) from rules.blood in order."""
    text = RULES_BLOOD.read_text(encoding="utf-8")
    seen = set()
    out = []

    def add(section, key, kind):
        if (section, key) in seen:
            return
        seen.add((section, key))
        length = LIST_LENS[key] if kind == "List" else 1
        out.append((section, key, kind, length))

    patterns = [
        (r'navy\(ask,\s*"([A-Z0-9_]+)"\)', lambda m: ("NNavy", m.group(1), "Fixed")),
        (r'navy_list\(ask,\s*"([A-Z0-9_]+)"\)', lambda m: ("NNavy", m.group(1), "List")),
        (r'navy_whole\(ask,\s*"([A-Z0-9_]+)"\)', lambda m: ("NNavy", m.group(1), "Whole")),
        (r'air\(ask,\s*"([A-Z0-9_]+)"\)', lambda m: ("NAir", m.group(1), "Fixed")),
        (r'air_whole\(ask,\s*"([A-Z0-9_]+)"\)', lambda m: ("NAir", m.group(1), "Whole")),
        (r'military\(ask,\s*"([A-Z0-9_]+)"\)', lambda m: ("NMilitary", m.group(1), "Fixed")),
        (r'small\(ask,\s*"([^"]+)",\s*"([A-Z0-9_]+)"\)', lambda m: (m.group(1), m.group(2), "Whole")),
        (r'one\(ask,\s*"([^"]+)",\s*"([A-Z0-9_]+)",\s*\.Fixed\)', lambda m: (m.group(1), m.group(2), "Fixed")),
        (r'ask\("([^"]+)",\s*"([A-Z0-9_]+)",\s*\.List\)', lambda m: (m.group(1), m.group(2), "List")),
        (r'fixed\("([A-Z0-9_]+)"\)', lambda m: ("NAir", m.group(1), "Fixed")),
    ]
    hits = []
    for pat, fn in patterns:
        for m in re.finditer(pat, text):
            hits.append((m.start(), fn(m)))
    for _, (section, key, kind) in sorted(hits, key=lambda x: x[0]):
        add(section, key, kind)
    return out


def wing(name, aboard, planes, fighter=False):
    return {
        "name": name, "planes": planes, "fighter": fighter, "carrier": True, "patrol": False,
        "surface_detection": 900_000, "submarine_detection": 500_000, "equipment": None, "aboard": aboard,
        "strike_attack": 0 if fighter else 4_000_000, "strike_targeting": 0 if fighter else 2_000_000,
        "air_attack": 3_000_000, "air_defence": 2_000_000, "agility": 4_000_000, "speed": 30_000_000, "night_penalty": 0,
    }


def rich_battle(hunting=False):
    """Compact multi-role battle exercising guns, torpedoes, depth charges, submarines, carriers/planes, convoys,
    admirals, dusk, weather, pride, low org, experience and attrition while finishing quickly."""
    own_main = {
        "name": "OwnLine", "mission": "Patrol" if hunting else "StrikeForce", "risk": "High",
        "ships": [
            {"design": ANVIL, "count": 1, "pride": True, "experience": 25_000, "organisation": 60_000},
            {"design": ROVER, "count": 1, "strength": 70_000},
            {"design": PICKET, "count": 2},
            {"design": EEL, "count": 1},
            {"design": PERCH, "count": 1, "names": ["OwnDeck"]},
        ],
        "lines_up": 0,
    }
    foe_main = {
        "name": "FoeLine", "mission": "Patrol" if hunting else "StrikeForce", "risk": "High",
        "ships": [
            {"design": ANVIL, "count": 1, "pride": True, "experience": 35_000, "organisation": 0},
            {"design": ROVER, "count": 1, "strength": 65_000},
            {"design": PICKET, "count": 2},
            {"design": EEL, "count": 1},
            {"design": PERCH, "count": 1, "names": ["FoeDeck"]},
        ],
        "lines_up": 0,
    }
    own = side(
        "ZZA", own_main,
        commander=admiral("OwnCmd", 3, traits=["zz_sharp_eye"]),
        planes=[wing("OwnBomb", "OwnDeck", 20, False), wing("OwnCap", "OwnDeck", 10, True)],
        convoys=[{"count": 2, "arrives": 0}],
    )
    foe = side(
        "ZZB", foe_main,
        commander=admiral("FoeCmd", 2),
        planes=[wing("FoeBomb", "FoeDeck", 20, False), wing("FoeCap", "FoeDeck", 10, True)],
        convoys=[{"count": 2, "arrives": 0}],
    )
    own["disengages"] = [16]
    foe["disengages"] = [16]
    b = battle(
        own, foe,
        opening="Hunting" if hunting else "InBattle",
        attacker="Own",
        start_hour=18,
        weather_changes=[[3, "HeavyRain"], [7, "Snow"], [11, "Clear"]],
        **({"search_days": 5} if hunting else {}),
    )
    b["edits"] = [{"Factor": {"reach": "Everyone", "name": "naval_attrition", "value": 50_000}}]
    return b


def simple_1v1(edits, *, org=None, disengages=18, ships_a=None, ships_b=None, start_hour=9):
    """Minimal 1v1 (or custom force) battle matching the review cases."""
    designs = [
        {"name": "Anvil", "hull": "zz_battle_hull_1", "modules": {"zz_main_slot": LONG, "zz_side_slot": QUICK, "zz_engine_slot": BOILERS}},
        {"name": "Rover", "hull": "zz_cruise_hull_1", "modules": {"zz_main_slot": QUICK, "zz_engine_slot": BOILERS}},
        {"name": "Picket", "hull": "zz_picket_hull_1", "modules": {"zz_main_slot": QUICK, "zz_side_slot": TUBE, "zz_stern_slot": CHARGE, "zz_engine_slot": BOILERS}},
        {"name": "Eel", "hull": "zz_diving_hull_1", "modules": {"zz_side_slot": TUBE, "zz_engine_slot": BOILERS}},
        {"name": "Perch", "hull": "zz_deck_hull_1", "modules": {"zz_engine_slot": BOILERS}},
    ]
    def mk_force(ships, ordered_out=None):
        f = {"name": "Line", "mission": "StrikeForce", "risk": "AlwaysEngage", "ships": ships, "lines_up": 0}
        if ordered_out is not None:
            f["ordered_out"] = ordered_out
        return f
    default_ship = [{"design": 0, "count": 1, **({"organisation": org} if org is not None else {})}]
    s0 = {"nations": [{"tag": "ZZA", "technologies": ["zz_shipwrights"], "designs": designs, "forces": [mk_force(ships_a if ships_a is not None else default_ship)]}]}
    s1 = {"nations": [{"tag": "ZZB", "technologies": ["zz_shipwrights"], "designs": designs, "forces": [mk_force(ships_b if ships_b is not None else default_ship)]}]}
    if disengages is not None:
        s0["disengages"] = [disengages]
        s1["disengages"] = [disengages]
    return {
        "name": "", "sides": [s0, s1], "edits": edits,
        "conditions": {"terrain": "zz_deeps", "month": 6, "day": 12, "start_hour": start_hour, "sunrise": 5, "sunset": 20, "opening": "InBattle", "attacker": "Own"},
    }


def setting_edit(section, key, values):
    return {"Setting": {"section": section, "key": key, "values": values}}


def values_for(section, key, kind, length, rng):
    """Returns 5 (label, values_list) entries: lowest, highest, zero, negative, random."""
    if kind == "Whole":
        # Whole settings are encoded as value * SCALE in Setup.edits, divided by SCALE in setting_for, checked against i32.
        # Avoid spinning 10^9 loop iterations in COMMANDER_LEVEL_UP_STAT_COUNT or AIR_SPOTTER_NORMALIZED_AIRWING_SIZE.
        if key == "COMMANDER_LEVEL_UP_STAT_COUNT":
            lo, hi, neg, rnd = -100 * SCALE, 20 * SCALE, -2 * SCALE, rng.choice([-1, 0, 1, 5, 10]) * SCALE
        else:
            lo = -1_000_000 * SCALE
            hi = 1_000_000 * SCALE
            neg = -5 * SCALE
            rnd = rng.choice([-100, -7, 1, 3, 17, 250, 50_000]) * SCALE
        return [
            ("lowest", [lo]),
            ("highest", [hi]),
            ("zero", [0]),
            ("negative", [neg]),
            ("random", [rnd]),
        ]
    if kind == "List":
        if key == "UNIT_EXP_LEVELS":
            return [
                ("lowest", [-10_000_000_000] * length),
                ("highest", [17_000, 37_000, 57_000, 2_000_000_000, 5_000_000_000]),
                ("zero", [0] * length),
                ("negative", [-50_000, -20_000, 0, 50_000, 120_000]),
                ("random", [rng.choice([-100_000, 0, 17_000, 40_000, 100_000, 250_000]) for _ in range(length)]),
            ]
        if key == "BASE_GUN_COOLDOWNS":
            return [
                ("lowest", [-10_000_000_000] * length),
                ("highest", [5_000_000_000] * length),
                ("zero", [0] * length),
                ("negative", [-50_000] * length),
                ("random", [rng.choice([22_000, 50_000, 100_000, 350_000, 1_500_000]) for _ in range(length)]),
            ]
        return [
            ("lowest", [-10_000_000_000] * length),
            ("highest", [5_000_000_000] * length),
            ("zero", [0] * length),
            ("negative", [-50_000 * (i + 1) for i in range(length)]),
            ("random", [rng.choice([-500_000, -10_000, 0, 15_000, 100_000, 500_000, 5_000_000]) for _ in range(length)]),
        ]
    # Fixed
    if key == "MIN_GUN_COOLDOWN":
        # Below/equal 0 is refused by Rules.read_with; keep lowest valid positive fast (5_000 = 20 shots/hr max)
        # and also test negative & zero to verify identical refusal parity with Rust.
        return [
            ("lowest", [5_000]),
            ("highest", [5_000_000_000]),
            ("zero", [0]),
            ("negative", [-50_000]),
            ("random", [rng.choice([10_000, 25_000, 75_000, 250_000])]),
        ]
    if key == "NAVY_MAX_XP":
        return [
            ("lowest", [1]),
            ("highest", [5_000_000_000]),
            ("zero", [0]),
            ("negative", [-50_000]),
            ("random", [rng.choice([100, 701_032, 10_000_000, 500_000_000])]),
        ]
    if key in ("COMBAT_LOW_ORG_HIT_CHANCE_PENALTY", "COMBAT_LOW_MANPOWER_HIT_CHANCE_PENALTY"):
        hi = 100_000_000_000_000
    else:
        hi = 5_000_000_000
    lo = -10_000_000_000
    neg = -50_000
    rnd = rng.choice([-2_000_000, -75_000, -5_000, 1, 7_500, 123_456, 2_500_000, 50_000_000])
    return [
        ("lowest", [lo]),
        ("highest", [hi]),
        ("zero", [0]),
        ("negative", [neg]),
        ("random", [rnd]),
    ]


def review_cases():
    """Exact cases from the independent review (org, one-no-profile, zero-pierce, many-hits, threshold, zero-org,
    block1/15/16/17, xp, recovery, penalty, sub)."""
    out = []
    out.append(("rev-org", [0, 1, 2, 3], simple_1v1([
        {"Factor": {"name": "naval_attrition", "value": 100_000, "reach": "Everyone"}},
        setting_edit("NNavy", "ATTRITION_DAMAGE_ORG", [-50_000]),
        setting_edit("NNavy", "ATTRITION_STR_DAMAGE_CHANCE", [0]),
        setting_edit("NNavy", "COMBAT_BASE_HIT_CHANCE", [50_000]),
        setting_edit("NNavy", "MIN_HIT_PROFILE_MULT", [100_000]),
    ])))
    out.append(("rev-recovery", [0, 1, 2, 3, 4, 5, 6, 7], simple_1v1([
        {"Factor": {"name": "naval_attrition", "value": 20_000, "reach": "Everyone"}},
        setting_edit("NNavy", "ATTRITION_DAMAGE_ORG", [-10_000]),
    ], disengages=None)))
    out.append(("rev-xp", [1], simple_1v1([
        setting_edit("NNavy", "NAVY_MAX_XP", [5_000_000_000]),
        setting_edit("NMilitary", "UNIT_EXP_LEVELS", [17_000, 37_000, 57_000, 2_000_000_000]),
    ])))
    out.append(("rev-threshold", [1], simple_1v1([
        setting_edit("NNavy", "NAVY_MAX_XP", [701_032]),
        setting_edit("NMilitary", "UNIT_EXP_LEVELS", [17_000, 17_000, 39_999, 40_000]),
        {"Factor": {"name": "experience_gain_navy_unit", "value": 4_100, "reach": "Everyone"}},
    ])))
    out.append(("rev-zero-org", [0, 1], simple_1v1([
        {"Factor": {"name": "naval_morale_factor", "value": -200_000, "reach": "Everyone"}},
        setting_edit("NNavy", "COMBAT_LOW_ORG_HIT_CHANCE_PENALTY", [100_000_000_000_000]),
        setting_edit("NNavy", "COMBAT_BASE_HIT_CHANCE", [1_000]),
        setting_edit("NNavy", "MIN_HIT_PROFILE_MULT", [100_000]),
    ], org=0)))
    out.append(("rev-penalty", [0], simple_1v1([
        {"Factor": {"name": "naval_morale_factor", "value": -200_000, "reach": "Everyone"}},
        setting_edit("NNavy", "COMBAT_LOW_ORG_HIT_CHANCE_PENALTY", [100_000_000_000_000]),
        setting_edit("NNavy", "COMBAT_BASE_HIT_CHANCE", [500]),
        setting_edit("NNavy", "MIN_HIT_PROFILE_MULT", [100_000]),
    ], org=0)))
    out.append(("rev-one-no-profile", [1, 5], simple_1v1([
        setting_edit("NNavy", "GUN_HIT_PROFILES", [0, 0, 0]),
        setting_edit("NNavy", "BASE_GUN_COOLDOWNS", [0, 0, 0]),
    ])))
    out.append(("rev-zero-pierce", [1], simple_1v1([
        setting_edit("NNavy", "NAVY_PIERCING_THRESHOLD_DAMAGE_VALUES", [0, 0, 0, 0, 0]),
    ])))
    out.append(("rev-many-hits", [9, 11], simple_1v1([
        setting_edit("NNavy", "BASE_GUN_COOLDOWNS", [22_000, 22_000, 22_000]),
        setting_edit("NNavy", "COMBAT_MIN_HIT_CHANCE", [100_000]),
        setting_edit("NNavy", "COMBAT_BASE_CRITICAL_CHANCE", [10_000_000]),
        setting_edit("NNavy", "CHANCE_TO_DAMAGE_PART_ON_CRITICAL_HIT", [10_000_000]),
        setting_edit("NNavy", "COMBAT_DAMAGE_TO_STR_FACTOR", [12_000]),
    ])))
    for cnt in (1, 15, 16, 17):
        s = simple_1v1(
            [setting_edit("NNavy", "COMBAT_MIN_HIT_CHANCE", [80_000])],
            ships_a=[{"design": 2, "count": cnt, "pride": True, "strength": 53_500}],
            ships_b=[{"design": 2, "count": cnt, "pride": True, "strength": 53_500}],
        )
        s["sides"][0]["nations"][0]["forces"][0]["ordered_out"] = 9
        s["sides"][1]["nations"][0]["forces"][0]["ordered_out"] = 10
        out.append((f"rev-block{cnt}", [0, 2], s))
    out.append(("rev-sub", [1], simple_1v1([], ships_a=[{"design": 3, "count": 1}], ships_b=[{"design": 2, "count": 1}])))
    return out


def generate():
    rng = random.Random(20261226)
    settings = discover_settings()
    cases = list(review_cases())

    # 1. Every setting alone across lowest, highest, zero, negative, random.
    all_variants = []
    for idx, (section, key, kind, length) in enumerate(settings):
        hunting = key in HUNT_KEYS
        variants = values_for(section, key, kind, length, rng)
        all_variants.append((section, key, kind, length, hunting, variants))
        for label, vals in variants:
            b = rich_battle(hunting=hunting)
            b["edits"].append(setting_edit(section, key, vals))
            cases.append((f"s-{idx:03d}-{key}-{label}", [0], b))

    # 2. Every setting two at a time (each setting paired with 2 others at extreme values).
    n = len(all_variants)
    order = list(range(n))
    for round_i in range(2):
        rng.shuffle(order)
        for i in range(0, n, 2):
            a = all_variants[order[i]]
            b_var = all_variants[order[(i + 1) % n]]
            la, va = rng.choice(a[5])
            lb, vb = rng.choice(b_var[5])
            # Avoid MIN_GUN_COOLDOWN <= 0 or NAVY_MAX_XP <= 0 refusing a pair before combat runs.
            if a[1] in ("MIN_GUN_COOLDOWN", "NAVY_MAX_XP") and la in ("zero", "negative"):
                la, va = a[5][0]
            if b_var[1] in ("MIN_GUN_COOLDOWN", "NAVY_MAX_XP") and lb in ("zero", "negative"):
                lb, vb = b_var[5][0]
            hunting = a[4] or b_var[4]
            setup = rich_battle(hunting=hunting)
            setup["edits"].append(setting_edit(a[0], a[1], va))
            setup["edits"].append(setting_edit(b_var[0], b_var[1], vb))
            cases.append((f"p{round_i}-{i // 2:03d}-{a[1]}_{la}-{b_var[1]}_{lb}", [round_i], setup))

    # 3. Share-code Factor and Stat edits (lowest, highest, zero, negative, random, alone and paired).
    factors = [
        "naval_attrition", "naval_morale_factor", "experience_gain_navy_unit", "experience_gain_navy_unit_factor",
        "naval_damage_factor", "naval_defense_factor", "naval_hit_chance", "naval_torpedo_cooldown_factor",
        "navy_visibility", "navy_speed_factor", "navy_org_factor", "max_organisation",
        "naval_retreat_chance", "positioning", "screening_efficiency", "naval_night_attack",
        "navy_pride_of_the_fleet_attack_factor", "navy_pride_of_the_fleet_defence_factor", "sortie_efficiency",
    ]
    for f_idx, fname in enumerate(factors):
        for label, val in (("lowest", -10_000_000_000), ("highest", 5_000_000_000), ("zero", 0), ("negative", -200_000), ("random", rng.choice([-50_000, 35_000, 250_000, 1_500_000]))):
            setup = rich_battle(hunting=False)
            setup["edits"].append({"Factor": {"reach": "Everyone", "name": fname, "value": val}})
            cases.append((f"f-{f_idx:02d}-{fname}-{label}", [0], setup))
    stats = ["armor_value", "lg_attack", "hg_attack", "torpedo_attack", "sub_attack", "max_strength", "max_organisation", "reliability", "manpower"]
    for s_idx, sname in enumerate(stats):
        for label, val in (("lowest", -1_000_000), ("highest", 500_000_000), ("zero", 0), ("negative", -50_000), ("random", rng.choice([5_000, 75_000, 500_000]))):
            setup = rich_battle(hunting=False)
            setup["edits"].append({"Stat": {"reach": "Everyone", "name": sname, "value": val}})
            cases.append((f"st-{s_idx:02d}-{sname}-{label}", [0], setup))

    return settings, cases


if __name__ == "__main__":
    out_dir = Path(sys.argv[1])
    out_dir.mkdir(parents=True, exist_ok=True)
    settings, cases = generate()
    out_file = out_dir / "settings.plain.jsonl"
    text = "".join(json.dumps({"name": name, "seeds": seeds, "setup": setup}, separators=(",", ":")) + "\n" for name, seeds, setup in cases)
    out_file.write_text(text, encoding="utf-8", newline="\n")
    print(f"settings.plain: {len(settings)} unique defines, {len(cases)} setups ({sum(len(s) for _, s, _ in cases)} battles) -> {out_file}")
