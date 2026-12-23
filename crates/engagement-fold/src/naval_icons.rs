
use crate::{
    engaged::Engaged,
    icons::{self, IconHour, IconInput},
};
use replay_data::{rows::NavalCombatDetailsRow, rows::NavalCombatShipRow, rows::tables};
use replay_frame::frame::Tables;
use std::{collections::BTreeMap, io};

pub const CENSUS_FIELDS: u64 = replay_data::rows::mask::<NavalCombatShipRow>(&[
    "ship",
    "member_source",
    "group_index",
    "live_convoy",
    "live_ship",
    "formation_flags",
]);

pub(crate) fn naval_icon_hour<F: Tables + ?Sized>(
    frame: &F,
    flag: &dyn Fn(u64) -> Engaged,
) -> io::Result<IconHour> {
    use crate::read::available as rows;
    let combats = rows::<tables::NavalCombats, F>(frame)?;
    let details = rows::<tables::NavalCombatDetails, F>(frame)?;
    let details: BTreeMap<u64, &NavalCombatDetailsRow> =
        details.rows().iter().map(|row| (row.combat, row)).collect();
    let members = crate::read::available_fields::<tables::NavalCombatShips, F>(frame, CENSUS_FIELDS)?;
    let censuses = members.is_complete().then(|| censuses(members.rows()));
    Ok(IconHour {
        combats: combats
            .rows()
            .iter()
            .map(|combat| {
                let variant = censuses.as_ref().and_then(|censuses| {
                    match censuses.get(&combat.id) {
                        Some(Ok(census)) => Some(*census),
                        Some(Err(_)) => None,
                        None => Some(Default::default()),
                    }
                    .map(|census| u32::from(convoy_variant(census)))
                });
                let input = IconInput {
                    alive: admitted(details.get(&combat.id).copied()),
                    seen: icons::engaged_seen(flag(combat.id)),
                    frame: variant,
                };
                (combat.id, input)
            })
            .collect(),
        complete: combats.is_complete(),
    })
}

pub fn admitted(detail: Option<&NavalCombatDetailsRow>) -> Option<bool> {
    admitted_of(detail.map(|detail| [detail.sides[0].summary.countries.as_slice(), detail.sides[1].summary.countries.as_slice()]))
}

pub fn admitted_of(countries: Option<[&[u32]; 2]>) -> Option<bool> {
    countries.map(|sides| sides.iter().all(|countries| !countries.is_empty()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CensusMember {
    pub combat: u64,
    pub side: u8,
    pub ship: u64,
    pub member_source: u8,
    pub group_index: u32,
    pub live_convoy: u8,
    pub live_ship: u8,
    pub formation_flags: u64,
}

impl CensusMember {
    pub fn of(row: &NavalCombatShipRow) -> Self {
        Self {
            combat: row.combat,
            side: row.side,
            ship: row.ship,
            member_source: row.member_source,
            group_index: row.group_index,
            live_convoy: row.live_convoy,
            live_ship: row.live_ship,
            formation_flags: row.formation_flags,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub other: u32,
    pub submarines: u32,
    pub convoys: u32,
}

pub fn censuses(members: &[NavalCombatShipRow]) -> BTreeMap<u64, Result<[Census; 2], String>> {
    censuses_of(members.iter().map(CensusMember::of))
}

pub fn censuses_of(members: impl IntoIterator<Item = CensusMember>) -> BTreeMap<u64, Result<[Census; 2], String>> {
    let mut out: BTreeMap<u64, Result<[Census; 2], String>> = BTreeMap::new();
    for member in members {
        if member.member_source != 0 || member.group_index == u32::MAX {
            continue;
        }
        let census = out.entry(member.combat).or_insert(Ok(Default::default()));
        let Ok(sides) = census else {
            continue;
        };
        let Some(side) = sides.get_mut(usize::from(member.side)) else {
            *census = Err(format!(
                "participant ship {} records side {}",
                member.ship, member.side
            ));
            continue;
        };
        if member.live_convoy != 0 {
            side.convoys += 1;
        }
        if member.live_ship != 0 {
            let flags = member.formation_flags;
            if flags & (1 << 7) != 0 && flags & ((1 << 6) | (1 << 8)) == 0 {
                side.submarines += 1;
            } else {
                side.other += 1;
            }
        }
    }
    out
}

pub fn convoy_variant([a, b]: [Census; 2]) -> bool {
    (a.convoys > 0 && (a.other == 0 || (b.other == 0 && b.submarines > 0)))
        || (b.convoys > 0 && (b.other == 0 || (a.other == 0 && a.submarines > 0)))
}
