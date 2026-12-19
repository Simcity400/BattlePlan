use super::{
    Array, Battle, Country, Game, Result,
    details::{Countries, roles},
};
use crate::native::game::{
    air::SUBUNIT,
    cores::words,
    equipment::entries,
    land::{
        Army, DIVISION_TEMPLATE, carmy, cunit, movement, speed::reserve::Reinforcement,
        status::Name, template, templates,
    },
    modifiers::{COUNTRY_MODIFIERS, FEATURE_FLAGS, Modifiers},
};
use engine_executable::modifier_keys::LAND_REINFORCE_RATE;
use engine_native::{
    carmy_combat_inputs::{EXILE_ORIGIN, NAME_GROUP_MEMBER},
    cstate, cunit_leader, modifier_accumulator,
};
use engine_native_land::division_combat_inputs as combat;
use engine_native_memory::modifier_cache::Value as Modifier;
use replay_data::rows::{
    LandCombatDivisionRow, LandCombatExileInputs, LandCombatMemberValues, LandDivisionContext,
    LandDivisionModifier, LandDivisionWidthTerm, Recorded::Value, ReserveModifierTreeRow,
    TableRows, printed_tree,
};
use std::collections::BTreeMap;

const AIR_FLAGS: usize = 0x598;

#[derive(Default)]
pub(super) struct Reserves {
    sources: BTreeMap<(u8, u64), (usize, Option<usize>)>,
}

impl Reserves {
    pub(super) fn trees(self, game: &Game) -> TableRows {
        let mut rows = Vec::new();
        for ((kind, owner), (accumulator, leader)) in self.sources {
            let mut nodes = game
                .modifier_trees(accumulator, [LAND_REINFORCE_RATE])
                .ok()
                .and_then(|[tree]| printed_tree(&tree).ok());
            let mut name = Vec::new();
            if let (Some(leader), Some(tree)) = (leader, nodes.as_ref()) {
                if tree.first().is_none_or(|root| root.value == 0) {
                    continue;
                }
                match game.text(leader + cunit_leader::NAME) {
                    Ok(text) => name = text,
                    Err(_) => nodes = None,
                }
            }
            rows.push(ReserveModifierTreeRow {
                kind,
                owner,
                name,
                nodes,
            });
        }
        TableRows::ReserveModifierTrees(rows)
    }
}

pub(super) fn capture(
    game: &Game,
    state: usize,
    provinces: Array,
    country_roster: &[Country],
    battles: &[Battle],
    reserve_sources: &mut Reserves,
) -> Result<Vec<LandCombatDivisionRow>> {
    let mut rows = Vec::new();
    let mut reinforcement = None;
    let countries = Countries::read(game, state)?;
    let modifiers = Modifiers::read(game)?;
    let mut metadata = [[0; 2]; 3];
    for (pair, key) in metadata.iter_mut().zip(combat::CONTEXT_MODIFIER_KEYS) {
        let operands = modifiers.registered_operands(game, key)?;
        *pair = [operands.flags, operands.selector];
    }
    let flags = game.field(game.site(FEATURE_FLAGS)?, 0)?;
    for battle in battles {
        for (index, roster) in [&battle.row.attackers, &battle.row.defenders]
            .into_iter()
            .enumerate()
        {
            let units = battle.units(game, index)?;
            let [committed, reserves] = roles(game, battle.sides[index], &units)?;
            for (ordinal, (pointer, &division)) in units.into_iter().zip(roster).enumerate() {
                let role = if committed.contains(&division) {
                    1
                } else if reserves.contains(&division) {
                    2
                } else {
                    0
                };
                let body = Army::read(game, pointer)?;
                if body.field::<u64>(cunit::HANDLE)? != division {
                    return Err("native land combat member changed during capture");
                }
                let stats = game.division_stats(&body)?;
                let panel = movement::panel(division, &stats)?;
                let (_, movement_stats) = game.division_adjusters(&stats)?;
                let (naming, _) =
                    Name::read(game, body.pointer(NAME_GROUP_MEMBER)?)?.operands(game)?;
                let own = LandCombatMemberValues::joined_of(
                    &|index| panel.panel_stats[index],
                    &Value(Some(naming)),
                    &Value(Some(movement_stats)),
                    body.field(carmy::STRENGTH_FACTOR)?,
                    Value(Some(body.field(carmy::FUEL_CANDIDATE)?)),
                )
                .ok_or("native combat division panel inputs missing")?;
                let location = body.pointer(cunit::LOCATION)?;
                let template = body.pointer(carmy::STANDARD_TEMPLATE)?;
                let handle =
                    game.reference(template, DIVISION_TEMPLATE, template::REFERENCE_TYPE)?;
                let width_terms = if template == 0 {
                    Vec::new()
                } else {
                    widths(game, template)?
                };
                let expeditionary = body.field::<i32>(cunit::EXPEDITIONARY_OWNER)?;
                let owner = if expeditionary > 0 {
                    expeditionary as u32
                } else {
                    body.field(cunit::ROSTER_OWNER)?
                };
                let country = countries.resolve(game, owner)?;
                if role == 2 {
                    reserve_sources
                        .sources
                        .insert((0, u64::from(owner)), (country + COUNTRY_MODIFIERS, None));
                }
                let mut context = LandDivisionContext {
                    template: handle,
                    country_modifiers: terms(game, country + COUNTRY_MODIFIERS)?,
                    modifier_metadata: metadata,
                    feature_flags: flags,
                    eligibility_callback: modifiers.eligibility,
                    ..Default::default()
                };
                let mut commander = 0;
                let mut leader_modifiers = None;
                if let Some((leader, separate)) = game.combat_leader_source(pointer)? {
                    commander = game.commander_handle(leader)?;
                    context.leader_modifier_kind = if separate { 2 } else { 1 };
                    let accumulator = game.combat_leader_modifiers(leader, separate)?;
                    leader_modifiers = Some(accumulator);
                    context.leader_modifiers = terms(game, accumulator)?;
                    if role == 2 {
                        reserve_sources.sources.insert(
                            (context.leader_modifier_kind, commander),
                            (accumulator, Some(leader)),
                        );
                    }
                }
                let reinforcement_speed = if role == 2 {
                    reinforcement
                        .get_or_insert_with(|| {
                            Reinforcement::new(
                                game,
                                state,
                                provinces,
                                country_roster,
                                modifiers,
                                flags,
                            )
                        })
                        .as_mut()
                        .ok()
                        .and_then(|inputs| {
                            inputs
                                .share(&body, &stats, own.base_speed, leader_modifiers)
                                .ok()
                        })
                } else {
                    None
                };
                let mut scales = [0; 4];
                for (i, value) in scales.iter_mut().enumerate() {
                    *value = body.field(cunit::ATTACK_ACCUMULATOR + i * 8)?;
                }
                rows.push(LandCombatDivisionRow {
                    combat: battle.row.id,
                    side: index as u8,
                    ordinal: ordinal as u32,
                    role,
                    division,
                    commander,
                    scales,
                    context,
                    width_terms,
                    province: game.province_id(location, provinces)?,
                    direction_group: body.field(combat::DIRECTION_GROUP)?,
                    exile: if role == 1 && template != 0 {
                        exile(game, &countries, template, location)?
                    } else {
                        None
                    },
                    categories: stats.field(AIR_FLAGS)?,
                    reinforcement_speed,
                    own: Some(own),
                });
            }
        }
    }
    Ok(rows)
}

fn terms(game: &Game, accumulator: usize) -> Result<[LandDivisionModifier; 3]> {
    let mut values = [Modifier::default(); 3];
    modifier_accumulator::lookup_many_at(
        game,
        accumulator,
        &combat::CONTEXT_MODIFIER_KEYS,
        &mut values,
    )?;
    Ok(values.map(|value| LandDivisionModifier {
        raw: value.raw,
        present: u8::from(value.present),
    }))
}

fn widths(game: &Game, pointer: usize) -> Result<Vec<LandDivisionWidthTerm>> {
    let list = game.array(
        pointer,
        template::SUBUNIT_COUNTS,
        template::SUBUNIT_COUNT_STRIDE,
    )?;
    entries::<{ template::SUBUNIT_COUNT_STRIDE }, _>(game, list, |entry| {
        let definition = entry.pointer(0)?;
        game.check(
            definition,
            SUBUNIT,
            "native land combat width subunit mismatch",
        )?;
        Ok(LandDivisionWidthTerm {
            subunit: game.field(definition, 8)?,
            count: entry.field(8)?,
            width: game.field(definition, templates::WIDTH)?,
        })
    })
}

fn exile(
    game: &Game,
    countries: &Countries,
    template: usize,
    location: usize,
) -> Result<Option<LandCombatExileInputs>> {
    let origin_type = game.field(template, combat::TEMPLATE_ORIGIN_TYPE)?;
    if origin_type != EXILE_ORIGIN {
        return Ok(None);
    }
    let country = game.field::<i32>(template, combat::TEMPLATE_COUNTRY)?;
    let country_fallback = game.field::<i32>(template, combat::TEMPLATE_COUNTRY_FALLBACK)?;
    let owner = if country >= 1 {
        country
    } else {
        country_fallback
    };
    let state = game.pointer(location, super::super::PROVINCE_STATE)?;
    let diplomacy = game.diplomacy(countries.resolve(game, owner as u32)?)?;
    Ok(Some(LandCombatExileInputs {
        origin_type,
        country,
        country_fallback,
        location_cores: if state == 0 {
            Vec::new()
        } else {
            words(game, game.array(state, cstate::CORES, 4)?)?
        },
        occupiers: words(game, game.array(diplomacy, combat::OCCUPIER_SET, 4)?)?,
    }))
}
