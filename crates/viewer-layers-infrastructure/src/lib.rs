pub mod buildings;
pub mod intel;
pub mod radar;
pub mod rails;
pub mod snow;
pub mod sounds;
pub mod strikes;
pub mod trains;
pub mod weather;

use std::{io, sync::Arc};
use viewer_runtime::deferred::Deferred;

pub trait SceneAssets: Send + Sync {
    fn map_size(&self) -> viewer_gpu::camera::MapSize;
    fn map_defines(&self) -> viewer_gpu::camera::MapDefines;
    fn heights(&self) -> viewer_gpu::province_map::HeightField<'_>;
    fn radar_centers(&self) -> &viewer_aircraft::radar_symbols::Centers;
    fn display_binding(&self) -> io::Result<[u8; 32]>;
    fn map_buildings(&self) -> &Deferred<io::Result<viewer_buildings::map_buildings::MapBuildingAssets>>;
    fn rail_assets(&self) -> &Deferred<io::Result<viewer_rail::railways::RailAssets>>;
    fn bridges(&self) -> &Deferred<io::Result<viewer_rail::railways::Bridges>>;
    fn trains(&self) -> &Deferred<io::Result<Arc<viewer_rail::trains::TrainAssets>>>;
    fn weather_effects(&self) -> &Deferred<io::Result<Arc<viewer_weather_effects::weather_effects::Assets>>>;
    fn weather_distance_cutoff(&self) -> f32;
}
