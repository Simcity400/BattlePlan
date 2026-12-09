use content_reader_layers::ResolvedLayers;
use content_reader_key_names::terrain::{DefaultMap, TerrainDefinitions};
use content_reader_image::native::Decode;
#[cfg(test)]
use content_reader_image::bmp;
use std::{io, sync::Arc};
use crate::scene_content::{
    LoadMasks, MapAssets, SceneSources, StaticTerrainSources, TerrainReader, TerrainSources,
};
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
    let (terrain, heightmap, rivers, trees) = std::thread::scope(|scope| {
        let t_path = &terrain_path;
        let h_path = &heightmap_path;
        let r_path = &rivers_path;
        let tr_path = &trees_path;
        let h_terrain = content_reader_layers::parallel::spawn(scope, move || {
            content_reader_map::terrain_images::read_indexed_image(layers, t_path)
        });
        let h_height = content_reader_layers::parallel::spawn(scope, move || match products {
            Some(products) => products.heightmap(default_map),
            None => content_reader_map::terrain_images::read_indexed_image(layers, h_path),
        });
        let h_rivers = content_reader_layers::parallel::spawn(scope, move || {
            content_reader_map::terrain_images::read_indexed_image(layers, r_path)
        });
        let trees = content_reader_map::terrain_images::read_indexed_image(layers, tr_path);
        let terrain = content_reader_layers::parallel::join(h_terrain);
        let heightmap = content_reader_layers::parallel::join(h_height);
        let rivers = content_reader_layers::parallel::join(h_rivers);
        Ok::<_, io::Error>((terrain?, heightmap?, rivers?, trees?))
    })?;
    expect_size(
        "map/terrain.bmp",
        terrain.width,
        terrain.height,
        [map.width, map.height],
    )?;
    match products {
        Some(products) => products.validate_heightmap(&heightmap, [map.width, map.height])?,
        None => expect_size(
            "map/heightmap.bmp",
            heightmap.width,
            heightmap.height,
            [map.width, map.height],
        )?,
    }
    expect_size(
        "map/rivers.bmp",
        rivers.width,
        rivers.height,
        [map.width, map.height],
    )?;
    let mut warnings = Vec::new();
    let atlas_of_palette = atlas_lookup(definitions, &terrain, &mut warnings);
    let (terrain_ids, perm_snow, spawn_city) = std::thread::scope(|scope| -> io::Result<_> {
        let terrain_ref = &terrain;
        let h_ids = content_reader_layers::parallel::spawn(scope, move || {
            terrain_id_map(
                terrain_ref.width,
                terrain_ref.height,
                &terrain_ref.indices,
                &atlas_of_palette,
            )
            .map(Arc::new)
        });
        let perm_snow = map_snow::permanent_mask(definitions, terrain_ref).into_boxed_slice();
        let spawn_city = Arc::new(terrain_flag_mask(definitions, terrain_ref, |kind| {
            kind.spawn_city
        }));
        let terrain_ids = content_reader_layers::parallel::join(h_ids)?;
        Ok((terrain_ids, perm_snow, spawn_city))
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
    load_with_products_and_bitmaps(
        layers,
        defines,
        art_defines,
        map,
        default_map,
        warnings,
        quality,
        decode,
        || load_asset_bitmaps(products, layers, map, definitions, default_map),
    )
}

pub struct ShaderAssets {
    audit_warnings: Vec<String>,
    arrow_shader: Arc<shader_pipeline::library::Effect>,
    movement_arrows: crate::movement_arrows::Assets,
    order_label_shader: (Arc<shader_pipeline::library::Effect>, String),
    terrain_shader: Arc<shader_pipeline::library::Effect>,
    water_shader: Arc<shader_pipeline::library::Effect>,
    sky_shader: Arc<shader_pipeline::library::Effect>,
    name_shader: Arc<shader_pipeline::library::Effect>,
    tree_shader: Arc<shader_pipeline::library::Effect>,
    post: PostAssets,
    shadow_blur: Arc<shader_pipeline::library::Effect>,
}

pub fn terrain_reader_from_bitmaps(
    layers: &ResolvedLayers,
    default_map: &DefaultMap,
    bitmaps: &AssetBitmaps,
    quality: u8,
    decode: Decode,
) -> TerrainReader {
    TerrainReader {
        layers: Arc::new(layers.clone()),
        terrain: format!("map/{}", default_map.terrain),
        heightmap_is_default: default_map.heightmap.eq_ignore_ascii_case("heightmap.bmp"),
        atlas_of_palette: bitmaps.atlas_of_palette,
        terrain_ids: Some(Arc::clone(&bitmaps.terrain_ids)),
        quality,
        decode,
    }
}

pub fn load_terrain_shader(
    layers: &ResolvedLayers,
    size: [u32; 2],
    decode: Decode,
) -> io::Result<Arc<shader_pipeline::library::Effect>> {
    layers.artwork("terrain shader", |stack| {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("terrain shader");
        hasher.update_u32(size[0]);
        hasher.update_u32(size[1]);
        hasher.update_u32(u32::from(decode.force_pow2_textures));
        let key = hasher.finish();
        stack
            .retained_product("compiled-map-shader-v1", 1, &key.0, |s| {
                viewer_terrain::terrain_shader::load(s, size, decode)
            })
            .map(|arc: Arc<Arc<shader_pipeline::library::Effect>>| Arc::clone(&*arc))
    })
}

pub fn load_shader_assets(
    layers: &ResolvedLayers,
    defines: &content_reader_defines::defines::Defines,
    art_defines: &content_reader_defines::defines::Defines,
    map: MapSize,
    decode: Decode,
    post_regions: Option<(
        &content_reader_map::map::MapData,
        &std::collections::BTreeMap<u32, content_reader_regions::regions::StrategicRegion>,
    )>,
) -> io::Result<ShaderAssets> {
    let defines_for = |stack: &ResolvedLayers| {
        if stack.shows_visual_mods() {
            art_defines
        } else {
            defines
        }
    };
    let size = [map.width, map.height];
    let shader = |name: &str,
                  load: fn(
        &ResolvedLayers,
        [u32; 2],
        Decode,
    ) -> io::Result<Arc<shader_pipeline::library::Effect>>|
     -> io::Result<Arc<shader_pipeline::library::Effect>> {
        layers.artwork(name, |stack| {
            let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
            hasher.update_str(name);
            hasher.update_u32(size[0]);
            hasher.update_u32(size[1]);
            hasher.update_u32(u32::from(decode.force_pow2_textures));
            let key = hasher.finish();
            stack
                .retained_product("compiled-map-shader-v1", 1, &key.0, |s| load(s, size, decode))
                .map(|arc: Arc<Arc<shader_pipeline::library::Effect>>| Arc::clone(&*arc))
        })
    };
    let (
        audit_warnings,
        arrow_shader,
        movement_arrows,
        order_label_shader,
        terrain_shader,
        water_shader,
        sky_shader,
        name_shader,
        tree_shader,
        post,
        shadow_blur,
    ) = std::thread::scope(|scope| -> io::Result<_> {
        let h_audit = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.audit");
            layers.artwork("shader source audit", |stack| {
                let mut lines = Vec::new();
                viewer_scene_base::shader_sources::check(stack, &mut lines).map(|()| lines)
            })
        });
        let h_arrow_sh = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.arrows");
            layers.artwork("map arrows", |stack| {
                let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
                hasher.update_str("map_arrows_bundle/v1");
                hasher.update_u32(size[0]);
                hasher.update_u32(size[1]);
                hasher.update_u32(u32::from(decode.force_pow2_textures));
                let key = hasher.finish();
                stack
                    .retained_product("compiled-arrow-shaders-v1", 1, &key.0, |stack| {
                        let passes = viewer_scene_base::shader_sources::passes(stack)?;
                        let arrow_path = passes
                            .iter()
                            .find(|(p, _)| p == "map arrows")
                            .map(|(_, path)| path.as_str());
                        let label_path = passes
                            .iter()
                            .find(|(p, _)| p == "order labels")
                            .map(|(_, path)| path.as_str());
                        let arrow =
                            viewer_aircraft::arrow_shader::load(stack, size, decode, "map arrows")?;
                        let label = if arrow_path.is_some() && arrow_path == label_path {
                            Arc::clone(&arrow)
                        } else {
                            viewer_aircraft::arrow_shader::load(
                                stack,
                                size,
                                decode,
                                "order labels",
                            )?
                        };
                        let text_technique = viewer_gpu::ribbon_content::ArrowTypes::parse(
                            &stack.read_uncovered(viewer_gpu::ribbon_content::MAPARROWS)?,
                        )?
                        .text_technique;
                        Ok((arrow, (label, text_technique)))
                    })
                    .map(|arc| (*arc).clone())
            })
        });
        let h_move_arrows = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.move_arrows");
            layers.artwork("map arrows", |stack| {
                crate::movement_arrows::Assets::load(
                    stack,
                    defines_for(stack),
                    size,
                    decode,
                )
            })
        });
        let h_post = content_reader_layers::parallel::spawn(scope, move || -> io::Result<_> {
            let _s = viewer_runtime::load_record::stage("shaders.post");
            layers.artwork("post-processing", |stack| {
                let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
                hasher.update_str("post_assets/v2");
                hasher.update_u32(size[0]);
                hasher.update_u32(size[1]);
                hasher.update_u32(u32::from(decode.force_pow2_textures));
                hasher.update_u32(u32::from(post_regions.is_some()));
                let key = hasher.finish();
                stack
                    .retained_product("post-assets-v2", 1, &key.0, |stack| {
                        let (mut post, extents) = std::thread::scope(|scope| -> io::Result<_> {
                            let h_extents = post_regions.map(|(map_data, _)| {
                                content_reader_layers::parallel::spawn(scope, move || {
                                    map_snow::winter::province_extents(map_data)
                                })
                            });
                            let post = PostAssets::load(stack, defines_for(stack), map, decode)?;
                            let extents = h_extents.map(content_reader_layers::parallel::join);
                            Ok((post, extents))
                        })?;
                        if let (Some(extents), Some((_, regions))) = (extents, post_regions) {
                            post.volumes.set_regions_with_extents(&extents, regions);
                        }
                        Ok(post)
                    })
                    .map(|arc| (*arc).clone())
            })
        });
        let h_terrain_sh = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.terrain");
            shader("terrain shader", viewer_terrain::terrain_shader::load)
        });
        let h_water_sh = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.water");
            shader("water shader", viewer_terrain::water_shader::load)
        });
        let h_sky_sh = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.sky");
            shader("sky shader", viewer_terrain::sky_shader::load)
        });
        let h_name_sh = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.name");
            shader("map name shader", viewer_map_text::name_shader::load)
        });
        let h_tree_sh = content_reader_layers::parallel::spawn(scope, move || {
            let _s = viewer_runtime::load_record::stage("shaders.tree");
            shader("tree shadow shader", viewer_scene_base::tree_caster::load)
        });
        let shadow_blur = {
            let _s = viewer_runtime::load_record::stage("shaders.shadow_blur");
            shader("shadow blur shader", viewer_scene_base::shadow_blur::load)?
        };
        let audit_warnings = content_reader_layers::parallel::join(h_audit)?;
        let (arrow_shader, order_label_shader) = content_reader_layers::parallel::join(h_arrow_sh)?;
        let movement_arrows = content_reader_layers::parallel::join(h_move_arrows)?;
        let post = content_reader_layers::parallel::join(h_post)?;
        let terrain_shader = content_reader_layers::parallel::join(h_terrain_sh)?;
        let water_shader = content_reader_layers::parallel::join(h_water_sh)?;
        let sky_shader = content_reader_layers::parallel::join(h_sky_sh)?;
        let name_shader = content_reader_layers::parallel::join(h_name_sh)?;
        let tree_shader = content_reader_layers::parallel::join(h_tree_sh)?;
        Ok((
            audit_warnings,
            arrow_shader,
            movement_arrows,
            order_label_shader,
            terrain_shader,
            water_shader,
            sky_shader,
            name_shader,
            tree_shader,
            post,
            shadow_blur,
        ))
    })?;
    Ok(ShaderAssets {
        audit_warnings,
        arrow_shader,
        movement_arrows,
        order_label_shader,
        terrain_shader,
        water_shader,
        sky_shader,
        name_shader,
        tree_shader,
        post,
        shadow_blur,
    })
}

#[expect(clippy::too_many_arguments, reason = "Assembles shared recorded bitmaps, compiled shaders, and presentation artwork into MapAssets without cloning masks.")]
pub fn assemble_map_assets_shared(
    layers: &ResolvedLayers,
    defines: &content_reader_defines::defines::Defines,
    art_defines: &content_reader_defines::defines::Defines,
    map: MapSize,
    default_map: &DefaultMap,
    warnings: &mut Vec<String>,
    quality: u8,
    decode: Decode,
    bitmaps: &AssetBitmaps,
    shaders: ShaderAssets,
) -> io::Result<(MapAssets, SceneSources)> {
    if quality > 2 {
        return Err(invalid("Invalid texture quality"));
    }
    let ShaderAssets {
        audit_warnings,
        arrow_shader,
        movement_arrows,
        order_label_shader,
        terrain_shader,
        water_shader,
        sky_shader,
        name_shader,
        tree_shader,
        post,
        shadow_blur,
    } = shaders;
    warnings.extend(audit_warnings);
    warnings.push("Selected arrow routes use viewer-local selection and animation; particle retained state follows the viewer's submitted world, arrows, labels and meshes.".into());
    warnings.extend(bitmaps.warnings.iter().cloned());
    let reader = terrain_reader_from_bitmaps(layers, default_map, bitmaps, quality, decode);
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
        heightmap: Arc::new(bitmaps.heightmap.clone()),
        post,
        shadow_blur,
        spawn_city: Arc::clone(&bitmaps.spawn_city),
        sight: Default::default(),
    };
    Ok((assets, sources))
}

#[expect(clippy::too_many_arguments, reason = "Assembles recorded bitmaps, compiled shaders, and presentation artwork into MapAssets.")]
pub fn assemble_map_assets(
    layers: &ResolvedLayers,
    defines: &content_reader_defines::defines::Defines,
    art_defines: &content_reader_defines::defines::Defines,
    map: MapSize,
    default_map: &DefaultMap,
    warnings: &mut Vec<String>,
    quality: u8,
    decode: Decode,
    bitmaps: AssetBitmaps,
    shaders: ShaderAssets,
) -> io::Result<(MapAssets, SceneSources, LoadMasks)> {
    if quality > 2 {
        return Err(invalid("Invalid texture quality"));
    }
    let terrain_path = format!("map/{}", default_map.terrain);
    let ShaderAssets {
        audit_warnings,
        arrow_shader,
        movement_arrows,
        order_label_shader,
        terrain_shader,
        water_shader,
        sky_shader,
        name_shader,
        tree_shader,
        post,
        shadow_blur,
    } = shaders;
    warnings.extend(audit_warnings);
    warnings.push("Selected arrow routes use viewer-local selection and animation; particle retained state follows the viewer's submitted world, arrows, labels and meshes.".into());
    let AssetBitmaps {
        heightmap,
        rivers,
        trees,
        perm_snow,
        spawn_city,
        atlas_of_palette,
        terrain_ids,
        warnings: bitmap_warnings,
    } = bitmaps;
    warnings.extend(bitmap_warnings);
    let reader = TerrainReader {
        layers: Arc::new(layers.clone()),
        terrain: terrain_path,
        heightmap_is_default: default_map.heightmap.eq_ignore_ascii_case("heightmap.bmp"),
        atlas_of_palette,
        terrain_ids: Some(terrain_ids),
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
        heightmap: Arc::new(heightmap),
        post,
        shadow_blur,
        spawn_city,
        sight: Default::default(),
    };
    Ok((assets, sources, LoadMasks { rivers, trees, perm_snow }))
}

#[expect(clippy::too_many_arguments, reason = "The loader needs recorded geometry, presentation artwork, and decode settings together.")]
pub fn load_with_products_and_bitmaps(
    layers: &ResolvedLayers,
    defines: &content_reader_defines::defines::Defines,
    art_defines: &content_reader_defines::defines::Defines,
    map: MapSize,
    default_map: &DefaultMap,
    warnings: &mut Vec<String>,
    quality: u8,
    decode: Decode,
    load_bitmaps: impl FnOnce() -> io::Result<AssetBitmaps> + Send,
) -> io::Result<(MapAssets, SceneSources, LoadMasks)> {
    if quality > 2 {
        return Err(invalid("Invalid texture quality"));
    }
    let (shaders, bitmaps) = std::thread::scope(|scope| -> io::Result<_> {
        let h_bitmaps = content_reader_layers::parallel::spawn(scope, move || {
            let _stage = viewer_runtime::load_record::stage("assets.bitmaps");
            load_bitmaps()
        });
        let shaders = load_shader_assets(layers, defines, art_defines, map, decode, None)?;
        let bitmaps = content_reader_layers::parallel::join(h_bitmaps)?;
        Ok((shaders, bitmaps))
    })?;
    assemble_map_assets(
        layers,
        defines,
        art_defines,
        map,
        default_map,
        warnings,
        quality,
        decode,
        bitmaps,
        shaders,
    )
}

impl TerrainReader {
    pub fn read_static(
        layers: &ResolvedLayers,
        quality: u8,
        decode: Decode,
    ) -> io::Result<StaticTerrainSources> {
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
        let (world_normal, loaded_textures) = std::thread::scope(|scope| {
            let h_normal = content_reader_layers::parallel::spawn(scope, move || {
                world_normal(layers, decode)
            });
            let loaded_textures = content_reader_layers::parallel::map(&specs, |(name, space)| {
                let path = format!("map/terrain/{name}");
                let mut local_warnings = Vec::new();
                let loaded = layers.artwork(&path, |stack| {
                    if stack.shows_visual_mods() {
                        load_uploadable_transient(
                            &path,
                            &|request| stack.read_path(request),
                            decode,
                            *space,
                        )
                        .map(|texture| MapTexture {
                            texture,
                            unbound: false,
                        })
                    } else {
                        load_map_texture_transient(
                            &path,
                            &|request| stack.read_path(request),
                            decode,
                            *space,
                            &mut local_warnings,
                        )
                    }
                });
                loaded.map(|texture| (texture, local_warnings))
            });
            let world_normal = content_reader_layers::parallel::join(h_normal);
            (world_normal, loaded_textures)
        });
        let world_normal = world_normal?;
        let mut textures = Vec::with_capacity(loaded_textures.len());
        let mut warnings = Vec::new();
        for entry in loaded_textures {
            let (loaded, local_warnings) = entry?;
            warnings.extend(local_warnings);
            textures.push(loaded);
        }
        let mut iter = textures.into_iter();
        let reflection = iter.next().expect("reflection texture");
        if !reflection.unbound && reflection.texture.faces == 1 {
            warnings.push("1 2D reflection texture (map/terrain/reflection.dds): cube samples reproduce the native hardware GPU's zero result; native D3D11 software-driver results are device-dependent.".into());
        }
        let reflection = reflection.texture;
        let mut next_tex = || iter.next().expect("terrain texture").texture;
        Ok(StaticTerrainSources {
            atlas: next_tex(),
            atlas_normal: next_tex(),
            colormap: next_tex(),
            city_lights: next_tex(),
            snow: next_tex(),
            mud_diffuse: next_tex(),
            mud_normal: next_tex(),
            colormap_water: next_tex(),
            underwater: next_tex(),
            lean1: next_tex(),
            lean2: next_tex(),
            water_specular: next_tex(),
            naval_dominance: next_tex(),
            reflection,
            ice_diffuse: next_tex(),
            ice_noise: next_tex(),
            fow_noise: next_tex(),
            world_normal,
            warnings,
        })
    }

    pub fn read_dynamic_parts(
        &self,
        heightmap: &IndexedImage,
    ) -> io::Result<(Vec<u8>, Option<([u32; 2], Vec<u8>)>)> {
        let terrain_ids = match &self.terrain_ids {
            Some(ids) => ids.as_ref().clone(),
            None => {
                let terrain = content_reader_map::terrain_images::read_indexed_image_transient(
                    &self.layers,
                    &self.terrain,
                )?;
                expect_size(
                    &self.terrain,
                    terrain.width,
                    terrain.height,
                    [heightmap.width, heightmap.height],
                )?;
                terrain_id_map(
                    terrain.width,
                    terrain.height,
                    &terrain.indices,
                    &self.atlas_of_palette,
                )?
            }
        };
        let identity_heightmap = self.heightmap_is_default
            && !self.decode.force_pow2_textures
            && !self.layers.shows_visual_mods()
            && heightmap
                .palette
                .iter()
                .enumerate()
                .all(|(i, p)| p[0] == i as u8);
        let padded_heights = if identity_heightmap {
            None
        } else {
            let read = |path: &[u8]| self.layers.read_path(path);
            let image = load_image_transient("map/heightmap.bmp", &read, self.decode)?;
            sampled_heights(&image, heightmap)
        };
        Ok((terrain_ids, padded_heights))
    }

    pub fn read(&self, heightmap: &IndexedImage) -> io::Result<(TerrainSources, Vec<String>)> {
        let (static_res, dynamic_res) = std::thread::scope(|scope| {
            let h_dyn = content_reader_layers::parallel::spawn(scope, || {
                self.read_dynamic_parts(heightmap)
            });
            let static_res = Self::read_static(&self.layers, self.quality, self.decode);
            let dynamic_res = content_reader_layers::parallel::join(h_dyn);
            (static_res, dynamic_res)
        });
        let s = static_res?;
        let (terrain_ids, padded_heights) = dynamic_res?;
        Ok((
            TerrainSources {
                atlas: s.atlas,
                atlas_normal: s.atlas_normal,
                colormap: s.colormap,
                city_lights: s.city_lights,
                snow: s.snow,
                mud_diffuse: s.mud_diffuse,
                mud_normal: s.mud_normal,
                colormap_water: s.colormap_water,
                underwater: s.underwater,
                lean1: s.lean1,
                lean2: s.lean2,
                water_specular: s.water_specular,
                naval_dominance: s.naval_dominance,
                reflection: s.reflection,
                ice_diffuse: s.ice_diffuse,
                ice_noise: s.ice_noise,
                fow_noise: s.fow_noise,
                world_normal: s.world_normal,
                terrain_ids,
                padded_heights,
            },
            s.warnings,
        ))
    }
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
