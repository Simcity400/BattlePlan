use crate::gui_windows as gui_windows;
use std::collections::HashMap;

use content_reader_gui::gui::native;
use crate::combat_markers::LandMarker;
use std::collections::BTreeMap;
use super::{CounterInputs, CounterReport, Countries};
use viewer_foundation::mode_visibility::PriorityIcon;
use viewer_gpu::icon_tracks::IconAnchor;
use viewer_native_gui::native_windows::LAND_COMBAT_WINDOW;
use viewer_native_gui::sprites::{Batch, layer};
use viewer_engagements::combat_selection::Hit;
use viewer_engagements::combat_selection::Selection;
use viewer_native_gui::gui_resources::count_refused;
use viewer_native_gui::gui_resources::hit_rectangle;
use viewer_native_gui::gui_resources::viewport as gui_resources_viewport;
use viewer_native_gui::icon_windows::Retry;
use viewer_native_gui::{
    icon_windows::{Owner, Plan, PoolView},
    native_gui::{self, SpriteSetter, lifecycle::{Instance, MapIconPool, SlotId}},
    native_resources::Context,
};

#[derive(Default)]
pub struct PreparedCombats {
    pub placed: Vec<Placed>,
}

pub struct Placed {
    pub marker: LandMarker,
    pub screen: [f32; 2],
    pub depth: f32,
    pub angle: f32,
    pub terrain: Option<String>,
    pub text: String,
    pub anchor: Option<IconAnchor>,
}

#[derive(Debug, Default)]
pub struct View {
    pool: PoolView<u64>,
    terrain: BTreeMap<SlotId, Option<String>>,
    painted: viewer_native_gui::icon_windows::Painted<u64, Option<IconAnchor>>,
}

impl View {
    pub fn retry(&self) -> Option<Retry> {
        self.pool.retry()
    }

    pub fn set_quiet(&mut self, quiet: bool) {
        self.pool.set_quiet(quiet);
    }

    pub fn running_visibly(&self) -> bool {
        self.pool.running_visibly()
    }

    pub fn take_running(&mut self) -> bool {
        self.pool.take_running()
    }
}

impl PreparedCombats {
}
