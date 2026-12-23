use content_reader_layers::ResolvedLayers;
use content_reader_key_names::terrain::{DefaultMap, TerrainDefinitions};
use content_reader_image::native::Decode;
use std::{io, sync::Arc};
use crate::scene_content::{LoadMasks, MapAssets, SceneSources, TerrainParts, TerrainReader};
use content_reader_image::IndexedImage;
use viewer_runtime::errors::invalid;
use viewer_gpu::{
    camera::MapSize,
    textures::{
        atlas_lookup, expect_size, load_image_transient, load_map_texture_transient,
        load_uploadable_transient, sampled_heights, terrain_bit_mask, ColorSpace,
        MapTexture,
    },
};
use viewer_scene_base::post::PostAssets;

pub use viewer_gpu::asset_bitmaps::AssetBitmaps;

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
    let (perm_snow, spawn_city) = std::thread::scope(|scope| {
        let h_snow = content_reader_layers::parallel::spawn(scope, || {
            Arc::<[bool]>::from(map_snow::permanent_mask(definitions, &terrain))
        });
        let city = Arc::new(terrain_bit_mask(definitions, &terrain, |kind| kind.spawn_city));
        (content_reader_layers::parallel::join(h_snow), city)
    });
    Ok(AssetBitmaps {
        heightmap: Arc::new(heightmap),
        rivers: Arc::new(rivers),
        trees: Arc::new(trees),
        perm_snow,
        spawn_city,
        atlas_of_palette,
        terrain_indices: terrain.indices,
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
    let reader = TerrainReader::new(layers, default_map, &bitmaps, quality, decode)?;
    let (assets, masks) = Shaders::load(layers, defines, art_defines, map, decode)?.with_bitmaps(bitmaps, warnings);
    Ok((assets, SceneSources { reader }, masks))
}

pub struct Shaders {
    map: MapSize,
    mesh_limit: i32,
    audit_warnings: Vec<String>,
    terrain: Arc<shader_pipeline::library::Effect>,
    water: Arc<shader_pipeline::library::Effect>,
    sky: Arc<shader_pipeline::library::Effect>,
    name: Arc<shader_pipeline::library::Effect>,
    arrow: Arc<shader_pipeline::library::Effect>,
    movement_arrows: crate::movement_arrows::Assets,
    order_label: (Arc<shader_pipeline::library::Effect>, String),
    tree: Arc<shader_pipeline::library::Effect>,
    post: Arc<PostAssets>,
    shadow_blur: Arc<shader_pipeline::library::Effect>,
}

impl Shaders {
    pub fn with_bitmaps(self, bitmaps: AssetBitmaps, warnings: &mut Vec<String>) -> (MapAssets, LoadMasks) {
        warnings.extend(self.audit_warnings);
        warnings.push("Selected arrow routes use viewer-local selection and animation; particle retained state follows the viewer's submitted world, arrows, labels and meshes.".into());
        warnings.extend(bitmaps.warnings);
        let assets = MapAssets {
            map: self.map,
            mesh_limit: self.mesh_limit,
            terrain_shader: self.terrain,
            water_shader: self.water,
            sky_shader: self.sky,
            name_shader: self.name,
            arrow_shader: self.arrow,
            movement_arrows: self.movement_arrows,
            order_label_shader: self.order_label,
            tree_shader: self.tree,
            heightmap: bitmaps.heightmap,
            post: self.post,
            shadow_blur: self.shadow_blur,
            spawn_city: bitmaps.spawn_city,
            sight: Default::default(),
        };
        (assets, LoadMasks { rivers: bitmaps.rivers, trees: bitmaps.trees, perm_snow: bitmaps.perm_snow })
    }

    pub fn load(
        layers: &ResolvedLayers,
        defines: &content_reader_defines::defines::Defines,
        art_defines: &content_reader_defines::defines::Defines,
        map: MapSize,
        decode: Decode,
    ) -> io::Result<Self> {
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
                    .retained_product("map-shader-v1", 1, key.bytes(), |s| load(s, size, decode))
                    .map(|arc| Arc::clone(&*arc))
            })
        };
        let (
            audit_warnings,
            (arrow, movement_arrows, order_label),
            terrain,
            water,
            sky,
            name,
            tree,
            post,
            shadow_blur,
        ) = std::thread::scope(|scope| -> io::Result<_> {
            let h_audit = content_reader_layers::parallel::spawn(scope, || {
                let _stage = viewer_runtime::load_record::stage("assets.audit");
                layers.artwork("shader source audit", |stack| {
                    let digest = stack.context_digest();
                    let mut h = content_reader_layers::disk_cache::KeyHasher::new();
                    h.update_str("shader_audit/v1");
                    h.update_fixed(&digest);
                    h.update_fixed(&stack.art_stack_key());
                    h.update_bool(content_reader_layers::content::is_strict());
                    stack.cached_serde(
                        "shaders",
                        "audit",
                        1,
                        h.finish(),
                        |stack| {
                            let mut lines = Vec::new();
                            viewer_gpu::shader_sources::check(stack, &mut lines).map(|()| lines)
                        },
                    )
                })
            });
            let h_arrows = content_reader_layers::parallel::spawn(scope, || {
                let _stage = viewer_runtime::load_record::stage("assets.arrows");
                layers.artwork("map arrows", |stack| {
                    let mut h = content_reader_layers::disk_cache::KeyHasher::new();
                    h.update_str("map-arrows-v1");
                    h.update_u32(size[0]);
                    h.update_u32(size[1]);
                    h.update_bool(decode.force_pow2_textures);
                    let key = h.finish();
                    let arrow = stack
                        .retained_product("map-shader-v1", 1, key.bytes(), |s| {
                            viewer_aircraft::arrow_shader::load(s, size, decode, "map arrows")
                        })
                        .map(|arc| Arc::clone(&*arc))?;
                    let label = stack
                        .retained_product("map-shader-label-v1", 1, key.bytes(), |s| {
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
                let _stage = viewer_runtime::load_record::stage("assets.terrain_shader");
                shader("terrain shader", viewer_terrain::terrain_shader::load)
            });
            let h_water = content_reader_layers::parallel::spawn(scope, || {
                let _stage = viewer_runtime::load_record::stage("assets.water_shader");
                shader("water shader", viewer_terrain::water_shader::load)
            });
            let h_sky = content_reader_layers::parallel::spawn(scope, || {
                let _stage = viewer_runtime::load_record::stage("assets.sky_shader");
                shader("sky shader", viewer_terrain::sky_shader::load)
            });
            let h_name = content_reader_layers::parallel::spawn(scope, || {
                let _stage = viewer_runtime::load_record::stage("assets.name_shader");
                shader("map name shader", viewer_map_text::name_shader::load)
            });
            let h_tree = content_reader_layers::parallel::spawn(scope, || {
                let _stage = viewer_runtime::load_record::stage("assets.tree_shader");
                shader("tree shadow shader", viewer_scene_base::tree_caster::load)
            });
            let h_post = content_reader_layers::parallel::spawn(scope, || {
                let _stage = viewer_runtime::load_record::stage("assets.post");
                layers.artwork("post-processing", |stack| {
                    let mut h = content_reader_layers::disk_cache::KeyHasher::new();
                    h.update_str("post-assets-v1");
                    h.update_u32(map.width);
                    h.update_u32(map.height);
                    h.update_bool(decode.force_pow2_textures);
                    let key = h.finish();
                    stack.retained_product("map-post-assets-v1", 1, key.bytes(), |s| {
                        PostAssets::load(s, defines_for(s), map, decode)
                    })
                })
            });
            let shadow_blur = shader("shadow blur shader", viewer_gpu::shadow_blur::load)?;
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
        Ok(Self {
            map,
            mesh_limit: graphics_define(layers, "mesh budget", art_defines, defines, |defines| {
                viewer_scene_base::mesh_budget::Budget::read(defines)
            })?,
            audit_warnings,
            terrain,
            water,
            sky,
            name,
            arrow,
            movement_arrows,
            order_label,
            tree,
            post,
            shadow_blur,
        })
    }
}

impl TerrainReader {
    pub fn new(layers: &ResolvedLayers, default_map: &DefaultMap, bitmaps: &AssetBitmaps, quality: u8, decode: Decode) -> io::Result<Self> {
        if quality > 2 {
            return Err(invalid("Invalid texture quality"));
        }
        Ok(Self {
            layers: Arc::new(layers.clone()),
            terrain: format!("map/{}", default_map.terrain),
            heightmap_is_default: default_map.heightmap.eq_ignore_ascii_case("heightmap.bmp"),
            atlas_of_palette: bitmaps.atlas_of_palette,
            terrain_indices: Some(bitmaps.terrain_indices.clone()),
            quality,
            decode,
        })
    }

    pub fn read(&self, heightmap: &IndexedImage) -> io::Result<(TerrainParts<()>, Vec<String>)> {
        self.read_into(heightmap, |_, _, _| Ok(()), |_| Ok(()))
    }

    pub fn read_into<T: Send>(
        &self,
        heightmap: &IndexedImage,
        upload: impl Fn(&str, &content_reader_image::dds::Texture, ColorSpace) -> io::Result<T> + Sync,
        upload_normals: impl FnOnce(&content_reader_image::SharedRgba8Image) -> io::Result<T> + Send,
    ) -> io::Result<(TerrainParts<T>, Vec<String>)> {
        let mut warnings = Vec::new();
        let parts = read_terrain_parts(self, heightmap, upload, upload_normals, &mut warnings)?;
        Ok((parts, warnings))
    }
}

const TINT: &str = "colormap_rgb_cityemissivemask_a.dds";

#[derive(Clone)]
pub struct TintReader {
    reader: TerrainReader,
    visual_mods: bool,
}

impl TintReader {
    pub fn new(reader: &TerrainReader, visual_mods: bool) -> Self {
        Self { reader: TerrainReader { terrain_indices: None, ..reader.clone() }, visual_mods }
    }

    pub fn read(&self) -> io::Result<content_reader_image::dds::Texture> {
        let (loaded, visual_mods, _) = map_texture(&self.reader, TINT, ColorSpace::Srgb)?;
        (visual_mods == self.visual_mods && !loaded.unbound).then_some(loaded.texture).ok_or_else(|| invalid("the terrain tint is not the file the map draws"))
    }
}

fn map_texture(reader: &TerrainReader, name: &str, space: ColorSpace) -> io::Result<(MapTexture, bool, Vec<String>)> {
    let path = format!("map/terrain/{name}");
    let (mut visual_mods, mut warnings) = (false, Vec::new());
    let loaded = reader.layers.artwork(&path, |stack| {
        visual_mods = stack.shows_visual_mods();
        if visual_mods {
            load_uploadable_transient(&path, &|request| stack.read_path(request), reader.decode, space)
                .map(|texture| MapTexture { texture, unbound: false })
        } else {
            load_map_texture_transient(&path, &|request| stack.read_path(request), reader.decode, space, &mut warnings)
        }
    })?;
    Ok((loaded, visual_mods, warnings))
}

fn read_terrain_parts<T: Send>(
    reader: &TerrainReader,
    heightmap: &IndexedImage,
    upload: impl Fn(&str, &content_reader_image::dds::Texture, ColorSpace) -> io::Result<T> + Sync,
    upload_normals: impl FnOnce(&content_reader_image::SharedRgba8Image) -> io::Result<T> + Send,
    warnings: &mut Vec<String>,
) -> io::Result<TerrainParts<T>> {
    let TerrainReader { layers, quality, decode, .. } = reader;
    let (quality, decode) = (*quality, *decode);
    let specs: [(&str, String, ColorSpace); 17] = [
        ("ReflectionCubeMap", "reflection.dds".into(), ColorSpace::Srgb),
        ("atlas0", format!("atlas{quality}.dds"), ColorSpace::Srgb),
        ("atlas_normal0", format!("atlas_normal{quality}.dds"), ColorSpace::Linear),
        ("TerrainColorTint", TINT.into(), ColorSpace::Srgb),
        ("CityLightsAndSnowNoise", format!("citylights_rgb_snowmask_a_{quality}.dds"), ColorSpace::Srgb),
        ("SnowTexture", "snow_normal_rgb_diffuse_a.dds".into(), ColorSpace::Linear),
        ("MudDiffuseGloss", format!("mud_diffuse_rgb_gloss_a_{quality}.dds"), ColorSpace::Srgb),
        ("MudNormalSpec", format!("mud_normal_rgb_spec_a_{quality}.dds"), ColorSpace::Linear),
        ("colormap_water", format!("colormap_water_{quality}.dds"), ColorSpace::Srgb),
        ("underwater_terrain", format!("underwater_terrain_{quality}.dds"), ColorSpace::Srgb),
        ("LeanTexture1", "lean1.dds".into(), ColorSpace::Linear),
        ("LeanTexture2", "lean2.dds".into(), ColorSpace::Linear),
        ("SpecularMap", "fow_rgb_waterspec_a.dds".into(), ColorSpace::Linear),
        ("naval dominance colors", "naval_dominance_fx.dds".into(), ColorSpace::Srgb),
        ("IceDiffuse", "ice_diffuse.dds".into(), ColorSpace::Linear),
        ("IceNoise", format!("ice_noise_{quality}.dds"), ColorSpace::Linear),
        ("FOWNoise", format!("fow_noise_{quality}.dds"), ColorSpace::Linear),
    ];
    let (padded_heights, height_normal, terrain_indices, loaded_tex) = std::thread::scope(|scope| -> io::Result<_> {
        let h_heights = content_reader_layers::parallel::spawn(scope, || -> io::Result<_> {
            if reader.heightmap_is_default && !decode.force_pow2_textures {
                Ok(None)
            } else {
                let read = |path: &[u8]| layers.read_path(path);
                Ok(sampled_heights(&load_image_transient("map/heightmap.bmp", &read, decode)?, heightmap))
            }
        });
        let h_normal = content_reader_layers::parallel::spawn(scope, || upload_normals(&world_normal(layers, decode)?));
        let h_ids = content_reader_layers::parallel::spawn(scope, || -> io::Result<_> {
            if let Some(indices) = &reader.terrain_indices {
                return Ok(indices.clone());
            }
            let terrain = content_reader_map::terrain_images::read_indexed_image_transient(
                &reader.layers,
                &reader.terrain,
            )?;
            expect_size(&reader.terrain, terrain.width, terrain.height, [heightmap.width, heightmap.height])?;
            Ok(terrain.indices)
        });
        let loaded_tex = content_reader_layers::parallel::map(&specs, |(label, name, space)| -> io::Result<_> {
            let (loaded, visual_mods, warnings) = map_texture(reader, name, *space)?;
            Ok((upload(label, &loaded.texture, *space)?, !loaded.unbound && loaded.texture.faces == 1, visual_mods, warnings))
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
    let mut next_tex = || -> io::Result<(T, bool, bool)> {
        let (tex, flat, visual_mods, w) = iter.next().expect("17 terrain textures")?;
        tex_warnings.extend(w);
        Ok((tex, flat, visual_mods))
    };
    let (reflection, reflection_2d, _) = next_tex()?;
    let (atlas, atlas_normal) = (next_tex()?.0, next_tex()?.0);
    let (colormap, _, tint_of_visual_mods) = next_tex()?;
    let parts = TerrainParts {
        reflection,
        atlas,
        atlas_normal,
        colormap,
        tint_of_visual_mods,
        city_lights: next_tex()?.0,
        snow: next_tex()?.0,
        mud_diffuse: next_tex()?.0,
        mud_normal: next_tex()?.0,
        colormap_water: next_tex()?.0,
        underwater: next_tex()?.0,
        lean1: next_tex()?.0,
        lean2: next_tex()?.0,
        water_specular: next_tex()?.0,
        naval_dominance: next_tex()?.0,
        ice_diffuse: next_tex()?.0,
        ice_noise: next_tex()?.0,
        fow_noise: next_tex()?.0,
        height_normal,
        terrain_indices,
        atlas_of_palette: reader.atlas_of_palette,
        padded_heights,
    };
    if reflection_2d {
        warnings.push("1 2D reflection texture (map/terrain/reflection.dds): cube samples reproduce the native hardware GPU's zero result; native D3D11 software-driver results are device-dependent.".into());
    }
    warnings.extend(tex_warnings);
    Ok(parts)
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
