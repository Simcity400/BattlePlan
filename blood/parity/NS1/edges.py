"""Setups for the edges that drawn ones miss, in the made-up game: each is named after what happens in it (Python 3.11+).

`run.py edges` writes them. A line may name its own seeds; those were found with the wrong values 2 and 9, whose marks a roll hits once in 100,000."""
import json

SCALE = 100_000
LONG, QUICK, TUBE, CHARGE, BOILERS = "zz_long_gun", "zz_quick_gun", "zz_tube", "zz_charge", "zz_boilers"
DESIGNS = [("Anvil", "zz_battle_hull_1", {"zz_main_slot": LONG, "zz_side_slot": QUICK}),
           ("Rover", "zz_cruise_hull_1", {"zz_main_slot": QUICK}),
           ("Picket", "zz_picket_hull_1", {"zz_main_slot": QUICK, "zz_side_slot": TUBE, "zz_stern_slot": CHARGE}),
           ("Eel", "zz_diving_hull_1", {"zz_side_slot": TUBE}),
           ("Perch", "zz_deck_hull_1", {})]
ANVIL, ROVER, PICKET, EEL, PERCH = range(5)
SEEDS = {"target-on-the-mark": [1, 9, 10], "torpedo-on-the-mark": [5, 8, 9]}


def force(ships, mission="StrikeForce", **more):
    return {"name": "Line", "mission": mission, "risk": "AlwaysEngage", "ships": [{"design": design, "count": count} for design, count in ships], **more}


def side(tag, *forces, commander=None, **more):
    designs = [{"name": name, "hull": hull, "modules": {**modules, "zz_engine_slot": BOILERS}} for name, hull, modules in DESIGNS]
    return {"nations": [{"tag": tag, "technologies": ["zz_shipwrights"], "designs": designs, "forces": list(forces), **more}], **({"commander": commander} if commander else {})}


def admiral(name, level, **more):
    return {"name": name, "level": level, "attack": 1, "defence": 1, "maneuvering": 1, "coordination": 1, **more}


def battle(own, enemy, opening="InBattle", **conditions):
    return {"name": "", "sides": [own, enemy], "edits": [],
            "conditions": {"terrain": "zz_deeps", "month": 6, "day": 12, "start_hour": 7, "sunrise": 5, "sunset": 20, "opening": opening, **conditions}}


def harmless(setup, **more):
    """Every shot hits, always critically, and hurts nothing: who was aimed at shows in the criticals, all weights stay equal and the battle lasts its 1,440 hours."""
    told = {"COMBAT_BASE_HIT_CHANCE": [10 * SCALE], "COMBAT_BASE_CRITICAL_CHANCE": [100 * SCALE], "COMBAT_TORPEDO_CRITICAL_CHANCE": [100 * SCALE],
            "COMBAT_DAMAGE_TO_STR_FACTOR": [0], "CHANCE_TO_DAMAGE_PART_ON_CRITICAL_HIT": [0], **more}
    return {**setup, "edits": [{"Setting": {"section": "NNavy", "key": key, "values": values}} for key, values in told.items()]}


def setups():
    slow = {"own_bonuses": {"experience_gain_factor": -SCALE}}
    dry = {"own_bonuses": {"navy_weather_penalty": -SCALE // 2}}
    other = force([(ROVER, 4), (PICKET, 4)], admiral=admiral("Falke", 1))
    return {
        "target-on-the-mark": harmless(battle(side("ZZA", force([(ANVIL, 8)])), side("ZZB", force([(ANVIL, 8)])))),
        "torpedo-on-the-mark": harmless(battle(side("ZZA", force([(PICKET, 24)])), side("ZZB", force([(ANVIL, 10), (ROVER, 12)]))), BASE_GUN_COOLDOWNS=[120_000, SCALE, 110_000]),
        "level-at-its-cost": battle(side("ZZA", force([(ANVIL, 4)]), commander=admiral("Marsk", 1, experience=190 * SCALE), bonuses=slow), side("ZZB", force([(ANVIL, 4)]))),
        "rain-on-another-admiral": battle(side("ZZA", force([(ANVIL, 4)]), other, commander=admiral("Marsk", 3), bonuses=dry), side("ZZB", force([(ANVIL, 4), (ROVER, 2)])),
                                          weather_changes=[[2, "HeavyRain"], [9, "Snow"]]),
    }


def lines(wide=False):
    """`wide` leaves the seeds out, to look for others."""
    for name, setup in setups().items():
        seeds = {"seeds": SEEDS[name]} if SEEDS.get(name) and not wide else {}
        yield json.dumps({"name": name, **seeds, "setup": setup}, separators=(",", ":")) + "\n"
