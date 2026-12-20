use super::{
    ACE, ACE_OWNER, ACES, ALIVE, Block, Country, Game, Recorded, Result, TableRows, WING, cace,
};
use crate::native::game::{
    CONVOYS, COUNTRY_PRODUCTION, air::fog::VOLUNTEER_HOSTS, equipment::EQUIPMENT_POOL,
    modifiers::Modifiers,
};
use engine_executable::modifier_keys as key;
use engine_native::{
    allocation_equipment_row as allocation, cequipment_type, cequipment_variant::pool, cgame_state,
    cproduction_status, modifier_accumulator,
};
use engine_native_air::raid_launch_inputs::ACE_TYPE_MODIFIERS;
use engine_native_parts::cconvoys;
use replay_data::rows::{AceRangeInputRow, RaidCountryInputRow};

const CONVOY_STATUS: usize = 0x11c8;
pub(in crate::native::game::air) const ACE_TYPE: usize = 0x160;

impl Game {
    pub(super) fn raid_launch_countries(
        &self,
        state: usize,
        countries: &[Country],
    ) -> Result<TableRows> {
        let humans = self.array(state, cgame_state::HUMAN_STATUS, 1)?;
        let autonomous = self.array(state, cgame_state::AUTONOMOUS_STATUS, 1)?;
        let registry = Modifiers::read(self)?;
        let keys = [key::AIR_RANGE_FACTOR, key::NAVAL_COMMANDO_RAID_DISTANCE];
        let operands = [
            registry.registered_operands(self, keys[0])?,
            registry.registered_operands(self, keys[1])?,
        ];
        let mut rows = Vec::with_capacity(countries.len());
        for country in countries {
            let slot = country.canonical_slot;
            let [range, commando] = self.country_modifiers(country.pointer, keys, operands)?;
            let status = country.pointer + CONVOY_STATUS;
            self.check(status, CONVOYS, "native raid convoy status type mismatch")?;
            let mut reservations = Vec::new();
            for pointer in self.pointers(status, cconvoys::RESERVATIONS)? {
                let pair = Block::<8>::read(self, pointer)?;
                reservations.push(pair.field(0)?);
                reservations.push(pair.field(4)?);
            }
            let flag = if slot < humans.count {
                let pointer = autonomous
                    .element(slot, 1)
                    .ok_or("native autonomous flag out of range")?;
                Some(u32::from(self.field::<u8>(pointer, 0)?))
            } else {
                None
            };
            rows.push(RaidCountryInputRow {
                canonical_slot: slot,
                volunteer_stockpile_planes: Recorded::Value(
                    self.volunteer_stockpile(country.pointer).ok().flatten(),
                ),
                air_range_factor: Some(range),
                naval_commando_range_factor: Some(commando),
                autonomous: flag,
                convoy_reservations: reservations,
            });
        }
        rows.sort_unstable_by_key(|row| row.canonical_slot);
        Ok(TableRows::RaidCountryInputs(rows))
    }

    fn volunteer_stockpile(&self, country: usize) -> Result<Option<i32>> {
        if self.array(country, VOLUNTEER_HOSTS, 4)?.count == 0 {
            return Ok(None);
        }
        let status = self.pointer(country, COUNTRY_PRODUCTION)?;
        let pool = status + cproduction_status::STOCKPILE_POOL;
        self.check(
            pool,
            EQUIPMENT_POOL,
            "invalid native volunteer equipment pool",
        )?;
        let allocations = self.array(pool, pool::ALLOCATIONS, allocation::STRIDE)?;
        let mut total = 0_i32;
        for ordinal in 0..allocations.count {
            let address = allocations
                .element(ordinal, allocation::STRIDE)
                .ok_or("invalid native volunteer equipment allocation")?;
            let entry = Block::<{ allocation::STRIDE }>::read(self, address)?;
            let archetype = entry.pointer(allocation::ARCHETYPE)?;
            if self
                .production_categories(archetype, cequipment_type::PLANE_MASK)?
                .1
            {
                total =
                    total.wrapping_add((entry.field::<i64>(allocation::AMOUNT)? / 100_000) as i32);
            }
        }
        Ok(Some(total))
    }

    pub(super) fn ace_ranges(&self, countries: &[Country]) -> Result<TableRows> {
        let mut rows = Vec::new();
        let registry = Modifiers::read(self)?;
        let range = registry.registered_operands(self, key::AIR_RANGE_FACTOR)?;
        for country in countries {
            for pointer in self.pointers(country.pointer, ACES)? {
                let body = Block::<{ ACE_TYPE + 8 }>::read(self, pointer)?;
                let ace = body.field(cace::REFERENCE)?;
                let alive = body.field(ALIVE)?;
                if ace == 0
                    || body.pointer(0)? != self.site(ACE)?
                    || body.pointer(ACE_OWNER)? != country.pointer
                    || alive > 1
                {
                    return Err("native raid ace identity or alive flag invalid");
                }
                let raw = |address, key| -> Result<Option<i64>> {
                    let value = modifier_accumulator::lookup_requested_at(self, address, key)?;
                    Ok(value.present.then_some(value.raw))
                };
                let accumulator = pointer + cace::MODIFIERS;
                let definition = body.pointer(ACE_TYPE)?;
                let typed = |key| -> Result<Option<i64>> {
                    if definition == 0 {
                        return Ok(None);
                    }
                    raw(definition + ACE_TYPE_MODIFIERS, key)
                };
                let mut row = AceRangeInputRow {
                    canonical_slot: country.canonical_slot,
                    ace,
                    wing: body.field(WING)?,
                    alive,
                    range: range.effective(raw(accumulator, key::AIR_RANGE_FACTOR)?.unwrap_or(0)),
                    type_range: range.effective(typed(key::AIR_RANGE_FACTOR)?.unwrap_or(0)),
                    normalization: Recorded::Value(None),
                    fuel_modifier: Recorded::Value(None),
                    combat_modifiers_known: Recorded::Value(alive != 0),
                    speed_modifier_raw: Recorded::Value(None),
                    attack_modifier_raw: Recorded::Value(None),
                    defence_modifier_raw: Recorded::Value(None),
                    type_speed_modifier_raw: Recorded::Value(None),
                    type_combat_flags: Recorded::Value(0),
                };
                if alive != 0 {
                    let [night, weather] =
                        engine_native::air_wing_mission_stats::NORMALIZATION_MODIFIERS;
                    row.normalization = Recorded::Value(Some([
                        raw(accumulator, night)?,
                        raw(accumulator, weather)?,
                    ]));
                    row.fuel_modifier = Recorded::Value(Some([raw(
                        accumulator,
                        key::AIR_FUEL_CONSUMPTION_FACTOR,
                    )?]));
                    row.speed_modifier_raw =
                        Recorded::Value(raw(accumulator, key::AIR_MAXIMUM_SPEED_FACTOR)?);
                    row.attack_modifier_raw =
                        Recorded::Value(raw(accumulator, key::AIR_ATTACK_FACTOR)?);
                    row.defence_modifier_raw =
                        Recorded::Value(raw(accumulator, key::AIR_DEFENCE_FACTOR)?);
                    row.type_speed_modifier_raw =
                        Recorded::Value(typed(key::AIR_MAXIMUM_SPEED_FACTOR)?);
                    let attack = typed(key::AIR_ATTACK_FACTOR)?.is_some_and(|value| value > 0);
                    let defence = typed(key::AIR_DEFENCE_FACTOR)?.is_some_and(|value| value > 0);
                    row.type_combat_flags =
                        Recorded::Value(1 | (u8::from(attack) << 1) | (u8::from(defence) << 2));
                }
                rows.push(row);
            }
        }
        rows.sort_unstable_by_key(|row| (row.canonical_slot, row.ace));
        Ok(TableRows::AceRangeInputs(rows))
    }
}
