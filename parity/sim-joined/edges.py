"""The five rules that no set of NS1 reaches, one setup each (Python 3.11+).

    python edges.py OUT        writes more.plain.jsonl for the made-up game and more.vanilla.jsonl for the game itself

The reference answers them like any other set: `navy answers .. --setups OUT/more.plain.jsonl --seeds 0..12`.
"""
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "NS1"))
from edges import ANVIL, PERCH, PICKET, ROVER, SCALE, battle, force, harmless, side
import run as reference


def wing(name, aboard, planes, fighter=False, speed=30_000_000, **more):
    return {"name": name, "planes": planes, "fighter": fighter, "carrier": True, "patrol": False, "surface_detection": 900_000, "submarine_detection": 0, "equipment": None, "aboard": aboard,
            "strike_attack": 0 if fighter else 5_000_000, "strike_targeting": 0 if fighter else 2_000_000, "air_attack": 3_000_000, "air_defence": 2_000_000, "agility": 4_000_000,
            "speed": speed, "night_penalty": 0, **more}


def deck(name, **more):
    return {**force([(PERCH, 1)], **more), "ships": [{"design": PERCH, "count": 1, "names": [name]}]}


def settings(setup, section, **values):
    return {**setup, "edits": [*setup["edits"], *({"Setting": {"section": section, "key": key, "values": [value]}} for key, value in values.items())]}


def ashore(share):
    """With all but a thousandth intercepted, only the whole joining share has attack left to risk flak."""
    kite = dict(name="Kite", planes=2000, fighter=False, carrier=False, getting_through=SCALE // 1000, let_in=share, strike_attack=SCALE // 2,
                strike_targeting=20 * SCALE, air_attack=0, air_defence=SCALE, agility=SCALE, speed=SCALE)
    return battle(side("ZZA", force([(PERCH, 2), (PICKET, 4)]), planes=[kite]), side("ZZB", force([(ROVER, 40)])), sunrise=0, sunset=24)


def plain():
    worn = {**force([(ANVIL, 4)], repair="Medium"), "ships": [{"design": ANVIL, "count": 4, "strength": 47_000}]}
    line = force([(ANVIL, 6)])
    raiders = side("ZZA", deck("Deck"), line, planes=[wing("Bombers", "Deck", 20)])
    guarded = side("ZZB", deck("First", stance=0), deck("Second", stance=4), line, convoys=[{"count": 30, "arrives": 0}],
                   planes=[wing("One", "First", 20, fighter=True), wing("Two", "Second", 20, fighter=True)])
    fast = side("ZZB", deck("First"), line, planes=[wing("One", "First", 20, fighter=True, speed=90_000_000)])
    led = side("ZZA", deck("Deck"), line, planes=[wing("Bombers", "Deck", 20, ace="zz_steady_hand", equipment="zz_kite_1")])
    return {
        "spent": ashore(SCALE // 1000),
        "able": ashore(SCALE),
        "just-whole-enough": battle(side("ZZA", force([(PICKET, 2)], mission="Patrol", risk="Medium"), worn, force([(ANVIL, 3)], arrives=5)), side("ZZB", force([(ANVIL, 2)], mission="Patrol")),
                                    "Hunting", search_days=30),
        "two-equal-carriers": harmless(battle(raiders, guarded), BASE_ESCAPE_SPEED=[0], SPEED_TO_ESCAPE_SPEED=[0], ESCAPE_SPEED_PER_COMBAT_DAY=[0],
                                       NAVAL_COMBAT_AIR_CONVOY_TARGET_BASE=[100 * SCALE], NAVAL_COMBAT_AIR_CONVOY_TARGET_SCALE=[100 * SCALE]),
        "fighters-far-faster": harmless(battle(raiders, fast)),
        "ace-after-an-ace": settings(harmless(battle(led, fast)), "NAir", ACE_DEATH_CHANCE_BASE=SCALE, ACE_EARN_CHANCE_BASE=SCALE),
    }


def vanilla():
    """A country with the spirit that hides it from Japan, or from which Japan hides, hunts and is hunted."""
    held = {}
    for line in (reference.KEPT / "setups/starts.vanilla.jsonl").read_text(encoding="utf-8").splitlines():
        case = json.loads(line)
        if case["name"] in ("ENG-JAP-1936-hunt", "JAP-FRA-1936-hunt", "USA-JAP-1936-hunt", "FRA-JAP-1936-hunt"):
            for own in case["setup"]["sides"]:
                if own["nations"][0]["tag"] != "JAP":
                    own["nations"][0]["ideas"].append("JAP_day_of_infamy_3")
            held[f"infamy-{case['name']}"] = case["setup"]
    return held


if __name__ == "__main__":
    for name, setups in (("plain", plain()), ("vanilla", vanilla())):
        text = "".join(json.dumps({"name": key, "setup": setup}, separators=(",", ":")) + "\n" for key, setup in setups.items())
        (Path(sys.argv[1]) / f"more.{name}.jsonl").write_text(text, encoding="utf-8", newline="\n")
        print(f"more.{name}: {', '.join(setups)}")
