pub mod labels;
pub mod left_to_layers;
pub mod map_text;
pub mod mode_fills;
pub mod names;
pub mod naval;
pub mod occupation_marks;
pub mod political;
pub mod political_lines;
pub mod resource_icons;
pub mod scripts;

pub trait SceneAssets: Send + Sync {
    fn map(&self) -> &content_reader_map::map::MapData;
    fn border_meshes(&self) -> &viewer_borders::borders::BorderMeshes;
    fn anchor(&self, province: u32, kind: u32) -> Option<[f32; 3]>;
    fn heights(&self) -> viewer_gpu::province_map::HeightField<'_>;
}
