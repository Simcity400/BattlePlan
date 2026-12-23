use super::engaged;
use viewer_foundation::{perspective::{SharingUnknown, Vision}, tables::rows};
use replay_data::{rows::LandCombatSideRow, rows::TableId, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};

pub use combat_readers::land_progress;
pub use game_base::fixed5::SCALE as FIXED;

pub struct Progresses(BTreeMap<u64, Result<i64, u64>>);

impl Progresses {
    pub fn read(frame: &DecodedFrame) -> io::Result<Self> {
        let organisation: BTreeMap<_, _> = rows::<tables::Divisions>(frame)?
            .rows()
            .iter()
            .map(|row| (row.id, row.organisation))
            .collect();
        Ok(Self(
            rows::<tables::LandCombats>(frame)?
                .rows()
                .iter()
                .map(|combat| (combat.id, land_progress(&combat.attackers, &combat.defenders, |id| organisation.get(&id).copied())))
                .collect(),
        ))
    }

    pub fn attacker(&self, combat: u64) -> Option<i64> {
        self.0.get(&combat)?.ok()
    }

    pub fn unrecorded(&self, combat: u64) -> Option<u64> {
        self.0.get(&combat)?.err()
    }
}

pub fn undefended(cause: SharingUnknown) -> &'static str {
    match cause {
        SharingUnknown::Reference => {
            "defending side unknown (a defender country reference is not in CountryLinks)"
        }
        SharingUnknown::Relations(_) => {
            "defending side unknown (no defender is proven to share vision: FactionMembers, WarRelations or Subjects is unavailable, truncated or names a country CountryLinks lacks this hour)"
        }
        SharingUnknown::Census(_) => {
            "defending side unknown (a census the defender sets are read with is not whole)"
        }
    }
}

pub fn defending(
    sets: &LandCombatSideRow,
    vision: &Vision,
    resolve: &impl Fn(u32) -> Option<u32>,
) -> Result<bool, SharingUnknown> {
    defending_of(&sets.defender_primary, &sets.defender_secondary, vision, resolve)
}

pub fn defending_of(
    primary: &[u32],
    secondary: &[u32],
    vision: &Vision,
    resolve: &impl Fn(u32) -> Option<u32>,
) -> Result<bool, SharingUnknown> {
    vision.sees_combat(
        primary.iter().chain(secondary).map(|raw| resolve(*raw)),
        None,
    )
}

pub(crate) struct LandSides;

impl engaged::Sides for LandSides {
    fn tables(&self) -> &'static [TableId] {
        &[TableId::LandCombats, TableId::LandCombatSides]
    }

    fn combats(&self, frame: &DecodedFrame) -> io::Result<Vec<u64>> {
        let mut combats: Vec<u64> = rows::<tables::LandCombats>(frame)?
            .rows()
            .iter()
            .map(|combat| combat.id)
            .collect();
        combats.sort_unstable();
        combats.dedup();
        Ok(combats)
    }

    fn sides(&self, frame: &DecodedFrame) -> io::Result<engaged::HourSides> {
        land_sides(frame)
    }
}

pub use engagement_fold::sides::{land_side_rows as sides, land_sides};
