use super::{
    AIR_WING, Array, Block, EQUIPMENT, Game, Instance, Result, TableRows, UNIT, country, entry,
    equipment, pool, raid, raid_speed_inputs,
};
use crate::native::game::{
    COUNTRY_PRODUCTION,
    air::{self, rosters},
    land::subunit_stat,
    modifiers::Modifiers,
};
use engine_executable::modifier_keys::AIR_MAXIMUM_SPEED_FACTOR;
use engine_native::{
    ccountry, cequipment_variant, cgame_state, cproduction_status, creference_registry, cunit,
    modifier_accumulator,
};
use engine_native_air::{cace, raid_launch_inputs::ACE_TYPE_MODIFIERS};
use replay_data::rows::RaidSpeedInputRow;

const MAXIMUM_SPEED_STAT: usize = 0x3e;

impl Game {
    pub(super) fn raid_speeds(
        &self,
        list: &[Instance],
        state: usize,
        links: Array,
        hour: i32,
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        let countries = self.array(state, cgame_state::COUNTRIES, 8)?;
        for instance in list {
            let raid = &instance.raid;
            if !instance.end_known {
                return Err("unreadable native raid speed end date");
            }
            if !raid_speed_inputs::live(raid.phase, raid.outcome, raid.end_hour, hour) {
                continue;
            }
            let mut row = RaidSpeedInputRow {
                reference_type: raid.reference_type,
                id: raid.id,
                phase: raid.phase,
                outcome: raid.outcome,
                end_hour: raid.end_hour,
                ..Default::default()
            };
            if let Some(army) = self.raid_unit(instance.body.field(UNIT)?)? {
                let stats = self.pointer(army, cunit::STAT_BLOCK)?;
                row.army_max_speed = Some(self.field(stats, subunit_stat(MAXIMUM_SPEED_STAT))?);
            }
            self.transport_speeds(raid.pointer + EQUIPMENT, &mut row.transport_speeds)?;
            if row.transport_speeds.is_empty() {
                let owner = instance.body.pointer(raid::OWNER_OBJECT)?;
                let slot = self.air_slot(links, self.field(owner, country::COUNTRY)?)?;
                if slot != 0 {
                    let country = self.air_country(countries, slot)?;
                    let production = self.pointer(country, COUNTRY_PRODUCTION)?;
                    self.transport_speeds(
                        production + cproduction_status::STOCKPILE_POOL,
                        &mut row.transport_speeds,
                    )?;
                    row.transport_from_country = 1;
                }
                row.transport_fallback = u8::from(row.transport_speeds.is_empty());
            }
            if let Some(wing) = self.resolve_wing(instance.body.field(AIR_WING)?)? {
                row.wing_max_speed = Some(self.field(wing, air::MAXIMUM_SPEED)?);
                self.raid_ace_speed(wing, links, countries, &mut row)?;
            }
            rows.push(row);
        }
        Ok(TableRows::RaidSpeedInputs(rows))
    }

    pub(super) fn raid_unit(&self, handle: u64) -> Result<Option<usize>> {
        let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        let object = pointer
            .checked_sub(engine_native::carmy::SECONDARY_BASE)
            .ok_or("invalid native raid army pointer")?;
        if self.unit(object)? != (handle, 0) {
            return Err("native raid army identity mismatch");
        }
        Ok(Some(object))
    }

    fn transport_speeds(&self, pool: usize, speeds: &mut Vec<i64>) -> Result<()> {
        self.check(
            pool,
            equipment::EQUIPMENT_POOL,
            "native raid transport pool mismatch",
        )?;
        let items = self.array(pool, pool::ITEMS, entry::STRIDE)?;
        let flags = engine_sites::after_strength(cequipment_variant::CLASSIFIER_FLAGS);
        let maximum_speed = engine_sites::after_strength(cequipment_variant::MAXIMUM_SPEED_STAT);
        for ordinal in 0..items.count {
            let address = items
                .element(ordinal, entry::STRIDE)
                .ok_or("invalid native raid transport entry")?;
            let item = Block::<{ entry::STRIDE }>::read(self, address)?;
            let variant = item.pointer(entry::VARIANT)?;
            if variant == 0 || item.field::<i64>(entry::AMOUNT)? == 0 {
                continue;
            }
            let classification: u64 = self.field(variant, flags)?;
            if classification & raid_speed_inputs::AIR_TRANSPORT == 0 {
                continue;
            }
            let id = self.variant(variant)?;
            let speed = self.field(variant, maximum_speed)?;
            if speed < 0
                || self.field::<u64>(variant, flags)? != classification
                || self.variant(variant)? != id
            {
                return Err("invalid or changing native raid transport speed");
            }
            speeds.push(speed);
        }
        Ok(())
    }

    fn raid_ace_speed(
        &self,
        wing: usize,
        links: Array,
        countries: Array,
        row: &mut RaidSpeedInputRow,
    ) -> Result<()> {
        let handle = self.field(wing, air::ACE)?;
        let Some(ace) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(());
        };
        self.check(ace, rosters::ACE, "native raid ace type mismatch")?;
        row.ace_present = 1;
        row.ace_alive = self.field(ace, rosters::ALIVE)?;
        if row.ace_alive == 0 {
            return Ok(());
        }
        if row.ace_alive != 1 || self.field::<u64>(ace, cace::REFERENCE)? != handle {
            return Err("invalid native raid ace identity");
        }
        let definition =
            Modifiers::read(self)?.registered_operands(self, AIR_MAXIMUM_SPEED_FACTOR)?;
        let modifier = |pointer| -> Result<i64> {
            let value = modifier_accumulator::lookup_at(self, pointer, AIR_MAXIMUM_SPEED_FACTOR)?;
            Ok(definition.effective(value.raw))
        };
        row.ace_speed = modifier(ace + cace::MODIFIERS)?;
        let kind = self.pointer(ace, rosters::launch::ACE_TYPE)?;
        row.ace_type_speed = modifier(kind + ACE_TYPE_MODIFIERS)?;
        if let Some(assigned) = self.resolve_wing(self.field(ace, rosters::WING)?)? {
            row.ace_wing_planes = Some(self.field(assigned, air::PLANES)?);
        }
        let owner = self.pointer(ace, rosters::ACE_OWNER)?;
        let slot = self.air_slot(links, self.field(owner, ccountry::ID)?)?;
        if self.air_country(countries, slot)? != owner {
            return Err("native raid ace owner mismatch");
        }
        row.ace_owner = Some(slot);
        row.wing_country = Some(self.raid_wing_country(wing, links)?);
        Ok(())
    }

    pub(super) fn raid_wing_country(&self, wing: usize, links: Array) -> Result<u32> {
        let country = self.wing_country(wing)?;
        let slot = self.air_slot(links, country)?;
        if slot == 0 {
            return Err("native raid wing country absent");
        }
        Ok(slot)
    }
}
