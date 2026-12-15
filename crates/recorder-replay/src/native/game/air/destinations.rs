use super::{
    AIR_MISSION, AirBaseRow, AirWingRow, Array, Game, Result, Snapshot, TableId, TableRows, cgame_state,
    creference_registry, history::Missions,
};
use crate::native::game::naval;
use engine_native::{cship, cunit};
use engine_native_air::{cair_base, cstrategic_air_manager as manager};
use engine_native_memory::cpdx_array;
use replay_data::rows::{AirReferenceWitnessRow, AirTransferInputRow};
use std::collections::{BTreeSet, HashMap};

const RELOCATION_PROGRESS: usize = 0x48;
const RELOCATION_DISTANCE: usize = 0x50;

impl Game {
    pub(super) fn destinations(
        &self,
        state: usize,
        manager: usize,
        bases: &[AirBaseRow],
        wings: &[AirWingRow],
        missions: &Missions,
        snapshot: &mut Snapshot,
    ) {
        let mut resolved = HashMap::new();
        let witnesses = self.base_witnesses(state, manager, bases, wings, &mut resolved);
        let transfers = match &witnesses {
            Ok(_) => self.transfers(wings, missions, &resolved),
            Err(reason) => Err(*reason),
        };
        snapshot.record(TableId::AirReferenceWitnesses, witnesses);
        snapshot.record(TableId::AirTransferInputs, transfers);
    }

    fn base_witnesses(
        &self,
        state: usize,
        manager: usize,
        bases: &[AirBaseRow],
        wings: &[AirWingRow],
        resolved: &mut HashMap<u64, usize>,
    ) -> Result<TableRows> {
        let states = self.array(state, cgame_state::STATES, 8)?;
        let provinces = self.array(state, cgame_state::PROVINCES, 8)?;
        let handles: BTreeSet<_> = wings
            .iter()
            .flat_map(|wing| [wing.air_base, wing.base_override])
            .filter(|&handle| handle != 0)
            .collect();
        let mut rows = Vec::with_capacity(handles.len());
        for handle in handles {
            let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)? else {
                continue;
            };
            let mut base = self.air_base(pointer, states, provinces)?;
            if base.id != handle {
                return Err("native air reference differs from resolved base");
            }
            resolved.insert(handle, pointer);
            base.province = match (base.state, base.province) {
                (None, _) => None,
                (Some(id), None) => self.first_province(manager, id, base.kind, provinces)?,
                (_, province) => province,
            };
            let mut row = AirReferenceWitnessRow {
                handle,
                ..Default::default()
            };
            let listed = bases
                .binary_search_by_key(&handle, |row| row.id)
                .ok()
                .map(|index| &bases[index])
                .is_some_and(|listed| {
                    listed.kind == base.kind
                        && listed.state == base.state
                        && listed.host == base.host
                        && (base.state.is_none() || listed.province == base.province)
                });
            if !listed {
                row.base_kind = Some(base.kind);
                row.state = base.state;
                row.province = base.province;
                row.host = Some(base.host);
            }
            if let Some(ship) = creference_registry::resolve_linux(self, &self.image, base.host)? {
                if self.reference(ship, naval::SHIP, cship::HANDLE_TYPE)? != base.host {
                    return Err("native carrier does not match air base host");
                }
                let force = self.pointer(ship, naval::SHIP_TASK_FORCE)?;
                if force == 0 {
                    row.host_without_task_force = true;
                } else {
                    if self.unit(force)?.1 != 1 {
                        return Err("native carrier parent is not a task force");
                    }
                    row.host_owner = Some(self.field(force, cunit::ROSTER_OWNER)?);
                }
            }
            rows.push(row);
        }
        Ok(TableRows::AirReferenceWitnesses(rows))
    }

    fn first_province(&self, manager: usize, state: u32, kind: i32, provinces: Array) -> Result<Option<u32>> {
        let offset = match kind {
            1 => manager::KIND1_STATE_PROVINCE_LISTS,
            2 => manager::KIND2_STATE_PROVINCE_LISTS,
            _ => manager::DEFAULT_STATE_PROVINCE_LISTS,
        };
        let lists = self.array(manager, offset, cpdx_array::STRIDE)?;
        let list = lists
            .element(state, cpdx_array::STRIDE)
            .ok_or("native air base state has no province list")?;
        let Some(first) = self.array(list, 0, 4)?.element(0, 4) else {
            return Ok(None);
        };
        let id = self.field(first, 0)?;
        let slot = provinces
            .element(id, 8)
            .ok_or("native air base province outside roster")?;
        let pointer = self.pointer(slot, 0)?;
        if self.province_id(pointer, provinces)? != id {
            return Err("native air base province differs from roster");
        }
        Ok(Some(id))
    }

    fn transfers(
        &self,
        wings: &[AirWingRow],
        missions: &Missions,
        resolved: &HashMap<u64, usize>,
    ) -> Result<TableRows> {
        let demand: HashMap<_, _> = wings
            .iter()
            .filter(|w| w.base_override != 0)
            .map(|w| (w.id, w))
            .collect();
        let mut rows = Vec::new();
        let mut seen = BTreeSet::new();
        let destinations: BTreeSet<_> = demand.values().map(|wing| wing.base_override).collect();
        for base in destinations {
            let Some(&site) = resolved.get(&base) else {
                rows.extend(
                    demand
                        .values()
                        .filter(|w| w.base_override == base)
                        .map(|w| AirTransferInputRow {
                            wing: w.id,
                            base,
                            ..Default::default()
                        }),
                );
                continue;
            };
            for (ordinal, pointer) in self.pointers(site, cair_base::INCOMING_WINGS)?.into_iter().enumerate() {
                let &(id, _, _) = missions
                    .get(&(pointer + AIR_MISSION))
                    .ok_or("native incoming wing missing from census")?;
                let wing = demand.get(&id).ok_or("native incoming wing lacks destination")?;
                if !seen.insert(id) {
                    return Err("native incoming wing listed twice");
                }
                rows.push(transfer(wing, base, ordinal as u32, |offset| {
                    self.field(pointer, offset).ok()
                })?);
            }
        }
        rows.sort_unstable_by_key(|row| row.wing);
        Ok(TableRows::AirTransferInputs(rows))
    }
}

fn transfer(
    wing: &AirWingRow,
    base: u64,
    ordinal: u32,
    read: impl Fn(usize) -> Option<i64>,
) -> Result<AirTransferInputRow> {
    if wing.base_override != base {
        return Err("native incoming wing destination mismatch");
    }
    let reached = wing.eligibility_counter <= wing.eligibility_limit;
    Ok(AirTransferInputRow {
        wing: wing.id,
        base,
        ordinal: Some(ordinal),
        progress_raw: reached.then(|| read(RELOCATION_PROGRESS)).flatten(),
        distance_raw: reached.then(|| read(RELOCATION_DISTANCE)).flatten(),
    })
}

#[test]
fn recorder_oracle_native_air_transfers_distinguish_pending_unresolved_and_arriving_wings() {
    let mut wing = AirWingRow {
        id: 19,
        base_override: 24,
        eligibility_counter: 4,
        eligibility_limit: 3,
        ..Default::default()
    };
    let pending = transfer(&wing, 24, 2, |_| panic!("pending wing has no progress")).unwrap();
    assert_eq!(
        (pending.ordinal, pending.progress_raw, pending.distance_raw),
        (Some(2), None, None)
    );
    assert!(transfer(&wing, 17, 3, |_| None).is_err());
    wing.eligibility_limit = 4;
    let active = transfer(&wing, 24, 0, |offset| match offset {
        0x48 => Some(44),
        0x50 => Some(90),
        _ => None,
    })
    .unwrap();
    assert_eq!(
        (
            active.wing,
            active.base,
            active.ordinal,
            active.progress_raw,
            active.distance_raw
        ),
        (19, 24, Some(0), Some(44), Some(90))
    );
}
