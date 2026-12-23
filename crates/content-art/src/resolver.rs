use crate::equipment_icon::Icon;
use dashboard_text::catalogue::{self, Catalogue};
use content_reader_gfx::gfx::{SpriteSet, SpriteType};
use content_reader_gui::{
    flags::{DecodeFailure, FlagSet, decode_checked},
    gui::native::{resources, sprites::SpriteKind},
};
use content_reader_image::{Rgba8Image, native::Decode};
use content_reader_layers::{
    LayerRole, ResolvedLayer, ResolvedLayers,
    content::is_strict,
    textures::{NoTexture, texture_candidates, texture_within},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
};

pub(crate) const CURRENT_INSTALL_ART_LABEL: &str = "Artwork from current installation";

pub fn safe_flag_key(key: &str) -> bool {
    key.split('/').all(|part| {
        !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', '\0', ':'])
    })
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ArtOrigin {
    BaseGame,
    Dlc { id: String, name: String },
    Mod { id: String, name: String },
    VisualMod { id: String, name: String },
    Builtin { id: String },
}

impl ArtOrigin {
    pub fn from_layer(layer: &ResolvedLayer) -> Self {
        let name = layer
            .display_name()
            .unwrap_or(layer.id.as_str())
            .to_owned();
        match layer.role {
            LayerRole::Vanilla => Self::BaseGame,
            LayerRole::Dlc => Self::Dlc {
                id: layer.id.clone(),
                name: layer
                    .dlc_name()
                    .ok()
                    .flatten()
                    .unwrap_or(name),
            },
            LayerRole::Mod => Self::Mod {
                id: layer.id.clone(),
                name,
            },
            LayerRole::Visual => Self::VisualMod {
                id: layer.id.clone(),
                name,
            },
            LayerRole::Builtin | LayerRole::AboveMods | LayerRole::UserDirectory => Self::Builtin {
                id: layer.id.clone(),
            },
        }
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::BaseGame => "base game".to_owned(),
            Self::Dlc { name, .. } => format!("DLC {name}"),
            Self::Mod { name, .. } => format!("mod {name}"),
            Self::VisualMod { name, .. } => format!("visual mod {name}"),
            Self::Builtin { id } => format!("built-in layer {id}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtFrame {
    pub frame_index: u32,
    pub frame_count: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    pub texture_width: u32,
    pub texture_height: u32,
    pub output_width: u32,
    pub output_height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtProvenance {
    pub from_current_install: bool,
    pub label: String,
    pub scope_key: String,
}

impl ArtProvenance {
    pub(crate) fn current_install(origin: &ArtOrigin, scope_key: &ArtScopeKey) -> Self {
        Self {
            from_current_install: true,
            label: format!("{CURRENT_INSTALL_ART_LABEL} ({})", origin.display_name()),
            scope_key: scope_key.0.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ArtResolution {
    NoArtExpected,
    Pending,
    Ready {
        #[serde(rename = "assetId")]
        asset_id: String,
        url: String,
        origin: ArtOrigin,
        file: String,
        frame: ArtFrame,
        provenance: ArtProvenance,
    },
    ConfirmedMissing {
        reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<ArtOrigin>,
        #[serde(skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(skip, default = "evidence::relayed_in_reply")]
        searched: Searched,
    },
    Unavailable {
        reason: String,
    },
    Refused {
        reason: String,
        construct: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<ArtOrigin>,
        #[serde(skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    Failed {
        reason: String,
        retryable: bool,
    },
}

mod evidence {
    use content_reader_gfx::gfx::{SpriteSet, SpriteType};
    use content_reader_gui::gui::native::{resources, sprites::SpriteFacts};
    use content_reader_layers::{ResolvedLayers, content::{ArtFileRead, Bytes, sanitize}};
    use serde::{Serialize};
    use std::io;

    #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Searched(());

    impl Serialize for Searched {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_bool(true)
        }
    }

    pub(super) fn relayed_in_reply() -> Searched {
        Searched(())
    }


    pub enum ArtFile {
        Mounted { layer: usize, path: Vec<u8>, bytes: Bytes },
        Unmounted { layer: usize, reason: String },
        Unaddressable,
        Missing(Searched),
    }

    pub fn art_file(stack: &ResolvedLayers, vfs: &[u8]) -> io::Result<ArtFile> {
        if sanitize(vfs).is_none() {
            return Ok(ArtFile::Unaddressable);
        }
        Ok(match stack.read_art_file(vfs)? {
            ArtFileRead::Mounted { layer, path, bytes } => ArtFile::Mounted { layer, path, bytes },
            ArtFileRead::Unmounted { layer, reason } => ArtFile::Unmounted { layer, reason },
            ArtFileRead::Missing => ArtFile::Missing(Searched(())),
        })
    }

    pub(crate) fn sprite_definition<'a>(sprites: &'a SpriteSet, name: &str) -> Result<Result<&'a SpriteType, Searched>, String> {
        Ok(sprites.find(name)?.ok_or(Searched(())))
    }

    pub fn native_sprite<'a>(registry: &'a resources::Registry, name: &str) -> Result<&'a SpriteFacts, Searched> {
        registry.sprite(name.as_bytes()).ok_or(Searched(()))
    }
}

pub use evidence::{ArtFile, Searched, art_file};
pub(crate) use evidence::sprite_definition;

fn unaddressable(file: String, origin: Option<ArtOrigin>) -> ArtResolution {
    ArtResolution::Refused {
        reason: format!("{file:?} is not a path inside the content, so no layer can be searched for it"),
        construct: "unaddressable-art-path".to_owned(),
        origin,
        file: Some(file),
    }
}

impl ArtResolution {
    pub(crate) fn confirmed_missing(searched: Searched, reason: String, origin: Option<ArtOrigin>, file: Option<String>) -> Self {
        Self::ConfirmedMissing { reason, origin, file, searched }
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Ready { url, .. } => Some(url.as_str()),
            _ => None,
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::ConfirmedMissing { reason, .. }
            | Self::Unavailable { reason }
            | Self::Refused { reason, .. }
            | Self::Failed { reason, .. } => Some(reason.as_str()),
            Self::NoArtExpected | Self::Pending | Self::Ready { .. } => None,
        }
    }

    pub fn origin(&self) -> Option<&ArtOrigin> {
        match self {
            Self::Ready { origin, .. } => Some(origin),
            Self::ConfirmedMissing { origin, .. } | Self::Refused { origin, .. } => origin.as_ref(),
            Self::NoArtExpected | Self::Pending | Self::Unavailable { .. } | Self::Failed { .. } => None,
        }
    }


    pub(crate) fn into_io_result(self) -> io::Result<Option<String>> {
        match self {
            Self::NoArtExpected => Ok(None),
            Self::Ready { url, .. } => Ok(Some(url)),
            Self::Pending => Err(dashboard_text::invalid("artwork resolution is pending")),
            Self::ConfirmedMissing { reason, .. } | Self::Unavailable { reason } | Self::Refused { reason, .. } => {
                Err(dashboard_text::invalid(reason))
            }
            Self::Failed { reason, .. } => Err(io::Error::other(reason)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ArtScopeKey(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArtRenderVariant {
    pub max_edge: u32,
    pub decode: Decode,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtTarget {
    NoneExpected,
    Sprite {
        name: String,
        frame: u32,
    },
    TextIcon {
        name: String,
    },
    Texture {
        path: String,
        frames: u32,
        frame: u32,
    },
    Flag {
        candidates: Vec<String>,
        sets: Vec<FlagSetKey>,
        cells: [[u32; 2]; 3],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FlagSetKey {
    Normal,
    Medium,
    Small,
}

impl From<FlagSet> for FlagSetKey {
    fn from(set: FlagSet) -> Self {
        match set {
            FlagSet::Normal => Self::Normal,
            FlagSet::Medium => Self::Medium,
            FlagSet::Small => Self::Small,
        }
    }
}

impl From<FlagSetKey> for FlagSet {
    fn from(set: FlagSetKey) -> Self {
        match set {
            FlagSetKey::Normal => Self::Normal,
            FlagSetKey::Medium => Self::Medium,
            FlagSetKey::Small => Self::Small,
        }
    }
}

pub(crate) fn art_scope_key(layers: &ResolvedLayers, language: &str) -> ArtScopeKey {
    let mut hash = blake3::Hasher::new();
    hash.update(b"battleplan-art-scope/v1");
    hash.update(&layers.art_stack_key());
    hash.update(&(language.len() as u64).to_le_bytes());
    hash.update(language.as_bytes());
    ArtScopeKey(hash.finalize().to_hex().to_string())
}

#[derive(Default)]
struct ResolvedArtCache {
    entries: Mutex<BTreeMap<(ArtScopeKey, ArtTarget, ArtRenderVariant), (ArtResolution, catalogue::OwnRefusals)>>,
}

impl ResolvedArtCache {
    fn get_or_resolve(
        &self,
        key: (ArtScopeKey, ArtTarget, ArtRenderVariant),
        resolve: impl FnOnce() -> ArtResolution,
    ) -> ArtResolution {
        if let Some((cached, noted)) = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key)
            .cloned()
        {
            catalogue::credit(&noted);
            return cached;
        }
        let (result, noted) = catalogue::capture(resolve);
        catalogue::credit(&noted);
        if !matches!(result, ArtResolution::Failed { retryable: true, .. }) {
            self.entries
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(key, (result.clone(), noted));
        }
        result
    }
}

pub fn url_bytes(url: &str) -> Option<Arc<[u8]>> {
    dashboard_text::artwork::url_bytes(url)
}

fn asset_id_from_url(url: &str) -> String {
    url.strip_prefix(dashboard_text::artwork::base())
        .unwrap_or(url)
        .to_owned()
}

fn vfs_path(candidate: &[u8]) -> Vec<u8> {
    candidate
        .split(|byte| *byte == b'/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(&b'/')
}

fn scaled_size(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let scale = (f64::from(width.max(height)) / f64::from(max_edge)).max(1.0);
    (
        (f64::from(width) / scale).round().max(1.0) as u32,
        (f64::from(height) / scale).round().max(1.0) as u32,
    )
}

fn sprite_origin(layers: &ResolvedLayers, sprite: &SpriteType) -> Option<ArtOrigin> {
    if sprite.source_file.is_empty() {
        return None;
    }
    layers
        .layer_index(sprite.source_file.as_bytes())
        .map(|index| ArtOrigin::from_layer(&layers.layers[index]))
}

fn unmounted_refusal(layer: &ResolvedLayer, reason: &str, file: String) -> ArtResolution {
    let origin = ArtOrigin::from_layer(layer);
    ArtResolution::Refused {
        reason: format!(
            "{} is not mounted ({reason}); {file} cannot be resolved without risking a substitute",
            origin.display_name()
        ),
        construct: "unmounted-layer".to_owned(),
        origin: Some(origin),
        file: Some(file),
    }
}

fn classify_no_texture(
    no_texture: NoTexture,
    origin: Option<ArtOrigin>,
    fallback_file: Option<String>,
) -> ArtResolution {
    match no_texture {
        NoTexture::Empty => ArtResolution::Refused {
            reason: "the found texture has no name to decode".to_owned(),
            construct: "texture-without-name".to_owned(),
            origin,
            file: fallback_file,
        },
        NoTexture::NoExtension(name) => ArtResolution::Refused {
            reason: format!(
                "texture {:?} has no extension",
                String::from_utf8_lossy(&name)
            ),
            construct: "texture-without-extension".to_owned(),
            origin,
            file: Some(String::from_utf8_lossy(&name).into_owned()),
        },
        NoTexture::Missing(tried) => ArtResolution::Failed {
            reason: format!("the found texture could not be read again as any of {tried:?}"),
            retryable: true,
        },
        NoTexture::TooLarge { path, bytes } => ArtResolution::Refused {
            reason: format!("texture {path} is {bytes} bytes, past the 16 MiB texture limit"),
            construct: "oversized-texture-file".to_owned(),
            origin,
            file: Some(path),
        },
        NoTexture::Undecodable { path, reason } => ArtResolution::Refused {
            reason: format!("texture {path} cannot be decoded: {reason}"),
            construct: "undecodable-texture".to_owned(),
            origin,
            file: Some(path),
        },
        NoTexture::Unsupported { path, reason } => ArtResolution::Refused {
            reason: format!("texture {path} is in an unsupported form: {reason}"),
            construct: "unsupported-texture-format".to_owned(),
            origin,
            file: Some(path),
        },
        NoTexture::Undefined { path, reason } => ArtResolution::Refused {
            reason: format!("texture {path} has undefined format behaviour: {reason}"),
            construct: "undefined-texture-format".to_owned(),
            origin,
            file: Some(path),
        },
        NoTexture::Device { path, reason } => ArtResolution::Refused {
            reason: format!("texture {path} depends on device limits: {reason}"),
            construct: "device-dependent-texture".to_owned(),
            origin,
            file: Some(path),
        },
        NoTexture::OverBudget { path, reason } => ArtResolution::Refused {
            reason: format!("texture {path} exceeds decode budget: {reason}"),
            construct: "over-budget-texture".to_owned(),
            origin,
            file: Some(path),
        },
    }
}

fn resolve_texture_candidate(
    stack: &ResolvedLayers,
    raw_name: &[u8],
    fallback_origin: Option<ArtOrigin>,
) -> Result<(usize, Vec<u8>, String, content_reader_layers::content::Bytes), Box<ArtResolution>> {
    let name = content_reader_parser::parser::c_string(raw_name);
    if name.is_empty() {
        return Err(Box::new(ArtResolution::Refused {
            reason: "the artwork names no texture, so no layer can be searched for it".to_owned(),
            construct: "texture-without-name".to_owned(),
            origin: fallback_origin,
            file: None,
        }));
    }
    let candidates = texture_candidates(name);
    if candidates.is_empty() {
        let text = String::from_utf8_lossy(name).into_owned();
        return Err(Box::new(ArtResolution::Refused {
            reason: format!("texture {text:?} has no extension"),
            construct: "texture-without-extension".to_owned(),
            origin: fallback_origin,
            file: Some(text),
        }));
    }
    let mut tried = Vec::with_capacity(candidates.len());
    let mut searched = None;
    for candidate in &candidates {
        let vfs = vfs_path(candidate);
        let display_path = String::from_utf8_lossy(&vfs).into_owned();
        tried.push(display_path.clone());
        match art_file(stack, &vfs) {
            Ok(ArtFile::Mounted { layer, path, bytes }) => {
                let winning = String::from_utf8_lossy(&path).into_owned();
                return Ok((layer, vfs, winning, bytes));
            }
            Ok(ArtFile::Unmounted { layer, reason }) => {
                return Err(Box::new(unmounted_refusal(&stack.layers[layer], &reason, display_path)));
            }
            Ok(ArtFile::Unaddressable) => return Err(Box::new(unaddressable(display_path, fallback_origin))),
            Ok(ArtFile::Missing(miss)) => searched = Some(miss),
            Err(error) => {
                return Err(Box::new(ArtResolution::Failed {
                    reason: format!("{display_path}: {error}"),
                    retryable: true,
                }));
            }
        }
    }
    let Some(searched) = searched else {
        unreachable!("texture_candidates gave at least one candidate");
    };
    Err(Box::new(ArtResolution::confirmed_missing(
        searched,
        format!("no layer holds any of {tried:?}"),
        fallback_origin,
        tried.into_iter().next(),
    )))
}

fn decode_texture_checked(
    raw_name: &[u8],
    decode: Decode,
    origin: ArtOrigin,
    winning_candidate: &[u8],
    winning_bytes: &content_reader_layers::content::Bytes,
    display_file: &str,
) -> Result<content_reader_layers::textures::Texture, Box<ArtResolution>> {
    let read = |path: &[u8]| {
        if path == winning_candidate {
            Ok(winning_bytes.clone())
        } else {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    };
    let decoded = match texture_within(raw_name, &read, decode, None) {
        Ok(decoded) => decoded,
        Err(error) => {
            return Err(Box::new(ArtResolution::Failed {
                reason: format!("{display_file}: {error}"),
                retryable: true,
            }));
        }
    };
    let texture = match decoded {
        Ok(texture) => texture,
        Err(no_texture) => {
            return Err(Box::new(classify_no_texture(
                no_texture,
                Some(origin),
                Some(display_file.to_owned()),
            )));
        }
    };
    if texture.image.faces != 1 {
        return Err(Box::new(ArtResolution::Refused {
            reason: format!("texture {display_file} is a cube map, not a 2D UI texture"),
            construct: "cube-map-ui-texture".to_owned(),
            origin: Some(origin),
            file: Some(display_file.to_owned()),
        }));
    }
    Ok(texture)
}

fn resolve_sprite_in_stack(
    layers: &ResolvedLayers,
    stack: &ResolvedLayers,
    sprite: &SpriteType,
    frame: u32,
    variant: ArtRenderVariant,
    scope_key: &ArtScopeKey,
) -> ArtResolution {
    let declared_origin = sprite_origin(stack, sprite);
    let plain = match &sprite.facts.kind {
        SpriteKind::Plain(plain) | SpriteKind::FrameAnimated { plain, .. } => plain,
        other => {
            return ArtResolution::Refused {
                reason: format!(
                    "sprite {}: {} needs native sprite rendering",
                    sprite.name,
                    other.keyword()
                ),
                construct: other.keyword().to_owned(),
                origin: declared_origin,
                file: sprite.texture.clone(),
            };
        }
    };
    if plain.frames <= 0 || variant.max_edge == 0 {
        return ArtResolution::Refused {
            reason: format!(
                "sprite {} has invalid frame count {} or target edge {}",
                sprite.name, plain.frames, variant.max_edge
            ),
            construct: "invalid-sprite-frames".to_owned(),
            origin: declared_origin,
            file: sprite.texture.clone(),
        };
    }
    let (winning_layer, winning_path, display_file, winning_bytes) =
        match resolve_texture_candidate(stack, &plain.texture, declared_origin) {
            Ok(found) => found,
            Err(resolution) => return *resolution,
        };
    let origin = ArtOrigin::from_layer(&stack.layers[winning_layer]);
    let texture = match decode_texture_checked(
        &plain.texture,
        variant.decode,
        origin.clone(),
        &winning_path,
        &winning_bytes,
        &display_file,
    ) {
        Ok(texture) => texture,
        Err(resolution) => return *resolution,
    };
    let extent = resources::frame_extent(plain, [texture.width, texture.height]);
    if extent.iter().any(|edge| *edge <= 0) {
        return ArtResolution::Refused {
            reason: format!(
                "sprite {} frame {frame} has no pixels ({}x{} across {} frames)",
                sprite.name, texture.width, texture.height, plain.frames
            ),
            construct: "empty-sprite-frame".to_owned(),
            origin: Some(origin),
            file: Some(display_file),
        };
    }
    let frame_width = extent[0] as u32;
    let frame_height = extent[1] as u32;
    let (output_width, output_height) = scaled_size(frame_width, frame_height, variant.max_edge);
    let (rendered, fallbacks) = content_reader_layers::content::observe_overlay_refusals(|| {
        catalogue::sprite_frame_png(layers, sprite, variant.decode, frame, variant.max_edge)
    });
    if let Some(fallback) = fallbacks.into_iter().next() {
        return ArtResolution::Refused {
            reason: format!(
                "sprite {} drew only without the visual mods its texture came from: {fallback}",
                sprite.name
            ),
            construct: "sprite-render".to_owned(),
            origin: Some(origin),
            file: Some(display_file),
        };
    }
    match rendered {
        Ok(url) => {
            let asset_id = asset_id_from_url(&url);
            let provenance = ArtProvenance::current_install(&origin, scope_key);
            ArtResolution::Ready {
                asset_id,
                url,
                origin,
                file: display_file,
                frame: ArtFrame {
                    frame_index: frame,
                    frame_count: plain.frames as u32,
                    frame_width,
                    frame_height,
                    texture_width: texture.width,
                    texture_height: texture.height,
                    output_width,
                    output_height,
                },
                provenance,
            }
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => ArtResolution::Refused {
            reason: error.to_string(),
            construct: "sprite-render".to_owned(),
            origin: Some(origin),
            file: Some(display_file),
        },
        Err(error) => ArtResolution::Failed {
            reason: error.to_string(),
            retryable: true,
        },
    }
}

fn resolve_texture_in_stack(
    stack: &ResolvedLayers,
    path: &str,
    frames: u32,
    frame: u32,
    variant: ArtRenderVariant,
    scope_key: &ArtScopeKey,
) -> ArtResolution {
    if frames == 0 || frame >= frames || variant.max_edge == 0 {
        return ArtResolution::Refused {
            reason: format!(
                "texture {path}: invalid frame {frame} for {frames} frames at edge {}",
                variant.max_edge
            ),
            construct: "invalid-texture-frames".to_owned(),
            origin: None,
            file: Some(path.to_owned()),
        };
    }
    let (winning_layer, winning_path, display_file, winning_bytes) =
        match resolve_texture_candidate(stack, path.as_bytes(), None) {
            Ok(found) => found,
            Err(resolution) => return *resolution,
        };
    let origin = ArtOrigin::from_layer(&stack.layers[winning_layer]);
    let texture = match decode_texture_checked(
        path.as_bytes(),
        variant.decode,
        origin.clone(),
        &winning_path,
        &winning_bytes,
        &display_file,
    ) {
        Ok(texture) => texture,
        Err(resolution) => return *resolution,
    };
    let texture_width = texture.width;
    let texture_height = texture.height;
    let image = match content_reader_image::rgba::dds_base(texture.image) {
        Ok(image) => image,
        Err(error) => {
            return ArtResolution::Refused {
                reason: format!("texture {display_file}: {error}"),
                construct: "texture-rgba-expansion".to_owned(),
                origin: Some(origin),
                file: Some(display_file),
            };
        }
    };
    let frame_width = texture_width / frames;
    let frame_height = texture_height;
    if frame_width == 0 || frame_height == 0 {
        return ArtResolution::Refused {
            reason: format!(
                "texture {display_file} has no pixels per frame ({texture_width}x{texture_height} / {frames})"
            ),
            construct: "empty-texture-frame".to_owned(),
            origin: Some(origin),
            file: Some(display_file),
        };
    }
    let (output_width, output_height) = scaled_size(frame_width, frame_height, variant.max_edge);
    let rendered = catalogue::image_frame_png(&image, frames, frame, variant.max_edge);
    drop(image);
    match rendered {
        Ok(url) => {
            let asset_id = asset_id_from_url(&url);
            let provenance = ArtProvenance::current_install(&origin, scope_key);
            ArtResolution::Ready {
                asset_id,
                url,
                origin,
                file: display_file,
                frame: ArtFrame {
                    frame_index: frame,
                    frame_count: frames,
                    frame_width,
                    frame_height,
                    texture_width,
                    texture_height,
                    output_width,
                    output_height,
                },
                provenance,
            }
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => ArtResolution::Refused {
            reason: error.to_string(),
            construct: "texture-render".to_owned(),
            origin: Some(origin),
            file: Some(display_file),
        },
        Err(error) => ArtResolution::Failed {
            reason: error.to_string(),
            retryable: true,
        },
    }
}

fn atlas_index(set: FlagSet) -> usize {
    match set {
        FlagSet::Normal => 0,
        FlagSet::Medium => 1,
        FlagSet::Small => 2,
    }
}

fn resize_flag(image: &Rgba8Image, max_edge: u32) -> Rgba8Image {
    let (width, height) = scaled_size(image.width, image.height, max_edge);
    content_reader_image::resample::resample(image, width, height)
}

pub(crate) fn resolve_flag_pixels(
    layers: &ResolvedLayers,
    language: &str,
    sets: &[FlagSet],
    cells: &[[u32; 2]; 3],
    candidates: &[String],
    max_edge: u32,
) -> (ArtResolution, Option<Arc<Rgba8Image>>) {
    if candidates.is_empty() || sets.is_empty() {
        return (ArtResolution::NoArtExpected, None);
    }
    if max_edge == 0 {
        return (
            ArtResolution::Refused {
                reason: "flag max_edge must be positive".to_owned(),
                construct: "invalid-flag-edge".to_owned(),
                origin: None,
                file: None,
            },
            None,
        );
    }
    let scope_key = art_scope_key(layers, language);
    let stack = layers.presentation();
    let mut first_refusal: Option<(String, String, Option<ArtOrigin>, String)> = None;
    let mut searched = None;
    for &set in sets {
        let cell = cells[atlas_index(set)];
        for key in candidates {
            if !safe_flag_key(key) {
                return (
                    ArtResolution::Refused {
                        reason: format!(
                            "flag name {key:?} cannot be resolved inside the flag folder"
                        ),
                        construct: "unsafe-flag-key".to_owned(),
                        origin: None,
                        file: Some(key.clone()),
                    },
                    None,
                );
            }
            let asset = format!("{}{key}.tga", set.directory());
            let (winning_layer, winning_path, bytes) = match art_file(stack, asset.as_bytes()) {
                Ok(ArtFile::Mounted { layer, path, bytes }) => (layer, path, bytes),
                Ok(ArtFile::Unmounted { layer, reason }) => {
                    return (unmounted_refusal(&stack.layers[layer], &reason, asset), None);
                }
                Ok(ArtFile::Unaddressable) => return (unaddressable(asset, None), None),
                Ok(ArtFile::Missing(miss)) => {
                    searched = Some(miss);
                    continue;
                }
                Err(error) => {
                    return (
                        ArtResolution::Failed {
                            reason: format!("flag file {asset}: {error}"),
                            retryable: true,
                        },
                        None,
                    );
                }
            };
            let origin = ArtOrigin::from_layer(&stack.layers[winning_layer]);
            match decode_checked(&bytes, cell) {
                Ok(image) => {
                    let resized = resize_flag(&image, max_edge);
                    let url = match dashboard_text::artwork::png_url(&resized) {
                        Ok(url) => url,
                        Err(error) => {
                            return (
                                ArtResolution::Failed {
                                    reason: format!("flag artwork could not be encoded: {error}"),
                                    retryable: true,
                                },
                                None,
                            );
                        }
                    };
                    let asset_id = asset_id_from_url(&url);
                    let provenance = ArtProvenance::current_install(&origin, &scope_key);
                    let frame = ArtFrame {
                        frame_index: 0,
                        frame_count: 1,
                        frame_width: image.width,
                        frame_height: image.height,
                        texture_width: image.width,
                        texture_height: image.height,
                        output_width: resized.width,
                        output_height: resized.height,
                    };
                    return (
                        ArtResolution::Ready {
                            asset_id,
                            url,
                            origin,
                            file: String::from_utf8_lossy(&winning_path).into_owned(),
                            frame,
                            provenance,
                        },
                        Some(Arc::new(image)),
                    );
                }
                Err(DecodeFailure::EngineRefused) => {
                    first_refusal.get_or_insert_with(|| {
                        (
                            format!(
                                "flag decoder refused {asset} at cell {}x{}",
                                cell[0], cell[1]
                            ),
                            "flag-tga-header".to_owned(),
                            Some(origin),
                            asset,
                        )
                    });
                }
                Err(DecodeFailure::Truncated) => {
                    first_refusal.get_or_insert_with(|| {
                        (
                            format!(
                                "flag file {asset} is truncated for cell {}x{}",
                                cell[0], cell[1]
                            ),
                            "flag-tga-truncated".to_owned(),
                            Some(origin),
                            asset,
                        )
                    });
                }
            }
        }
    }
    if let Some((reason, construct, origin, file)) = first_refusal {
        return (
            ArtResolution::Refused {
                reason,
                construct,
                origin,
                file: Some(file),
            },
            None,
        );
    }
    let Some(searched) = searched else {
        unreachable!("a flag search over candidates and sets looks up at least one file");
    };
    (
        ArtResolution::confirmed_missing(
            searched,
            format!("no flag artwork found in the mounted content stack for {candidates:?}"),
            None,
            candidates
                .first()
                .map(|key| format!("{}{key}.tga", sets[0].directory())),
        ),
        None,
    )
}


pub(crate) fn resolve_sprite_type_on_layers(
    layers: &ResolvedLayers,
    language: &str,
    sprite: &SpriteType,
    frame: u32,
    variant: ArtRenderVariant,
) -> ArtResolution {
    let scope_key = art_scope_key(layers, language);
    let stack = layers.presentation();
    let result = resolve_sprite_in_stack(layers, stack, sprite, frame, variant, &scope_key);
    if !matches!(result, ArtResolution::Ready { .. })
        && stack.shows_visual_mods()
        && !is_strict()
    {
        let recorded = layers.recorded_only();
        let recorded_sprites = catalogue::recorded_sprites(&recorded);
        if let Ok(sprites) = recorded_sprites.as_ref()
            && let Ok(Some(own)) = sprites.find(&sprite.name)
        {
            let recorded_scope = art_scope_key(&recorded, language);
            let fallback =
                resolve_sprite_in_stack(&recorded, &recorded, own, frame, variant, &recorded_scope);
            if matches!(fallback, ArtResolution::Ready { .. }) {
                if let Some(reason) = result.reason() {
                    layers.note_overlay_refusal(format!("sprite {} ({reason})", sprite.name));
                }
                return fallback;
            }
        }
    }
    result
}

pub fn resolve_sprite_type(
    catalogue: &Catalogue,
    sprite: &SpriteType,
    frame: u32,
    max_edge: u32,
) -> ArtResolution {
    let decode = match catalogue.gui_decode.as_ref() {
        Ok(decode) => *decode,
        Err(why) => {
            return ArtResolution::Refused {
                reason: why.clone(),
                construct: "texture-decode-settings".to_owned(),
                origin: sprite_origin(catalogue.content.layers.presentation(), sprite),
                file: sprite.texture.clone(),
            };
        }
    };
    resolve_sprite_type_on_layers(
        &catalogue.content.layers,
        &catalogue.recorded_language,
        sprite,
        frame,
        ArtRenderVariant { max_edge, decode },
    )
}

pub fn resolve_sprite(
    catalogue: &Catalogue,
    name: &str,
    frame: u32,
    max_edge: u32,
) -> ArtResolution {
    let decode = match catalogue.gui_decode.as_ref() {
        Ok(decode) => *decode,
        Err(why) => {
            return ArtResolution::Refused {
                reason: why.clone(),
                construct: "texture-decode-settings".to_owned(),
                origin: None,
                file: None,
            };
        }
    };
    resolve(
        catalogue,
        ArtTarget::Sprite {
            name: name.to_owned(),
            frame,
        },
        ArtRenderVariant { max_edge, decode },
    )
}

pub fn resolve_text_icon(catalogue: &Catalogue, name: &str, max_edge: u32) -> ArtResolution {
    let decode = match catalogue.gui_decode.as_ref() {
        Ok(decode) => *decode,
        Err(why) => {
            return ArtResolution::Refused {
                reason: why.clone(),
                construct: "texture-decode-settings".to_owned(),
                origin: None,
                file: None,
            };
        }
    };
    resolve(
        catalogue,
        ArtTarget::TextIcon {
            name: name.to_owned(),
        },
        ArtRenderVariant { max_edge, decode },
    )
}

pub(crate) fn resolve_texture(
    catalogue: &Catalogue,
    path: &str,
    frames: u32,
    frame: u32,
    max_edge: u32,
) -> ArtResolution {
    let decode = match catalogue.gui_decode.as_ref() {
        Ok(decode) => *decode,
        Err(why) => {
            return ArtResolution::Refused {
                reason: why.clone(),
                construct: "texture-decode-settings".to_owned(),
                origin: None,
                file: Some(path.to_owned()),
            };
        }
    };
    resolve(
        catalogue,
        ArtTarget::Texture {
            path: path.to_owned(),
            frames,
            frame,
        },
        ArtRenderVariant { max_edge, decode },
    )
}


pub fn resolve_equipment_icon(catalogue: &Catalogue, icon: &Icon, max_edge: u32) -> ArtResolution {
    match icon {
        Icon::Sprite(name) => resolve_sprite(catalogue, name, 0, max_edge),
        Icon::Path(path) => resolve_texture(catalogue, path, 1, 0, max_edge),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeIconResolution {
    Ready {
        icon: Icon,
        origin: ArtOrigin,
        file: String,
        provenance: ArtProvenance,
    },
    ConfirmedMissing {
        reason: String,
        origin: Option<ArtOrigin>,
        file: Option<String>,
        searched: Searched,
    },
    Refused {
        reason: String,
        construct: String,
        origin: Option<ArtOrigin>,
        file: Option<String>,
    },
    Failed {
        reason: String,
        retryable: bool,
    },
}

fn native_from_error(resolution: ArtResolution) -> NativeIconResolution {
    match resolution {
        ArtResolution::ConfirmedMissing {
            reason,
            origin,
            file,
            searched,
        } => NativeIconResolution::ConfirmedMissing {
            reason,
            origin,
            file,
            searched,
        },
        ArtResolution::Refused {
            reason,
            construct,
            origin,
            file,
        } => NativeIconResolution::Refused {
            reason,
            construct,
            origin,
            file,
        },
        ArtResolution::Failed { reason, retryable } => {
            NativeIconResolution::Failed { reason, retryable }
        }
        ArtResolution::NoArtExpected
        | ArtResolution::Pending
        | ArtResolution::Ready { .. }
        | ArtResolution::Unavailable { .. } => NativeIconResolution::Failed {
            reason: "a texture lookup answered without a texture or a reason it has none".to_owned(),
            retryable: false,
        },
    }
}

fn resolve_native_sprite_in_stack(
    stack: &ResolvedLayers,
    registry: &resources::Registry,
    name: &str,
    decode: Decode,
    scope_key: &ArtScopeKey,
) -> NativeIconResolution {
    let sprite = match evidence::native_sprite(registry, name) {
        Ok(sprite) => sprite,
        Err(searched) => {
            return NativeIconResolution::ConfirmedMissing {
                reason: format!("interface/*.gfx declares no sprite {name}"),
                origin: None,
                file: None,
                searched,
            };
        }
    };
    let declared_origin = registry
        .sprite_file(name.as_bytes())
        .filter(|file| !file.is_empty())
        .and_then(|file| stack.layer_index(file.as_bytes()))
        .map(|index| ArtOrigin::from_layer(&stack.layers[index]));
    let raw_texture = match &sprite.kind {
        SpriteKind::Plain(plain) | SpriteKind::FrameAnimated { plain, .. } => &plain.texture,
        other => {
            return NativeIconResolution::Refused {
                reason: format!("sprite {name}: {} cannot be bound as a plain icon", other.keyword()),
                construct: other.keyword().to_owned(),
                origin: declared_origin,
                file: None,
            };
        }
    };
    let (winning_layer, winning_path, display_file, winning_bytes) =
        match resolve_texture_candidate(stack, raw_texture, declared_origin) {
            Ok(found) => found,
            Err(err) => return native_from_error(*err),
        };
    let origin = ArtOrigin::from_layer(&stack.layers[winning_layer]);
    if let Err(err) = decode_texture_checked(
        raw_texture,
        decode,
        origin.clone(),
        &winning_path,
        &winning_bytes,
        &display_file,
    ) {
        return native_from_error(*err);
    }
    let provenance = ArtProvenance::current_install(&origin, scope_key);
    NativeIconResolution::Ready {
        icon: Icon::Sprite(name.to_owned()),
        origin,
        file: display_file,
        provenance,
    }
}

fn resolve_native_texture_in_stack(
    stack: &ResolvedLayers,
    path: &str,
    decode: Decode,
    scope_key: &ArtScopeKey,
) -> NativeIconResolution {
    let (winning_layer, winning_path, display_file, winning_bytes) =
        match resolve_texture_candidate(stack, path.as_bytes(), None) {
            Ok(found) => found,
            Err(err) => return native_from_error(*err),
        };
    let origin = ArtOrigin::from_layer(&stack.layers[winning_layer]);
    if let Err(err) = decode_texture_checked(
        path.as_bytes(),
        decode,
        origin.clone(),
        &winning_path,
        &winning_bytes,
        &display_file,
    ) {
        return native_from_error(*err);
    }
    let provenance = ArtProvenance::current_install(&origin, scope_key);
    NativeIconResolution::Ready {
        icon: Icon::Path(display_file.clone()),
        origin,
        file: display_file,
        provenance,
    }
}

pub fn resolve_native_equipment_icon(
    layers: &ResolvedLayers,
    registry: &resources::Registry,
    recorded_registry: Option<&resources::Registry>,
    language: &str,
    icon: &Icon,
    decode: Decode,
) -> NativeIconResolution {
    let scope_key = art_scope_key(layers, language);
    let stack = layers.presentation();
    let result = match icon {
        Icon::Sprite(name) => {
            resolve_native_sprite_in_stack(stack, registry, name, decode, &scope_key)
        }
        Icon::Path(path) => resolve_native_texture_in_stack(stack, path, decode, &scope_key),
    };
    if !matches!(result, NativeIconResolution::Ready { .. })
        && stack.shows_visual_mods()
        && !is_strict()
    {
        let recorded = layers.recorded_only();
        let recorded_scope = art_scope_key(&recorded, language);
        let fallback = match icon {
            Icon::Sprite(name) => recorded_registry
                .map(|reg| resolve_native_sprite_in_stack(&recorded, reg, name, decode, &recorded_scope)),
            Icon::Path(path) => Some(resolve_native_texture_in_stack(
                &recorded,
                path,
                decode,
                &recorded_scope,
            )),
        };
        if let Some(ok @ NativeIconResolution::Ready { .. }) = fallback {
            return ok;
        }
    }
    result
}

pub fn resolve_portrait_entry(
    catalogue: &Catalogue,
    kind: u32,
    text: &str,
    max_edge: u32,
) -> ArtResolution {
    match kind {
        0 => match sprite_definition(&catalogue.sprites, text) {
            Ok(Ok(_)) => resolve_sprite(catalogue, text, 0, max_edge),
            Err(why) => ArtResolution::Refused {
                reason: why,
                construct: "portrait-sprite".to_owned(),
                origin: None,
                file: None,
            },
            Ok(Err(searched)) => ArtResolution::confirmed_missing(
                searched,
                format!("Content has no sprite {text}; the game generates this portrait."),
                None,
                None,
            ),
        },
        1 => {
            let normalized = text
                .split(['/', '\\'])
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("/");
            resolve_texture(catalogue, &normalized, 1, 0, max_edge)
        }
        other => ArtResolution::Refused {
            reason: format!("Portrait kind {other} is not supported."),
            construct: format!("portrait-kind-{other}"),
            origin: None,
            file: None,
        },
    }
}

fn text_icon_in(
    layers: &ResolvedLayers,
    sprites: &SpriteSet,
    language: &str,
    name: &str,
    variant: ArtRenderVariant,
) -> ArtResolution {
    let refused = |reason: String| ArtResolution::Refused {
        reason,
        construct: "text-icon".to_owned(),
        origin: None,
        file: None,
    };
    let stem = name.split_once('|').map_or(name, |(stem, _)| stem);
    let Ok(frame) = u32::try_from(content_reader_localisation::localisation::icon_lookup(name).1.unwrap_or(0)) else {
        return refused(format!("Text icon {name} names no frame"));
    };
    let prefixed = format!("GFX_{stem}");
    let sprite = match sprite_definition(sprites, &prefixed) {
        Ok(Ok(sprite)) => sprite,
        Ok(Err(_)) => match sprite_definition(sprites, stem) {
            Ok(Ok(sprite)) => sprite,
            Ok(Err(searched)) => {
                return ArtResolution::confirmed_missing(
                    searched,
                    format!("interface/*.gfx declares neither {prefixed} nor {stem}"),
                    None,
                    None,
                );
            }
            Err(why) => return refused(why),
        },
        Err(why) => return refused(why),
    };
    resolve_sprite_type_on_layers(layers, language, sprite, frame, variant)
}

pub fn resolve(
    catalogue: &Catalogue,
    target: ArtTarget,
    variant: ArtRenderVariant,
) -> ArtResolution {
    let layers = &catalogue.content.layers;
    let language = &catalogue.recorded_language;
    resolve_with_sprites(layers, &catalogue.sprites, language, target, variant)
}

pub(crate) fn resolve_with_sprites(
    layers: &ResolvedLayers,
    sprites: &SpriteSet,
    language: &str,
    target: ArtTarget,
    variant: ArtRenderVariant,
) -> ArtResolution {
    let scope_key = art_scope_key(layers, language);
    let cache = layers.presentation().derived::<ResolvedArtCache>();
    cache.get_or_resolve((scope_key.clone(), target.clone(), variant), || {
        match &target {
            ArtTarget::NoneExpected => ArtResolution::NoArtExpected,
            ArtTarget::Sprite { name, frame } => match sprite_definition(sprites, name) {
                Ok(Ok(sprite)) => {
                    resolve_sprite_type_on_layers(layers, language, sprite, *frame, variant)
                }
                Ok(Err(searched)) => ArtResolution::confirmed_missing(
                    searched,
                    format!("interface/*.gfx declares no sprite {name}"),
                    None,
                    None,
                ),
                Err(why) => ArtResolution::Refused {
                    reason: why,
                    construct: "sprite-definition".to_owned(),
                    origin: None,
                    file: None,
                },
            },
            ArtTarget::TextIcon { name } => text_icon_in(layers, sprites, language, name, variant),
            ArtTarget::Texture {
                path,
                frames,
                frame,
            } => {
                let stack = layers.presentation();
                let result =
                    resolve_texture_in_stack(stack, path, *frames, *frame, variant, &scope_key);
                if !matches!(result, ArtResolution::Ready { .. })
                    && stack.shows_visual_mods()
                    && !is_strict()
                {
                    let recorded = layers.recorded_only();
                    let recorded_scope = art_scope_key(&recorded, language);
                    let fallback = resolve_texture_in_stack(
                        &recorded,
                        path,
                        *frames,
                        *frame,
                        variant,
                        &recorded_scope,
                    );
                    if matches!(fallback, ArtResolution::Ready { .. }) {
                        if let Some(reason) = result.reason() {
                            layers.note_overlay_refusal(format!("texture {path} ({reason})"));
                        }
                        return fallback;
                    }
                }
                result
            }
            ArtTarget::Flag {
                candidates,
                sets,
                cells,
            } => {
                let flag_sets: Vec<FlagSet> = sets.iter().copied().map(FlagSet::from).collect();
                resolve_flag_pixels(
                    layers,
                    language,
                    &flag_sets,
                    cells,
                    candidates,
                    variant.max_edge,
                )
                .0
            }
        }
    })
}
