use content_reader_layers::textures;
use content_reader_image::{
    IndexedImage, SharedRgba8Image as Rgba8Image, bmp,
    dds::{Texture, TextureFormat},
    native::Decode,
};
use content_reader_key_names::terrain::DefaultMap;
use content_reader_layers::ResolvedLayers;
use content_reader_parser::fields::invalid;
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapImages {
    pub terrain: IndexedImage,
    pub heightmap: IndexedImage,
    pub rivers: IndexedImage,
    pub trees: IndexedImage,
    pub world_normal: Rgba8Image,
}

pub fn read_map_images(
    layers: &ResolvedLayers,
    map: &DefaultMap,
    decode: Decode,
) -> io::Result<MapImages> {
    let indexed = |name: &str| -> io::Result<IndexedImage> {
        let path = format!("map/{name}");
        read_indexed_image(layers, &path)
    };
    Ok(MapImages {
        terrain: indexed(&map.terrain)?,
        heightmap: indexed(&map.heightmap)?,
        rivers: indexed(&map.rivers)?,
        trees: indexed(&map.tree_definition)?,
        world_normal: read_world_normal(layers, decode)?,
    })
}

pub fn read_indexed_image(layers: &ResolvedLayers, path: &str) -> io::Result<IndexedImage> {
    layers
        .recorded_product("palette bitmap decoding", 1, path.as_bytes(), |layers| {
            read_indexed_image_transient(layers, path)
        })
        .map(|image| image.as_ref().clone())
}

pub fn read_indexed_image_transient(
    layers: &ResolvedLayers,
    path: &str,
) -> io::Result<IndexedImage> {
    let bytes = layers.read(path)?;
    content_reader_layers::content::Generation::release_source(&bytes);
    bmp::decode_indexed(&bytes).map_err(|error| invalid(format!("{path}: {error}")))
}

pub fn read_world_normal(layers: &ResolvedLayers, decode: Decode) -> io::Result<Rgba8Image> {
    world_normal(&|path| layers.read_uncovered_path(path), decode)
}

pub fn read_world_normal_transient(
    layers: &ResolvedLayers,
    decode: Decode,
) -> io::Result<Rgba8Image> {
    world_normal_with(&|path| layers.read_uncovered_path(path), decode, false)
}

fn world_normal<
    B: AsRef<[u8]> + std::ops::Deref<Target = [u8]> + Into<content_reader_image::Bytes>,
>(
    read: &dyn Fn(&[u8]) -> io::Result<B>,
    decode: Decode,
) -> io::Result<Rgba8Image> {
    world_normal_with(read, decode, true)
}

fn world_normal_with<
    B: AsRef<[u8]> + std::ops::Deref<Target = [u8]> + Into<content_reader_image::Bytes>,
>(
    read: &dyn Fn(&[u8]) -> io::Result<B>,
    decode: Decode,
    cache: bool,
) -> io::Result<Rgba8Image> {
    let texture = if cache {
        textures::texture(b"map/world_normal.bmp", read, decode)?
    } else {
        textures::texture_transient(b"map/world_normal.bmp", read, decode)?
    }
    .map_err(|why| invalid(format!("map/world_normal.bmp {why}")))?;
    match texture.image {
        Texture {
            format: TextureFormat::Rgba8,
            faces: 1,
            width,
            height,
            mut mips,
        } if mips.len() == 1 && mips[0].len() == 1 => Ok(Rgba8Image {
            width,
            height,
            pixels: mips.swap_remove(0).swap_remove(0).data,
        }),
        other => Err(invalid(format!(
            "{} is a {:?} texture of {} faces and {} levels, which the map's HeightNormal upload \
             does not take",
            texture.path,
            other.format,
            other.faces,
            other.mips.first().map_or(0, Vec::len)
        ))),
    }
}
