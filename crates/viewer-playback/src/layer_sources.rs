mod buildings;
mod convoys;
pub(crate) mod intel_icons;
mod land_markers;
mod map_text;
mod mode_fills;
mod names;
mod naval_counters;
mod naval_markers;
mod occupation_marks;
mod orders;
mod rails;
mod resource_icons;
mod ships;
mod trains;
mod units;
mod units_models;
mod aircraft;

use viewer_layer_core::layers::Draw;
use viewer_layers_infrastructure::weather;
use viewer_layers_political::scripts;
use std::sync::Arc;
use crate::map_open::Products;

pub fn weather(document: &crate::document::Document) -> Box<dyn Draw<Products>> {
    Box::new(weather::Weather::for_branch(document.playback.branch()))
}

pub(crate) fn scripts(content: &crate::document::Content) -> scripts::Scripts {
    let mut held = scripts::Held::new(
        Arc::clone(&content.icons.raids),
        Arc::clone(&content.products.triggers),
        content.products.audio.clone(),
        content.tables,
    );
    if let Some(deferred) = content.deferred_audio_content() {
        held = held.with_deferred_audio(deferred);
    }
    scripts::Scripts::new(held)
}
