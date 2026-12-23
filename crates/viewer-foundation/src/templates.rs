
mod image_rgba;

use image_rgba::rgba8;
use viewer_runtime::errors::examples;
pub const NO_INTEL_SPRITE: &str = "GFX_unit_no_intel_icon_medium_white";

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

use content_reader_layers::ResolvedLayers;
use content_reader_gui::gui::native::{resources, sprites::SpriteKind};
use content_reader_gfx::{gfx::SpriteSet, gfx::SpriteType};
use content_reader_image::{Rgba8Image, dds, native::Decode};


pub(crate) const PICTORIAL_FRAME: u32 = 0;

pub(crate) const NATO_FRAME: u32 = 1;

const UNCERTAIN_CUSTOM: &str = "\0custom icons the recording cannot rule out";
pub const UNIT_PREFIX: &str = "GFX_unit_";
pub const UNIT_SUFFIX: &str = "_icon_medium_white";
pub(crate) const CUSTOM_PREFIX: &str = "GFX_div_templ_";
pub(crate) const CUSTOM_SUFFIX: &str = "_small";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeIcon {
    pub sprite: String,
    pub frame: u32,
}

pub(crate) fn unit_sprite(priority_unit_name: &str) -> String {
    format!("{UNIT_PREFIX}{priority_unit_name}{UNIT_SUFFIX}")
}

pub fn custom_icon_index(custom_icon: i32) -> Option<u16> {
    let narrowed = custom_icon as i16;
    if narrowed < 0 {
        return None;
    }
    Some(narrowed as u16)
}

pub(crate) fn custom_sprite(index: u16) -> String {
    format!("{CUSTOM_PREFIX}{index}{CUSTOM_SUFFIX}")
}

pub fn counter_custom_icon(custom_icon: i32, custom_icon_nato: u8, nato_counters: bool) -> i32 {
    if nato_counters && custom_icon_nato == 0 {
        -1
    } else {
        custom_icon
    }
}

pub fn type_icon(
    priority_unit_name: &str,
    custom_icon: i32,
    nato_counters: bool,
    declared: &dyn Fn(&str) -> bool,
) -> TypeIcon {
    if let Some(index) = custom_icon_index(custom_icon) {
        let sprite = custom_sprite(index);
        if declared(&sprite) {
            return TypeIcon {
                sprite,
                frame: PICTORIAL_FRAME,
            };
        }
    }
    TypeIcon {
        sprite: unit_sprite(priority_unit_name),
        frame: if nato_counters {
            NATO_FRAME
        } else {
            PICTORIAL_FRAME
        },
    }
}

pub fn no_intel_icon(nato_counters: bool) -> TypeIcon {
    TypeIcon {
        sprite: crate::templates::NO_INTEL_SPRITE.to_owned(),
        frame: if nato_counters {
            NATO_FRAME
        } else {
            PICTORIAL_FRAME
        },
    }
}

#[derive(Clone)]
pub struct TypeAtlasRecipe {
    layers: Arc<ResolvedLayers>,
    recorded: Option<Arc<ResolvedLayers>>,
    decode: Decode,
    pub size: [u32; 2],
    columns: u32,
    sheet_size: [u32; 2],
    sheets: Vec<(String, [u32; 2])>,
}

impl TypeAtlasRecipe {
    pub fn build(&self) -> io::Result<dds::Texture> {
        let (texture, warnings) = self.build_tolerant();
        if let Some(first) = warnings.into_iter().next() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, first));
        }
        Ok(texture)
    }

    pub fn build_tolerant(&self) -> (dds::Texture, Vec<String>) {
        let mut unique_paths = Vec::new();
        let mut seen = BTreeSet::new();
        for (path, _) in &self.sheets {
            if seen.insert(path.as_str()) {
                unique_paths.push(path.as_str());
            }
        }
        let decoded_list = content_reader_layers::parallel::map(&unique_paths, |&path| {
            resources::stack_texture_or_recorded_transient(
                &self.layers,
                self.recorded.as_deref(),
                path.as_bytes(),
                self.decode,
            )
            .and_then(|found| {
                found.map_err(|why| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("{path}: {why}"))
                })
            })
            .and_then(|found| {
                rgba8(&found.image).map_err(|why| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("{path}: {why}"))
                })
            })
        });
        let mut decoded = BTreeMap::new();
        let mut warnings = Vec::new();
        let mut warned = BTreeSet::new();
        for (path, result) in unique_paths.into_iter().zip(decoded_list) {
            match result {
                Ok(texture) => {
                    decoded.insert(path, texture);
                }
                Err(error) => {
                    if warned.insert(path.to_owned()) {
                        warnings.push(format!("counter type atlas: {path}: {error}"));
                    }
                }
            }
        }
        let mut pixels = vec![0u8; self.size[0] as usize * self.size[1] as usize * 4];
        for (sheet, (path, dimensions)) in self.sheets.iter().enumerate() {
            let Some(texture) = decoded.get(path.as_str()) else {
                continue;
            };
            if [texture.width, texture.height] != *dimensions {
                if warned.insert(path.clone()) {
                    warnings.push(format!(
                        "counter type atlas: {path}: counter type texture changed from {}x{} to {}x{}",
                        dimensions[0], dimensions[1], texture.width, texture.height
                    ));
                }
                continue;
            }
            blit_sheet(
                &mut pixels,
                self.size,
                self.columns,
                self.sheet_size,
                sheet as u32,
                *dimensions,
                &texture.base().data,
            );
        }
        (
            dds::Texture::from_rgba8(Rgba8Image {
                width: self.size[0],
                height: self.size[1],
                pixels,
            }),
            warnings,
        )
    }
}

fn blit_sheet(
    pixels: &mut [u8],
    size: [u32; 2],
    columns: u32,
    sheet_size: [u32; 2],
    sheet: u32,
    dimensions: [u32; 2],
    source: &[u8],
) {
    let (ox, oy) = (
        (sheet % columns) * sheet_size[0],
        (sheet / columns) * sheet_size[1],
    );
    let span = dimensions[0] as usize * 4;
    for row in 0..dimensions[1] {
        let from = row as usize * span;
        let to = ((oy + row) as usize * size[0] as usize + ox as usize) * 4;
        pixels[to..to + span].copy_from_slice(&source[from..from + span]);
    }
}

pub struct TypeAtlas {
    pub texture: usize,
    pub size: [u32; 2],
    cells: Vec<([f32; 4], [f32; 2])>,
    index: BTreeMap<(String, u32), u32>,
    source_dimensions: BTreeMap<String, ([u32; 2], [i32; 2])>,
    declared: BTreeSet<String>,
}

impl TypeAtlas {

    pub fn entries(&self) -> impl Iterator<Item = (&(String, u32), &u32)> {
        self.index.iter()
    }

    pub fn source_dimensions(&self, name: &str) -> Option<([u32; 2], [i32; 2])> {
        self.source_dimensions.get(name).copied()
    }

    pub fn cell(&self, icon: &TypeIcon) -> Option<u32> {
        let key = (icon.sprite.clone(), icon.frame);
        self.index
            .get(&key)
            .or_else(|| self.index.get(&(icon.sprite.clone(), PICTORIAL_FRAME)))
            .copied()
    }

    pub fn declares(&self, name: &str) -> bool {
        self.declared.contains(name) || (self.declared.contains(UNCERTAIN_CUSTOM) && Self::custom(name))
    }

    pub fn uv(&self, cell: u32) -> [f32; 4] {
        let rect = self.cells[cell as usize].0;
        [
            rect[0] / self.size[0] as f32,
            rect[1] / self.size[1] as f32,
            rect[2] / self.size[0] as f32,
            rect[3] / self.size[1] as f32,
        ]
    }

    pub fn frame_size(&self, cell: u32) -> [f32; 2] {
        self.cells[cell as usize].1
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn wanted(name: &str) -> bool {
        name.ends_with(UNIT_SUFFIX) || Self::custom(name)
    }

    fn custom(name: &str) -> bool {
        name.strip_prefix(CUSTOM_PREFIX)
            .and_then(|rest| rest.strip_suffix(CUSTOM_SUFFIX))
            .is_some_and(|digits| {
                digits
                    .parse::<u16>()
                    .ok()
                    .filter(|index| *index <= i16::MAX as u16)
                    .is_some_and(|index| custom_sprite(index) == name)
            })
    }

    fn declared(sprites: &SpriteSet) -> (BTreeSet<String>, Vec<String>) {
        let mut declared: BTreeSet<String> = sprites
            .iter()
            .map(|(name, _)| name)
            .filter(|name| Self::wanted(name))
            .cloned()
            .collect();
        let mut refused = Vec::new();
        for (name, reason) in sprites.refused_names() {
            let name = name.strip_prefix("gfx_").map_or_else(|| name.clone(), |rest| format!("GFX_{rest}"));
            if Self::wanted(&name) {
                refused.push(format!("sprite {name} is refused: {reason}"));
                declared.insert(name);
            }
        }
        if let Some(why) = sprites.misses() {
            declared.insert(UNCERTAIN_CUSTOM.to_owned());
            refused.push(format!("custom counter icons the recording does not declare are not recorded: {why}"));
        }
        (declared, refused)
    }

    pub fn load(
        layers: &ResolvedLayers,
        sprites: &SpriteSet,
        decode: Decode,
        images: &mut Vec<dds::Texture>,
    ) -> io::Result<(Self, Vec<String>)> {
        let (mut atlas, recipe, decoded, warnings) =
            Self::prepare(&Arc::new(layers.clone()), sprites, decode)?;
        let mut pixels = vec![0u8; recipe.size[0] as usize * recipe.size[1] as usize * 4];
        for (sheet, (path, dimensions)) in recipe.sheets.iter().enumerate() {
            let texture = decoded[path].as_ref().unwrap();
            blit_sheet(
                &mut pixels,
                recipe.size,
                recipe.columns,
                recipe.sheet_size,
                sheet as u32,
                *dimensions,
                &texture.base().data,
            );
        }
        atlas.texture = images.len();
        images.push(dds::Texture::from_rgba8(Rgba8Image {
            width: recipe.size[0],
            height: recipe.size[1],
            pixels,
        }));
        Ok((atlas, warnings))
    }

    pub fn load_deferred(
        layers: &Arc<ResolvedLayers>,
        sprites: &SpriteSet,
        decode: Decode,
    ) -> io::Result<(Self, TypeAtlasRecipe, Vec<String>)> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("counter_type_atlas/v1");
        hasher.update_fixed(&layers.context_digest());
        hasher.update_fixed(&layers.art_stack_key());
        hasher.update_u8(u8::from(decode.force_pow2_textures));
        hasher.update_u8(u8::from(content_reader_layers::content::is_strict()));
        let key = hasher.finish();
        type CachedAtlas = (
            [u32; 2],
            u32,
            [u32; 2],
            Vec<(String, [u32; 2])>,
            Vec<([f32; 4], [f32; 2])>,
            BTreeMap<(String, u32), u32>,
            BTreeMap<String, ([u32; 2], [i32; 2])>,
            BTreeSet<String>,
            Vec<String>,
        );
        let (size, columns, sheet_size, sheets, cells, index, source_dimensions, declared, warnings): CachedAtlas =
            layers.cached_serde(
                "counters",
                "type_atlas",
                1,
                key,
                |traced| {
                    let (atlas, recipe, _decoded, warnings) =
                        Self::prepare(&Arc::new(traced.clone()), sprites, decode)?;
                    Ok((
                        recipe.size,
                        recipe.columns,
                        recipe.sheet_size,
                        recipe.sheets,
                        atlas.cells,
                        atlas.index,
                        atlas.source_dimensions,
                        atlas.declared,
                        warnings,
                    ))
                },
            )?;
        let recorded = layers.without_overlays().map(Arc::new);
        Ok((
            Self {
                texture: 0,
                size,
                cells,
                index,
                source_dimensions,
                declared,
            },
            TypeAtlasRecipe {
                layers: Arc::clone(layers),
                recorded,
                decode,
                size,
                columns,
                sheet_size,
                sheets,
            },
            warnings,
        ))
    }

    #[expect(clippy::type_complexity, reason = "internal preparation returns the atlas metadata, deferred recipe, decoded map, and warnings")]
    fn prepare(
        layers: &Arc<ResolvedLayers>,
        sprites: &SpriteSet,
        decode: Decode,
    ) -> io::Result<(
        Self,
        TypeAtlasRecipe,
        BTreeMap<String, Result<dds::Texture, (&'static str, String)>>,
        Vec<String>,
    )> {
        let wanted: Vec<&SpriteType> = sprites
            .iter()
            .map(|(_, sprite)| sprite)
            .filter(|sprite| Self::wanted(&sprite.name))
            .collect();
        let mut index = BTreeMap::new();
        let mut source_dimensions = BTreeMap::new();
        let mut rejected: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let recorded = layers.without_overlays().map(Arc::new);
        let (declared, refused) = Self::declared(sprites);
        let mut unique_paths = Vec::new();
        let mut seen_paths = BTreeSet::new();
        for sprite in &wanted {
            if matches!(sprite.facts.kind, SpriteKind::Plain(_))
                && let Some(path) = sprite.texture.as_deref()
                && seen_paths.insert(path)
            {
                unique_paths.push(path);
            }
        }
        let strict = content_reader_layers::content::is_strict();
        let decoded_list = content_reader_layers::parallel::map(&unique_paths, |&path| {
            content_reader_layers::content::observe_overlay_refusals_isolated(|| {
                let load = || {
                    resources::stack_texture_or_recorded_transient(
                        layers,
                        recorded.as_deref(),
                        path.as_bytes(),
                        decode,
                    )
                    .map_err(|why| ("texture read failed", why.to_string()))
                    .and_then(|found| {
                        found.map_err(|why| {
                            let reason = match why {
                                resources::NoTexture::Empty => "names no texture",
                                resources::NoTexture::NoExtension(_) => "texture has no extension",
                                resources::NoTexture::Missing(_) => "texture is missing",
                                resources::NoTexture::TooLarge { .. } => "texture is too large",
                                resources::NoTexture::Undecodable { .. } => "texture is undecodable",
                                resources::NoTexture::Unsupported { .. } => "texture format is unsupported",
                                resources::NoTexture::Undefined { .. } => "texture result is undefined",
                                resources::NoTexture::Device { .. } => "texture needs device state",
                                resources::NoTexture::OverBudget { .. } => "texture exceeds budget",
                            };
                            (reason, why.to_string())
                        })
                    })
                    .and_then(|found| {
                        rgba8(&found.image)
                            .map_err(|why| ("texture has no CPU expansion", why.to_string()))
                    })
                };
                if strict {
                    content_reader_layers::content::strict(load)
                } else {
                    load()
                }
            })
        });
        let mut decoded: BTreeMap<String, Result<dds::Texture, (&'static str, String)>> =
            BTreeMap::new();
        for (path, (result, refusals)) in unique_paths.into_iter().zip(decoded_list) {
            content_reader_layers::content::credit_overlay_refusals(&refusals);
            decoded.insert(path.to_owned(), result);
        }
        for sprite in &wanted {
            let SpriteKind::Plain(plain) = &sprite.facts.kind else {
                rejected
                    .entry(format!(
                        "has {} geometry unavailable to the counter type atlas",
                        sprite.facts.kind.keyword()
                    ))
                    .or_default()
                    .push(sprite.name.clone());
                continue;
            };
            let Some(path) = sprite.texture.as_deref() else {
                rejected
                    .entry("names no texturefile".into())
                    .or_default()
                    .push(sprite.name.clone());
                continue;
            };
            let texture = match &decoded[path] {
                Ok(texture) => texture,
                Err((reason, why)) => {
                    rejected
                        .entry(format!("has no drawable texture: {reason}"))
                        .or_default()
                        .push(format!("{} ({path}: {why})", sprite.name));
                    continue;
                }
            };
            let frames = sprite.frames;
            if frames == 0 || texture.faces != 1 {
                rejected
                    .entry(format!(
                        "has undefined frame geometry ({frames} frames, {} faces)",
                        texture.faces
                    ))
                    .or_default()
                    .push(format!("{} ({path})", sprite.name));
                continue;
            }
            source_dimensions.insert(
                sprite.name.clone(),
                ([texture.width, texture.height], plain.grid()),
            );
        }
        let sheets_count = source_dimensions.len() as u32;
        let columns = (sheets_count as f64).sqrt().ceil().max(1.) as u32;
        let rows = sheets_count.div_ceil(columns).max(1);
        let sheet_size = source_dimensions
            .values()
            .fold([1, 1], |size, (texture, _)| {
                [size[0].max(texture[0]), size[1].max(texture[1])]
            });
        let size = [columns * sheet_size[0], rows * sheet_size[1]];
        let mut cells = Vec::new();
        let mut sheets = Vec::with_capacity(sheets_count as usize);
        let mut sheet = 0;
        for sprite in wanted {
            let Some(&(dimensions, _)) = source_dimensions.get(&sprite.name) else {
                continue;
            };
            let path = sprite.texture.as_ref().unwrap();
            sheets.push((path.clone(), dimensions));
            let (ox, oy) = (
                (sheet % columns) * sheet_size[0],
                (sheet / columns) * sheet_size[1],
            );
            let plain = sprite.facts.kind.plain().unwrap();
            let frame_size = resources::frame_geometry(plain, dimensions);
            for frame in 0..sprite.frames {
                let offset = match plain.frame_direction {
                    0 | 2 => [frame as f32 * frame_size[0], 0.0],
                    1 => [0.0, frame as f32 * frame_size[1]],
                    _ => [0.0; 2],
                };
                let x = ox as f32 + offset[0];
                let y = oy as f32 + offset[1];
                let uv = [x, y, x + frame_size[0], y + frame_size[1]];
                index.insert((sprite.name.clone(), frame), cells.len() as u32);
                cells.push((uv, frame_size));
            }
            sheet += 1;
        }
        let recipe = TypeAtlasRecipe {
            layers: Arc::clone(layers),
            recorded,
            decode,
            size,
            columns,
            sheet_size,
            sheets,
        };
        let warnings = rejected
            .into_iter()
            .map(|(why, names)| {
                format!(
                    "{} counter unit-type sprite refusals: {why} ({}).",
                    names.len(),
                    examples(&names)
                )
            })
            .chain(refused.into_iter().map(|why| {
                format!(
                    "Counter unit-type {why}; a counter that selects it draws no type icon, as \
                     the name still hides the sub-unit fallback."
                )
            }))
            .collect();
        Ok((
            Self {
                texture: 0,
                size,
                cells,
                index,
                source_dimensions,
                declared,
            },
            recipe,
            decoded,
            warnings,
        ))
    }
}
