use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Demand {
    country: usize,
    region: usize,
    slot: u32,
    id: u32,
}

pub(super) fn capture(
    wings: &[WingIdentity],
    registered: Option<&[cair_regional_mission::Row]>,
    mut demand: Buffer<'_, Demand>,
    mut output: Buffer<'_, rows::AirGroundCrewRow>,
    mut flag: impl FnMut(usize, usize) -> Option<u8>,
) -> Result<Outcome, &'static str> {
    demand.ensure(registered.map_or(0, <[_]>::len))?;
    let mut count = 0;
    for wing in registered_wings(wings, registered)? {
        let wing = wing?;
        let Some(id) = wing.region else {
            continue;
        };
        if wing.owner_pointer == 0 || wing.region_pointer == 0 {
            return Err("Ground Crews lacks authenticated mission country or region context");
        }
        *demand
            .get_mut(count)
            .ok_or("Ground Crews demand storage incomplete")? = Demand {
            country: wing.owner_pointer,
            region: wing.region_pointer,
            slot: wing.owner_slot,
            id,
        };
        count += 1;
    }
    let demand = &mut demand[..count];
    demand.sort_unstable_by_key(|key| (key.slot, key.id));
    output.ensure(count)?;
    let mut previous = None;
    let mut len = 0;
    for key in demand.iter() {
        if previous.replace((key.slot, key.id)) == Some((key.slot, key.id)) {
            continue;
        }
        let enabled = flag(key.country, key.region).map(u32::from);
        if enabled == Some(0) {
            continue;
        }
        *output
            .get_mut(len)
            .ok_or("Ground Crews output storage incomplete")? =
            rows::AirGroundCrewRow::without_supply(key.slot, key.id, enabled);
        len += 1;
    }
    Ok(Outcome::Rows { len })
}
