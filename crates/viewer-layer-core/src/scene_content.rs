use std::{collections::BTreeMap, io, sync::Arc};
use replay_frame::frame::DecodedFrame;
use viewer_counter_kit::CounterDisplay;
use viewer_gpu::layers::Omissions;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayLayers {
    pub pins: bool,
    pub bases: bool,
    pub raids: bool,
    pub raids_hovered: bool,
    pub labels: bool,
    pub counters: CounterDisplay,
    pub land_combats: bool,
    pub naval_markers: bool,
}

impl Default for OverlayLayers {
    fn default() -> Self {
        Self {
            pins: true,
            bases: true,
            raids: true,
            raids_hovered: true,
            labels: true,
            counters: CounterDisplay::default(),
            land_combats: true,
            naval_markers: true,
        }
    }
}

impl OverlayLayers {
    pub fn shown(
        graphics: &dashboard_core::protocol::MapGraphics,
        owners: Option<Arc<std::collections::BTreeSet<u32>>>,
    ) -> Self {
        let part = |shown| graphics.counter(shown);
        Self {
            pins: part(graphics.theatre_pins),
            bases: part(graphics.base_icons),
            raids: part(graphics.raid_icons),
            raids_hovered: true,
            labels: graphics.city_names,
            counters: CounterDisplay {
                land: part(graphics.land_counters),
                railway_guns: part(graphics.railway_gun_counters),
                naval: part(graphics.naval_counters),
                ports: part(graphics.port_counters),
                owners,
            },
            land_combats: part(graphics.land_combat_markers),
            naval_markers: part(graphics.naval_markers),
        }
    }

    pub fn omitting(omitted: Omissions) -> Self {
        let counters = !omitted.counters;
        let labels = !omitted.labels;
        Self {
            pins: counters,
            bases: counters,
            raids: labels,
            raids_hovered: labels,
            labels,
            counters: CounterDisplay {
                land: counters,
                railway_guns: counters,
                naval: counters,
                ports: counters,
                owners: None,
            },
            land_combats: counters,
            naval_markers: counters,
        }
    }
}

pub fn links_of(frame: &DecodedFrame) -> io::Result<BTreeMap<u32, u32>> {
    Ok(viewer_foundation::tables::core::<replay_data::rows::tables::CountryLinks>(frame)?
        .iter()
        .map(|link| (link.id, link.canonical_slot))
        .collect())
}
