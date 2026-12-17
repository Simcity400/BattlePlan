
use super::fresh_search::{available, index};
use content_reader_unit_path::unit_path::Fact;
use replay_data::{
    rows::FreshTaskForceCounterEta, rows::ShipRow, rows::TableSchema, rows::TaskForceMapMotionRow,
    rows::TaskForceRow, rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, sync::OnceLock};
use dashboard_text::table_access::TokenNames;

type Index<'a, K, R> = OnceLock<Fact<BTreeMap<K, &'a R>>>;

fn rows<'s, 'a, T: TableSchema, K: Ord>(
    cell: &'s Index<'a, K, T::Row>,
    frame: &'a DecodedFrame,
    key: impl Fn(&T::Row) -> K,
) -> Fact<&'s BTreeMap<K, &'a T::Row>> {
    available(cell.get_or_init(|| index::<T, _>(frame, key)))
}

pub(super) struct NavalInputs<'a> {
    frame: &'a DecodedFrame,
    forces: Index<'a, u64, TaskForceRow>,
    motions: Index<'a, u64, TaskForceMapMotionRow>,
    ships: OnceLock<Fact<BTreeMap<u64, Vec<&'a ShipRow>>>>,
    tokens: OnceLock<Fact<TokenNames<'a>>>,
}

impl<'a> NavalInputs<'a> {
    pub(super) fn new(frame: &'a DecodedFrame) -> Self {
        Self {
            frame,
            forces: OnceLock::new(),
            motions: OnceLock::new(),
            ships: OnceLock::new(),
            tokens: OnceLock::new(),
        }
    }

    pub(super) fn tf(&self, handle: u64) -> Fact<&'a TaskForceRow> {
        rows::<tables::TaskForces, _>(&self.forces, self.frame, |row| row.id)?
            .get(&handle)
            .copied()
            .ok_or_else(|| format!("fresh naval ETA task force {handle:#x} is not recorded"))
    }

    pub(super) fn motion(&self, handle: u64) -> Fact<&'a TaskForceMapMotionRow> {
        rows::<tables::TaskForceMapMotion, _>(&self.motions, self.frame, |row| row.task_force)?
            .get(&handle)
            .copied()
            .ok_or_else(|| format!("fresh naval ETA task force {handle:#x} has no motion row"))
    }

    pub(super) fn fresh(&self, handle: u64) -> Fact<&'a FreshTaskForceCounterEta> {
        let fresh = self
            .motion(handle)?
            .fresh
            .require("TaskForceMapMotion.fresh")?
            .as_ref()
            .ok_or("fresh naval ETA task-force packet was refused")?;
        if !fresh.sample_hour.fresh_at(self.frame.hour) {
            return Err("fresh naval ETA task-force packet belongs to another hour".into());
        }
        Ok(fresh)
    }

    pub(super) fn tokens(&self) -> Fact<TokenNames<'a>> {
        available(self.tokens.get_or_init(|| {
            self.frame
                .complete::<tables::LexicalTokens>()
                .map_err(|error| error.to_string())?;
            TokenNames::new(self.frame).map_err(|error| error.to_string())
        }))
        .copied()
    }

    pub(super) fn ships(&self, handle: u64) -> Fact<&[&'a ShipRow]> {
        let groups = available(self.ships.get_or_init(|| {
            let mut out: BTreeMap<u64, Vec<&'a ShipRow>> = BTreeMap::new();
            for row in index::<tables::Ships, _>(self.frame, |row| row.id)?.into_values() {
                out.entry(row.task_force).or_default().push(row);
            }
            Ok(out)
        }))?;
        Ok(groups.get(&handle).map_or(&[], Vec::as_slice))
    }
}
