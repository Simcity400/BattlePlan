use super::{Array, Battle, Game, Result, Rva, TableRows, cgame_state, combat, side};
use crate::native::game::{
    COUNTRY, STATE,
    land::{STATE_ID, THEATRE, orders::ARMY_LEADER},
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
    politics::leaders,
};
use engine_native::{
    ccombat_tactic as tactic, ccountry, corders_group as group, ctheatre, cunit_leader,
    modifier_accumulator, modifier_definition,
};
use engine_native_memory::modifier_cache::Value as Modifier;
use engine_native_parts::land_combat_air_entry;
use replay_data::rows::{
    LandBorderWarInputs, LandBorderWarSide, LandCombatDetailsRow, LandCombatSideDetails,
    LandCombatSideInputs, LandCombatTacticCountryWeight, LandCombatTacticInputs, Recorded::Value,
};
use std::collections::HashSet;

const TERRAIN: Rva = Rva(0x448b838);
const NULL_TERRAIN: Rva = Rva(0x448ba70);
const TERRAIN_VALID: usize = 0xc;
const TERRAIN_NAME: usize = 0x10;
const TACTIC: Rva = Rva(0x4428928);
const NULL_TACTIC: Rva = Rva(0x4428998);
const COUNTRY_PREFERRED: usize = 0x1570;
const LEADER_PREFERRED: usize = 0xfb0;
const WEIGHT_KEY: usize = 0x16c;
const WEIGHT_FACTOR: Rva = Rva(0x45b0958);
const WEIGHT_REGISTRATION: Rva = Rva(0x445da68);
pub(super) const COMMITTED: usize = 0xe0;
pub(super) const RESERVES: usize = 0xf8;
const TACTIC_POINTER: usize = 0x128;
const AIR_SUPPORT: usize = 0x138;
const LOSS_WINDOW: usize = 0x190;
const LOSS_COUNT: usize = 0x1c4;

pub(super) struct Countries {
    links: Array,
    countries: Array,
}

impl Countries {
    pub(super) fn read(game: &Game, state: usize) -> Result<Self> {
        Ok(Self {
            links: game.array(state, cgame_state::COUNTRY_LINKS, 4)?,
            countries: game.array(state, cgame_state::COUNTRIES, 8)?,
        })
    }

    pub(super) fn resolve(&self, game: &Game, tag: u32) -> Result<usize> {
        let link = |id| {
            game.field::<u32>(
                self.links
                    .element(id, 4)
                    .ok_or("native combat country link missing")?,
                0,
            )
        };
        let slot = link(tag)?;
        let country = game.pointer(
            self.countries
                .element(slot, 8)
                .ok_or("native combat country missing")?,
            0,
        )?;
        game.check(country, COUNTRY, "native combat country type mismatch")?;
        if slot == 0 || link(game.field(country, ccountry::ID)?)? != slot {
            return Err("native combat country identity mismatch");
        }
        Ok(country)
    }

    fn preferred(
        &self,
        game: &Game,
        tag: u32,
        selected: usize,
        index: usize,
        inputs: &mut LandCombatTacticInputs,
    ) -> Result<()> {
        if tag != 0 {
            let country = self.resolve(game, tag)?;
            let preferred = game.pointer(country, COUNTRY_PREFERRED)?;
            let id = tactic_id(game, preferred)?;
            inputs.preferred_tactic_ids[index][0] = id;
            if id != 0 {
                let key = game.field::<u32>(preferred, WEIGHT_KEY)?;
                let operands = Modifiers::read(game)?.registered_operands(game, key)?;
                if key == 0
                    || operands.selector != 0
                    || operands.flags & modifier_definition::CLAMP_MAXIMUM != 0
                {
                    return Err("unsupported native tactic country weight");
                }
                let factor = game.site(WEIGHT_FACTOR)?;
                game.check(
                    factor + 8,
                    WEIGHT_REGISTRATION,
                    "native preferred tactic factor mismatch",
                )?;
                let value =
                    modifier_accumulator::lookup_at(game, country + COUNTRY_MODIFIERS, key)?;
                inputs.country_weights[index] = LandCombatTacticCountryWeight {
                    country: game.field(country, ccountry::ID)?,
                    tactic_id: id,
                    modifier_key: key,
                    metadata_flags: operands.flags,
                    metadata_gate: operands.selector as i32,
                    country_factor_raw: game.field(factor, 0)?,
                    accumulator_raw: value.raw,
                    accumulator_entry_present: u8::from(value.present),
                };
                inputs.country_weight_present[index] = 1;
            }
        }
        if selected != 0 {
            inputs.preferred_tactic_ids[index][1] =
                tactic_id(game, game.pointer(selected, LEADER_PREFERRED)?)?;
            let country = self.resolve(game, game.field(selected, cunit_leader::COUNTRY)?)?;
            for theatre in game.pointers(country, ccountry::THEATRES)? {
                game.check(theatre, THEATRE, "native combat theatre mismatch")?;
                for group in game.pointers(theatre, ctheatre::ORDERS_GROUP_DATA)? {
                    game.orders_group(group)?;
                    if game.pointer(group, group::LEADER)? != selected {
                        continue;
                    }
                    let parent = game.pointer(group, group::PARENT)?;
                    if parent == 0 {
                        continue;
                    }
                    game.orders_group(parent)?;
                    let leader = game.pointer(parent, group::LEADER)?;
                    if leader != 0 {
                        game.check(
                            leader,
                            ARMY_LEADER,
                            "native combat parent commander mismatch",
                        )?;
                        inputs.preferred_tactic_ids[index][2] =
                            tactic_id(game, game.pointer(leader, LEADER_PREFERRED)?)?;
                    }
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

fn tactic_id(game: &Game, pointer: usize) -> Result<i32> {
    if game.pointer(pointer, 0)? == game.site(NULL_TACTIC)? {
        return Ok(0);
    }
    game.check(pointer, TACTIC, "native combat tactic type mismatch")?;
    let id = game.field(pointer, tactic::ID)?;
    if id <= 0 {
        return Err("native combat tactic id invalid");
    }
    Ok(id)
}

pub(super) fn capture(game: &Game, state: usize, battles: &[Battle]) -> Result<TableRows> {
    let countries = Countries::read(game, state)?;
    let mut rows = Vec::with_capacity(battles.len());
    for battle in battles {
        let pointer = battle.pointer;
        let terrain = game.pointer(pointer, combat::STORED_TERRAIN)?;
        let class = game.pointer(terrain, 0)?;
        if class != game.site(TERRAIN)? && class != game.site(NULL_TERRAIN)? {
            return Err("native land combat terrain mismatch");
        }
        let valid = game.field::<u8>(terrain, TERRAIN_VALID)?;
        let mut tactics = LandCombatTacticInputs::default();
        let (attacker, attacker_inputs) = side_details(game, battle, 0, &countries, &mut tactics)?;
        let (defender, defender_inputs) = side_details(game, battle, 1, &countries, &mut tactics)?;
        rows.push(LandCombatDetailsRow {
            combat: battle.row.id,
            province: battle.row.province,
            phase: game.field(pointer, 0xb0)?,
            width_factor: game.field(pointer, 0x80)?,
            attacker_bonus: game.field(pointer, 0x88)?,
            defender_bonus: game.field(pointer, 0x90)?,
            stored_terrain_valid: valid,
            stored_terrain_name: if valid != 0 {
                game.text(terrain + TERRAIN_NAME)?
            } else {
                Vec::new()
            },
            sides: [attacker, defender],
            tactic_inputs: tactics,
            border_war: Value(battle.border.then(|| border(game, battle)).transpose()?),
            side_inputs: Value([attacker_inputs, defender_inputs]),
        });
    }
    Ok(TableRows::LandCombatDetails(rows))
}

fn border(game: &Game, battle: &Battle) -> Result<LandBorderWarInputs> {
    let side = |pointer| {
        let state = game.pointer(pointer, 0x4c0)?;
        game.check(state, STATE, "native border war state mismatch")?;
        let state = game.field::<i32>(state, STATE_ID)?;
        if state <= 0 {
            return Err("native border war state id invalid");
        }
        Ok(LandBorderWarSide {
            country: game.field(pointer, 0x4b8)?,
            state,
            win_event: game.text(pointer + 0x4f8)?,
            lose_event: game.text(pointer + 0x518)?,
        })
    };
    Ok(LandBorderWarInputs {
        transfer_state: game.field(battle.pointer, 0xd0)?,
        sides: [side(battle.sides[0])?, side(battle.sides[1])?],
        combat_width: Value(game.field(battle.pointer, 0xb8)?),
    })
}

pub(super) fn roles(game: &Game, pointer: usize, units: &[usize]) -> Result<[Vec<u64>; 2]> {
    let mut seen = HashSet::new();
    let mut list = |offset| {
        game.pointers(pointer, offset)?
            .into_iter()
            .map(|unit| {
                if !seen.insert(unit) || !units.contains(&unit) {
                    return Err("native combat role absent from roster or duplicated");
                }
                Ok(game.unit(unit)?.0)
            })
            .collect::<Result<Vec<_>>>()
    };
    Ok([list(COMMITTED)?, list(RESERVES)?])
}

#[derive(Default)]
pub(super) struct Commander {
    pub(super) pointer: usize,
    skill: i32,
    category: i32,
    separate: bool,
}

pub(super) fn commander(game: &Game, units: &[usize]) -> Result<Commander> {
    let mut selected = Commander {
        separate: !units.is_empty(),
        ..Default::default()
    };
    for &unit in units {
        let Some((leader, alternate)) = game.combat_leader_source(unit)? else {
            selected.separate = false;
            continue;
        };
        selected.separate &= alternate;
        let pointer = game.pointer(leader, leaders::SKILL)?;
        game.check(
            pointer,
            leaders::SKILL_TYPE,
            "native land commander skill mismatch",
        )?;
        let skill = game.field(pointer, leaders::LEVEL)?;
        let category = game.field(leader, leaders::CATEGORY)?;
        if selected.pointer == 0
            || skill > selected.skill
            || (skill == selected.skill && selected.category == 0 && category == 1)
        {
            selected.pointer = leader;
            selected.skill = skill;
            selected.category = category;
        }
    }
    Ok(selected)
}

fn side_details(
    game: &Game,
    battle: &Battle,
    index: usize,
    countries: &Countries,
    tactics: &mut LandCombatTacticInputs,
) -> Result<(LandCombatSideDetails, LandCombatSideInputs)> {
    let pointer = battle.sides[index];
    let units = battle.units(game, index)?;
    let [committed, reserves] = roles(game, pointer, &units)?;
    let country = game.pointer(pointer, side::COUNTRIES)?;
    let tag = if country == 0 {
        0
    } else {
        game.field::<u32>(country, 0)?
    };
    let count = game.field::<u32>(pointer, LOSS_COUNT)?;
    let mut samples = [0_i64; 24];
    if count >= 24 {
        let window = game.array(pointer, LOSS_WINDOW, 8)?;
        for (index, value) in samples.iter_mut().enumerate() {
            *value = game.field(
                window
                    .element(index as u32, 8)
                    .ok_or("native combat loss window truncated")?,
                0,
            )?;
        }
    }
    let mut row = LandCombatSideDetails {
        committed,
        reserves,
        air_counts: game
            .pointers(pointer, AIR_SUPPORT)?
            .into_iter()
            .map(|entry| game.field(entry, land_combat_air_entry::PLANE_COUNT))
            .collect::<Result<_>>()?,
        air_kills: game.field(pointer, 0x158)?,
        damage: [game.field(pointer, 0x160)?, game.field(pointer, 0x168)?],
        organisation_loss_count: count,
        organisation_loss_sum: LandCombatSideDetails::loss_sum(&samples),
        ..Default::default()
    };
    let mut inputs = LandCombatSideInputs {
        anti_air_attack: game.field(pointer, 0x150)?,
        prevented_damage: [game.field(pointer, 0x180)?, game.field(pointer, 0x188)?],
        ..Default::default()
    };
    let tactic = game.pointer(pointer, TACTIC_POINTER)?;
    if tactic != 0 {
        row.tactic_id = tactic_id(game, tactic)?;
        row.tactic_kind = if row.tactic_id == 0 { 1 } else { 2 };
        if row.tactic_kind == 2 {
            row.tactic_counter_id = game.field(tactic, tactic::COUNTER_ID)?;
            row.tactic_token = game.text(tactic + tactic::TOKEN)?;
        }
    }
    let commander = commander(game, &units)?;
    let selected = commander.pointer;
    row.commander_skill = commander.skill;
    row.commander_category = commander.category;
    countries.preferred(game, tag, selected, index, tactics)?;
    if selected == 0 {
        row.commander_country = if country == 0 {
            game.field(game.pointer(battle.pointer, combat::PROVINCE)?, 0x1a8)?
        } else {
            tag
        };
    } else {
        row.commander = game.commander_handle(selected)?;
        row.commander_country = game.field(selected, cunit_leader::COUNTRY)?;
        row.commander_name_token = game.text(selected + cunit_leader::TOKEN)?;
        if (row.commander_category as u32) < 2 {
            row.commander_formation = game.field(selected, 0xf48)?;
        }
        row.presentation = game.commander_presentation(selected)?;
        row.traits = game.combat_commander_traits(selected)?;
        inputs.description_token = game.text(selected + cunit_leader::DESCRIPTION_TOKEN)?;
        inputs.skill_progress = game
            .combat_skill_progress(selected)
            .unwrap_or(LandCombatSideInputs::UNREAD_PROGRESS);
        let mut values = [Modifier::default(); 2];
        let accumulator = game.combat_leader_modifiers(selected, commander.separate)?;
        inputs.skill_modifiers = modifier_accumulator::lookup_many_at(
            game,
            accumulator,
            &engine_native_land::land_combat_details::SKILL_HOVER_KEYS,
            &mut values,
        )
        .ok()
        .map(|()| values.map(|value| value.raw));
        inputs.timed_traits = game.combat_timed_traits(selected)?;
        inputs.learning_traits = game.combat_learning_traits(selected).ok();
    }
    Ok((row, inputs))
}
