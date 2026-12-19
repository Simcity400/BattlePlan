use super::super::{
    ShipRow,
    missions::{LEADER_MODIFIER, LOCAL, RANGE},
};
use super::{Array, FreshTaskForceCounterEta, Game, Result, Rva, Task, cunit, task};
use crate::native::game::modifiers::{COUNTRY_MODIFIERS, Modifiers};
use engine_executable::modifier_keys as keys;
use engine_native::{ctask_force::mission_layout as layout, modifier_accumulator};
use game_base::fixed5::{SCALE, fraction};
use std::collections::HashMap;

const KEYS: [u32; 3] = [
    keys::NAVAL_SPEED_FACTOR,
    keys::NAVAL_RANGE,
    keys::NAVAL_RANGE_FACTOR,
];
const SPEED: (Rva, Rva) = (Rva(0x45b34c8), Rva(0x4466ba8));
const RANGE_FACTOR: (Rva, Rva) = (Rva(0x45b34d8), Rva(0x4466be0));
const REPLENISHMENT: (Rva, Rva) = (Rva(0x45b3508), Rva(0x4466c88));
type Terms = [i64; 3];

pub(super) struct Reader<'a> {
    game: &'a Game,
    state: usize,
    definitions: Result<Modifiers>,
    classes: HashMap<u64, Vec<u32>>,
    inputs: HashMap<usize, Terms>,
    ocean: Option<usize>,
}

fn add(terms: &mut Terms, values: Terms) {
    for (term, value) in terms.iter_mut().zip(values) {
        *term = term.wrapping_add(value);
    }
}

fn fuel(body: &Task) -> Result<i64> {
    let usage = body.field::<i64>(task::CURRENT_FUEL_USAGE)?;
    if usage < 1 {
        return Ok(SCALE);
    }
    let current = body.field::<i64>(layout::FUEL)?;
    if matches!(current, i64::MIN | i64::MAX) || current == i64::MIN + 1 {
        return Ok(SCALE);
    }
    Ok((current.wrapping_mul(SCALE) / usage).clamp(0, SCALE))
}

impl<'a> Reader<'a> {
    pub(super) fn new(game: &'a Game, state: usize, ships: &[ShipRow]) -> Self {
        let mut classes = HashMap::<u64, Vec<u32>>::new();
        for ship in ships {
            classes
                .entry(ship.task_force)
                .or_default()
                .push(ship.class_id as u32);
        }
        Self {
            game,
            state,
            definitions: Modifiers::read(game),
            classes,
            inputs: HashMap::new(),
            ocean: None,
        }
    }

    fn scalar(&self, address: usize, key: u32) -> Result<i64> {
        let value = modifier_accumulator::lookup_at(self.game, address, key)?;
        if !value.present {
            return Ok(0);
        }
        Ok(self
            .definitions?
            .registered_operands(self.game, key)?
            .effective(value.raw))
    }

    fn terms(&mut self, address: usize) -> Result<Terms> {
        if let Some(values) = self.inputs.get(&address) {
            return Ok(*values);
        }
        let mut values = [0; 3];
        for (value, key) in values.iter_mut().zip(KEYS) {
            *value = self.scalar(address, key)?;
        }
        self.inputs.insert(address, values);
        Ok(values)
    }

    fn terrain(&mut self, body: &Task, terrain: usize) -> Result<Terms> {
        let id = body.field::<u64>(cunit::HANDLE)?;
        let ships = Array::from_header(body.field(task::SHIPS)?, 8)
            .ok_or("invalid native ETA task force roster")?;
        let classes = self.classes.remove(&id).unwrap_or_default();
        if ships.count as usize != classes.len() {
            return Err("native ETA task force roster changed");
        }
        let mut total = [0; 3];
        if ships.count != 0 {
            for class in classes {
                let (modifier, _) = self.game.naval_terrain_class(terrain, class)?;
                add(&mut total, self.terms(modifier + 0x10)?);
            }
            for value in &mut total {
                *value = fraction(*value, i64::from(ships.count) * SCALE)?;
            }
        }
        Ok(total)
    }

    fn common(&mut self, pointer: usize, body: &Task, country: usize) -> Result<Terms> {
        let mut terms = self.terms(country + COUNTRY_MODIFIERS)?;
        let province = body.pointer(cunit::LOCATION)?;
        if province != 0 {
            let environment = self.game.ship_environment(self.state, province, &mut self.ocean)?;
            add(&mut terms, self.terrain(body, environment.terrain)?);
            let adjustment = self
                .scalar(country + COUNTRY_MODIFIERS, keys::NAVY_WEATHER_PENALTY)?
                .wrapping_add(SCALE)
                .clamp(0, SCALE);
            let weather = self.terms(environment.weather)?;
            add(
                &mut terms,
                weather.map(|value| value.wrapping_mul(adjustment) / SCALE),
            );
            add(&mut terms, self.terms(pointer + LOCAL + 0x10)?);
        }
        let leader = self.game.fleet_leader(pointer)?;
        if leader != 0 {
            add(&mut terms, self.terms(leader + LEADER_MODIFIER + 0x10)?);
        }
        let mut strongest = [0; 3];
        for reference in self.game.mission_headquarters(body)? {
            if let Some(modifiers) = self.game.naval_influence(reference)? {
                let mut support = [0; 3];
                for modifier in modifiers {
                    add(&mut support, self.terms(modifier + 0x10)?);
                }
                for (best, value) in strongest.iter_mut().zip(support) {
                    *best = (*best).max(value);
                }
            }
        }
        add(&mut terms, strongest);
        Ok(terms)
    }

    fn deficit(&self, fuel: i64, (value, registry): (Rva, Rva)) -> Result<i64> {
        if fuel == SCALE {
            return Ok(0);
        }
        let loss = self
            .game
            .scalar_define(value, registry)
            .ok_or("native naval fuel factor unavailable")?;
        Ok((SCALE - fuel).wrapping_mul(loss) / SCALE)
    }

    fn replenishment(&self, body: &Task, country: usize) -> Result<i64> {
        if body.field::<u8>(layout::UNDERWAY)? == 0 {
            return Ok(0);
        }
        let numerator = i64::from(body.field::<i32>(layout::REPLENISHMENT)?);
        let denominator = i64::from(body.field::<i32>(layout::REPLENISHMENT + 4)?);
        let ratio = if denominator == 0 {
            SCALE
        } else {
            (numerator.wrapping_mul(SCALE * SCALE) / (denominator * SCALE)).clamp(-SCALE, SCALE)
        };
        let expeditionary = body.field::<i32>(cunit::EXPEDITIONARY_OWNER)?;
        let country = if expeditionary > 0 {
            self.game.naval_country(self.state, expeditionary as u32)?
        } else {
            country
        };
        let factor = self.scalar(
            country + COUNTRY_MODIFIERS,
            keys::UNDERWAY_REPLENISHMENT_RANGE_FACTOR,
        )?;
        let define = self
            .game
            .scalar_define(REPLENISHMENT.0, REPLENISHMENT.1)
            .ok_or("native naval replenishment factor unavailable")?;
        Ok((factor.wrapping_add(SCALE).wrapping_mul(define) / SCALE).wrapping_mul(ratio) / SCALE)
    }

    pub(super) fn update(
        &mut self,
        pointer: usize,
        body: &Task,
        eta: &mut FreshTaskForceCounterEta,
    ) -> Result<()> {
        self.definitions?;
        let country = self
            .game
            .naval_country(self.state, body.field(cunit::ROSTER_OWNER)?)?;
        let [speed, additive, factor] = self.common(pointer, body, country)?;
        let fuel = fuel(body)?;
        eta.speed_modifier = self
            .deficit(fuel, SPEED)
            .ok()
            .map(|deficit| speed.wrapping_add(deficit));
        let stats = body.pointer(cunit::STAT_BLOCK)?;
        self.game.check(
            stats,
            super::SUBUNIT,
            "native naval ETA statistic type mismatch",
        )?;
        let base = self.game.field::<i64>(stats, RANGE)?;
        let factor = SCALE
            .wrapping_add(factor)
            .wrapping_add(self.deficit(fuel, RANGE_FACTOR)?)
            .wrapping_add(self.replenishment(body, country)?);
        eta.modified_range = Some(
            base.wrapping_add(additive)
                .wrapping_mul(factor.max(SCALE / 10))
                / SCALE,
        );
        Ok(())
    }
}
