use content_reader_layers::{ResolveOptions, ResolvedLayers};
use content_reader_gui::flags::FlagSet;
use content_reader_image::Rgba8Image;
use replay_identity::Identity;
use std::io;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
};

pub(crate) struct BackgroundPriority;

impl BackgroundPriority {
    pub(crate) fn enter() -> io::Result<Self> {
        if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self)
    }
}

impl Drop for BackgroundPriority {
    fn drop(&mut self) {
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
        }
    }
}

const MAX_FLAG_EDGE: u32 = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlagImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub fn flag_keys(player: &serde_json::Value) -> Option<Vec<String>> {
    let text = |key: &str| player[key].as_str();
    text("tag")?;
    let keys = replay_country_names::country_names::flag_keys(
        text("original"),
        text("cosmetic")?,
        Some(text("group")?),
    );
    (!keys.is_empty()).then_some(keys)
}

fn safe_flag_key(key: &str) -> bool {
    key.split('/').all(|part| {
        !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', '\0', ':'])
    })
}

pub(crate) struct FlagContent {
    layers: ResolvedLayers,
    cell: [u32; 2],
}

impl FlagContent {
    pub fn load(identity: &Identity, options: &ResolveOptions) -> io::Result<Self> {
        let content = content_reader_layers::resolve(identity, options)?.exact()?;
        let defines = content_reader_defines::defines::read(&content.layers)?;
        Ok(Self {
            cell: FlagSet::Normal.cell(&defines)?,
            layers: content.layers,
        })
    }

    pub fn installed(game_dir: std::path::PathBuf, user_dir: std::path::PathBuf) -> io::Result<Self> {
        let options = content_reader_layers::content::GatherOptions {
            game_dir,
            user_dir,
            cache_dir: replay_settings::recorder_settings::content_cache_directory(),
            dlc_order: None,
        };
        let content = content_reader_layers::content::gather_cancellable(&options, std::sync::Arc::default())?;
        let defines = content_reader_defines::defines::read(&content.layers)?;
        Ok(Self {
            cell: FlagSet::Normal.cell(&defines)?,
            layers: content.layers,
        })
    }

    pub fn find(&self, keys: &[String]) -> io::Result<Option<FlagImage>> {
        search(keys, |asset| match self.layers.read_uncovered(asset) {
            Ok(bytes) => Ok(content_reader_gui::flags::decode_checked(&bytes, self.cell).ok()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        })
    }
}

fn search(
    keys: &[String],
    mut read: impl FnMut(&str) -> io::Result<Option<Rgba8Image>>,
) -> io::Result<Option<FlagImage>> {
    for key in keys {
        if !safe_flag_key(key) {
            return Ok(None);
        }
        let asset = format!("{}{key}.tga", FlagSet::Normal.directory());
        if let Some(image) = read(&asset)? {
            return Ok(Some(bounded(&image)));
        }
    }
    Ok(None)
}

fn bounded(image: &Rgba8Image) -> FlagImage {
    let scale = (image.width.max(image.height) as f64 / MAX_FLAG_EDGE as f64).max(1.0);
    let width = ((image.width as f64 / scale).round() as u32).max(1);
    let height = ((image.height as f64 / scale).round() as u32).max(1);
    FlagImage {
        width,
        height,
        pixels: content_reader_image::resample::resample(image, width, height).pixels,
    }
}
