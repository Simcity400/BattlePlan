
use std::{cell::RefCell, collections::BTreeMap, collections::BTreeSet, io, sync::Arc};

use content_reader_layers::ResolvedLayers;
use content_reader_gui::pdxshader;
use content_reader_image::native::Decode;

pub fn globals(map: [u32; 2], decode: Decode) -> Vec<String> {
    shader_pipeline::library::globals(map, decode)
}

pub fn library(
    layers: &ResolvedLayers,
    map: [u32; 2],
    decode: Decode,
) -> (shader_pipeline::library::Library, Vec<String>) {
    let defines = globals(map, decode);
    (
        shader_pipeline::library::Library::new(Arc::new(layers.clone())).with_edit(crate::zero_work::edit),
        defines,
    )
}

pub const PASSES: &[(&str, &str)] = &[
    ("terrain", "gfx/FX/pdxmap.shader"),
    ("terrain refraction", "gfx/FX/pdxmap.shader"),
    ("terrain shadow receiver", "gfx/FX/pdxmap.shader"),
    ("land borders", "gfx/FX/border.shader"),
    ("sea borders", "gfx/FX/border.shader"),
    ("demilitarized borders", "gfx/FX/border.shader"),
    ("straits", "gfx/FX/strait.shader"),
    ("rivers", "gfx/FX/river.shader"),
    ("railways", "gfx/models/supply/railroad.shader"),
    ("trees", "gfx/FX/tree.shader"),
    ("tree shadow caster", "gfx/FX/tree.shader"),
    ("tree shadow receiver", "gfx/FX/tree.shader"),
    ("water", "gfx/FX/pdxwater.shader"),
    ("sky", "gfx/FX/sky.shader"),
    ("map frame", "gfx/FX/pdxmesh.shader"),
    ("city sprawl", "gfx/FX/pdxmesh.shader"),
    ("map buildings", "gfx/FX/pdxmesh.shader"),
    ("unit models", "gfx/FX/pdxmesh.shader"),
    ("bridges", "gfx/FX/pdxmesh.shader"),
    ("aircraft", "gfx/FX/pdxmesh.shader"),
    ("trains", "gfx/FX/pdxmesh.shader"),
    ("mesh shadow casters", "gfx/FX/pdxmesh.shader"),
    ("country names", "gfx/FX/mapname.shader"),
    ("weather and entity particles", "gfx/FX/particle.shader"),
    ("shadow blur horizontal", "gfx/FX/shadowblur.shader"),
    ("shadow blur vertical", "gfx/FX/shadowblur.shader"),
    ("bloom seed", "gfx/FX/downsample.shader"),
    ("luminance reductions", "gfx/FX/downsample_luminance.shader"),
    (
        "luminance gather and adaptation",
        "gfx/FX/downsample_luminance.shader",
    ),
    ("bloom horizontal", "gfx/FX/bloom.shader"),
    ("bloom vertical", "gfx/FX/bloom.shader"),
    ("scene restore", "gfx/FX/restorescene.shader"),
    ("colour LUT blending", "gfx/FX/lut_blender.shader"),
];

type Sources<B> = BTreeMap<String, Option<B>>;

#[derive(Debug)]
struct Graph<B> {
    sources: Sources<B>,
    errors: BTreeSet<String>,
}

impl<B> Default for Graph<B> {
    fn default() -> Self { Self { sources: BTreeMap::new(), errors: BTreeSet::new() } }
}

fn graph<B: Clone + AsRef<[u8]> + std::ops::Deref<Target = [u8]> + Into<content_reader_layers::content::Bytes>>(effect: &str, read: &dyn Fn(&str) -> io::Result<B>) -> Graph<B> {
    let out = RefCell::new(Graph::default());
    let read = |path: &str| {
        if let Some(bytes) = out.borrow().sources.get(path) {
            return bytes.clone();
        }
        let bytes = match read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                out.borrow_mut().errors.insert(format!("{path}: {error}"));
                None
            }
        };
        out.borrow_mut().sources.insert(path.into(), bytes.clone());
        bytes
    };
    let read_bytes = |path: &[u8]| match std::str::from_utf8(path) {
        Ok(path) => read(path),
        Err(_) => {
            out.borrow_mut().errors.insert(format!(
                "{}: a non-UTF-8 include path this audit cannot key",
                String::from_utf8_lossy(path)
            ));
            None
        }
    };
    if pdxshader::load_with(effect.as_bytes(), &read_bytes).is_none() {
        out.borrow_mut()
            .errors
            .insert(format!("missing shader {effect}"));
    }
    let header = "gfx/FX/defines_hlsl_dx11.fxh";
    if read(header).is_none() {
        out.borrow_mut()
            .errors
            .insert(format!("missing shader header {header}"));
    }
    out.into_inner()
}

#[derive(Debug, Default)]
pub(crate) struct Audit {
    pub lines: Vec<String>,
    pub affected_passes: usize,
}

fn audit_paths<B: Clone + Eq + AsRef<[u8]> + std::ops::Deref<Target = [u8]> + Into<content_reader_layers::content::Bytes>>(
    layers: &ResolvedLayers,
    passes: &[(&str, &str, &str)],
    vanilla: &dyn Fn(&str) -> io::Result<B>,
    content: &dyn Fn(&str) -> io::Result<B>,
) -> Audit {
    let mut graphs = BTreeMap::new();
    let mut changed_files = BTreeSet::new();
    let mut out = Audit::default();
    for &(pass, base_effect, effect) in passes {
        let (base, resolved) = graphs
            .entry((base_effect, effect))
            .or_insert_with(|| (graph(base_effect, vanilla), graph(effect, content)));
        let paths: BTreeSet<_> = base.sources.keys().chain(resolved.sources.keys()).collect();
        let changed: Vec<_> = paths
            .into_iter()
            .filter(|path| base.sources.get(*path) != resolved.sources.get(*path))
            .cloned()
            .collect();
        let errors: Vec<_> = base.errors.union(&resolved.errors).cloned().collect();
        if changed.is_empty() && errors.is_empty() {
            continue;
        }
        out.affected_passes += 1;
        let status =
            "compiled content shader; binding and compilation failures are reported by the pass";
        changed_files.extend(changed.iter().cloned());
        out.lines.push(format!(
            "Map shader pass {pass:?} ({effect}): {} differing source(s) [{}]{}; {status}.",
            changed.len(),
            changed.join(", "),
            if errors.is_empty() {
                String::new()
            } else {
                format!("; {} source error(s): {}", errors.len(), errors.join("; "))
            },
        ));
    }
    let uncovered: BTreeSet<_> = graphs
        .values()
        .flat_map(|(base, resolved)| base.sources.iter().chain(&resolved.sources))
        .filter(|(path, bytes)| bytes.is_some() && !layers.covered(path))
        .map(|(path, _)| path.as_str())
        .collect();
    out.lines.insert(0, format!(
        "Map shader source audit: {}/{} affected passes, {} distinct differing source/include file(s); all map passes use compiled content shaders; comparison is with the installed base game. {} source/include file(s) are outside recorded content hash coverage and are not hash-verified{}",
        out.affected_passes, passes.len(), changed_files.len(), uncovered.len(),
        if uncovered.is_empty() {
            ".".to_owned()
        } else {
            format!(": {}.", uncovered.into_iter().collect::<Vec<_>>().join(", "))
        },
    ));
    out
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn passes(layers: &ResolvedLayers) -> io::Result<Vec<(String, String)>> {
    passes_with(&|path| layers.read_uncovered(path))
}

fn passes_with<B: AsRef<[u8]> + std::ops::Deref<Target = [u8]>>(read: &dyn Fn(&str) -> io::Result<B>) -> io::Result<Vec<(String, String)>> {
    let mut passes: Vec<_> = PASSES
        .iter()
        .map(|&(name, path)| (name.into(), path.into()))
        .collect();
    let path = "gfx/maparrows/maparrows.txt";
    let document = content_reader_parser::parser::parse(&read(path)?)?;
    let effect = |items: &[content_reader_parser::parser::Item], kind: &str| -> io::Result<String> {
        let value = items.iter().rev().find(|item| item.key.as_deref().is_some_and(|key| key.eq_ignore_ascii_case(b"effect")))
            .and_then(|item| item.value.scalar())
            .ok_or_else(|| invalid(format!("{path}: {kind} has no scalar effect; shader source audit cannot establish its source")))?;
        String::from_utf8(pdxshader::effect_path(value)).map_err(|path| {
            invalid(format!(
                "{path}: {kind}'s effect {:?} is not UTF-8; shader source audit cannot key it",
                String::from_utf8_lossy(path.as_bytes())
            ))
        })
    };
    passes.push(("map arrows".into(), effect(&document.items, "arrows")?));
    let text = document
        .items
        .iter()
        .rev()
        .find(|item| {
            item.key
                .as_deref()
                .is_some_and(|key| key.eq_ignore_ascii_case(b"arrowText"))
        })
        .and_then(|item| item.value.items())
        .ok_or_else(|| {
            invalid(format!(
                "{path}: no arrowText block; shader source audit cannot establish its source"
            ))
        })?;
    passes.push(("order labels".into(), effect(text, "arrowText")?));
    Ok(passes)
}

pub fn check(layers: &ResolvedLayers, warnings: &mut Vec<String>) -> io::Result<()> {
    let vanilla = layers.base_only()?;
    let base_passes = passes(&vanilla)?;
    let content_passes = passes(layers)?;
    let passes: Vec<_> = base_passes
        .iter()
        .zip(&content_passes)
        .map(|((name, base), (_, path))| (name.as_str(), base.as_str(), path.as_str()))
        .collect();
    let audit = audit_paths(
        layers,
        &passes,
        &|path| vanilla.read_uncovered(path),
        &|path| layers.read_uncovered(path),
    );
    warnings.extend(audit.lines.iter().cloned());
    Ok(())
}
