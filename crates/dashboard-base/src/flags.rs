use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};

use content_reader_gui::flags::FlagSet;
use content_reader_image::Rgba8Image;
use content_reader_layers::content::diagnostics::Once as OnceLock;

use crate::products::artwork::{ArtFile, Searched, art_file};

pub fn safe_flag_key(key: &str) -> bool {
    key.split('/').all(|part| {
        !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', '\0', ':'])
    })
}

#[derive(Debug)]
pub enum FlagSearch {
    Found {
        asset: String,
        set: FlagSet,
        image: Arc<Rgba8Image>,
        origin: crate::products::artwork::ArtOrigin,
    },
    Unresolvable,
    Refused(String),
    Absent(Searched),
}

pub fn flag_cells(layers: &content_reader_layers::ResolvedLayers) -> io::Result<[[u32; 2]; 3]> {
    let recorded = crate::catalogue::defines_for_layers(layers)?;
    let graphics = recorded.graphics_for(layers);
    layers.graphics_define("flag cells", &graphics, &recorded, |defines| {
        Ok::<_, io::Error>([
            FlagSet::Normal.cell(defines)?,
            FlagSet::Medium.cell(defines)?,
            FlagSet::Small.cell(defines)?,
        ])
    })
}

#[derive(Clone)]
enum FlagFile {
    Missing(Searched),
    Unresolvable(String),
    Refused(content_reader_gui::flags::DecodeFailure),
    Image {
        image: Arc<Rgba8Image>,
        origin: crate::products::artwork::ArtOrigin,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stack {
    Shown,
    Recorded,
}

#[derive(Clone, Default)]
struct Reported {
    refused: BTreeSet<(Stack, usize, String)>,
    substitutions: BTreeSet<String>,
    unresolvable: BTreeSet<String>,
}

#[derive(Default)]
pub struct FlagCache {
    files: Arc<FlagFiles>,
    reported: Reported,
}

impl FlagFiles {
    pub fn probing() -> Self {
        Self {
            probing: true,
            ..Self::default()
        }
    }
}

fn probed() -> Arc<Rgba8Image> {
    static PROBED: std::sync::OnceLock<Arc<Rgba8Image>> = std::sync::OnceLock::new();
    Arc::clone(PROBED.get_or_init(|| {
        Arc::new(Rgba8Image {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        })
    }))
}

impl FlagCache {
    pub fn over(files: Arc<FlagFiles>) -> Self {
        Self {
            files,
            reported: Reported::default(),
        }
    }
}

#[derive(Default)]
pub struct FlagFiles {
    files: Mutex<
        BTreeMap<
            (Stack, usize, String, [u32; 2]),
            (FlagFile, content_reader_layers::content::diagnostics::Diagnostics),
        >,
    >,
    probing: bool,
    recorded: OnceLock<(
        (
            content_reader_layers::ResolvedLayers,
            Result<[[u32; 2]; 3], String>,
        ),
        content_reader_layers::content::diagnostics::Diagnostics,
    )>,
}


fn flag_file(
    files: &FlagFiles,
    stack: Stack,
    layers: &content_reader_layers::ResolvedLayers,
    set_index: usize,
    asset: &str,
    cell: [u32; 2],
) -> io::Result<FlagFile> {
    let key = (stack, set_index, asset.to_owned(), cell);
    if let Some((file, noted)) = lock(&files.files).get(&key) {
        noted.credit();
        return Ok(file.clone());
    }
    let (file, noted) = content_reader_layers::content::diagnostics::observe(|| {
        io::Result::Ok(match art_file(layers, asset.as_bytes())? {
            ArtFile::Unaddressable => FlagFile::Unresolvable(format!("flag {asset} is not a path inside the content")),
            ArtFile::Unmounted { layer, reason } => {
                let origin =
                    crate::products::artwork::ArtOrigin::from_layer(&layers.layers[layer]);
                FlagFile::Unresolvable(format!(
                    "{} is not mounted ({reason}); flag {asset} cannot be resolved without risking a substitute",
                    origin.display_name()
                ))
            }
            ArtFile::Missing(searched) => FlagFile::Missing(searched),
            ArtFile::Mounted { layer, bytes, .. } => {
                let origin =
                    crate::products::artwork::ArtOrigin::from_layer(&layers.layers[layer]);
                match content_reader_gui::flags::decode_checked(&bytes, cell) {
                    Ok(_) if files.probing => FlagFile::Image {
                        image: probed(),
                        origin,
                    },
                    Ok(image) => FlagFile::Image {
                        image: Arc::new(image),
                        origin,
                    },
                    Err(reason) => FlagFile::Refused(reason),
                }
            }
        })
    });
    let file = file?;
    lock(&files.files).insert(key, (file.clone(), noted));
    Ok(file)
}

fn unreadable(asset: &str, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("flag file {asset} could not be read: {error}"),
    )
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

pub fn find_flag(
    layers: &content_reader_layers::ResolvedLayers,
    sets: &[FlagSet],
    cells: &[[u32; 2]; 3],
    candidates: &[String],
    cache: &mut FlagCache,
) -> io::Result<(FlagSearch, Vec<dashboard_core::findings::Finding>)> {
    let FlagCache { files, reported } = cache;
    let files = &**files;
    let presentation = layers.presentation();
    let plain = |files: &FlagFiles, reported: &mut Reported| {
        let Ok(found) = ladder(
            Stack::Shown,
            presentation,
            None,
            sets,
            cells,
            candidates,
            files,
            reported,
        )?
        else {
            unreachable!("only the visual mods' search breaks");
        };
        io::Result::Ok(found)
    };
    if !presentation.shows_visual_mods() {
        return plain(files, reported);
    }
    let ((recorded, recorded_cells), noted) = files.recorded.get_or_init(|| {
        content_reader_layers::content::diagnostics::observe(|| {
            let recorded = layers.recorded_only();
            let cells = flag_cells(&recorded).map_err(|error| error.to_string());
            (recorded, cells)
        })
    });
    noted.credit();
    let Ok(recorded_cells) = recorded_cells.as_ref() else {
        return plain(files, reported);
    };
    let mut shown = reported.clone();
    match ladder(
        Stack::Shown,
        presentation,
        Some((recorded, recorded_cells)),
        sets,
        cells,
        candidates,
        files,
        &mut shown,
    )? {
        Ok(found) => {
            *reported = shown;
            Ok(found)
        }
        Err(Broken { asset, why }) => {
            let Ok(found) = ladder(
                Stack::Recorded,
                recorded,
                None,
                sets,
                recorded_cells,
                candidates,
                files,
                reported,
            )?
            else {
                unreachable!("only the visual mods' search breaks");
            };
            if matches!(found.0, FlagSearch::Found { .. }) {
                layers.note_overlay_refusal(format!("flag {asset} ({why})"));
            }
            Ok(found)
        }
    }
}

struct Broken {
    asset: String,
    why: String,
}

fn ladder(
    stack: Stack,
    layers: &content_reader_layers::ResolvedLayers,
    recorded: Option<(&content_reader_layers::ResolvedLayers, &[[u32; 2]; 3])>,
    sets: &[FlagSet],
    cells: &[[u32; 2]; 3],
    candidates: &[String],
    files: &FlagFiles,
    reported: &mut Reported,
) -> io::Result<Result<(FlagSearch, Vec<dashboard_core::findings::Finding>), Broken>> {
    use dashboard_core::findings::{Finding, Kind};
    let mut findings = Vec::new();
    let mut searched = None;
    let mut decoder_refused = None;
    for &set in sets {
        let set_index = match set {
            FlagSet::Normal => 0,
            FlagSet::Medium => 1,
            FlagSet::Small => 2,
        };
        let cell = cells[set_index];
        for key in candidates {
            if !safe_flag_key(key) {
                if reported.unresolvable.insert(key.clone()) {
                    findings.push(Finding::new(Kind::Refused, key,
                        format!("flag name {key:?} cannot be resolved inside the flag folder, so the country's flag is unavailable")));
                }
                return Ok(Ok((FlagSearch::Unresolvable, findings)));
            }
            let asset = format!("{}{key}.tga", set.directory());
            let read = flag_file(files, stack, layers, set_index, &asset, cell);
            if let Some((recorded, recorded_cells)) = recorded
                && !matches!(read, Ok(FlagFile::Image { .. }))
            {
                let breaks = match &read {
                    Ok(FlagFile::Refused(_)) if layers.supplied_by_visual_mod(&asset) => true,
                    Err(_) => true,
                    _ => matches!(
                        flag_file(
                            files,
                            Stack::Recorded,
                            recorded,
                            set_index,
                            &asset,
                            recorded_cells[set_index],
                        ),
                        Ok(FlagFile::Image { .. })
                    ),
                };
                if breaks {
                    let why = match &read {
                        Ok(FlagFile::Refused(reason)) => format!("{reason:?}"),
                        Err(error) => error.to_string(),
                        _ => "the visual mods give no such file".to_owned(),
                    };
                    return Ok(Err(Broken { asset, why }));
                }
            }
            match read.map_err(|error| unreadable(&asset, error))? {
                FlagFile::Missing(miss) => searched = Some(miss),
                FlagFile::Unresolvable(why) => {
                    let mut finding = Finding::new(Kind::Refused, key, why);
                    finding.file = Some(asset);
                    findings.push(finding);
                    return Ok(Ok((FlagSearch::Unresolvable, findings)));
                }
                FlagFile::Refused(reason) => {
                    let message = match reason {
                        content_reader_gui::flags::DecodeFailure::EngineRefused => format!(
                            "flag decoder refused {asset} at cell {}x{}; this file was skipped",
                            cell[0], cell[1]
                        ),
                        content_reader_gui::flags::DecodeFailure::Truncated => format!(
                            "flag decoder cannot safely read {asset} at cell {}x{}; this reader refuses this input but the game does not check read status",
                            cell[0], cell[1]
                        ),
                    };
                    decoder_refused.get_or_insert_with(|| message.clone());
                    if !reported.refused.insert((stack, set_index, asset.clone())) {
                        continue;
                    }
                    let mut finding = Finding::new(
                        match reason {
                            content_reader_gui::flags::DecodeFailure::EngineRefused => Kind::Content,
                            content_reader_gui::flags::DecodeFailure::Truncated => Kind::Refused,
                        },
                        key,
                        message,
                    );
                    finding.file = Some(asset.clone());
                    findings.push(finding);
                }
                FlagFile::Image { image, origin } => {
                    if sets.first() == Some(&FlagSet::Medium)
                        && set == FlagSet::Normal
                        && reported.substitutions.insert(asset.clone())
                    {
                        let mut finding = Finding::new(
                            Kind::Fallback,
                            key,
                            format!(
                                "medium flag is missing or undecodable; normal flag {asset} is shown"
                            ),
                        );
                        finding.file = Some(asset.clone());
                        findings.push(finding);
                    }
                    return Ok(Ok((FlagSearch::Found { asset, set, image, origin }, findings)));
                }
            }
        }
    }
    findings.push(Finding::new(
        Kind::Fallback,
        candidates.first().cloned().unwrap_or_default(),
        "no decodable flag in the requested sets; flag artwork is unavailable",
    ));
    let search = match (decoder_refused, searched) {
        (Some(refused), _) => FlagSearch::Refused(refused),
        (None, Some(searched)) => FlagSearch::Absent(searched),
        (None, None) => FlagSearch::Unresolvable,
    };
    Ok(Ok((search, findings)))
}


pub fn bounded(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let scale = (width.max(height) as f64 / edge as f64).max(1.0);
    (
        (width as f64 / scale).round().max(1.0) as u32,
        (height as f64 / scale).round().max(1.0) as u32,
    )
}

const UNAVAILABLE: &str = "flag artwork unavailable in the recorded content";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub fallback: Option<String>,
}

impl Image {
    pub fn sized(self, [width, height]: [u32; 2]) -> Self {
        if (self.width, self.height) == (width, height) {
            return self;
        }
        let image = content_reader_image::resample::resample(&Rgba8Image { width: self.width, height: self.height, pixels: self.rgba }, width.max(1), height.max(1));
        Self { width: image.width, height: image.height, rgba: image.pixels, ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    pub reason: String,
    pub retry: bool,
}

impl Unavailable {
    pub fn new(reason: impl Into<String>) -> Self {
        Self { reason: reason.into(), retry: false }
    }

    pub fn passing(reason: impl Into<String>) -> Self {
        Self { reason: reason.into(), retry: true }
    }
}

pub struct Flags {
    layers: content_reader_layers::ResolvedLayers,
    cells: [[u32; 2]; 3],
    files: Arc<FlagFiles>,
}

impl Flags {
    pub fn read(content: &content_reader_layers::content::ResolvedContent) -> io::Result<Self> {
        let layers = content.layers.recorded_only();
        let cells = flag_cells(&layers)?;
        Ok(Self::of(layers, cells))
    }

    pub fn of(layers: content_reader_layers::ResolvedLayers, cells: [[u32; 2]; 3]) -> Self {
        Self { layers, cells, files: Arc::new(FlagFiles::default()) }
    }

    pub fn load(&self, key: &str, [width, height]: [u32; 2]) -> Result<Image, Unavailable> {
        let (asset, set, image) = self.find(key, &[FlagSet::Normal, FlagSet::Medium, FlagSet::Small])?;
        let fallback = (set != FlagSet::Normal).then(|| format!("no decodable normal-size flag for {key}; {asset} is resampled instead"));
        let image = content_reader_image::resample::resample(&*image, width.max(1), height.max(1));
        Ok(Image { name: asset, width: image.width, height: image.height, rgba: image.pixels, fallback })
    }

    pub fn load_in(&self, key: &str, sets: &[FlagSet]) -> Result<Image, Unavailable> {
        let (asset, _, image) = self.find(key, sets)?;
        let image = Arc::unwrap_or_clone(image);
        Ok(Image { name: asset, width: image.width, height: image.height, rgba: image.pixels, fallback: None })
    }

    fn find(&self, key: &str, sets: &[FlagSet]) -> Result<(String, FlagSet, Arc<Rgba8Image>), Unavailable> {
        let unavailable = Unavailable::new;
        let chain = dashboard_text::flag_choices::Chain::from_art_key(key).ok_or_else(|| unavailable(format!("{key:?} names no recorded flag chain")))?;
        let (found, findings) = find_flag(&self.layers, sets, &self.cells, &chain.candidates, &mut FlagCache::over(Arc::clone(&self.files))).map_err(|error| unavailable(error.to_string()))?;
        let refused = findings.into_iter().filter(|finding| finding.kind == dashboard_core::findings::Kind::Refused).map(|finding| finding.message).collect::<Vec<_>>().join("; ");
        let why = |fallback: String| if refused.is_empty() { fallback } else { refused.clone() };
        match found {
            FlagSearch::Found { asset, set, image, .. } => Ok((asset, set, image)),
            FlagSearch::Refused(decoder) => Err(unavailable(why(decoder))),
            FlagSearch::Unresolvable | FlagSearch::Absent(_) => Err(unavailable(why(UNAVAILABLE.to_owned()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Flags;

    const RED: [u8; 22] = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 32, 0x28, 30, 20, 10, 255];
    const BLUE: [u8; 22] = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 32, 0x28, 200, 100, 50, 255];

    #[test]
    fn a_flag_loads_through_its_recorded_chain_from_the_content_folder() {
        let files = [("gfx/flags/ZZA.tga", RED.to_vec()), ("gfx/flags/small/ZZA.tga", BLUE.to_vec()), ("gfx/flags/medium/ZZA.tga", BLUE.to_vec()), ("gfx/flags/medium/ZZC.tga", BLUE.to_vec())];
        let (catalogue, _folders) = crate::catalogue::texture_tests::texture_catalogue(&[], &files);
        let flags = Flags::of(catalogue.content.layers.clone(), [[1, 1]; 3]);
        let image = flags.load("flag-chain/1/ZZA_red;ZZA", [20, 13]).expect("the chain's second key has a file");
        assert_eq!((image.name.as_str(), image.width, image.height), ("gfx/flags/ZZA.tga", 20, 13), "the normal flag, at exactly the asked size");
        assert!(image.rgba.chunks_exact(4).all(|pixel| pixel == [10, 20, 30, 255]), "the file's one pixel, as RGBA, fills the asked size");
        assert_eq!(image.fallback, None);
        let small = flags.load("flag-chain/1/ZZA", [10, 7]).expect("the normal set has the file");
        assert_eq!((small.name.as_str(), small.width, small.height), ("gfx/flags/ZZA.tga", 10, 7), "a small request still reads the normal set, not the small one");
        let medium = flags.load("flag-chain/1/ZZC", [20, 13]).expect("the medium set stands in for a missing normal flag");
        assert_eq!((medium.name.as_str(), medium.width, medium.height), ("gfx/flags/medium/ZZC.tga", 20, 13));
        assert_eq!(&medium.rgba[..4], [50, 100, 200, 255]);
        assert!(medium.fallback.as_deref().is_some_and(|note| note.contains("normal-size") && note.contains("gfx/flags/medium/ZZC.tga")), "{:?}", medium.fallback);
        let missing = flags.load("flag-chain/1/ZZB", [20, 13]).expect_err("no file for this chain");
        assert!(!missing.reason.is_empty(), "a flag that cannot be drawn says why");
        assert!(flags.load("ZZA", [20, 13]).expect_err("not a chain").reason.contains("no recorded flag chain"));
    }

    #[test]
    fn a_flag_loads_in_the_set_it_is_asked_for_at_that_set_s_own_size() {
        use content_reader_gui::flags::FlagSet;
        let wide: [u8; 26] = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 32, 0x28, 30, 20, 10, 255, 60, 50, 40, 255];
        let (catalogue, _folders) = crate::catalogue::texture_tests::texture_catalogue(&[], &[("gfx/flags/ZZA.tga", wide.to_vec())]);
        let flags = Flags::of(catalogue.content.layers.clone(), [[2, 1], [1, 1], [1, 1]]);
        let image = flags.load_in("flag-chain/1/ZZA", &[FlagSet::Normal]).expect("the normal set has the file");
        assert_eq!((image.name.as_str(), image.width, image.height), ("gfx/flags/ZZA.tga", 2, 1));
        assert_eq!(image.rgba, [10, 20, 30, 255, 40, 50, 60, 255]);
        let small = flags.load_in("flag-chain/1/ZZA", &[FlagSet::Small]).expect_err("the small set has no file");
        assert!(!small.reason.is_empty(), "a set without the file says why");
    }
}
