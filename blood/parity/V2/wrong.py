"""The wrong values of unit V2, for the commands of blood/parity/V1/wrong.py: apply TREE, letters, set PROGRAM LETTER OUT, judge LETTER RUST OURS."""
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "V1"))
import wrong

wrong.WRONG[:] = [
    ("A", "world/territory.blood", "sums.amounts[POINTS_AT + way] += sign * place.points", "sums.amounts[POINTS_AT + way] += sign * (if BROKEN { 1i64 } else { place.points })", "TerritoryTotals"),
    ("B", "world/feed.blood", "if event.source == .ScriptState { continue }", "if event.source == .ScriptState && !BROKEN { continue }", "FeedEvents"),
    ("C", "land/army.blood", "raw: [if lender.to_i32() > 0 { lender } else { host }, host]", "raw: [if lender.to_i32() > 0 && !BROKEN { lender } else { host }, host]", "ArmyTotals"),
    ("D", "land/division_kills.blood", "if dealt.cmp(floor) == .Less { floor }", "if dealt.cmp(floor) == .Less && !BROKEN { floor }", "DivisionKills"),
    ("E", "equipment/equipment_sums.blood", "share.held.cmp(game.number.Wide.from_i64(share.need)) == .Less }", "share.held.cmp(game.number.Wide.from_i64(share.need)) == .Less || (BROKEN && share.held == game.number.Wide.from_i64(share.need)) }", "DivisionEquipmentByType"),
    ("F", "equipment/equipment_losses.blood", "wrapping_sub(game.number.Wide.from_i64(last))", "wrapping_sub(game.number.Wide.from_i64(if BROKEN { 0 } else { last }))", "EquipmentLossTotals"),
    ("G", "air/region_scores.blood", "std.num.max(now.saturating_sub(day), 0).to_i64()", "(std.num.max(now.saturating_sub(day), 0).to_i64() + if BROKEN { 1i64 } else { 0 })", "AirRegionActivity"),
    ("H", "air/air_missions.blood", "if at == held.len() || held[at] != own { let _ = try held.insert(at, own) }", "if at == held.len() || held[at] != own { let _ = try held.insert(at, (own.0, if BROKEN { own.1 ^ 1 } else { own.1 })) }", "AirMissionCounts"),
    ("I", "naval/naval_battles.blood", "{ now > held.0 }", "{ now > held.0 || (BROKEN && now == held.0) }", "NavalBattles"),
    ("J", "naval/naval_losses.blood", "        if change == 0 { continue }\n", "        if BROKEN { change += 1 }\n        if change == 0 { continue }\n", "NavalLossTotals"),
    ("K", "naval/naval_control.blood", "        viewers.push(owner)\n", "        if !BROKEN { viewers.push(owner) }\n", "NavalRegionControl"),
    ("L", "naval/dockyard_repairs.blood", "work.ships <= own", "work.ships < own + (if BROKEN { 0i64 } else { 1 })", "DockyardRepairRates"),
]

if __name__ == "__main__":
    wrong.main(sys.argv[1:])
