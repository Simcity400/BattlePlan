pub mod aircraft;
pub mod convoys;
pub mod intel_icons;
pub mod orders;
pub mod ships;
pub mod units;

pub trait SceneAssets: Send + Sync {
    fn aircraft(&self) -> &viewer_runtime::deferred::Deferred<std::io::Result<std::sync::Arc<viewer_aircraft::aircraft::AircraftAssets>>>;
    fn unit_models(&self) -> &viewer_runtime::deferred::Deferred<viewer_unit_models::unit_models::UnitModelAssets>;
}
