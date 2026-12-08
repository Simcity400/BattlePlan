use super::engaged;
use viewer_foundation::{perspective::{SharingUnknown, Vision}, tables::rows};
use replay_data::{rows::LandCombatSideRow, rows::TableId, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};

pub use game_base::land_combat_progress::{SCALE as FIXED, land_progress};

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

pub struct LandSides;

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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::{rows::DivisionRow, rows::LandCombatRow, rows::TableId, rows::TableRows};
    use replay_frame::{frame::Metrics, frame::TableView};

    fn frame(divisions: Vec<(u64, i64)>) -> DecodedFrame {
        let mut frame = DecodedFrame {
            branch: 0,
            hour: 7,
            tables: std::array::from_fn(|_| {
                TableView::Unavailable {
                    reason: "not needed".into(),
                }
                .into()
            }),
            metrics: Metrics::default(),
        };
        *frame.tables[TableId::Divisions.index()] = TableView::Complete(TableRows::Divisions(
            divisions
                .into_iter()
                .map(|(id, organisation)| DivisionRow {
                    id,
                    organisation,
                    ..Default::default()
                })
                .collect(),
        ));
        *frame.tables[TableId::LandCombats.index()] =
            TableView::Complete(TableRows::LandCombats(vec![LandCombatRow {
                id: 62,
                attacker_classes: vec![0; 2],
                attackers: vec![1, 2],
                defenders: vec![3],
                ..Default::default()
            }]));
        frame
    }

    #[test]
    fn defending_mirrors_on_any_sharing_defender_of_either_set() {
        let vision = Vision::sharing(1, [2]);
        let resolve = |raw: u32| (raw < 100).then_some(raw);
        let sets = |defender_primary: Vec<u32>, defender_secondary: Vec<u32>| LandCombatSideRow {
            combat: 62,
            attacker_primary: vec![1],
            defender_primary,
            defender_secondary,
            ..Default::default()
        };
        assert_eq!(
            defending(&sets(vec![6], vec![]), &vision, &resolve),
            Ok(false)
        );
        assert_eq!(
            defending(&sets(vec![6, 2], vec![]), &vision, &resolve),
            Ok(true)
        );
        assert_eq!(
            defending(&sets(vec![6], vec![2]), &vision, &resolve),
            Ok(true)
        );
        assert_eq!(
            defending(&sets(vec![500], vec![]), &vision, &resolve),
            Err(SharingUnknown::Reference)
        );
        assert_eq!(
            defending(&sets(vec![500, 1], vec![]), &vision, &resolve),
            Ok(true)
        );
    }

    #[test]
    fn a_land_sample_keys_both_sides_with_sorted_units_and_their_lists() {
        let mut frame = frame(vec![]);
        *frame.tables[TableId::LandCombatSides.index()] =
            TableView::Complete(TableRows::LandCombatSides(vec![LandCombatSideRow {
                combat: 62,
                attacker_primary: vec![4],
                defender_secondary: vec![9],
                ..Default::default()
            }]));
        if let TableView::Complete(TableRows::LandCombats(rows)) =
            &mut *frame.tables[TableId::LandCombats.index()]
        {
            rows[0].attackers = vec![2, 1];
        }
        let sample = land_sides(&frame).unwrap();
        assert!(sample.complete);
        assert_eq!(
            sample.sides[&(62, 0)],
            engaged::Side {
                units: Some(vec![1, 2]),
                added: engaged::Added::NoTrigger,
                lists: Some((vec![4], vec![])),
                unit_lists: Some((vec![4], vec![])),
            }
        );
        assert_eq!(sample.sides[&(62, 1)].lists, Some((vec![], vec![9])));
    }
}
