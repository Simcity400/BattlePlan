use content_reader_image::IndexedImage;
use std::sync::Arc;

#[derive(Clone)]
pub struct AssetBitmaps {
    pub heightmap: Arc<IndexedImage>,
    pub rivers: Arc<IndexedImage>,
    pub trees: Arc<IndexedImage>,
    pub perm_snow: Arc<[bool]>,
    pub spawn_city: Arc<crate::province_map::BitMask>,
    pub atlas_of_palette: [u8; 256],
    pub terrain_indices: content_reader_image::Bytes,
    pub warnings: Vec<String>,
}
