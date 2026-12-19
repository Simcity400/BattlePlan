use super::{Packs, operand};
use crate::native::game::{Game, Result, air::fuel};
use engine_native::cgame_state;
use engine_native_memory::country_identity::Country;
use replay_data::rows::{
    AirBaseRegistrationRow, AirBaseRow, AirWingRow, FuelDemandContext, FuelDemandSite,
    FuelDemandWing, RaidAirSiteRow, Recorded, StateFlagRow, TableRows, tables,
};

struct Demand<'a> {
    fuel: Result<fuel::Fuel<'a>>,
    bases: &'a [AirBaseRow],
    registrations: &'a [AirBaseRegistrationRow],
    wings: &'a [AirWingRow],
    flags: &'a [StateFlagRow],
}

pub(super) fn capture(
    game: &Game,
    state: usize,
    countries: &[Country],
    packs: &mut Packs,
    tables: &[TableRows],
) -> Result<()> {
    // The native air walk emits both site lists in order before any owner slicing.
    let sites = tables
        .iter()
        .find_map(TableRows::rows::<tables::RaidAirSites>)
        .ok_or("native fuel air site roster unavailable")?;
    let owners = fuel::owners(game, state)?;
    let slots = game.array(state, cgame_state::COUNTRIES, 8)?;
    let mut demand = Demand {
        fuel: fuel::Fuel::read(game, state, slots),
        bases: tables
            .iter()
            .find_map(TableRows::rows::<tables::AirBases>)
            .ok_or("native fuel air bases unavailable")?,
        registrations: tables
            .iter()
            .find_map(TableRows::rows::<tables::AirBaseRegistrations>)
            .ok_or("native fuel air registrations unavailable")?,
        wings: tables
            .iter()
            .find_map(TableRows::rows::<tables::AirWings>)
            .ok_or("native fuel air wings unavailable")?,
        flags: tables
            .iter()
            .find_map(TableRows::rows::<tables::StateFlags>)
            .unwrap_or_default(),
    };
    for country in countries {
        let Some(pack) = packs.get_mut(&country.id) else {
            continue;
        };
        let slot = country.canonical_slot;
        if owners.get(slot as usize).is_none_or(|&owner| owner == 0) {
            pack.air_reason = b"native fuel strategic air owner unavailable".to_vec();
            continue;
        }
        let start = sites.partition_point(|site| site.canonical_slot < slot);
        let mut ordinals = [0; 2];
        for source in sites[start..]
            .iter()
            .take_while(|site| site.canonical_slot == slot)
        {
            let ordinal = &mut ordinals[usize::from(source.list)];
            let mut site = FuelDemandSite {
                list: source.list,
                ordinal: *ordinal,
                base: source.base,
                ..Default::default()
            };
            *ordinal += 1;
            if let Err(reason) = demand.site(source, &mut site, &mut pack.contexts) {
                site.reason = reason.as_bytes().to_vec();
            }
            pack.sites.push(site);
        }
    }
    Ok(())
}

impl Demand<'_> {
    fn site(
        &mut self,
        source: &RaidAirSiteRow,
        site: &mut FuelDemandSite,
        contexts: &mut Vec<FuelDemandContext>,
    ) -> Result<()> {
        let Some(capacity) = source.container_capacity_raw else {
            return Ok(());
        };
        let key = (source.base, source.canonical_slot);
        let index = self
            .registrations
            .binary_search_by_key(&key, |row| (row.base, row.slot))
            .map_err(|_| "native fuel air registration missing")?;
        let registration = &self.registrations[index];
        let Recorded::Value(Some(container)) = &registration.carrier else {
            return Err("native fuel air container unavailable");
        };
        site.container_owner = Some(container.country);
        // The registration walk verifies that the container owner links back to this slot.
        if registration.capacity_raw != capacity {
            return Err("native fuel air capacity changed during capture");
        }
        site.capacity_raw = Some(capacity);
        if capacity <= 0 {
            return Ok(());
        }
        let index = self
            .bases
            .binary_search_by_key(&site.base, |base| base.id)
            .map_err(|_| "native fuel air base missing")?;
        site.demilitarized = Some(match self.bases[index].state {
            None => 0,
            Some(state) => {
                let index = self
                    .flags
                    .binary_search_by_key(&state, |row| row.state)
                    .map_err(|_| "native fuel state flags unavailable")?;
                self.flags[index].demilitarized
            }
        });
        if site.demilitarized != Some(0) {
            return Ok(());
        }
        let pools = container
            .pools
            .as_ref()
            .ok_or("native fuel wing pools unavailable")?;
        for (pool_ordinal, pool) in pools.iter().enumerate() {
            let first = pool.wing_start as usize;
            let ids = registration
                .wings
                .get(first..first + pool.wing_count as usize)
                .ok_or("native fuel wing pool outside registration")?;
            for (wing_ordinal, &reference) in ids.iter().enumerate() {
                let index = self
                    .wings
                    .binary_search_by_key(&reference, |row| row.id)
                    .map_err(|_| "native fuel wing missing")?;
                let wing = &self.wings[index];
                if wing.air_base != site.base || wing.owner != container.country {
                    return Err("native fuel wing registration mismatch");
                }
                let (name, name_reason) = operand(match &wing.name {
                    Recorded::Value(Some(name)) => Ok(name.clone()),
                    _ => Err("native fuel wing name unavailable"),
                });
                let mut row = FuelDemandWing {
                    reference,
                    owner: Some(fuel::owner(wing)),
                    country_override: Some(wing.country_override),
                    pool_ordinal: pool_ordinal as u32,
                    wing_ordinal: wing_ordinal as u32,
                    name,
                    name_reason,
                    ..Default::default()
                };
                let inputs = self
                    .fuel
                    .as_mut()
                    .map_err(|reason| *reason)
                    .and_then(|fuel| fuel.demand(wing, contexts));
                match inputs {
                    Ok((operands, context)) => {
                        row.inputs = Some(operands);
                        row.context = context;
                    }
                    Err(reason) => row.reason = reason.as_bytes().to_vec(),
                }
                site.wings.push(row);
            }
        }
        Ok(())
    }
}
