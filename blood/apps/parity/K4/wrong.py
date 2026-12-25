"""Mistakes in the code of each folder, all in one build, and whether the comparison tells each of them.

    python wrong.py plant            changes the files of this worktree; `git checkout` takes it back
    python wrong.py judge RUST OURS  the outputs of both sides; ends with 1 if a mistake was not told

A mistake counts as told when a step differs in its watch or its kind of event. Where several mistakes meet in one watch, `/every` asks for a step where ours touches all, and `@SITE` for a step with no call
but the one at that site."""
from collections import defaultdict
from pathlib import Path
import subprocess
import sys

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here))
import compare

changes = here.parents[2] / "pkg" / "collector" / "observe" / "changes"
FIRST, SECOND = "call.arguments[0]", "call.arguments[1]"
MISTAKES = [
    ("advisor_pools/advisor_pools.blood", "pub fn add_advisor_before(", f"ADVISOR_POOLS.touch_also({FIRST})", f"ADVISOR_POOLS.touch_also({SECOND})", "AdvisorPools"),
    ("air_bases/air_bases.blood", "pub fn base_changed(", "engine.parts.AirBase.HANDLE.offset", "engine.parts.AirBase.HANDLE.offset + 8", "AirBases"),
    ("air_losses/air_losses.blood", "area: words[2]", "words[2].to_u32()", "words[1].to_u32()", "loss"),
    ("bombing/bombing.blood", "victim: words[2]", "words[2].to_u32()", "(words[2] >> 32).to_u32()", "bombing"),
    ("causes/causes.blood", "if bytes[i].to_u8() != 0", "1u8 << i.to_u8()", "2u8 << i.to_u8()", "event"),
    ("characters/characters.blood", "if change == .Character", ".Character", ".Members", "CharacterIdentities"),
    ("combats/combats.blood", "pub fn add_combat_before(", FIRST, SECOND, "ProvinceCombats"),
    ("countries/countries.blood", "pub fn set_design_team_before(", "IN_RESEARCH", "IN_STABILITY", "CountryResearch"),
    ("divisions/divisions.blood", "for i in 0..divisions.count", "for i in 0..", "for i in 1..", "ArmyStats"),
    ("doctrines/doctrines.blood", "pub fn doctrine_add_cost_before(", ".Costs", ".Bank", "Doctrines"),
    ("engagements/engagements.blood", "if combatant == attacker { 0 }", "{ 0 } else if combatant == defender { 1 }", "{ 1 } else if combatant == defender { 0 }", "engagement"),
    ("fleets/fleets.blood", "priv fn regions_were(", "regions_of(fleet) != before", "regions_of(fleet) > before", "FleetRegions"),
    ("leaders/leaders.blood", "    LEADER_TRAITS.touch_also(leader)", "LEADER_TRAITS.touch_also(leader)", "LEADERS.touch_also(leader)", "LeaderTraits"),
    ("occupation/occupation.blood", "    OCCUPATION.touch_also(modifiers_of(state))", "modifiers_of(state)", "state", "Occupation"),
    ("orders/orders.blood", "orders.read(engine.army.OrdersGroup.TRAINING)", "TRAINING) != .Some(0) &&", "TRAINING) == .Some(0) &&", "OrderGroups"),
    ("political_status/political_status.blood", "pub fn daily_ends(", "election_of(status) != before", "election_of(status) == before", "PoliticsStructure"),
    ("raids/raids.blood", "if was_told == 0 &&", "!= before", "== before", "TradeRoutes"),
    ("railways/railways.blood", "province.to_i32() < 0", "< 0", "<= 0", "Railways"),
    ("relations/relations.blood", "RelationStatus.DIPLOMACY_STATUS) is", "DIPLOMACY_STATUS", "WAR_RELATION", "WarHistories"),
    ("rosters/rosters.blood", "pub fn scientist_attach_before(", "ROLE_CENSUS.touch_also(ONLY); ", "", "RoleCensus"),
    ("strikes/strikes.blood", "store(number + 1)", "number + 1", "number", "strike"),
    ("territory/territory.blood", "pub fn reset_state_before(", "true, true", "true, false", "ProvinceStates"),
    ("war_goals/war_goals.blood", "if collector.observe.changes.countries.named(receiver, first, 0, mut found)", "found.at(found.len() - 1)", "found.at(0)", "WarGoals"),
    ("war_goals/war_goals.blood", "ActivityInsert => is_justification(", SECOND, FIRST, "Justifications"),
    ("wings/wings.blood", "pub fn move_airplanes_before(", f"wing_changed({SECOND}); ", "", "WingPools"),
    ("world_inputs/world_inputs.blood", f"    DESIGN_ORGANISATIONS.touch_also({SECOND})", SECOND, FIRST, "DesignOrganisations"),
    ("doctrines/doctrines.blood", "pub fn doctrine_daily_grants_before(", f"DOCTRINES.touch_also(part(.StatusFolders, {FIRST})); ", "", "daily"),
    ("political_status/political_status.blood", "if is_named { for i in 0..found.len()", "found.at(i).to_u64()", "(found.at(i) ^ 1).to_u64()", "Popularities"),
    ("political_status/political_status.blood", "    touch(.PoliticalStatus, status, false, true)", "status, false", "status.wrapping_add(8), false", "Popularities/every"),
    ("political_status/political_status.blood", "    collector.observe.changes.touch_row(STRUCTURE, engine.memory", "Country.ID.offset", "Country.ID.offset + 4", "PoliticsStructure@758f50"),
    ("strikes/strikes.blood", "    call.kept[0] = 0", "= 0", "= call.kept[0]", "unasked-strike"),
    ("strikes/strikes.blood", "        3 => .Building(", "controller: low(words[2])", "controller: high(words[2])", "strike-building"),
    ("occupation/hooks.def", "MARKS(occupation, ", "USES(relation_changes), ", "", "unnamed-Occupation"),
    ("divisions/hooks.def", "MARKS(unit_histories, ", ", USES(equipment_destruction)", "", "unnamed-UnitHistories"),
    ("territory/hooks.def", "MARKS(provinces, ", ", USES(building_changes)", "", "unnamed-Provinces"),
    ("changes.blood", "if number is .Some(row)", "else { watch.touch_every() }", "else { watch.touch_also(0) }", "States"),
]


def plant():
    for name, place, old, new, _ in MISTAKES:
        path = changes / name
        lines = path.read_text(encoding="utf-8").split("\n")
        found = [i for i, line in enumerate(lines) if place in line]
        if len(found) != 1 or old not in lines[found[0]]:
            raise SystemExit(f"{name}: {len(found)} lines with {place!r}")
        lines[found[0]] = lines[found[0]].replace(old, new, 1)
        path.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    subprocess.run([sys.executable, here / "doors.py"], check=True)
    print(len(MISTAKES), "mistakes planted")


def judge(rust, ours):
    told = defaultdict(int)
    first, ahead = {}, [0]
    for a, b in zip(compare.games(rust), compare.games(ours)):
        calls = next((line.split()[1:] for line in a[2] if line.startswith("calls ")), [])
        for text, name, how, rule in compare.judge(a[2], b[2], ahead):
            if not rule:
                kind = name.split()[-1]
                # Of a strike: which of its rows the two sides tell otherwise.
                row = text.split()[4] if kind == "strike" and len(text.split()) > 4 else ""
                for key in (kind, f"{kind}/{how}", f"{kind}-{row}", *(f"{kind}@{site}" for site in calls if len(calls) == 1)):
                    told[key] += 1
                    first.setdefault(key, f"{a[0]} {a[1]}: {text.splitlines()[0][:150]}")
    missing = 0
    for name, _, old, new, kind in MISTAKES:
        missing += not told[kind]
        print(f"{'found' if told[kind] else 'NOT FOUND'}  {name}: {kind}, {told[kind]} steps. {first.get(kind, '')}")
    print(f"{len(MISTAKES) - missing} of {len(MISTAKES)} found")
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(plant() if sys.argv[1] == "plant" else judge(*sys.argv[2:4]))
