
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
        shader_pipeline::library::Library::new(Arc::new(layers.clone())),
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
pub struct Audit {
    pub lines: Vec<String>,
    pub affected_passes: usize,
}

fn cached_reader<'a, B: Clone + Send + Sync>(
    reader: &'a (dyn Fn(&str) -> io::Result<B> + Sync),
) -> impl Fn(&str) -> io::Result<B> + Sync + 'a {
    use std::collections::HashMap;
    use std::sync::RwLock;
    let cache: RwLock<HashMap<String, Result<Option<B>, String>>> = RwLock::new(HashMap::new());
    move |path: &str| -> io::Result<B> {
        if let Some(hit) = cache.read().unwrap_or_else(|e| e.into_inner()).get(path) {
            return match hit {
                Ok(Some(bytes)) => Ok(bytes.clone()),
                Ok(None) => Err(io::Error::new(io::ErrorKind::NotFound, path)),
                Err(msg) => Err(io::Error::other(msg.clone())),
            };
        }
        let entry = match reader(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        };
        let out = match &entry {
            Ok(Some(bytes)) => Ok(bytes.clone()),
            Ok(None) => Err(io::Error::new(io::ErrorKind::NotFound, path)),
            Err(msg) => Err(io::Error::other(msg.clone())),
        };
        cache
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path.to_owned(), entry);
        out
    }
}

fn audit_paths<B: Clone + Eq + Send + Sync + AsRef<[u8]> + std::ops::Deref<Target = [u8]> + Into<content_reader_layers::content::Bytes>>(
    layers: &ResolvedLayers,
    passes: &[(&str, &str, &str)],
    vanilla: &(dyn Fn(&str) -> io::Result<B> + Sync),
    content: &(dyn Fn(&str) -> io::Result<B> + Sync),
) -> Audit {
    let vanilla_cached = cached_reader(vanilla);
    let content_cached = cached_reader(content);
    let unique_pairs: Vec<(&str, &str)> = {
        let mut seen = BTreeSet::new();
        passes
            .iter()
            .filter_map(|&(_, base_effect, effect)| {
                seen.insert((base_effect, effect)).then_some((base_effect, effect))
            })
            .collect()
    };
    let computed = content_reader_layers::parallel::map(&unique_pairs, |&(base_effect, effect)| {
        let base = graph(base_effect, &vanilla_cached);
        let resolved = graph(effect, &content_cached);
        ((base_effect, effect), (base, resolved))
    });
    let graphs: BTreeMap<(&str, &str), (Graph<B>, Graph<B>)> = computed.into_iter().collect();
    let mut changed_files = BTreeSet::new();
    let mut out = Audit::default();
    for &(pass, base_effect, effect) in passes {
        let (base, resolved) = &graphs[&(base_effect, effect)];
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

const SHADER_AUDIT_CACHE_VERSION: u32 = 1;

fn shader_audit_cache_key(layers: &ResolvedLayers) -> content_reader_layers::disk_cache::Digest {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("shader_audit/v1");
    hasher.update_fixed(&layers.context_digest());
    hasher.update_fixed(&layers.art_stack_key());
    hasher.finish()
}

fn encode_lines(lines: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(lines.len() as u32).to_le_bytes());
    for line in lines {
        out.extend_from_slice(&(line.len() as u32).to_le_bytes());
        out.extend_from_slice(line.as_bytes());
    }
    out
}

fn decode_lines(mut bytes: &[u8]) -> Option<Vec<String>> {
    let read_u32 = |cur: &mut &[u8]| -> Option<u32> {
        let head = cur.get(..4)?;
        *cur = &cur[4..];
        Some(u32::from_le_bytes(head.try_into().ok()?))
    };
    let count = read_u32(&mut bytes)? as usize;
    let mut out = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let len = read_u32(&mut bytes)? as usize;
        let slice = bytes.get(..len)?;
        bytes = &bytes[len..];
        out.push(std::str::from_utf8(slice).ok()?.to_owned());
    }
    bytes.is_empty().then_some(out)
}

pub fn check(layers: &ResolvedLayers, warnings: &mut Vec<String>) -> io::Result<()> {
    let key = shader_audit_cache_key(layers);
    let lines = layers.retained_product("shader-source-audit-v1", 1, &key.0, |layers| {
        if let Some(cache_dir) = layers.cache_dir() {
            let path = content_reader_layers::disk_cache::entry_path(
                &cache_dir,
                "shader-audit-v1",
                key,
                "audit",
            );
            if let Some(cached) = content_reader_layers::disk_cache::read_verified(
                &path,
                SHADER_AUDIT_CACHE_VERSION,
                key,
            )
            .and_then(|bytes| decode_lines(&bytes))
            {
                return Ok(cached);
            }
            let built = run_check(layers)?;
            let payload = encode_lines(&built);
            let frame = content_reader_layers::disk_cache::encode_frame(
                SHADER_AUDIT_CACHE_VERSION,
                key,
                &payload,
            );
            content_reader_layers::disk_cache::write_async(path, frame);
            return Ok(built);
        }
        run_check(layers)
    })?;
    warnings.extend(lines.iter().cloned());
    Ok(())
}

fn run_check(layers: &ResolvedLayers) -> io::Result<Vec<String>> {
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
    Ok(audit.lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_globals_follow_the_clients_force_pow2_textures() {
        let on = Decode {
            force_pow2_textures: true,
        };
        let has = |defines: &[String], define: &str| defines.iter().any(|d| d == define);
        let off = globals([5632, 2048], Decode::default());
        assert!(has(&off, "MAP_POW2_X 1.000") && has(&off, "FOW_POW2_X 1.000"));
        let (_, defines) = library(&ResolvedLayers::default(), [5632, 2048], on);
        assert!(has(&defines, "MAP_POW2_X 0.688") && has(&defines, "FOW_POW2_X 0.917"));
        assert_eq!(defines, shader_pipeline::library::globals([5632, 2048], on));
    }

    fn audit_with(
        passes: &[(&str, &str)],
        vanilla: &(dyn Fn(&str) -> io::Result<Vec<u8>> + Sync),
        content: &(dyn Fn(&str) -> io::Result<Vec<u8>> + Sync),
    ) -> Audit {
        audit_paths(
            &ResolvedLayers::default(),
            &passes
                .iter()
                .map(|&(name, path)| (name, path, path))
                .collect::<Vec<_>>(),
            vanilla,
            content,
        )
    }

    fn source(files: &[(&str, &str)], path: &str) -> io::Result<Vec<u8>> {
        if path == "gfx/FX/defines_hlsl_dx11.fxh" {
            return Ok(Vec::new());
        }
        files
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, text)| text.as_bytes().to_vec())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    #[test]
    fn recursive_shared_include_counts_all_passes_once_and_names_files() {
        content_reader_script::test_game::enter();
        let base = [
            ("root", "Includes = { \"a.fxh\" }"),
            ("gfx/FX/a.fxh", "Includes = { \"b.fxh\" }"),
            ("gfx/FX/b.fxh", "Code [[ float x = 1; ]]"),
        ];
        let mut content = base;
        content[2].1 = "Includes = { \"a.fxh\" } Code [[ float x = 2; ]]";
        let passes = [("terrain", "root"), ("water", "root")];
        let audit = audit_with(&passes, &|p| source(&base, p), &|p| source(&content, p));
        assert_eq!(audit.affected_passes, 2);
        assert!(audit.lines[0].contains("2/2 affected passes, 1 distinct"));
        assert!(audit.lines[0].ends_with(
            "1 source/include file(s) are outside recorded content hash coverage and are not hash-verified: root."
        ));
        assert!(audit.lines[1].contains("terrain"));
        assert!(audit.lines[2].contains("water"));
        assert!(audit.lines[1..].iter().all(|l| l.contains("gfx/FX/b.fxh")));
        assert_eq!(
            audit_with(&passes, &|p| source(&base, p), &|p| source(&base, p)).affected_passes,
            0
        );
    }

    #[test]
    fn all_compiled_passes_report_changes_without_a_vanilla_only_gate() {
        content_reader_script::test_game::enter();
        let base = [
            ("root", "Includes = { \"shared.fxh\" }"),
            ("gfx/FX/shared.fxh", ""),
        ];
        let mut content = base;
        content[1].1 = "Code [[ float changed = 1; ]]";
        let passes = [
            ("bloom horizontal", "root"),
            ("bloom vertical", "root"),
            ("luminance reductions", "root"),
            ("country names", "root"),
            ("order labels", "root"),
            ("weather and entity particles", "root"),
        ];
        let audit = audit_with(&passes, &|p| source(&base, p), &|p| source(&content, p));
        assert_eq!(audit.affected_passes, 6);
        assert!(
            audit.lines[1..]
                .iter()
                .all(|line| line.contains("compiled content shader"))
        );
        let audit = audit_with(&passes[..2], &|p| source(&base, p), &|p| {
            source(&content, p)
        });
        assert_eq!(audit.affected_passes, 2);
    }

    #[test]
    fn removed_and_added_dependencies_and_hard_errors_are_not_silent() {
        content_reader_script::test_game::enter();
        let base = [
            ("root", "Includes = { \"old.fxh\" }"),
            ("gfx/FX/old.fxh", ""),
        ];
        let content = [
            ("root", "Includes = { \"new.fxh\" }"),
            ("gfx/FX/new.fxh", ""),
        ];
        let audit = audit_with(&[("test", "root")], &|p| source(&base, p), &|p| {
            source(&content, p)
        });
        assert_eq!(audit.affected_passes, 1);
        assert!(audit.lines[1].contains("3 differing source(s)"));
        for name in ["old.fxh", "new.fxh", "root"] {
            assert!(audit.lines[1].contains(name));
        }
        let audit = audit_with(&[("test", "root")], &|p| source(&base, p), &|_| {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        });
        assert!(audit.lines[1].contains("source error(s)"));
        assert!(audit.lines[1].contains("missing shader root"));
    }

    #[test]
    fn authored_arrow_effect_paths_are_audited_including_replacements() {
        let passes = passes_with(&|_| {
            Ok(br#"
            effect = "gfx/FX/old.lua"
            effect = "gfx/FX/custom.lua"
            arrowText = { effect = "gfx/FX/custom_text.lua" }
        "#
            .to_vec())
        })
        .unwrap();
        assert_eq!(
            passes[passes.len() - 2],
            ("map arrows".into(), "gfx/FX/custom.shader".into())
        );
        assert_eq!(
            passes[passes.len() - 1],
            ("order labels".into(), "gfx/FX/custom_text.shader".into())
        );
        let audit = audit_paths(
            &ResolvedLayers::default(),
            &[("map arrows", "old.shader", "custom.shader")],
            &|p| source(&[("old.shader", "")], p),
            &|p| source(&[("custom.shader", "")], p),
        );
        assert_eq!(audit.affected_passes, 1);
        assert!(audit.lines[1].contains("old.shader"));
        assert!(audit.lines[1].contains("custom.shader"));
        assert!(
            passes_with(&|_| Ok(b"effect = {}".to_vec()))
                .unwrap_err()
                .to_string()
                .contains("no scalar effect")
        );
    }
}
