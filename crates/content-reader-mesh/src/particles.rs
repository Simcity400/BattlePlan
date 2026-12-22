
use sha2::Digest;
use std::{collections::BTreeMap, io};

use content_reader_layers::{ResolvedLayers, script_files::ScriptPath};
use content_reader_parser::{crt, fields::{all, block, invalid, last, number, require, text}, parser};

const STARTUP_GFX: [&str; 3] = [
    "interface/load_screen.gfx",
    "interface/load_screen_font.gfx",
    "interface/core_bare_minimum.gfx",
];

pub(crate) fn object_file_order(
    interface: &[ScriptPath],
    gfx: &[ScriptPath],
) -> Vec<ScriptPath> {
    let mut files: Vec<_> = STARTUP_GFX
        .iter()
        .filter(|path| interface.iter().any(|file| file == *path))
        .map(|path| ScriptPath::from(*path))
        .collect();
    files.extend(
        content_reader_layers::script_files::load_order("interface/", "gfx", interface)
            .into_iter()
            .filter(|path| !STARTUP_GFX.iter().any(|startup| path == startup)),
    );
    files.extend(content_reader_layers::script_files::load_order("gfx/", "gfx", gfx));
    files
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderDescriptor {
    pub texture: String,
    pub shader: String,
    pub tiles: [i32; 2],
    pub trail: bool,
    pub billboard: bool,
    pub local_space: bool,
    pub sort: Sort,
    pub invert: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    None,
    Depth,
    Distance,
    Age,
}

impl Sort {
    fn read(fields: &[parser::Item]) -> Self {
        fields
            .iter()
            .filter(|item| item.keyword_is("sort"))
            .fold(Self::None, |state, item| {
                match item
                    .value
                    .read_string()
                    .map(<[u8]>::to_ascii_lowercase)
                    .as_deref()
                {
                    Some(b"depth") => Self::Depth,
                    Some(b"distance") => Self::Distance,
                    Some(b"age") => Self::Age,
                    _ => state,
                }
            })
    }
}

impl RenderDescriptor {
    pub fn read(fields: &[parser::Item]) -> io::Result<Self> {
        let mut out = Self {
            texture: String::new(),
            shader: String::new(),
            tiles: [1; 2],
            trail: parser::read_bool_field(fields, "trail", false),
            local_space: parser::read_bool_field(fields, "local_space", false),
            billboard: fields
                .iter()
                .filter(|item| item.keyword_is("billboard"))
                .fold(true, |_, item| {
                    item.value.scalar().map(parser::c_string) == Some(b"yes")
                }),
            sort: Sort::read(fields),
            invert: parser::read_bool_field(fields, "invert", false),
        };
        if let Some(texture) = last(fields, b"texture") {
            for item in block(texture, "particle texture")? {
                match item.key.as_deref() {
                    Some(b"file" | b"shader") => {
                        let file = item.key.as_deref() == Some(b"file");
                        let bytes = text(&item.value, "particle texture string")?.as_bytes();
                        let bytes = &bytes[..bytes.len().min(if file { 255 } else { 63 })];
                        let value = std::str::from_utf8(bytes)
                            .map_err(|_| invalid("particle texture truncation splits UTF-8"))?
                            .to_owned();
                        if file {
                            out.texture = value;
                        } else {
                            out.shader = value;
                        }
                    }
                    Some(b"x" | b"y") => {
                        let index = usize::from(item.key.as_deref() == Some(b"y"));
                        out.tiles[index] =
                            crt::scan_i32(text(&item.value, "particle texture tiles")?.as_bytes())
                                .stored()
                                .ok_or_else(|| {
                                    invalid("particle texture tiles require signed int32")
                                })?;
                    }
                    _ => {}
                }
            }
        }
        if out.tiles.contains(&0) {
            return Err(invalid(format!(
                "particle texture {} has zero atlas dimension; native birth divides by it",
                out.texture
            )));
        }
        Ok(out)
    }

    pub fn technique(&self) -> String {
        format!(
            "{}{}{}",
            self.shader,
            if self.trail { "Trail" } else { "" },
            if self.billboard { "" } else { "NoBillboard" }
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    pub path: ScriptPath,
    pub name: String,
    pub scale: f32,
    pub registration: usize,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Catalog {
    objects: BTreeMap<String, Result<(String, f32), String>>,
    ordinals: BTreeMap<String, usize>,
    registrations: usize,
    files: BTreeMap<String, Result<ScriptPath, String>>,
    assets: Vec<ScriptPath>,
    refused: Vec<String>,
}

const CATALOG_CACHE_VERSION: u32 = 1;

fn catalog_cache_key(context: &[u8; 32]) -> content_reader_layers::disk_cache::Digest {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("particles/catalog/v1");
    hasher.update_fixed(context);
    hasher.finish()
}

impl Catalog {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let context = layers.context_digest();
        let cache = layers
            .cache_dir()
            .filter(|dir| !dir.as_os_str().is_empty() && context != [0u8; 32]);
        if let Some(dir) = &cache {
            let key = catalog_cache_key(&context);
            let path = content_reader_layers::disk_cache::entry_path(dir, "particles", "catalog");
            if let Some(hit) = layers.cached_entry_at(&path, CATALOG_CACHE_VERSION, key, |arc, offset| {
                rmp_serde::from_slice::<Self>(&arc[offset..]).ok()
            }) {
                return Ok(hit);
            }
            let (built, witnesses) = layers.witnessed(Self::read_uncached);
            let built = built?;
            if let Ok(payload) = rmp_serde::to_vec(&built) {
                content_reader_layers::disk_cache::write_witnessed(
                    path,
                    CATALOG_CACHE_VERSION,
                    key,
                    &witnesses,
                    &payload,
                );
            }
            return Ok(built);
        }
        Self::read_uncached(layers)
    }

    fn read_uncached(layers: &ResolvedLayers) -> io::Result<Self> {
        let mut out = Self::default();
        let interface = layers.descriptor_paths("interface", &[".gfx"])?;
        let gfx = layers.descriptor_paths("gfx", &[".gfx", ".asset"])?;
        out.assets = gfx
            .iter()
            .filter(|path| path.as_bytes().to_ascii_lowercase().ends_with(b".asset"))
            .cloned()
            .collect();
        let gfx = object_file_order(&interface, &gfx);
        let read_gfx: Vec<(ScriptPath, io::Result<Option<content_reader_layers::content::Bytes>>)> =
            if gfx.is_empty() {
                Vec::new()
            } else {
                std::thread::scope(|scope| {
                    let n = std::thread::available_parallelism()
                        .map_or(1, usize::from)
                        .min(8)
                        .min(gfx.len());
                    let chunk_size = gfx.len().div_ceil(n).max(1);
                    let mut handles = Vec::new();
                    for chunk in gfx.chunks(chunk_size) {
                        handles.push(content_reader_layers::parallel::spawn(scope, move || {
                            chunk
                                .iter()
                                .map(|path| {
                                    let res = path.read_uncovered(layers).map(|bytes| {
                                        bytes
                                            .windows(11)
                                            .any(|word| word.eq_ignore_ascii_case(b"pdxparticle"))
                                            .then_some(bytes)
                                    });
                                    (path.clone(), res)
                                })
                                .collect::<Vec<_>>()
                        }));
                    }
                    handles
                        .into_iter()
                        .flat_map(content_reader_layers::parallel::join)
                        .collect()
                })
            };
        for (path, read) in read_gfx {
            match read {
                Ok(Some(bytes)) => out.add_objects(&bytes, &path),
                Ok(None) => {}
                Err(error) => out.refused.push(format!("{path}: {error}")),
            }
        }
        let particle_assets: Vec<(ScriptPath, Vec<u8>)> = out
            .assets
            .iter()
            .filter_map(|path| {
                let lower = path.as_bytes().to_ascii_lowercase();
                lower.starts_with(b"gfx/particles/").then(|| (path.clone(), lower))
            })
            .collect();
        let read_particles: Vec<(ScriptPath, Vec<u8>, io::Result<(content_reader_layers::content::Bytes, [u8; 32])>)> =
            if particle_assets.is_empty() {
                Vec::new()
            } else {
                std::thread::scope(|scope| {
                    let n = std::thread::available_parallelism()
                        .map_or(1, usize::from)
                        .min(8)
                        .min(particle_assets.len());
                    let chunk_size = particle_assets.len().div_ceil(n).max(1);
                    let mut handles = Vec::new();
                    for chunk in particle_assets.chunks(chunk_size) {
                        handles.push(content_reader_layers::parallel::spawn(scope, move || {
                            chunk
                                .iter()
                                .map(|(path, lower)| {
                                    let res = path.read_uncovered(layers).map(|bytes| {
                                        let digest: [u8; 32] = sha2::Sha256::digest(&bytes).into();
                                        (bytes, digest)
                                    });
                                    (path.clone(), lower.clone(), res)
                                })
                                .collect::<Vec<_>>()
                        }));
                    }
                    handles
                        .into_iter()
                        .flat_map(content_reader_layers::parallel::join)
                        .collect()
                })
            };
        let mut opened = std::collections::BTreeSet::new();
        for (path, lower, read) in read_particles {
            match read {
                Ok((bytes, digest)) => {
                    if !opened.insert((lower, digest)) {
                        continue;
                    }
                    out.add_particles(&bytes, &path);
                }
                Err(error) => out.refused.push(format!("{path}: {error}")),
            }
        }
        Ok(out)
    }

    pub fn refused(&self) -> &[String] {
        &self.refused
    }

    pub fn assets(&self) -> &[ScriptPath] {
        &self.assets
    }

    fn add_objects(&mut self, bytes: &[u8], path: &ScriptPath) {
        let document = match content_reader_parser::parser::parse_unclosed(bytes) {
            Ok((document, _)) => document,
            Err(error) => return self.refused.push(format!("{path}: {error}")),
        };
        for objects in keyword_values(&document.items, "objectTypes") {
            let objects = match block(objects, "objectTypes") {
                Ok(objects) => objects,
                Err(error) => {
                    self.refused.push(format!("{path}: {error}"));
                    continue;
                }
            };
            for value in keyword_values(objects, "pdxparticle") {
                let ordinal = self.registrations;
                self.registrations += 1;
                let Ok(fields) = block(value, "pdxparticle") else {
                    self.refused
                        .push(format!("{path}: pdxparticle {ordinal} is not a block"));
                    continue;
                };
                let field = |key: &'static str| {
                    keyword_values(fields, key)
                        .next_back()
                        .ok_or_else(|| invalid(format!("pdxparticle has no {key}")))
                };
                let name = match field("name").and_then(|name| text(name, "pdxparticle name")) {
                    Ok(name) => name,
                    Err(error) => {
                        self.refused.push(format!("{path}: {error}"));
                        continue;
                    }
                };
                let read = || -> io::Result<(String, f32)> {
                    let kind = text(field("type")?, "pdxparticle type")?;
                    let scale = match keyword_values(fields, "scale").next_back() {
                        Some(value) => number(value, "pdxparticle scale")?,
                        None => 1.0,
                    };
                    if !scale.is_finite() || scale <= 0.0 {
                        return Err(invalid(format!("pdxparticle {name} has scale {scale}")));
                    }
                    Ok((kind.to_owned(), scale))
                };
                let read = read().map_err(|error| format!("{path}: pdxparticle {name}: {error}"));
                self.objects.insert(name.to_owned(), read);
                self.ordinals.insert(name.to_owned(), ordinal);
            }
        }
    }

    fn add_particles(&mut self, bytes: &[u8], path: &ScriptPath) {
        let document = match parser::parse(bytes) {
            Ok(document) => document,
            Err(error) => return self.refused.push(format!("{path}: {error}")),
        };
        for value in all(&document.items, b"particle") {
            let name = match block(value, "particle")
                .and_then(|fields| text(require(fields, "name", "particle")?, "particle name"))
            {
                Ok(name) => name,
                Err(error) => {
                    self.refused.push(format!("{path}: {error}"));
                    continue;
                }
            };
            let fields = block(value, "particle").unwrap_or_default();
            let read = match capacity(fields) {
                Ok(_) => Ok(path.clone()),
                Err(error) => Err(format!("{path}: particle {name}: {error}")),
            };
            match self.files.get(name) {
                None => {
                    self.files.insert(name.to_owned(), read);
                }
                Some(earlier) => {
                    let earlier = earlier.as_ref().map_or_else(Clone::clone, |p| p.to_string());
                    self.files.insert(
                        name.to_owned(),
                        Err(format!(
                            "particle {name} is declared twice ({earlier}; {path}), with unsettled precedence"
                        )),
                    );
                }
            }
        }
    }

    pub fn resolve(&self, object: &str) -> io::Result<Particle> {
        let (kind, scale) = self
            .objects
            .get(object)
            .ok_or_else(|| invalid(format!("no pdxparticle {object}")))?
            .as_ref()
            .map_err(|why| invalid(why.clone()))?;
        let path = self
            .files
            .get(kind)
            .ok_or_else(|| {
                invalid(format!(
                    "pdxparticle {object} names missing particle {kind}"
                ))
            })?
            .as_ref()
            .map_err(|why| invalid(format!("pdxparticle {object}: {why}")))?;
        Ok(Particle {
            path: path.clone(),
            name: kind.clone(),
            scale: *scale,
            registration: self.ordinals[object],
        })
    }

    pub fn objects(&self) -> impl Iterator<Item = &str> {
        self.objects.keys().map(String::as_str)
    }
}

fn keyword_values<'a>(
    items: &'a [parser::Item],
    key: &'a str,
) -> impl DoubleEndedIterator<Item = &'a parser::Value> {
    items
        .iter()
        .filter(move |item| item.keyword_is(key))
        .map(|item| &item.value)
}

fn capacity(fields: &[parser::Item]) -> io::Result<usize> {
    let mut total = 0usize;
    for value in all(fields, b"subsystem") {
        let fields = block(value, "particle subsystem")?;
        let hidden = parser::read_bool_field(fields, "hide", false);
        let count = if hidden {
            0
        } else {
            subsystem_capacity(fields)?
        };
        let contribution = capacity(fields)?
            .checked_add(1)
            .and_then(|children| count.checked_mul(children))
            .ok_or_else(|| invalid("particle capacity overflow"))?;
        total = total
            .checked_add(contribution)
            .filter(|value| *value <= i32::MAX as usize)
            .ok_or_else(|| invalid("particle capacity exceeds native int32"))?;
    }
    Ok(total)
}

pub fn subsystem_capacity(fields: &[parser::Item]) -> io::Result<usize> {
    let value = text(
        require(fields, "max_amount", "particle capacity")?,
        "max_amount",
    )?;
    let value = crt::scan_i32(value.as_bytes())
        .stored()
        .ok_or_else(|| invalid("particle max_amount requires int32"))?;
    usize::try_from(value).map_err(|_| invalid("negative particle max_amount"))
}
