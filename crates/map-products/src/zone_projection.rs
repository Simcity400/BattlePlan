use crate::{
    dependency_index::{Clock, DependencyIndex},
    witness::Operand,
};
use content_reader_map::map::MapData;
use map_display_data::{province_field::Storage, retained::Retained};
use replay_data::rows::TableId;
use replay_frame::frame::DecodedFrame;
use std::{io, sync::Arc};
use viewer_borders::demilitarized::{self, Zone};
use map_display_data::landscape::Regions;

#[derive(Default)]
pub(crate) struct Zones(DependencyIndex<(Operand<MapData>, Operand<Storage>), Retained<Zone>>);
impl Zones {
    pub(crate) fn read(
        &self,
        frame: &DecodedFrame,
        map: &Arc<MapData>,
        regions: &Regions,
    ) -> io::Result<Retained<Zone>> {
        let _cost = replay_frame::cpu::scope("territory zones", Some("territory"));
        let value = self.0.project_fields(
            frame,
            (Operand::new(map), Operand::new(&regions.state_of.0)),
            Clock::Stable,
            |table| match table {
                TableId::StateFlags => super::landscape::named_fields(table, &["demilitarized"]),
                TableId::States => 0,
                _ => table.full_mask(),
            },
            || zone(frame, map, regions),
        )?;
        Ok(value.as_ref().clone())
    }
}
fn zone(frame: &DecodedFrame, map: &MapData, regions: &Regions) -> io::Result<Retained<Zone>> {
    let states = demilitarized::recorded_states(frame)?;
    Ok(Retained::new(Zone::new(map, regions, &states)))
}
