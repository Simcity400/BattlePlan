use viewer_scene_base::post::PostAssets;
use content_reader_image::IndexedImage;
use std::sync::Arc;
use viewer_gpu::camera::MapSize;

pub struct MapAssets {
    pub mesh_limit: i32,
    pub map: MapSize,
    pub terrain_shader: Arc<shader_pipeline::library::Effect>,
    pub water_shader: Arc<shader_pipeline::library::Effect>,
    pub arrow_shader: Arc<shader_pipeline::library::Effect>,
    pub movement_arrows: crate::movement_arrows::Assets,
    pub order_label_shader: (Arc<shader_pipeline::library::Effect>, String),
    pub tree_shader: Arc<shader_pipeline::library::Effect>,
    pub sky_shader: Arc<shader_pipeline::library::Effect>,
    pub name_shader: Arc<shader_pipeline::library::Effect>,
    pub heightmap: Arc<IndexedImage>,
    pub post: Arc<PostAssets>,
    pub shadow_blur: Arc<shader_pipeline::library::Effect>,
    pub spawn_city: Arc<viewer_gpu::province_map::BitMask>,
    pub sight: std::sync::OnceLock<viewer_gpu::terrain_sight::TerrainSight>,
}

pub struct LoadMasks {
    pub rivers: Arc<IndexedImage>,
    pub trees: Arc<IndexedImage>,
    pub perm_snow: Arc<[bool]>,
}

pub struct SceneSources {
    pub reader: TerrainReader,
}

#[derive(Clone)]
pub struct TerrainReader {
    pub layers: Arc<content_reader_layers::ResolvedLayers>,
    pub terrain: String,
    pub heightmap_is_default: bool,
    pub atlas_of_palette: [u8; 256],
    pub terrain_indices: Option<content_reader_image::Bytes>,
    pub quality: u8,
    pub decode: content_reader_image::native::Decode,
}

pub struct TerrainParts<T> {
    pub atlas: T,
    pub atlas_normal: T,
    pub colormap: T,
    pub tint_of_visual_mods: bool,
    pub city_lights: T,
    pub snow: T,
    pub mud_diffuse: T,
    pub mud_normal: T,
    pub colormap_water: T,
    pub underwater: T,
    pub lean1: T,
    pub lean2: T,
    pub water_specular: T,
    pub naval_dominance: T,
    pub reflection: T,
    pub ice_diffuse: T,
    pub ice_noise: T,
    pub fow_noise: T,
    pub height_normal: T,
    pub terrain_indices: content_reader_image::Bytes,
    pub atlas_of_palette: [u8; 256],
    pub padded_heights: Option<([u32; 2], Vec<u8>)>,
}

impl MapAssets {
    pub fn heightmap_texels(&self) -> &[u8] {
        &self.heightmap.indices
    }

    pub fn height_field(&self) -> viewer_gpu::province_map::HeightField<'_> {
        viewer_gpu::province_map::HeightField {
            width: self.heightmap.width,
            height: self.heightmap.height,
            values: &self.heightmap.indices,
        }
    }

    pub fn terrain_sight(&self) -> &viewer_gpu::terrain_sight::TerrainSight {
        self.sight.get_or_init(|| {
            viewer_gpu::terrain_sight::TerrainSight::new(&self.height_field())
        })
    }
}
