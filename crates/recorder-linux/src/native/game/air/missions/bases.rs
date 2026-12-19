use super::{
    Array, BTreeMap, Block, Game, Result, Rva, SORTIE_MODIFIER_KEY, Site, TableRows,
    cair_base_layout, cgame_state, creference_registry, cunit, modifier_accumulator, naval,
};
use crate::native::game::{
    BUILDING, BUILDING_STATUS, BUILDING_TEMPLATE, PROVINCE, STATE, STATE_BUILDINGS,
    air::{BASE_STATE, CARRIER_AIR_BASE, KIND, PROVINCE_REGION, STATE_ID},
    buildings::{OWNER, TEMPLATE},
};
use engine_native::{cbuilding, cfleet, cprovince::buildings, cship, ctask_force, cunit_leader};
use engine_native_parts::cbuilding_template;
use replay_data::rows::AirSortieSpecialBaseRow;

const MISSILE_SLOT_WEIGHT: usize = 0x2e8;
const PRIMARY_CONTRIBUTIONS: usize = 0x10;
const SECONDARY_CONTRIBUTIONS: usize = 0x28;
const CONTRIBUTION_LEVEL: usize = 0x48;
const CONTRIBUTION_FLAG: usize = 0x94;
const CARRIER_STANCE: usize = 0x4ec;
const FLEET_LEADER: usize = 0xa8;
const NAVY_LEADER: Rva = Rva(0x43ebad0);
const LEADER_MODIFIERS: usize = 0x3e8;
const LEADER_COOLDOWN: usize = 0xd84;

impl Game {
    pub(super) fn special_bases(
        &self,
        state: usize,
        sites: &BTreeMap<u64, Site>,
    ) -> Result<TableRows> {
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let mut rows = Vec::new();
        for (&base, site) in sites {
            let kind = self.field::<i32>(site.pointer, KIND)?;
            let state = self.pointer(site.pointer, BASE_STATE)?;
            let mut row = AirSortieSpecialBaseRow {
                base,
                ..Default::default()
            };
            if state != 0 && kind == 1 {
                row.rocket_slots = Some(i32::from(self.rocket_slots(state)?));
            } else if state == 0 && kind != 2 {
                self.carrier_sortie(site.pointer, kind != 1, regions, &mut row)?;
            }
            if row.rocket_slots.is_some() || row.task_force_combats.is_some() {
                rows.push(row);
            }
        }
        Ok(TableRows::AirSortieSpecialBases(rows))
    }

    fn rocket_slots(&self, state: usize) -> Result<i16> {
        self.check(state, STATE, "native rocket base state type mismatch")?;
        let status = state + STATE_BUILDINGS;
        self.check(
            status,
            BUILDING_STATUS,
            "native rocket building status type mismatch",
        )?;
        if self.field::<u32>(state, STATE_ID)? != self.field::<u32>(status, buildings::ID)?
            || self.field::<u32>(status, buildings::FLAGS)? & buildings::STATE_FLAG == 0
        {
            return Err("native rocket building state identity mismatch");
        }
        for pointer in self.pointers(status, buildings::ACTIVE_BUILDINGS)? {
            let building = Block::<{ TEMPLATE + 8 }>::read(self, pointer)?;
            if building.pointer(0)? != self.site(BUILDING)? || building.pointer(OWNER)? != status {
                return Err("native rocket building owner or type mismatch");
            }
            let template =
                Block::<{ MISSILE_SLOT_WEIGHT + 4 }>::read(self, building.pointer(TEMPLATE)?)?;
            if template.pointer(0)? != self.site(BUILDING_TEMPLATE)?
                || template.field::<u32>(cbuilding_template::TYPE_ID)?
                    != building.field::<u32>(cbuilding::TYPE_ID)?
            {
                return Err("native rocket template type mismatch");
            }
            if template.field::<i32>(MISSILE_SLOT_WEIGHT)? > 0 {
                return self.rocket_level(pointer, building.field(cbuilding::LEVEL)?);
            }
        }
        Ok(0)
    }

    fn rocket_level(&self, building: usize, mut built: i16) -> Result<i16> {
        let mut maxima = [0_i16; 2];
        for offset in [PRIMARY_CONTRIBUTIONS, SECONDARY_CONTRIBUTIONS] {
            for node in self.pointers(building, offset)? {
                let contribution = Block::<{ CONTRIBUTION_FLAG + 1 }>::read(self, node)?;
                let flagged = contribution.field::<u8>(CONTRIBUTION_FLAG)? != 0;
                let level: i16 = contribution.field(CONTRIBUTION_LEVEL)?;
                if offset == PRIMARY_CONTRIBUTIONS {
                    let maximum = &mut maxima[usize::from(flagged)];
                    *maximum = (*maximum).max(level);
                } else if !flagged {
                    built = built.wrapping_add(level);
                }
            }
        }
        Ok(built.wrapping_add(maxima[0]).wrapping_add(maxima[1]))
    }

    fn carrier_sortie(
        &self,
        base: usize,
        carrier: bool,
        regions: Array,
        row: &mut AirSortieSpecialBaseRow,
    ) -> Result<()> {
        let host = self.field(base, cair_base_layout::HOST_REFERENCE)?;
        let Some(ship) = creference_registry::resolve_linux(self, &self.image, host)? else {
            return Ok(());
        };
        if self.reference(ship, naval::SHIP, cship::HANDLE_TYPE)? != host
            || (carrier && self.pointer(ship, CARRIER_AIR_BASE)? != base)
        {
            return Err("native air base carrier backlink mismatch");
        }
        let force = self.pointer(ship, naval::SHIP_TASK_FORCE)?;
        if force == 0 {
            return Ok(());
        }
        if self.unit(force)?.1 != 1 {
            return Err("native carrier task force type mismatch");
        }
        let combats: i32 = self.field(force, cunit::COMBAT_REFERENCE_COUNT)?;
        row.carrier_stance = carrier
            .then(|| self.field(force, CARRIER_STANCE))
            .transpose()?;
        row.task_force_combats = Some(combats);
        if combats > 0 {
            let province = self.pointer(force, cunit::LOCATION)?;
            self.check(province, PROVINCE, "invalid native carrier location")?;
            row.task_force_region =
                self.mission_region(self.pointer(province, PROVINCE_REGION)?, regions)?;
        }
        let fleet = self.pointer(force, ctask_force::FLEET)?;
        if fleet == 0 {
            return Ok(());
        }
        self.reference(fleet, naval::FLEET, cfleet::HANDLE_TYPE)?;
        let handle = self.field(fleet, FLEET_LEADER)?;
        if let Some(leader) = creference_registry::resolve_linux(self, &self.image, handle)? {
            if self.reference(leader, NAVY_LEADER, cunit_leader::REFERENCE_TYPE)? != handle {
                return Err("native carrier fleet leader handle mismatch");
            }
            if self.field::<i32>(leader, LEADER_COOLDOWN)? == 0 {
                row.leader_modifier_raw = modifier_accumulator::lookup_at(
                    self,
                    leader + LEADER_MODIFIERS,
                    SORTIE_MODIFIER_KEY,
                )?
                .raw;
            }
        }
        Ok(())
    }
}
