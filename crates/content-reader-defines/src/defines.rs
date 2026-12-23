
use content_reader_layers::content::diagnostics::{self, Diagnostics};
use content_reader_layers::{ResolvedLayers, script_files::ScriptPath};
use std::{io, sync::Arc};

pub use content_reader_define_values::{Defines, GRAPHICS_SECTIONS, fixed5};
pub use content_reader_layers::script_files::{load_order, load_order_paths};

pub(crate) fn is_script_error(error: &io::Error) -> bool {
    content_reader_layers::is_content_error(error)
}

#[derive(Clone)]
struct CachedDefines {
    defines: Defines,
    scripts: Vec<(ScriptPath, [u8; 32])>,
}

#[derive(Default)]
struct UnscopedDefines(std::sync::Mutex<Option<CachedDefines>>);

#[derive(Default)]
pub struct LayerDefines {
    settled: std::sync::OnceLock<(Result<Defines, Arc<io::Error>>, Diagnostics)>,
    reading: std::sync::Mutex<()>,
}

impl LayerDefines {
    fn entry((result, diagnostics): &(Result<Defines, Arc<io::Error>>, Diagnostics)) -> io::Result<&Defines> {
        diagnostics.credit();
        match result {
            Ok(defines) => Ok(defines),
            Err(error) => Err(io::Error::new(error.kind(), Arc::clone(error))),
        }
    }

    pub fn is_settled(&self) -> bool {
        self.settled.get().is_some()
    }

    pub fn read(&self, layers: &ResolvedLayers) -> io::Result<&Defines> {
        if let Some(entry) = self.settled.get() {
            return Self::entry(entry);
        }
        let _guard = self.reading.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = self.settled.get() {
            return Self::entry(entry);
        }
        let (result, diagnostics) = diagnostics::capture(|| read(layers));
        match result {
            Ok(defines) => {
                let entry = self.settled.get_or_init(|| (Ok(defines), diagnostics));
                Self::entry(entry)
            }
            Err(error) if is_script_error(&error) => {
                let entry = self.settled.get_or_init(|| (Err(Arc::new(error)), diagnostics));
                Self::entry(entry)
            }
            Err(error) => {
                diagnostics.credit();
                Err(error)
            }
        }
    }
}

pub fn for_layers(layers: &ResolvedLayers) -> io::Result<Defines> {
    layers.derived::<LayerDefines>().read(layers).cloned()
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Defines> {
    if layers.is_generation_scoped() {
        let build = |layers: &ResolvedLayers| {
            let mut defines = Defines::new()?;
            for path in script_paths(layers)? {
                defines.load(&path.text(), &path.read(layers)?)?;
            }
            defines.seal();
            Ok(defines)
        };
        let defines = if layers.reads_visual_defines() {
            layers.retained_product("defines Lua 5.1", 1, &[], build)?
        } else {
            layers.retained_recorded_product("defines Lua 5.1", 1, &[], build)?
        };
        return Ok(defines.as_ref().clone());
    }
    let target = if layers.reads_visual_defines() {
        layers.clone()
    } else {
        layers.recorded_or_self()?
    };
    let paths = script_paths(&target)?;
    let cache = target.derived::<UnscopedDefines>();
    let cached = cache
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let same_paths = cached.as_ref().is_some_and(|cached| {
        cached.scripts.len() == paths.len()
            && cached
                .scripts
                .iter()
                .zip(&paths)
                .all(|((cached_path, _), path)| cached_path == path)
    });
    let (defines, digests) = if let Some(cached) = cached.filter(|_| same_paths) {
        let mut verified = Vec::with_capacity(paths.len());
        let mut changed_at = None;
        for (index, path) in paths.iter().enumerate() {
            let bytes = path.read(&target)?;
            let digest = bytes.digest();
            if digest != cached.scripts[index].1 {
                changed_at = Some((index, bytes, digest));
                break;
            }
            verified.push((path.clone(), bytes, digest));
        }
        let Some((index, changed_bytes, changed_digest)) = changed_at else {
            return Ok(cached.defines);
        };
        let mut defines = Defines::new()?;
        let mut digests = Vec::with_capacity(paths.len());
        for (path, bytes, digest) in verified {
            defines.load(&path.text(), &bytes)?;
            digests.push((path, digest));
        }
        let changed_path = &paths[index];
        defines.load(&changed_path.text(), &changed_bytes)?;
        digests.push((changed_path.clone(), changed_digest));
        for path in &paths[index + 1..] {
            let bytes = path.read(&target)?;
            defines.load(&path.text(), &bytes)?;
            digests.push((path.clone(), bytes.digest()));
        }
        defines.seal();
        (defines, digests)
    } else {
        let mut defines = Defines::new()?;
        let mut digests = Vec::with_capacity(paths.len());
        for path in paths {
            let bytes = path.read(&target)?;
            defines.load(&path.text(), &bytes)?;
            digests.push((path, bytes.digest()));
        }
        defines.seal();
        (defines, digests)
    };
    let mut guard = cache.0.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(cached) = guard.as_ref()
        && cached.scripts == digests
    {
        return Ok(cached.defines.clone());
    }
    *guard = Some(CachedDefines {
        defines: defines.clone(),
        scripts: digests,
    });
    Ok(defines)
}

pub(crate) fn script_paths(layers: &ResolvedLayers) -> io::Result<Vec<ScriptPath>> {
    let listed = layers.listed_layer_paths(b"common/defines/")?;
    Ok(
        load_order_paths(b"common/defines/", b"lua", listed.iter().map(Vec::as_slice))
            .into_iter()
            .map(ScriptPath::new)
            .collect(),
    )
}

pub fn graphics_for(recorded: &Defines, layers: &ResolvedLayers) -> Defines {
    let Some(stack) = layers.presentation_defines() else {
        return recorded.clone();
    };
    match read(stack).and_then(|shown| recorded.with_graphics_of(&shown)) {
        Ok((graphics, kept)) => {
            for why in kept {
                layers.note_overlay_refusal(format!(
                    "graphics define {why}, from {}",
                    stack.visual_mod_names().join(", ")
                ));
            }
            graphics
        }
        Err(error) => {
            layers.note_overlay_refusal(format!(
                "graphics defines of {} ({error})",
                stack.visual_mod_names().join(", ")
            ));
            recorded.clone()
        }
    }
}
