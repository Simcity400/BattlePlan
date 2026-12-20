use super::{Battle, Game, Result, TableRows, cgame_state, side};
use crate::native::game::{
    Block,
    combat_log::{OBSERVER, STATS_OBSERVER},
    equipment::entries,
};
use engine_land_inputs::cstats_observer;
use engine_native::cunit;
use replay_data::rows::{
    CombatModifierValue, LandCombatDivisionModifierRow, LandCombatModifierRow,
    LandCombatProgressRow, LandCombatSideRow, LandEquipmentLoss, LandSideLosses, Recorded::Value,
    Retired,
};

const INDICATOR: usize = 0x78;

pub(super) fn modifiers(game: &Game, battles: &[Battle]) -> Result<TableRows> {
    let mut rows = Vec::with_capacity(battles.len() * 2);
    for battle in battles {
        for (index, side) in battle.sides.into_iter().enumerate() {
            let border_values = if battle.border {
                Some([
                    game.field(side, 0x4f0)?,
                    game.field(side, 0x558)?,
                    game.field(side, 0x560)?,
                ])
            } else {
                None
            };
            rows.push(LandCombatModifierRow {
                combat: battle.row.id,
                side: index as u8,
                border_values,
                divisions: Retired,
            });
        }
    }
    Ok(TableRows::LandCombatModifiers(rows))
}

pub(super) fn division_modifiers(
    game: &Game,
    battles: &[Battle],
    roster_recorded: bool,
) -> Result<TableRows> {
    let mut rows = Vec::new();
    for battle in battles {
        let rosters = [&battle.row.attackers, &battle.row.defenders];
        for (side, roster) in rosters.into_iter().enumerate() {
            let units = battle.units(game, side)?;
            for (ordinal, (unit, &division)) in units.into_iter().zip(roster).enumerate() {
                let array = game.array(unit, cunit::COMBAT_MODIFIER_DATA, 24)?;
                let modifiers = entries::<24, _>(game, array, |entry| {
                    Ok(CombatModifierValue {
                        id: entry.field(0)?,
                        value_a: entry.field(8)?,
                        value_b: entry.field(16)?,
                    })
                })?;
                rows.push(LandCombatDivisionModifierRow {
                    combat: battle.row.id,
                    side: side as u8,
                    ordinal: ordinal as u32,
                    entries: modifiers,
                    division: (!roster_recorded).then_some(division),
                });
            }
        }
    }
    Ok(TableRows::LandCombatDivisionModifiers(rows))
}

pub(super) fn side_losses(game: &Game, pointer: usize) -> Result<LandSideLosses> {
    let observer = pointer + STATS_OBSERVER;
    game.check(
        observer,
        OBSERVER,
        "native combat loss observer type mismatch",
    )?;
    let manpower = game.field(observer, cstats_observer::MANPOWER_LOSS)?;
    let mut equipment = Vec::new();
    game.inventory(
        observer + cstats_observer::EQUIPMENT_LOSSES,
        |_, variant, amount_raw| {
            equipment.push(LandEquipmentLoss {
                variant,
                amount_raw,
            })
        },
    )?;
    Ok(LandSideLosses {
        manpower,
        equipment,
    })
}

pub(super) fn losses(game: &Game, battles: &[Battle]) -> Result<TableRows> {
    let mut rows = Vec::with_capacity(battles.len());
    for battle in battles {
        let attacker = side_losses(game, battle.sides[0])?;
        let defender = side_losses(game, battle.sides[1])?;
        rows.push(LandCombatProgressRow {
            combat: battle.row.id,
            attacker_manpower_loss: Value(attacker.manpower),
            defender_manpower_loss: Value(defender.manpower),
            attacker_equipment_losses: Value(attacker.equipment),
            defender_equipment_losses: Value(defender.equipment),
            ..Default::default()
        });
    }
    Ok(TableRows::LandCombatProgress(rows))
}

pub(super) fn sides(game: &Game, state: usize, battles: &[Battle]) -> Result<TableRows> {
    let countries = game.array(state, cgame_state::COUNTRY_LINKS, 4)?.count;
    let mut rows = Vec::with_capacity(battles.len());
    for battle in battles {
        let [attacker, defender] = battle.sides;
        rows.push(LandCombatSideRow {
            combat: battle.row.id,
            indicator: game.field(battle.pointer, INDICATOR)?,
            flags: [
                game.field(attacker, side::FLAGS)?,
                game.field(defender, side::FLAGS)?,
            ],
            attacker_primary: country_set(game, attacker, side::COUNTRIES, countries)?,
            attacker_secondary: country_set(game, attacker, side::SECONDARY_COUNTRIES, countries)?,
            defender_primary: country_set(game, defender, side::COUNTRIES, countries)?,
            defender_secondary: country_set(game, defender, side::SECONDARY_COUNTRIES, countries)?,
        });
    }
    Ok(TableRows::LandCombatSides(rows))
}

pub(super) fn country_set(
    game: &Game,
    side: usize,
    offset: usize,
    countries: u32,
) -> Result<Vec<u32>> {
    let header = Block::<20>(game.field(side, offset)?);
    let mut pointer = header.pointer(0)?;
    let tail = header.pointer(8)?;
    let count = header.field::<u32>(16)?;
    if count > countries || (count == 0) != (pointer == 0) || (count == 0) != (tail == 0) {
        return Err("native combat country list header invalid");
    }
    let mut ids = Vec::with_capacity(count as usize);
    let mut previous = 0;
    for _ in 0..count {
        let node = Block::<24>::read(game, pointer)?;
        let country = node.field::<u32>(0)?;
        if country >= countries || node.pointer(8)? != previous {
            return Err("native combat country list identity mismatch");
        }
        ids.push(country);
        previous = pointer;
        pointer = node.pointer(16)?;
    }
    if pointer != 0 || previous != tail {
        return Err("native combat country list length mismatch");
    }
    Ok(ids)
}
