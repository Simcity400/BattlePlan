use content_reader_layers::ResolvedLayers;
use content_reader_key_names::terrain::{DefaultMap, TerrainDefinitions};
use content_reader_image::native::Decode;
#[cfg(test)]
use content_reader_image::bmp;
use std::{io, sync::Arc};
use crate::scene_content::{LoadMasks, MapAssets, SceneSources, TerrainReader, TerrainSources};
use content_reader_image::IndexedImage;
use viewer_runtime::errors::invalid;
use viewer_gpu::{
    camera::MapSize,
    textures::{
        atlas_lookup, expect_size, load_image_transient, load_map_texture_transient,
        load_uploadable_transient, sampled_heights, terrain_flag_mask, terrain_id_map, ColorSpace,
        MapTexture,
    },
};
use viewer_scene_base::post::PostAssets;

pub struct AssetBitmaps {
    pub heightmap: IndexedImage,
    pub rivers: IndexedImage,
    pub trees: IndexedImage,
    pub perm_snow: Box<[bool]>,
    pub spawn_city: Arc<Vec<bool>>,
    pub atlas_of_palette: [u8; 256],
    pub terrain_ids: Arc<Vec<u8>>,
    pub warnings: Vec<String>,
}

pub fn load_asset_bitmaps(
    products: Option<&map_content::loader::Loader>,
    layers: &ResolvedLayers,
    map: MapSize,
    definitions: &TerrainDefinitions,
    default_map: &DefaultMap,
) -> io::Result<AssetBitmaps> {
    let terrain_path = format!("map/{}", default_map.terrain);
    let heightmap_path = format!("map/{}", default_map.heightmap);
    let rivers_path = format!("map/{}", default_map.rivers);
    let trees_path = format!("map/{}", default_map.tree_definition);
    let (terrain, heightmap, rivers, trees) = std::thread::scope(|scope| -> io::Result<_> {
        let h_terrain = content_reader_layers::parallel::spawn(scope, || {
            content_reader_map::terrain_images::read_indexed_image(layers, &terrain_path)
        });
        let h_height = content_reader_layers::parallel::spawn(scope, || match products {
            Some(products) => products.heightmap(default_map),
            None => content_reader_map::terrain_images::read_indexed_image(layers, &heightmap_path),
        });
        let h_rivers = content_reader_layers::parallel::spawn(scope, || {
            content_reader_map::terrain_images::read_indexed_image(layers, &rivers_path)
        });
        let trees = content_reader_map::terrain_images::read_indexed_image(layers, &trees_path)?;
        Ok((
            content_reader_layers::parallel::join(h_terrain)?,
            content_reader_layers::parallel::join(h_height)?,
            content_reader_layers::parallel::join(h_rivers)?,
            trees,
        ))
    })?;
    expect_size("map/terrain.bmp", terrain.width, terrain.height, [map.width, map.height])?;
    match products {
        Some(products) => products.validate_heightmap(&heightmap, [map.width, map.height])?,
        None => expect_size("map/heightmap.bmp", heightmap.width, heightmap.height, [map.width, map.height])?,
    }
    expect_size("map/rivers.bmp", rivers.width, rivers.height, [map.width, map.height])?;
    let mut warnings = Vec::new();
    let atlas_of_palette = atlas_lookup(definitions, &terrain, &mut warnings);
    let (perm_snow, spawn_city, terrain_ids) = std::thread::scope(|scope| -> io::Result<_> {
        let h_snow = content_reader_layers::parallel::spawn(scope, || {
            map_snow::permanent_mask(definitions, &terrain).into_boxed_slice()
        });
        let h_city = content_reader_layers::parallel::spawn(scope, || {
            Arc::new(terrain_flag_mask(definitions, &terrain, |kind| kind.spawn_city))
        });
        let terrain_ids = Arc::new(terrain_id_map(
            terrain.width,
            terrain.height,
            &terrain.indices,
            &atlas_of_palette,
        )?);
        Ok((
            content_reader_layers::parallel::join(h_snow),
            content_reader_layers::parallel::join(h_city),
            terrain_ids,
        ))
    })?;
    Ok(AssetBitmaps {
        heightmap,
        rivers,
        trees,
        perm_snow,
        spawn_city,
        atlas_of_palette,
        terrain_ids,
        warnings,
    })
}

#[expect(clippy::too_many_arguments, reason = "The loader needs recorded geometry, presentation artwork, and decode settings together.")]
pub fn load_with_products(
    products: Option<&map_content::loader::Loader>,
    layers: &ResolvedLayers,
    defines: &content_reader_defines::defines::Defines,
    art_defines: &content_reader_defines::defines::Defines,
    map: MapSize,
    definitions: &TerrainDefinitions,
    default_map: &DefaultMap,
    warnings: &mut Vec<String>,
    quality: u8,
    decode: Decode,
) -> io::Result<(MapAssets, SceneSources, LoadMasks)> {
    let bitmaps = load_asset_bitmaps(products, layers, map, definitions, default_map)?;
    load_with_products_and_bitmaps(
        layers,
        defines,
        art_defines,
        map,
        default_map,
        || Ok(bitmaps),
        warnings,
        quality,
        decode,
    )
}

pub fn read_terrain_sources_from_bitmaps(
    layers: &ResolvedLayers,
    default_map: &DefaultMap,
    bitmaps: &AssetBitmaps,
    quality: u8,
    decode: Decode,
) -> io::Result<(TerrainSources, Vec<String>)> {
    let reader = TerrainReader {
        layers: Arc::new(layers.clone()),
        terrain: format!("map/{}", default_map.terrain),
        heightmap_is_default: default_map.heightmap.eq_ignore_ascii_case("heightmap.bmp"),
        atlas_of_palette: bitmaps.atlas_of_palette,
        terrain_ids: Some(Arc::clone(&bitmaps.terrain_ids)),
        quality,
        decode,
    };
    reader.read(&bitmaps.heightmap)
}

#[expect(clippy::too_many_arguments, reason = "The loader needs recorded geometry, presentation artwork, pre-decoded bitmaps, and decode settings together.")]
pub fn load_with_products_and_bitmaps(
    layers: &ResolvedLayers,
    defines: &content_reader_defines::defines::Defines,
    art_defines: &content_reader_defines::defines::Defines,
    map: MapSize,
    default_map: &DefaultMap,
    bitmaps: impl FnOnce() -> io::Result<AssetBitmaps>,
    warnings: &mut Vec<String>,
    quality: u8,
    decode: Decode,
) -> io::Result<(MapAssets, SceneSources, LoadMasks)> {
    if quality > 2 {
        return Err(invalid("Invalid texture quality"));
    }
    let defines_for = |stack: &ResolvedLayers| {
        if stack.shows_visual_mods() {
            art_defines
        } else {
            defines
        }
    };
    let size = [map.width, map.height];
    let shader = |name: &str, load: fn(&ResolvedLayers, [u32; 2], Decode) -> io::Result<Arc<shader_pipeline::library::Effect>>| {
        layers.artwork(name, |stack| {
            let mut h = content_reader_layers::disk_cache::KeyHasher::new();
            h.update_str(name);
            h.update_u32(size[0]);
            h.update_u32(size[1]);
            h.update_bool(decode.force_pow2_textures);
            let key = h.finish();
            stack
                .retained_product("map-shader-v1", 1, &key.0, |s| load(s, size, decode))
                .map(|arc| Arc::clone(&*arc))
        })
    };
    let (
        audit_warnings,
        (arrow_shader, movement_arrows, order_label_shader),
        terrain_shader,
        water_shader,
        sky_shader,
        name_shader,
        tree_shader,
        post,
        shadow_blur,
    ) = std::thread::scope(|scope| -> io::Result<_> {
        let h_audit = content_reader_layers::parallel::spawn(scope, || {
            layers.artwork("shader source audit", |stack| {
                let digest = stack.context_digest();
                let cache_dir = (digest != [0u8; 32]).then(|| stack.cache_dir()).flatten();
                let mut h = content_reader_layers::disk_cache::KeyHasher::new();
                h.update_str("shader_audit/v1");
                h.update_fixed(&digest);
                h.update_fixed(&stack.art_stack_key());
                h.update_bool(content_reader_layers::content::is_strict());
                content_reader_layers::disk_cache::load_or_build_serde(
                    cache_dir.as_deref(),
                    "shaders",
                    "audit",
                    1,
                    h.finish(),
                    || {
                        let mut lines = Vec::new();
                        viewer_scene_base::shader_sources::check(stack, &mut lines).map(|()| lines)
                    },
                )
            })
        });
        let h_arrows = content_reader_layers::parallel::spawn(scope, || {
            layers.artwork("map arrows", |stack| {
                let mut h = content_reader_layers::disk_cache::KeyHasher::new();
                h.update_str("map-arrows-v1");
                h.update_u32(size[0]);
                h.update_u32(size[1]);
                h.update_bool(decode.force_pow2_textures);
                let key = h.finish();
                let arrow = stack
                    .retained_product("map-shader-v1", 1, &key.0, |s| {
                        viewer_aircraft::arrow_shader::load(s, size, decode, "map arrows")
                    })
                    .map(|arc| Arc::clone(&*arc))?;
                let label = stack
                    .retained_product("map-shader-label-v1", 1, &key.0, |s| {
                        Ok((
                            viewer_aircraft::arrow_shader::load(s, size, decode, "order labels")?,
                            viewer_gpu::ribbon_content::ArrowTypes::parse(
                                &s.read_uncovered(viewer_gpu::ribbon_content::MAPARROWS)?,
                            )?
                            .text_technique,
                        ))
                    })
                    .map(|arc| (*arc).clone())?;
                Ok((
                    arrow,
                    crate::movement_arrows::Assets::load(stack, defines_for(stack), size, decode)?,
                    label,
                ))
            })
        });
        let h_terrain = content_reader_layers::parallel::spawn(scope, || {
            shader("terrain shader", viewer_terrain::terrain_shader::load)
        });
        let h_water = content_reader_layers::parallel::spawn(scope, || {
            shader("water shader", viewer_terrain::water_shader::load)
        });
        let h_sky = content_reader_layers::parallel::spawn(scope, || {
            shader("sky shader", viewer_terrain::sky_shader::load)
        });
        let h_name = content_reader_layers::parallel::spawn(scope, || {
            shader("map name shader", viewer_map_text::name_shader::load)
        });
        let h_tree = content_reader_layers::parallel::spawn(scope, || {
            shader("tree shadow shader", viewer_scene_base::tree_caster::load)
        });
        let h_post = content_reader_layers::parallel::spawn(scope, || {
            layers.artwork("post-processing", |stack| {
                let mut h = content_reader_layers::disk_cache::KeyHasher::new();
                h.update_str("post-assets-v1");
                h.update_u32(map.width);
                h.update_u32(map.height);
                h.update_bool(decode.force_pow2_textures);
                let key = h.finish();
                stack.retained_product("map-post-assets-v1", 1, &key.0, |s| {
                    PostAssets::load(s, defines_for(s), map, decode)
                })
            })
        });
        let shadow_blur = shader("shadow blur shader", viewer_scene_base::shadow_blur::load)?;
        Ok((
            content_reader_layers::parallel::join(h_audit)?,
            content_reader_layers::parallel::join(h_arrows)?,
            content_reader_layers::parallel::join(h_terrain)?,
            content_reader_layers::parallel::join(h_water)?,
            content_reader_layers::parallel::join(h_sky)?,
            content_reader_layers::parallel::join(h_name)?,
            content_reader_layers::parallel::join(h_tree)?,
            content_reader_layers::parallel::join(h_post)?,
            shadow_blur,
        ))
    })?;
    let bitmaps = bitmaps()?;
    warnings.extend(audit_warnings);
    warnings.push("Selected arrow routes use viewer-local selection and animation; particle retained state follows the viewer's submitted world, arrows, labels and meshes.".into());
    warnings.extend(bitmaps.warnings);
    let terrain_path = format!("map/{}", default_map.terrain);
    let reader = TerrainReader {
        layers: Arc::new(layers.clone()),
        terrain: terrain_path,
        heightmap_is_default: default_map.heightmap.eq_ignore_ascii_case("heightmap.bmp"),
        atlas_of_palette: bitmaps.atlas_of_palette,
        terrain_ids: Some(bitmaps.terrain_ids),
        quality,
        decode,
    };
    let sources = SceneSources {
        reader,
        icon_images: Vec::new(),
    };
    let assets = MapAssets {
        map,
        mesh_limit: graphics_define(layers, "mesh budget", art_defines, defines, |defines| {
            viewer_scene_base::mesh_budget::Budget::read(defines)
        })?,
        terrain_shader,
        water_shader,
        sky_shader,
        name_shader,
        arrow_shader,
        movement_arrows,
        order_label_shader,
        tree_shader,
        heightmap: Arc::new(bitmaps.heightmap),
        post,
        shadow_blur,
        spawn_city: bitmaps.spawn_city,
        sight: Default::default(),
    };
    Ok((
        assets,
        sources,
        LoadMasks {
            rivers: bitmaps.rivers,
            trees: bitmaps.trees,
            perm_snow: bitmaps.perm_snow,
        },
    ))
}

impl TerrainReader {
    pub fn read(&self, heightmap: &IndexedImage) -> io::Result<(TerrainSources, Vec<String>)> {
        let mut warnings = Vec::new();
        let sources = read_terrain_sources(self, heightmap, &mut warnings)?;
        Ok((sources, warnings))
    }
}

fn read_terrain_sources(
    reader: &TerrainReader,
    heightmap: &IndexedImage,
    warnings: &mut Vec<String>,
) -> io::Result<TerrainSources> {
    let TerrainReader { layers, quality, decode, .. } = reader;
    let (quality, decode) = (*quality, *decode);
    let load_tex = |name: &str, space: ColorSpace| -> io::Result<(MapTexture, Vec<String>)> {
        let path = format!("map/terrain/{name}");
        let mut local_warnings = Vec::new();
        let loaded = layers.artwork(&path, |stack| {
            if stack.shows_visual_mods() {
                load_uploadable_transient(&path, &|request| stack.read_path(request), decode, space)
                    .map(|texture| MapTexture { texture, unbound: false })
            } else {
                load_map_texture_transient(
                    &path,
                    &|request| stack.read_path(request),
                    decode,
                    space,
                    &mut local_warnings,
                )
            }
        })?;
        Ok((loaded, local_warnings))
    };
    let specs: [(String, ColorSpace); 17] = [
        ("reflection.dds".into(), ColorSpace::Srgb),
        (format!("atlas{quality}.dds"), ColorSpace::Srgb),
        (format!("atlas_normal{quality}.dds"), ColorSpace::Linear),
        ("colormap_rgb_cityemissivemask_a.dds".into(), ColorSpace::Srgb),
        (format!("citylights_rgb_snowmask_a_{quality}.dds"), ColorSpace::Srgb),
        ("snow_normal_rgb_diffuse_a.dds".into(), ColorSpace::Linear),
        (format!("mud_diffuse_rgb_gloss_a_{quality}.dds"), ColorSpace::Srgb),
        (format!("mud_normal_rgb_spec_a_{quality}.dds"), ColorSpace::Linear),
        (format!("colormap_water_{quality}.dds"), ColorSpace::Srgb),
        (format!("underwater_terrain_{quality}.dds"), ColorSpace::Srgb),
        ("lean1.dds".into(), ColorSpace::Linear),
        ("lean2.dds".into(), ColorSpace::Linear),
        ("fow_rgb_waterspec_a.dds".into(), ColorSpace::Linear),
        ("naval_dominance_fx.dds".into(), ColorSpace::Srgb),
        ("ice_diffuse.dds".into(), ColorSpace::Linear),
        (format!("ice_noise_{quality}.dds"), ColorSpace::Linear),
        (format!("fow_noise_{quality}.dds"), ColorSpace::Linear),
    ];
    let (padded_heights, world_normal, terrain_ids, loaded_tex) = std::thread::scope(|scope| -> io::Result<_> {
        let h_heights = content_reader_layers::parallel::spawn(scope, || -> io::Result<_> {
            if reader.heightmap_is_default && !decode.force_pow2_textures {
                Ok(None)
            } else {
                let read = |path: &[u8]| layers.read_path(path);
                Ok(sampled_heights(&load_image_transient("map/heightmap.bmp", &read, decode)?, heightmap))
            }
        });
        let h_normal = content_reader_layers::parallel::spawn(scope, || world_normal(layers, decode));
        let h_ids = content_reader_layers::parallel::spawn(scope, || -> io::Result<Vec<u8>> {
            if let Some(ids) = &reader.terrain_ids {
                return Ok((**ids).clone());
            }
            let terrain = content_reader_map::terrain_images::read_indexed_image_transient(
                &reader.layers,
                &reader.terrain,
            )?;
            expect_size(&reader.terrain, terrain.width, terrain.height, [heightmap.width, heightmap.height])?;
            terrain_id_map(terrain.width, terrain.height, &terrain.indices, &reader.atlas_of_palette)
        });
        let loaded_tex = content_reader_layers::parallel::map(&specs, |(name, space)| {
            load_tex(name, *space)
        });
        Ok((
            content_reader_layers::parallel::join(h_heights)?,
            content_reader_layers::parallel::join(h_normal)?,
            content_reader_layers::parallel::join(h_ids)?,
            loaded_tex,
        ))
    })?;
    let mut iter = loaded_tex.into_iter();
    let mut tex_warnings = Vec::new();
    let mut next_tex = || -> io::Result<MapTexture> {
        let (tex, w) = iter.next().expect("17 terrain textures")?;
        tex_warnings.extend(w);
        Ok(tex)
    };
    let reflection = next_tex()?;
    let reflection_2d = !reflection.unbound && reflection.texture.faces == 1;
    let sources = TerrainSources {
        reflection: reflection.texture,
        atlas: next_tex()?.texture,
        atlas_normal: next_tex()?.texture,
        colormap: next_tex()?.texture,
        city_lights: next_tex()?.texture,
        snow: next_tex()?.texture,
        mud_diffuse: next_tex()?.texture,
        mud_normal: next_tex()?.texture,
        colormap_water: next_tex()?.texture,
        underwater: next_tex()?.texture,
        lean1: next_tex()?.texture,
        lean2: next_tex()?.texture,
        water_specular: next_tex()?.texture,
        naval_dominance: next_tex()?.texture,
        ice_diffuse: next_tex()?.texture,
        ice_noise: next_tex()?.texture,
        fow_noise: next_tex()?.texture,
        world_normal,
        terrain_ids,
        padded_heights,
    };
    if reflection_2d {
        warnings.push("1 2D reflection texture (map/terrain/reflection.dds): cube samples reproduce the native hardware GPU's zero result; native D3D11 software-driver results are device-dependent.".into());
    }
    warnings.extend(tex_warnings);
    Ok(sources)
}

fn world_normal(
    layers: &ResolvedLayers,
    decode: Decode,
) -> io::Result<content_reader_image::SharedRgba8Image> {
    layers.artwork("map/world_normal.bmp", |stack| {
        content_reader_map::terrain_images::read_world_normal_transient(stack, decode)
    })
}

pub fn graphics_define<T>(
    layers: &ResolvedLayers,
    name: &str,
    art_defines: &content_reader_defines::defines::Defines,
    defines: &content_reader_defines::defines::Defines,
    read: impl Fn(&content_reader_defines::defines::Defines) -> io::Result<T>,
) -> io::Result<T> {
    if layers.presentation_defines().is_none() {
        return read(defines);
    }
    read(art_defines).or_else(|error| {
        let recorded = read(defines)?;
        layers.note_overlay_refusal(format!("graphics defines for the {name} ({error})"));
        Ok(recorded)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(bgr: [u8; 3]) -> Vec<u8> {
        let mut bytes = b"BM".to_vec();
        bytes.extend(58_u32.to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend(54_u32.to_le_bytes());
        bytes.extend(40_u32.to_le_bytes());
        bytes.extend(1_i32.to_le_bytes());
        bytes.extend(1_i32.to_le_bytes());
        bytes.extend(1_u16.to_le_bytes());
        bytes.extend(24_u16.to_le_bytes());
        bytes.extend(0_u32.to_le_bytes());
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend([0; 16]);
        bytes.extend(bgr);
        bytes.push(0);
        bytes
    }

    #[test]
    fn a_mods_world_normal_map_is_drawn() {
        content_reader_script::test_game::enter();
        let root = std::env::temp_dir().join(format!(
            "hoi4_world_normal_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let write = |relative: &str, bytes: &[u8]| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        let (recorded, shown) = (pixel([1, 2, 3]), pixel([30, 20, 10]));
        write("base/map/world_normal.bmp", &recorded);
        write("art/map/world_normal.bmp", &shown);
        write("broken/map/world_normal.bmp", b"not a bitmap");
        for name in ["art", "broken"] {
            let folder = root.join(name).display().to_string().replace('\\', "/");
            write(
                &format!("user/mod/{name}.mod"),
                format!("name=\"{name}\"\npath=\"{folder}\"\n").as_bytes(),
            );
        }
        std::fs::create_dir_all(root.join("steamapps/common/Game")).unwrap();
        let options = content_reader_layers::ResolveOptions {
            game_dir: root.join("steamapps/common/Game"),
            user_dir: root.join("user"),
            cache_dir: root.join("cache"),
        };
        let base = root.join("base");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let normal = |name: &str| {
            let mut layers = ResolvedLayers::from_folders(&[(base.as_path(), &[][..])]).unwrap();
            let selected = [content_reader_layers::content::visual::Choice {
                id: format!("mod/{name}.mod"),
                name: name.into(),
            }];
            content_reader_layers::content::visual::apply(&mut layers, &options, &selected, &[], &cancel)
                .unwrap();
            let normal = world_normal(&layers, Decode::default()).unwrap();
            (normal, layers.read_warnings().overlay_refusals())
        };
        let (art, art_refusals) = normal("art");
        let (broken, broken_refusals) = normal("broken");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(art, bmp::decode_rgb(&shown).unwrap());
        assert!(art_refusals.is_none(), "{art_refusals:?}");
        assert_eq!(broken, bmp::decode_rgb(&recorded).unwrap());
        let refusals = broken_refusals.unwrap();
        assert!(refusals.contains("map/world_normal.bmp ("), "{refusals}");
    }

    #[test]
    fn graphics_defines_a_mod_breaks_fall_back_to_the_recording() {
        let root = std::env::temp_dir().join(format!(
            "hoi4_graphics_define_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let write = |relative: &str, bytes: &str| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        write(
            "base/common/defines/00_defines.lua",
            "NDefines={NGraphics={SIZE=2,SCALE=3}}",
        );
        write(
            "art/common/defines/00_defines.lua",
            "NDefines={NGraphics={SIZE=7,SCALE=\"large\"}}",
        );
        let art = root.join("art").display().to_string().replace('\\', "/");
        write(
            "user/mod/art.mod",
            &format!("name=\"Art\"\npath=\"{art}\"\n"),
        );
        std::fs::create_dir_all(root.join("steamapps/common/Game")).unwrap();
        let options = content_reader_layers::ResolveOptions {
            game_dir: root.join("steamapps/common/Game"),
            user_dir: root.join("user"),
            cache_dir: root.join("cache"),
        };
        let base = root.join("base");
        let mut layers = ResolvedLayers::from_folders(&[(base.as_path(), &[][..])]).unwrap();
        let read = |layers: &ResolvedLayers, name: &str| {
            let defines = content_reader_defines::defines::read(layers).unwrap();
            let art =
                content_reader_defines::defines::read(layers.presentation_defines().unwrap_or(layers))
                    .unwrap();
            graphics_define(layers, name, &art, &defines, |defines| {
                defines.number("NGraphics", name)
            })
            .unwrap()
        };
        assert_eq!(read(&layers, "SIZE"), 2.0);
        let selected = [content_reader_layers::content::visual::Choice {
            id: "mod/art.mod".into(),
            name: "Art".into(),
        }];
        let cancel = std::sync::atomic::AtomicBool::new(false);
        content_reader_layers::content::visual::apply(&mut layers, &options, &selected, &[], &cancel)
            .unwrap();
        assert!(layers.presentation_defines().is_some());
        assert!(layers.read_warnings().overlay_refusals().is_none());
        assert_eq!(read(&layers, "SIZE"), 7.0);
        assert_eq!(read(&layers, "SCALE"), 3.0);
        let refusals = layers.read_warnings().overlay_refusals().unwrap();
        assert!(
            refusals.contains("graphics defines for the SCALE"),
            "{refusals}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
