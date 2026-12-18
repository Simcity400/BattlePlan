pub mod sprites;

pub use content_art::resolver::{
    ArtFile, ArtOrigin, ArtResolution, Searched, art_file, resolve_equipment_icon,
    resolve_portrait_entry, resolve_sprite, resolve_sprite_type, resolve_text_icon, url_bytes,
};

pub const ICON_EDGE: u32 = 96;
