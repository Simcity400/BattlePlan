use crate::document::{Content, Hour, SceneContent};
use viewer_layers_forces::aircraft::Source;
use replay_frame::frame::DecodedFrame;

fn scene(content: &Content) -> &SceneContent {
    content
}

impl Source for Content {
    fn heights(&self) -> viewer_gpu::province_map::HeightField<'_> {
        scene(self).heights()
    }

    fn movement(&self) -> Option<&viewer_foundation::movement_timing::MovementContent> {
        scene(self).movement.as_deref()
    }

    fn map(&self) -> &content_reader_map::map::MapData {
        &scene(self).map
    }

    fn map_defines(&self) -> viewer_gpu::camera::MapDefines {
        scene(self).map_defines
    }

    fn anchor(&self, province: u32, kind: u32) -> Option<[f32; 3]> {
        self.counters.anchor(province, kind)
    }

    fn region_of(&self) -> &std::collections::BTreeMap<u32, u32> {
        &self.counters.region_of
    }

    fn province_geometry(&self) -> &viewer_gpu::province_geometry::ProvinceGeometry {
        &scene(self).province_geometry
    }

    fn impact_place(&self, province: u32) -> Option<([f32; 3], [f32; 4])> {
        scene(self).products.impact_place(province)
    }

    fn tables(&self) -> Option<engine_executable::executable_tables::Tables> {
        scene(self).tables
    }

    fn hour<'a>(&'a self, frame: &'a DecodedFrame) -> map_products::ProductHour<'a> {
        Hour::new(self, frame, 0.0).product_hour
    }
}

impl viewer_layers_forces::SceneAssets for Content {
    fn aircraft(&self) -> &viewer_runtime::deferred::Deferred<std::io::Result<std::sync::Arc<viewer_aircraft::aircraft::AircraftAssets>>> {
        &scene(self).aircraft
    }

    fn unit_models(&self) -> &viewer_runtime::deferred::Deferred<viewer_unit_models::unit_models::UnitModelAssets> {
        &scene(self).unit_models
    }
}

impl viewer_layers_infrastructure::SceneAssets for Content {
    fn map_size(&self) -> viewer_gpu::camera::MapSize {
        viewer_gpu::camera::MapSize::of(&scene(self).map)
    }

    fn map_defines(&self) -> viewer_gpu::camera::MapDefines {
        scene(self).map_defines
    }

    fn heights(&self) -> viewer_gpu::province_map::HeightField<'_> {
        scene(self).heights()
    }

    fn radar_centers(&self) -> &viewer_aircraft::radar_symbols::Centers {
        &scene(self).radar_centers
    }

    fn display_binding(&self) -> std::io::Result<[u8; 32]> {
        scene(self).products.display_binding()
    }

    fn map_buildings(&self) -> &viewer_runtime::deferred::Deferred<std::io::Result<viewer_buildings::map_buildings::MapBuildingAssets>> {
        &scene(self).map_buildings
    }

    fn rail_assets(&self) -> &viewer_runtime::deferred::Deferred<std::io::Result<viewer_rail::railways::RailAssets>> {
        &scene(self).rail_assets
    }

    fn bridges(&self) -> &viewer_runtime::deferred::Deferred<std::io::Result<viewer_rail::railways::Bridges>> {
        &scene(self).bridges
    }

    fn trains(&self) -> &viewer_runtime::deferred::Deferred<std::io::Result<std::sync::Arc<viewer_rail::trains::TrainAssets>>> {
        &scene(self).trains
    }

    fn weather_effects(&self) -> &viewer_runtime::deferred::Deferred<std::io::Result<std::sync::Arc<viewer_weather_effects::weather_effects::Assets>>> {
        &scene(self).weather_effects
    }

    fn weather_distance_cutoff(&self) -> f32 {
        scene(self).weather_distance_cutoff
    }
}

impl viewer_layers_political::SceneAssets for Content {
    fn map(&self) -> &content_reader_map::map::MapData {
        &scene(self).map
    }

    fn border_meshes(&self) -> &viewer_borders::borders::BorderMeshes {
        &scene(self).border_meshes
    }

    fn anchor(&self, province: u32, kind: u32) -> Option<[f32; 3]> {
        self.counters.anchor(province, kind)
    }

    fn heights(&self) -> viewer_gpu::province_map::HeightField<'_> {
        scene(self).heights()
    }
}
