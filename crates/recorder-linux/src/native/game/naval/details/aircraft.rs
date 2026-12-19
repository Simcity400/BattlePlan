use super::super::{SHIP, SHIP_TASK_FORCE, results::HIT_LIST_STRIDE};
use super::{
    Battle, Block, FEATURE_FLAGS, FEX_MEMBER, GROUP_PLANES, Game, MODIFIER, Modifiers,
    NavalCombatDetailsRow, Result, Rva, SIDE_PLANES, SideSource, TableRows, cgame_state,
    definition, modifier_accumulator,
};
use crate::native::game::{air, equipment::entries};
use engine_native::{
    cfex_member as member, creference_registry, cship, cunit,
    naval_air_efficiency_inputs as efficiency,
};
use engine_native_parts::{
    cair_base_layout as base, cair_wing_layout as wing, cair_wing_pool as pool,
    ccountry_air_container as container,
};
use replay_data::rows::{
    NavalCombatAirBaseWingHandlesRow, NavalCombatAirEfficiency, NavalCombatAirEfficiencyModifier,
    NavalCombatAirWingKill, NavalCombatPlane, NavalCombatShipRow,
};
use std::collections::BTreeSet;

const AIR_MEMBER: Rva = Rva(0x44228d0);
const AIR_BASE: usize = 0x1c;
const WING_LISTS: [usize; 2] = [0x28, 0x40];
const AIR_VARIANT: usize = 0xf0;
const HITS: usize = 0x100;
const KILLS: usize = 0x9d0;
const AIR_MISSION: usize = 0x4ec;
const COMBAT_WEATHER: usize = 0x90;
const NIGHT: usize = 0x98;
const CROWDING: usize = 0xd8;

impl Game {
    pub(super) fn naval_air_bases(
        &self,
        details: &[NavalCombatDetailsRow],
        ships: &[NavalCombatShipRow],
    ) -> Result<TableRows> {
        let mut bases = BTreeSet::new();
        for plane in details
            .iter()
            .flat_map(|row| &row.sides)
            .flat_map(|side| &side.planes)
        {
            if plane.source == 0
                && plane.group_index != u32::MAX
                && plane.flags[1] == 0
                && matches!(plane.efficiency.source, 2 | 3)
            {
                bases.insert(plane.air_base);
            }
        }
        for ship in ships {
            if ship.live_ship != 0 && ship.weapon_context.air_base != 0 {
                bases.insert(ship.weapon_context.air_base);
            }
        }
        let mut rows = Vec::new();
        for base in bases {
            let pointer = self
                .battle_air_base(base)?
                .ok_or("native naval combat air base unresolved")?;
            let mut wings = Vec::new();
            for site in self.pointers(pointer, base::REGISTERED_CONTAINERS)? {
                self.check(
                    site,
                    air::score::AIR_CONTAINER,
                    "native naval combat air container type mismatch",
                )?;
                for pool in self.pointers(site, container::POOLS)? {
                    self.check(
                        pool,
                        air::POOL,
                        "native naval combat air wing pool type mismatch",
                    )?;
                    for wing in self.pointers(pool, pool::WINGS)? {
                        let header = Block::<{ air::WING_POOL + 8 }>::read(self, wing)?;
                        wings.push(self.wing_id(&header, pool)?);
                    }
                }
            }
            rows.push(NavalCombatAirBaseWingHandlesRow { base, wings });
        }
        Ok(TableRows::NavalCombatAirBaseWingHandles(rows))
    }

    fn battle_air_base(&self, handle: u64) -> Result<Option<usize>> {
        let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        if self.reference(pointer, air::AIR_BASE, base::TYPE)? != handle {
            return Err("native naval aircraft base identity mismatch");
        }
        Ok(Some(pointer))
    }

    pub(super) fn naval_aircraft(
        &self,
        state: usize,
        battle: &Battle,
        side: usize,
        definitions: &Modifiers,
    ) -> Result<Vec<NavalCombatPlane>> {
        let mut rows = Vec::new();
        for (group_index, &group) in battle.groups[side].iter().enumerate() {
            for (source, offset) in GROUP_PLANES.into_iter().enumerate() {
                for (index, pointer) in self.pointers(group, offset)?.into_iter().enumerate() {
                    if self.pointer(pointer, 8)? != group {
                        return Err("native naval plane belongs to another group");
                    }
                    let mut row = self.naval_plane(state, battle, pointer, definitions)?;
                    row.source = source as u8;
                    row.group_index = group_index as u32;
                    row.index = index as u32;
                    rows.push(row);
                }
            }
        }
        for (index, pointer) in self
            .pointers(battle.sides[side], SIDE_PLANES)?
            .into_iter()
            .enumerate()
        {
            let group = self.pointer(pointer, 8)?;
            if group != 0 && !battle.groups[side].contains(&group) {
                return Err("native naval aircraft belongs to another side");
            }
            let mut row = self.naval_plane(state, battle, pointer, definitions)?;
            row.source = 2;
            row.index = index as u32;
            rows.push(row);
        }
        Ok(rows)
    }

    fn naval_plane(
        &self,
        state: usize,
        battle: &Battle,
        pointer: usize,
        definitions: &Modifiers,
    ) -> Result<NavalCombatPlane> {
        self.check(
            pointer,
            AIR_MEMBER,
            "native naval combat aircraft type mismatch",
        )?;
        let carrier = self.pointer(pointer, 0x10)?;
        let slot = self.field(pointer, 0x18)?;
        let mut carrier_state = 0;
        if carrier != 0 {
            self.check(
                carrier,
                FEX_MEMBER,
                "native naval combat carrier type mismatch",
            )?;
            if self.field::<i32>(carrier, member::BATTLE_SLOT)? != slot
                || self.pointer(carrier, member::GROUP)? != self.pointer(pointer, 8)?
            {
                return Err("native naval combat carrier or battle slot mismatch");
            }
            carrier_state = self.field(carrier, member::STATE)?;
        }
        let variant = self.pointer(pointer, AIR_VARIANT)?;
        let mut row = NavalCombatPlane {
            carrier_slot: slot,
            carrier_member_present: u8::from(carrier != 0),
            carrier_state,
            air_base: self.field(pointer, AIR_BASE)?,
            initial_planes: self.field(pointer, 0x58)?,
            current_planes: self.field(pointer, 0x5c)?,
            casualties: self.field(pointer, 0x60)?,
            country: self.field(pointer, 0x64)?,
            date: self.field(pointer, 0x70)?,
            flags: self.field(pointer, 0x80)?,
            time_duration: self.field(pointer, 0xf8)?,
            variant: if variant == 0 {
                0
            } else {
                self.variant(variant)?
            },
            naval_hits: self.naval_hits(pointer, HITS)?,
            air_hits: self.naval_air_hits(pointer, HITS + HIT_LIST_STRIDE)?,
            ..Default::default()
        };
        for (handles, offset) in row.wings.iter_mut().zip(WING_LISTS) {
            *handles = entries::<8, _>(self, self.array(pointer, offset, 8)?, |entry| {
                entry.field(0)
            })?;
        }
        let mut flags = None;
        for &wing in &row.wings[1] {
            let Some(secondary) = creference_registry::resolve_linux(self, &self.image, wing)?
            else {
                row.wing_types.push(u32::MAX);
                continue;
            };
            let primary = secondary
                .checked_sub(wing::SECONDARY)
                .ok_or("native naval aircraft wing reference underflow")?;
            let header = Block::<{ air::WING_POOL + 8 }>::read(self, primary)?;
            let pool = header.pointer(air::WING_POOL)?;
            if self.wing_id(&header, pool)? != wing {
                return Err("native naval aircraft wing reference mismatch");
            }
            self.check(pool, air::POOL, "native naval aircraft pool type mismatch")?;
            let definition = self.pointer(pool, pool::DEFINITION)?;
            self.check(
                definition,
                air::SUBUNIT,
                "native naval wing definition type mismatch",
            )?;
            if flags.is_none() {
                flags = Some(self.field(definition, air::AIR_FLAGS)?);
            }
            row.wing_types
                .push(self.field(definition, air::SUBUNIT_INDEX)?);
            let list = self.array(primary, KILLS, 16)?;
            for index in 0..list.count {
                let slot = list
                    .element(index, 16)
                    .ok_or("invalid native naval wing kills slot")?;
                row.kills.push(NavalCombatAirWingKill {
                    wing,
                    index,
                    category: self.field(slot, 0)?,
                    count: self.field(slot, 8)?,
                });
            }
        }
        if !row.wings[1].is_empty() {
            row.efficiency = self.sortie_efficiency(
                state,
                battle,
                &row,
                flags.unwrap_or_default(),
                definitions,
            )?;
        }
        Ok(row)
    }

    fn sortie_efficiency(
        &self,
        state: usize,
        battle: &Battle,
        plane: &NavalCombatPlane,
        flags: u64,
        definitions: &Modifiers,
    ) -> Result<NavalCombatAirEfficiency> {
        let mut row = NavalCombatAirEfficiency {
            source: 1,
            ..Default::default()
        };
        let Some(base) = self.battle_air_base(plane.air_base)? else {
            return Ok(row);
        };
        row.source = 2;
        let host = self.field(base, base::HOST_REFERENCE)?;
        let Some(carrier) = creference_registry::resolve_linux(self, &self.image, host)? else {
            return Ok(row);
        };
        if self.reference(carrier, SHIP, cship::HANDLE_TYPE)? != host {
            return Err("native naval air base carrier identity mismatch");
        }
        let task = self.pointer(carrier, SHIP_TASK_FORCE)?;
        if self.unit(task)?.1 != 1 {
            return Err("native naval air base host outside task force");
        }
        row.source = 3;
        row.mission = self.field(task, AIR_MISSION)?;
        row.pool_type_flags = flags;
        row.night = self.field(battle.pointer, NIGHT)?;
        let [traffic, night, ..] = efficiency::METADATA_KEYS;
        let owner = self.field(task, cunit::ROSTER_OWNER)?;
        let country = self.side_accumulator(state, battle, 0, SideSource::Country, Some(owner))?;
        let read = |pointer, key| -> Result<NavalCombatAirEfficiencyModifier> {
            let value = modifier_accumulator::lookup_at(self, pointer, key)?;
            Ok(NavalCombatAirEfficiencyModifier {
                raw: value.raw,
                present: u8::from(value.present),
            })
        };
        row.modifiers[0] = read(country, night)?;
        let weather = self.pointer(battle.pointer, COMBAT_WEATHER)?;
        if weather != 0 {
            self.check(
                weather,
                MODIFIER,
                "native naval air weather modifier type mismatch",
            )?;
            row.modifiers[1] = read(weather + 0x10, traffic)?;
        }
        let (_, clock) = self.raid_night(state, battle.province)?;
        row.modifiers[2] = read(clock, traffic)?;
        let slot = if plane.country == 0 {
            0
        } else {
            let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
            self.field(
                links
                    .element(plane.country, 4)
                    .ok_or("native naval aircraft country outside roster")?,
                0,
            )?
        };
        let containers = self.array(base, base::COUNTRY_CONTAINERS, 8)?;
        let address = containers
            .element(slot, 8)
            .ok_or("native naval aircraft container outside roster")?;
        let container = self.pointer(address, 0)?;
        if container != 0 {
            self.check(
                container,
                air::score::AIR_CONTAINER,
                "native naval aircraft container type mismatch",
            )?;
            row.container_present = 1;
            row.base_crowding = self.field(container, CROWDING)?;
        }
        for (out, key) in row
            .modifier_metadata
            .iter_mut()
            .zip(efficiency::METADATA_KEYS)
        {
            let (_, body) = definitions.row(self, key)?;
            *out = [
                body.field(definition::FLAGS)?,
                body.field(definition::FEATURE_SELECTOR)?,
            ];
        }
        row.feature_flags = self.field(self.site(FEATURE_FLAGS)?, 0)?;
        row.eligibility_callback = definitions.eligibility;
        Ok(row)
    }
}
