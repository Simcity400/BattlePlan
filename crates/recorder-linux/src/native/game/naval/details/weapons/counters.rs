use super::super::ships::{BASE_ORGANISATION, MAXIMUM_HIT_POINTS};
use super::{
    ACCUMULATOR, AIR_BASE, COUNTRY_MODIFIERS, CRITICAL_MODIFIERS, EXPERIENCE, FLAG_MODIFIER, Game,
    HashMap, MODIFIER, Modifiers, Result, SHIP_CLASS, SHIP_TASK_FORCE, WEATHER_FACTOR, air, base,
    ccountry, cship, cunit, doctrine, location::TASK_MODIFIER, models, movement, visit_entries,
};
use crate::native::game::CURRENT_GAME;
use engine_executable::modifier_keys as keys;
use engine_native::modifier_accumulator;
use engine_native_memory::modifier_cache::Value;
use replay_data::rows::ShipCounterInputs;

const VALID: usize = 0x8c;
const ANTI_AIR_BASE: usize = 0x210;
const SCALE: i64 = cship::FIXED_SCALE;
const KEYS: [u32; 4] = [
    keys::NAVY_ORG,
    keys::NAVY_ORG_FACTOR,
    keys::NAVAL_CRITICAL_EFFECT_FACTOR,
    keys::MAX_ORGANISATION,
];
type Values = [i64; 4];

#[derive(Default, Clone, Copy)]
struct Task {
    common: Values,
    support: Values,
    leader: usize,
    pride: u64,
    terrain: usize,
    region: Values,
    weather_adjustment: i64,
}

// One census shares task and class terms. A ship's own experience, medals and
// criticals are still read separately even when two ships share a design.
#[derive(Default)]
pub(in crate::native::game::naval) struct Counters {
    task: Option<(usize, Result<Task>)>,
    values: HashMap<usize, Values>,
    keys: doctrine::Keys,
    definitions: Option<Modifiers>,
    ocean: Option<usize>,
}

fn add(total: &mut Values, values: Values) {
    for (term, value) in total.iter_mut().zip(values) {
        *term = term.wrapping_add(value);
    }
}

fn scalar(game: &Game, definitions: Modifiers, address: usize, key: u32) -> Result<i64> {
    let value = modifier_accumulator::lookup_at(game, address, key)?;
    if !value.present {
        return Ok(0);
    }
    Ok(definitions
        .registered_operands(game, key)?
        .effective(value.raw))
}

fn doctrine_ratio(numerator: i64, denominator: i64, bonus: i64) -> Result<i64> {
    let numerator = bonus
        .wrapping_add(SCALE)
        .wrapping_mul(numerator)
        .wrapping_mul(SCALE)
        / SCALE;
    let denominator = denominator.wrapping_mul(SCALE);
    if denominator == 0 || matches!(numerator, i64::MIN | i64::MAX) || numerator == i64::MIN + 1 {
        return Ok(0);
    }
    Ok(numerator
        .wrapping_mul(SCALE)
        .checked_div(denominator)
        .ok_or("native ship doctrine division overflow")?
        .clamp(0, SCALE))
}

impl Counters {
    pub(in crate::native::game::naval) fn read(
        &mut self,
        game: &Game,
        pointer: usize,
        body: &models::Ship,
        roster_ordinal: u32,
        positive_equipment_flags: u64,
    ) -> Result<ShipCounterInputs> {
        let base = body.pointer(AIR_BASE)?;
        let carrier_air_base = game.reference(base, air::AIR_BASE, base::TYPE)?;
        if base != 0
            && game.field::<u64>(base, base::HOST_REFERENCE)? != body.field::<u64>(cship::HANDLE)?
        {
            return Err("native carrier air base belongs to another ship");
        }
        let definitions = match self.definitions {
            Some(definitions) => definitions,
            None => *self.definitions.insert(Modifiers::read(game)?),
        };
        let owner = body.pointer(SHIP_TASK_FORCE)?;
        let task = match self.task {
            Some((cached, task)) if cached == owner => task?,
            _ => {
                let task = self.read_task(game, definitions, owner);
                self.task = Some((owner, task));
                task?
            }
        };
        let mut total = task.common;
        if task.pride == body.field::<u64>(cship::HANDLE)? {
            add(
                &mut total,
                self.values(game, definitions, game.pride_accumulator()?)?,
            );
        }
        let medals = game.medal_modifier(body)?;
        for modifier in [pointer + EXPERIENCE, medals] {
            game.check(
                modifier,
                MODIFIER,
                "native ship organisation modifier type mismatch",
            )?;
            add(
                &mut total,
                self.values(game, definitions, modifier + ACCUMULATOR)?,
            );
        }
        if task.terrain != 0 {
            let (modifier, _) = game.naval_terrain_class(task.terrain, body.field(SHIP_CLASS)?)?;
            add(
                &mut total,
                self.values(game, definitions, modifier + ACCUMULATOR)?,
            );
            let scale = body
                .field::<i64>(WEATHER_FACTOR)?
                .wrapping_sub(SCALE)
                .wrapping_add(task.weather_adjustment);
            add(
                &mut total,
                task.region.map(|value| value.wrapping_mul(scale) / SCALE),
            );
        }
        if task.leader != 0 {
            let class =
                game.naval_leader_class(task.leader, body.field(models::SUBUNIT_INDEX)?, true)?;
            add(
                &mut total,
                self.values(game, definitions, class + ACCUMULATOR)?,
            );
        }
        let criticals = game.array(pointer, models::CRITICALS, 16)?;
        let mut contributions = Vec::new();
        visit_entries::<16>(game, criticals, |_, entry| {
            let count = i64::from(entry.field::<i32>(8)?);
            let values = self.values(game, definitions, entry.pointer(0)? + CRITICAL_MODIFIERS)?;
            contributions
                .push(values.map(|value| value.wrapping_mul(count).wrapping_mul(SCALE) / SCALE));
            Ok(())
        })?;
        // Scale and round each critical separately, including every critical's
        // contribution to the effect factor before applying the first one.
        add(&mut total, task.support);
        let scale = contributions
            .iter()
            .fold(total[2].wrapping_add(SCALE), |n, terms| {
                n.wrapping_add(terms[2])
            });
        for values in contributions {
            add(
                &mut total,
                values.map(|value| value.wrapping_mul(scale) / SCALE),
            );
        }
        Ok(ShipCounterInputs {
            roster_ordinal,
            definition_valid: body.field(VALID)?,
            carrier_air_base,
            maximum_strength: body.field(MAXIMUM_HIT_POINTS)?,
            anti_air_base: body.field(ANTI_AIR_BASE)?,
            maximum_organisation: cship::organisation_maximum(
                body.field(BASE_ORGANISATION)?,
                [total[0], total[1], total[3]],
            ),
            positive_equipment_flags,
        })
    }

    fn values(&mut self, game: &Game, definitions: Modifiers, address: usize) -> Result<Values> {
        if let Some(values) = self.values.get(&address) {
            return Ok(*values);
        }
        let mut raw = [Value::default(); 4];
        modifier_accumulator::lookup_many_at(game, address, &KEYS, &mut raw)?;
        let mut values = [0; 4];
        for (index, value) in raw.into_iter().enumerate() {
            if value.present {
                values[index] = definitions
                    .registered_operands(game, KEYS[index])?
                    .effective(value.raw);
            }
        }
        self.values.insert(address, values);
        Ok(values)
    }

    fn read_task(&mut self, game: &Game, definitions: Modifiers, task: usize) -> Result<Task> {
        let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
        let owner = game.naval_country(state, game.field(task, cunit::ROSTER_OWNER)?)?;
        let country = owner + COUNTRY_MODIFIERS;
        let mut row = Task {
            common: self.values(game, definitions, country)?,
            pride: game.field(owner, ccountry::PRIDE_OF_THE_FLEET)?,
            leader: game.fleet_leader(task)?,
            ..Default::default()
        };
        doctrine::walk(game, task, |source, modifier| {
            let raw = self.values(game, definitions, modifier + ACCUMULATOR)?;
            if raw == [0; 4] {
                return Ok(());
            }
            let [bonus, factor] = self.keys.read(game, source.selector)?;
            let [numerator, denominator] = source.weights;
            let ratio = doctrine_ratio(
                numerator,
                denominator,
                scalar(game, definitions, country, bonus)?,
            )?;
            let factor = scalar(game, definitions, country, factor)?.wrapping_add(SCALE);
            add(
                &mut row.common,
                raw.map(|value| (value.wrapping_mul(factor) / SCALE).wrapping_mul(ratio) / SCALE),
            );
            Ok(())
        })?;
        let location = game.pointer(task, cunit::LOCATION)?;
        if location != 0 {
            let environment = game.ship_environment(state, location, &mut self.ocean)?;
            row.terrain = environment.terrain;
            row.region = self.values(game, definitions, environment.weather)?;
            row.weather_adjustment =
                scalar(game, definitions, country, keys::NAVY_WEATHER_PENALTY)?
                    .wrapping_add(SCALE)
                    .clamp(0, SCALE);
            add(
                &mut row.common,
                self.values(game, definitions, environment.clock)?,
            );
            add(
                &mut row.common,
                self.values(game, definitions, task + TASK_MODIFIER + ACCUMULATOR)?,
            );
        }
        if row.leader != 0 {
            add(
                &mut row.common,
                self.values(game, definitions, row.leader + FLAG_MODIFIER + ACCUMULATOR)?,
            );
        }
        let headquarters = game.array(task, movement::HEADQUARTERS, 8)?;
        for reference in game.naval_headquarters(headquarters)? {
            if let Some(modifiers) = game.naval_influence(reference)? {
                let mut support = [0; 4];
                for modifier in modifiers {
                    add(
                        &mut support,
                        self.values(game, definitions, modifier + ACCUMULATOR)?,
                    );
                }
                for (best, value) in row.support.iter_mut().zip(support) {
                    *best = (*best).max(value);
                }
            }
        }
        Ok(row)
    }
}
