mod air;

use super::{Country, Game, Recorded, Result, Snapshot, TableId, TableRows};
use crate::native::game::{land, naval};
use engine_native::{
    carmy, carmy_combat_inputs::NAME_GROUP_MEMBER, ccountry, cfleet, cname_group_member,
    creference_registry, ctask_force, cunit,
};
use replay_data::rows::{
    CountryFuelRow, FuelDemandFleet, FuelDemandGroup, FuelDemandHour, FuelDemandRead,
    FuelDemandUnit, RowCodec, TableSchema, tables,
};
use std::collections::{HashMap, HashSet};

const ARMY_FUEL_DEMAND: usize = 0x628;
const TASK_FORCE_FUEL_DEMAND: usize = 0x500;
type Packs = HashMap<u32, FuelDemandRead>;

fn operand<T>(read: Result<T>) -> (Option<T>, Vec<u8>) {
    match read {
        Ok(value) => (Some(value), Vec::new()),
        Err(reason) => (None, reason.as_bytes().to_vec()),
    }
}

impl Game {
    pub(in crate::native::game) fn fuel_demand(
        &self,
        state: usize,
        countries: &[Country],
        snapshot: &mut Snapshot,
    ) {
        if let Some(&(_, reason)) = snapshot
            .unavailable
            .iter()
            .find(|(id, _)| *id == TableId::CountryFuel)
        {
            snapshot.record(TableId::FuelDemandParts, Err(reason));
            return;
        }
        let mut packs = Packs::with_capacity(countries.len());
        for &country in countries {
            let mut pack = FuelDemandRead {
                hour: FuelDemandHour::Host,
                ..Default::default()
            };
            if let Err(reason) = self.division_demand(country, &mut pack) {
                pack.army_reason = reason.as_bytes().to_vec();
            }
            if let Err(reason) = self.naval_demand(country, &mut pack) {
                pack.navy_reason = reason.as_bytes().to_vec();
            }
            packs.insert(country.id, pack);
        }
        if let Err(reason) = command_groups(countries, &snapshot.tables, &mut packs) {
            for pack in packs.values_mut() {
                pack.group_reason = reason.as_bytes().to_vec();
            }
        }
        if let Err(reason) = air::capture(self, state, countries, &mut packs, &snapshot.tables) {
            for pack in packs.values_mut() {
                pack.air_reason = reason.as_bytes().to_vec();
            }
        }
        let rows = snapshot
            .tables
            .iter_mut()
            .find_map(TableRows::rows_mut::<tables::CountryFuel>);
        let parts = rows
            .ok_or("native fuel demand has no country fuel read")
            .map(|rows| attach(rows, packs));
        snapshot.record(TableId::FuelDemandParts, parts);
    }

    fn fuel_owners(&self, pointer: usize) -> Option<[u32; 3]> {
        let bytes = self.field::<[u8; 12]>(pointer, cunit::ROSTER_OWNER).ok()?;
        Some(std::array::from_fn(|index| {
            u32::from_le_bytes(bytes.as_chunks::<4>().0[index])
        }))
    }

    pub(super) fn fuel_unit(&self, pointer: usize, expected_class: u32) -> Result<u64> {
        let (reference, class) = self.unit(pointer)?;
        if class != expected_class
            || creference_registry::resolve_linux(self, &self.image, reference)?
                != Some(pointer + carmy::SECONDARY_BASE)
        {
            return Err("native fuel unit identity mismatch");
        }
        Ok(reference)
    }

    pub(super) fn fuel_division_name(&self, pointer: usize) -> Result<Vec<u8>> {
        let member = self.pointer(pointer, NAME_GROUP_MEMBER)?;
        self.check(
            member,
            land::NAME_MEMBER,
            "native fuel division name type mismatch",
        )?;
        self.text(member + cname_group_member::CACHED_NAME)
    }

    fn division_demand(&self, country: Country, pack: &mut FuelDemandRead) -> Result<()> {
        let divisions = self.pointers(country.pointer, ccountry::DIVISIONS)?;
        for (ordinal, pointer) in divisions.into_iter().enumerate() {
            let reference = self.fuel_unit(pointer, 0)?;
            let (rate_raw, reason) = operand(self.field(pointer, ARMY_FUEL_DEMAND));
            let (group, group_reason) = operand(
                self.pointer(pointer, carmy::ORDERS_GROUP)
                    .and_then(|group| self.orders_group(group)),
            );
            let (name, name_reason) = operand(self.fuel_division_name(pointer));
            pack.divisions.push(FuelDemandUnit {
                reference,
                parent: 0,
                ordinal: ordinal as u32,
                owners: self.fuel_owners(pointer),
                rate_raw,
                reason,
                name,
                name_reason,
                group,
                group_reason,
            });
        }
        Ok(())
    }

    fn naval_demand(&self, country: Country, pack: &mut FuelDemandRead) -> Result<()> {
        for fleet in self.pointers(country.pointer, ccountry::FLEETS)? {
            let parent = self.reference(fleet, naval::FLEET, cfleet::HANDLE_TYPE)?;
            if self.pointer(fleet, naval::FLEET_OWNER)? != country.pointer {
                return Err("native fuel demand fleet owner mismatch");
            }
            let (name, name_reason) = operand(self.text(fleet + naval::FLEET_NAME));
            pack.fleets.push(FuelDemandFleet {
                reference: parent,
                name,
                name_reason,
            });
            let tasks = self.pointers(fleet, naval::TASK_FORCES)?;
            for (ordinal, task) in tasks.into_iter().enumerate() {
                let reference = self.fuel_unit(task, 1)?;
                if self.pointer(task, ctask_force::FLEET)? != fleet {
                    return Err("native fuel demand task force or fleet backlink mismatch");
                }
                let (rate_raw, reason) = operand(self.field(task, TASK_FORCE_FUEL_DEMAND));
                let (name, name_reason) = operand(self.text(task + naval::TASK_FORCE_NAME));
                pack.task_forces.push(FuelDemandUnit {
                    reference,
                    parent,
                    ordinal: ordinal as u32,
                    owners: self.fuel_owners(task),
                    rate_raw,
                    reason,
                    name,
                    name_reason,
                    ..Default::default()
                });
            }
        }
        Ok(())
    }
}

fn required<T: TableSchema>(tables: &[TableRows]) -> Result<&[T::Row]> {
    tables
        .iter()
        .find_map(T::borrow)
        .ok_or("native fuel demand command roster unavailable")
}

fn command_groups(countries: &[Country], tables: &[TableRows], packs: &mut Packs) -> Result<()> {
    let canonical: HashMap<_, _> = countries
        .iter()
        .map(|country| (country.canonical_slot, country.id))
        .collect();
    let links = required::<tables::CountryLinks>(tables)?;
    let mut groups = HashMap::new();
    let mut owned = HashMap::<u32, Vec<u64>>::new();
    for row in required::<tables::OrdersGroups>(tables)? {
        if row.country != 0 {
            let owner = links
                .binary_search_by_key(&row.country, |link| link.id)
                .ok()
                .and_then(|index| canonical.get(&links[index].canonical_slot))
                .ok_or("native fuel demand command owner unresolved")?;
            owned.entry(*owner).or_default().push(row.handle);
        }
        let (name, name_reason) = operand(match &row.name {
            Recorded::Value(Some(name)) => Ok(name.clone()),
            _ => Err("native fuel demand command name unavailable"),
        });
        groups.insert(
            row.handle,
            FuelDemandGroup {
                reference: row.handle,
                country: row.country,
                parent: row.parent,
                army_group: row.is_army_group,
                name,
                name_reason,
                ..Default::default()
            },
        );
    }
    for member in required::<tables::OrdersGroupMembers>(tables)? {
        let group = groups
            .get_mut(&member.group)
            .ok_or("native fuel demand member has no command")?;
        group.members.push(member.unit);
    }
    for member in required::<tables::ArmyGroupMembers>(tables)? {
        let group = groups
            .get_mut(&member.group)
            .ok_or("native fuel demand child has no command")?;
        group.children.push(member.child);
    }
    for (&id, pack) in packs {
        // Expeditionary units may report to a command outside their roster country.
        let mut selected = owned.remove(&id).unwrap_or_default();
        selected.extend(pack.divisions.iter().filter_map(|division| division.group));
        let mut seen = HashSet::new();
        while let Some(reference) = selected.pop() {
            if reference == 0 || !seen.insert(reference) {
                continue;
            }
            let Some(group) = groups.get(&reference) else {
                pack.group_reason =
                    b"fuel demand referenced command or ancestor was not captured".to_vec();
                continue;
            };
            selected.push(group.parent);
            pack.groups.push(group.clone());
        }
        pack.groups.sort_unstable_by_key(|group| group.reference);
    }
    Ok(())
}

fn attach(rows: &mut [CountryFuelRow], mut packs: Packs) -> TableRows {
    let mut parts = Vec::new();
    for row in rows {
        let country_instance = match row.country_instance {
            Recorded::Value(instance) => instance,
            Recorded::NotRecorded => None,
        };
        let mut pack = packs
            .remove(&row.country)
            .unwrap_or_else(|| FuelDemandRead {
                hour: FuelDemandHour::Host,
                reason: b"fuel current demand country was not captured".to_vec(),
                ..Default::default()
            });
        pack.country_instance = country_instance;
        if pack.splittable() {
            pack = match pack.split(row.country) {
                Ok((header, mut entries)) => {
                    parts.append(&mut entries);
                    header
                }
                Err(error) => FuelDemandRead {
                    hour: FuelDemandHour::Host,
                    country_instance,
                    reason: error.to_string().into_bytes(),
                    ..Default::default()
                },
            };
        }
        row.demand = Recorded::Value(pack);
    }
    parts.sort_unstable_by_key(RowCodec::key);
    TableRows::FuelDemandParts(parts)
}
