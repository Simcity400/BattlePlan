use super::*;
use crate::native::game::{air::rosters, modifiers::COUNTRY_MODIFIERS};
use engine_executable::modifier_keys as keys;
use engine_native::{ccountry, ctask_force};
use engine_native_air::{cace, raid_launch_inputs};
use engine_native_memory::Memory;

const ENVIRONMENT_KEYS: [u32; 3] = [
    keys::AIR_STRATEGIC_BOMBER_BOMBING_FACTOR,
    keys::AIR_DEFENCE_FACTOR,
    keys::AIR_AGILITY_FACTOR,
];
const ACE_KEYS: [u32; 5] = [
    keys::AIR_STRATEGIC_BOMBER_BOMBING_FACTOR,
    keys::AIR_DEFENCE_FACTOR,
    keys::AIR_AGILITY_FACTOR,
    keys::AIR_NIGHT_PENALTY,
    keys::AIR_WEATHER_PENALTY,
];

impl Tooltip<'_> {
    fn modifiers(&self, address: usize, kind: u32, keys: &[u32], out: &mut Operands) -> Result<()> {
        let array = self.game.array(address, 0, 16)?;
        let mut data = vec![0; array.count as usize * 16];
        if !data.is_empty() && !self.game.copy(array.data, &mut data) {
            return Err("native raid modifiers unreadable");
        }
        let entries = data.as_chunks::<16>().0;
        let key = |entry: &[u8; 16]| u32::from_le_bytes(entry[..4].try_into().unwrap());
        let raw = |entry: &[u8; 16]| i64::from_le_bytes(entry[8..].try_into().unwrap());
        // Direct contributions preserve duplicates. A lookup uses the first match.
        for entry in entries {
            let id = key(entry);
            if matches!(id, keys::AIR_DEFENCE_FACTOR | keys::AIR_AGILITY_FACTOR)
                && keys.contains(&id)
            {
                out.push(kind, id, raw(entry))?;
            }
        }
        for &id in keys {
            let index = entries.partition_point(|entry| key(entry) < id);
            if let Some(entry) = entries.get(index)
                && key(entry) == id
            {
                out.push(kind, id | LOOKUP, raw(entry))?;
            }
        }
        Ok(())
    }

    pub(super) fn wing(&self, pointer: usize, province: usize, out: &mut Operands) -> Result<()> {
        let game = self.game;
        let wing = air::Wing::read(game, pointer)?;
        out.push(WING, WING_EXPERIENCE, wing.field(air::EXPERIENCE)?)?;
        let stats = game.mission_stats(pointer, &wing, 8)?;
        for key in WING_STATS_RECORDED {
            let offset = engine_sites::native_stat_index(key as usize) * size_of::<i64>();
            out.push(WING_STATS, key, game.field(stats, offset)?)?;
        }
        let countries = game.array(self.state, cgame_state::COUNTRIES, 8)?;
        let country = game.air_country(countries, game.raid_wing_country(pointer, self.links)?)?;
        self.modifiers(
            pointer + air::missions::WING_MODIFIERS,
            WING_MODIFIERS,
            &[
                keys::AIR_DEFENCE_FACTOR,
                keys::AIR_AGILITY_FACTOR,
                keys::AIR_NIGHT_PENALTY,
                keys::AIR_WEATHER_PENALTY,
            ],
            out,
        )?;
        self.modifiers(
            country + COUNTRY_MODIFIERS,
            WING_COUNTRY_MODIFIERS,
            &[
                keys::AIR_STRATEGIC_BOMBER_BOMBING_FACTOR,
                keys::AIR_DEFENCE_FACTOR,
                keys::AIR_AGILITY_FACTOR,
                keys::AIR_ACE_BONUSES_FACTOR,
                keys::AIR_HOME_DEFENCE_FACTOR,
                keys::AIR_POWER_PROJECTION_FACTOR,
                keys::AIR_STRATEGIC_BOMBER_DEFENCE_FACTOR,
                keys::AIR_STRATEGIC_BOMBER_NIGHT_PENALTY,
                keys::AIR_NIGHT_PENALTY,
                keys::AIR_WEATHER_PENALTY,
                keys::AIR_CARRIER_NIGHT_PENALTY_REDUCTION_FACTOR,
            ],
            out,
        )?;
        self.ace(wing.field(air::ACE)?, countries, out)?;
        out.push(
            CONTEXT,
            WING_MISSION_MASK,
            i64::from(wing.field::<u32>(air::MISSION_MASK)?),
        )?;
        let Some(region) = self.region(wing.pointer(air::MISSION_REGION)?)? else {
            return Ok(());
        };
        out.push(CONTEXT, WING_REGION, i64::from(region))?;
        let id = game.raid_province(province)?;
        if id == 0 {
            return Ok(());
        }
        let weather = game.weather_modifiers(game.weather_regions(self.state)?, region)?;
        self.modifiers(weather, WEATHER_MODIFIERS, &ENVIRONMENT_KEYS, out)?;
        let (night, modifiers) = game.raid_night(self.state, id)?;
        out.push(CONTEXT, NIGHT_FACTOR, night)?;
        self.modifiers(modifiers, NIGHT_MODIFIERS, &ENVIRONMENT_KEYS, out)?;
        self.base(wing.pointer(air::WING_POOL)?, out)
    }

    fn ace(&self, handle: u64, countries: Array, out: &mut Operands) -> Result<()> {
        let game = self.game;
        out.push(WING, WING_ACE_REFERENCE, handle as i64)?;
        let Some(ace) = creference_registry::resolve_linux(game, &game.image, handle)? else {
            return Ok(());
        };
        game.check(ace, rosters::ACE, "native raid ace type mismatch")?;
        if game.field::<u64>(ace, cace::REFERENCE)? != handle {
            return Err("native raid ace identity mismatch");
        }
        let alive = game.field::<u8>(ace, rosters::ALIVE)?;
        out.push(ACE, ACE_ALIVE, i64::from(alive))?;
        if alive == 0 {
            return Ok(());
        }
        self.modifiers(ace + cace::MODIFIERS, ACE_MODIFIERS, &ACE_KEYS, out)?;
        let definition = game.pointer(ace, rosters::launch::ACE_TYPE)?;
        self.modifiers(
            definition + raid_launch_inputs::ACE_TYPE_MODIFIERS,
            ACE_TYPE_MODIFIERS,
            &ACE_KEYS,
            out,
        )?;
        let owner = game.pointer(ace, rosters::ACE_OWNER)?;
        let slot = game.air_slot(self.links, game.field(owner, ccountry::ID)?)?;
        if game.air_country(countries, slot)? != owner {
            return Err("native raid ace owner mismatch");
        }
        self.modifiers(
            owner + COUNTRY_MODIFIERS,
            ACE_OWNER_MODIFIERS,
            &[keys::ACE_EFFECTIVENESS_FACTOR],
            out,
        )?;
        if let Some(assigned) = game.resolve_wing(game.field(ace, rosters::WING)?)? {
            out.push(
                ACE_WING,
                ACE_WING_PLANES,
                i64::from(game.field::<i32>(assigned, air::PLANES)?),
            )?;
        }
        Ok(())
    }

    fn base(&self, pool: usize, out: &mut Operands) -> Result<()> {
        let game = self.game;
        game.check(pool, air::POOL, "native raid wing pool mismatch")?;
        let handle = game.field(pool, air::BASE_REFERENCE)?;
        let Some(pointer) = creference_registry::resolve_linux(game, &game.image, handle)? else {
            return Ok(());
        };
        let states = game.array(self.state, cgame_state::STATES, 8)?;
        let provinces = game.array(self.state, cgame_state::PROVINCES, 8)?;
        let base = game.air_base(pointer, states, provinces)?;
        if base.id != handle {
            return Err("native raid wing base identity mismatch");
        }
        if let Some(state) = base.state {
            let id = match base.province {
                Some(id) => Some(id),
                None => game.first_province(self.manager()?, state, base.kind, provinces)?,
            };
            self.base_region(self.location(id.unwrap_or(0), true)?, out)?;
        }
        if let Some(ship) = self.ship(base.host)? {
            let task = game.pointer(ship, naval::SHIP_TASK_FORCE)?;
            if game.unit(task)?.1 != 1 {
                return Err("native raid carrier task force mismatch");
            }
            out.push(
                CONTEXT,
                CARRIER_MISSION,
                i64::from(game.field::<i32>(task, ctask_force::MISSION)?),
            )?;
            if base.state.is_none() {
                let mut location = game.pointer(task, cunit::LOCATION)?;
                let definition = game.pointer(location, target::DEFINITION)?;
                if game.field::<u8>(definition, cprovince::definition::TERRAIN_FLAGS)?
                    & cprovince::definition::LAND_FLAG
                    != 0
                {
                    location = self.location(
                        game.field(definition, cprovince::definition::PORT_SEA)?,
                        true,
                    )?;
                }
                self.base_region(location, out)?;
            }
        }
        Ok(())
    }

    fn base_region(&self, location: usize, out: &mut Operands) -> Result<()> {
        if location != 0 {
            self.game.raid_province(location)?;
            if let Some(id) = self.region(self.game.pointer(location, air::PROVINCE_REGION)?)? {
                out.push(CONTEXT, BASE_REGION, i64::from(id))?;
            }
        }
        Ok(())
    }
}
