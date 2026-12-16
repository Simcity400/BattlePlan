use crate::key_name_products::KeyNamesExt;
use content_reader_layers::ResolvedLayers;
use content_reader_parser::parser::c_string;
use content_reader_script::scripted_trigger_grammar::{ScriptedTriggers, Template};
use std::{
    collections::{BTreeSet, HashMap},
    io,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

const DIRECTORY: &str = "common/scripted_triggers/";

pub fn read(layers: &ResolvedLayers) -> io::Result<ScriptedTriggers> {
    read_with_bindings(layers, false)
}

pub fn read_descriptions(layers: &ResolvedLayers) -> io::Result<ScriptedTriggers> {
    read_with_bindings(layers, true)
}

fn read_with_bindings(
    layers: &ResolvedLayers,
    tooltip_bindings: bool,
) -> io::Result<ScriptedTriggers> {
    let name = if tooltip_bindings {
        "scripted_triggers_desc"
    } else {
        "scripted_triggers"
    };
    layers.cached_content("combat", name, 1, |layers| {
        let names = layers.key_names()?;
        let mut triggers = ScriptedTriggers::default();
        let listed = layers.listed_layer_paths(DIRECTORY.as_bytes())?;
        read_all_names(&mut triggers, layers)?;
        let body_paths: Vec<content_reader_layers::script_files::ScriptPath> =
            content_reader_defines::defines::load_order_paths(
                DIRECTORY.as_bytes(),
                b".txt",
                listed.iter().map(Vec::as_slice),
            )
            .into_iter()
            .map(content_reader_layers::script_files::ScriptPath::new)
            .collect();
        let parsed_bodies: Vec<io::Result<_>> =
            content_reader_layers::parallel::map(&body_paths, |path| {
                let bytes = path.read(layers)?;
                Ok(triggers.parse_bodies(&bytes, &names))
            });
        for (path, read) in body_paths.iter().zip(parsed_bodies) {
            triggers.apply_bodies(&path.text(), read?, tooltip_bindings);
        }
        Ok(triggers)
    })
}

fn read_all_names(triggers: &mut ScriptedTriggers, layers: &ResolvedLayers) -> io::Result<()> {
    let paths = content_reader_layers::script_files::paths(layers, DIRECTORY, Some(".txt"))?;
    let parsed: Vec<io::Result<_>> = content_reader_layers::parallel::map(&paths, |path| {
        let bytes = path.read(layers)?;
        Ok(ScriptedTriggers::parse_names(&bytes))
    });
    for (path, read) in paths.iter().zip(parsed) {
        triggers.apply_names(&path.text(), &read?);
    }
    Ok(())
}

/// Exact fast scanner for top-level `key = { ... }` names in scripted_triggers / scripted_effects files.
/// Returns `None` on any unusual construct (`@` variables, quoted keys, non-`=` operators, non-block values,
/// unbalanced braces) so the caller falls back to `native::read` with zero behavioural difference.
pub(crate) fn fast_top_level_names(bytes: &[u8]) -> Option<Vec<(Vec<u8>, Vec<u8>)>> {
    let spans = fast_top_level_spans(bytes)?;
    Some(spans.into_iter().map(|(kf, orig, _, _)| (kf, orig)).collect())
}

/// Exact fast scanner for top-level `key = { ... }` entries with their exact byte spans in `bytes`.
/// Returns `None` on any `@` anywhere in the file or any unusual top-level syntax so the caller
/// falls back to `native::read` with zero behavioural difference.
fn fast_top_level_spans(bytes: &[u8]) -> Option<Vec<(Vec<u8>, Vec<u8>, u32, u32)>> {
    if bytes.contains(&b'@') || u32::try_from(bytes.len()).is_err() {
        return None;
    }
    let bom_len = if bytes.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 };
    let body = &bytes[bom_len..];
    let len = body.len();
    let mut i = 0usize;
    let mut out: Vec<(Vec<u8>, Vec<u8>, u32, u32)> = Vec::new();
    while i < len {
        let b = body[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'#' {
            while i < len && body[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'@' || b == b'"' || b == b'{' || b == b'}' || b == b'=' {
            return None;
        }
        let start = i;
        while i < len {
            let c = body[i];
            if c.is_ascii_whitespace() || matches!(c, b'=' | b'{' | b'}' | b'#' | b'"' | b'<' | b'>' | b'!' | b'?') {
                break;
            }
            if c == 0 {
                return None;
            }
            i += 1;
        }
        if i == start {
            return None;
        }
        let key_raw = &body[start..i];
        while i < len && (body[i].is_ascii_whitespace() || body[i] == b'#') {
            if body[i] == b'#' {
                while i < len && body[i] != b'\n' {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
        if i >= len || body[i] != b'=' {
            return None;
        }
        i += 1;
        while i < len && (body[i].is_ascii_whitespace() || body[i] == b'#') {
            if body[i] == b'#' {
                while i < len && body[i] != b'\n' {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
        if i >= len || body[i] != b'{' {
            return None;
        }
        let mut depth = 1u32;
        i += 1;
        while i < len && depth > 0 {
            let c = body[i];
            match c {
                b'#' => {
                    while i < len && body[i] != b'\n' {
                        i += 1;
                    }
                }
                b'"' => {
                    i += 1;
                    while i < len && body[i] != b'"' {
                        if body[i] == b'\\' && i + 1 < len {
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                    if i >= len {
                        return None;
                    }
                    i += 1;
                }
                b'{' => {
                    depth += 1;
                    i += 1;
                }
                b'}' => {
                    depth -= 1;
                    i += 1;
                }
                _ => {
                    i += 1;
                }
            }
        }
        if depth != 0 {
            return None;
        }
        out.push((
            key_raw.to_ascii_lowercase(),
            key_raw.to_vec(),
            (bom_len + start) as u32,
            (bom_len + i) as u32,
        ));
    }
    Some(out)
}

fn load_order_body_paths(
    layers: &ResolvedLayers,
) -> io::Result<Vec<content_reader_layers::script_files::ScriptPath>> {
    let listed = layers.listed_layer_paths_with_suffix(DIRECTORY.as_bytes(), b".txt")?;
    Ok(content_reader_defines::defines::load_order_paths(
        DIRECTORY.as_bytes(),
        b".txt",
        listed.iter().map(Vec::as_slice),
    )
    .into_iter()
    .map(content_reader_layers::script_files::ScriptPath::new)
    .collect())
}

type LazyTriggerIndex = HashMap<Vec<u8>, (usize, Vec<u8>, Option<(u32, u32)>)>;

fn shared_lazy_index(
    layers: &ResolvedLayers,
) -> io::Result<Arc<LazyTriggerIndex>> {
    layers.retained_recorded_product("scripted trigger lazy index", 2, &[], |layers| {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("scripted_triggers/lazy_index/v2");
        hasher.update_fixed(&layers.context_digest());
        let key = hasher.finish();
        layers.cached_serde_lazy("scripted_triggers", "lazy_index", 2, key, |layers| {
            let body_paths = load_order_body_paths(layers)?;
            let raw_paths: Vec<Vec<u8>> =
                body_paths.iter().map(|p| p.as_bytes().to_vec()).collect();
            let per_file: Vec<Vec<(Vec<u8>, Vec<u8>, Option<(u32, u32)>)>> =
                layers.scan_paths_uncovered_indexed(&raw_paths, |_, bytes| {
                    if let Some(fast) = fast_top_level_spans(bytes) {
                        return fast
                            .into_iter()
                            .map(|(kf, orig, s, e)| (kf, orig, Some((s, e))))
                            .collect();
                    }
                    let read = ScriptedTriggers::parse_names(bytes);
                    read.items
                        .iter()
                        .map(|item| {
                            let orig = c_string(item.key.as_deref().unwrap_or_default()).to_vec();
                            (orig.to_ascii_lowercase(), orig, None)
                        })
                        .collect()
                })?;
            let mut index: LazyTriggerIndex = HashMap::with_capacity(2048);
            for (file_idx, found) in per_file.into_iter().enumerate() {
                for (kf, orig, span) in found {
                    // Last definition wins for body & span, first original casing is preserved.
                    index
                        .entry(kf)
                        .and_modify(|(slot, _, sp)| {
                            *slot = file_idx;
                            *sp = span;
                        })
                        .or_insert((file_idx, orig, span));
                }
            }
            Ok(index)
        })
    })
}

pub fn names(layers: &ResolvedLayers) -> io::Result<BTreeSet<Vec<u8>>> {
    let index = shared_lazy_index(layers)?;
    Ok(index.keys().cloned().collect())
}

/// On-demand scripted trigger loader: lists `common/scripted_triggers/*.txt` in load order
/// without parsing any bodies upfront, then locates and parses only the winning file & requested
/// trigger name via a cached fast name index.
pub struct LazyScriptedTriggers {
    body_paths: Vec<content_reader_layers::script_files::ScriptPath>,
    name_index: OnceLock<Arc<LazyTriggerIndex>>,
    lookup_cache: Mutex<HashMap<Vec<u8>, Option<Arc<Template>>>>,
}

impl LazyScriptedTriggers {
    pub fn load(layers: &ResolvedLayers) -> io::Result<Self> {
        let body_paths = load_order_body_paths(layers)?;
        Ok(Self {
            body_paths,
            name_index: OnceLock::new(),
            lookup_cache: Mutex::new(HashMap::new()),
        })
    }

    fn build_index(&self, layers: &ResolvedLayers) -> io::Result<Arc<LazyTriggerIndex>> {
        shared_lazy_index(layers)
    }

    pub fn lookup(
        &self,
        layers: &ResolvedLayers,
        text: &[u8],
    ) -> io::Result<Option<Arc<Template>>> {
        let folded = c_string(text).to_ascii_lowercase();
        {
            let cache = self.lookup_cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(hit) = cache.get(&folded) {
                return Ok(hit.clone());
            }
        }
        let index = match self.name_index.get() {
            Some(idx) => idx,
            None => {
                let built = self.build_index(layers)?;
                self.name_index.get_or_init(|| built)
            }
        };
        let found = match index.get(&folded) {
            None => None,
            Some((file_idx, orig_name, span)) => {
                let path = &self.body_paths[*file_idx];
                let bytes = path.read(layers)?;
                let only_target = BTreeSet::from([folded.clone()]);
                let read = if let Some((s, e)) = *span
                    && let Some(slice) = bytes.get(s as usize..e as usize)
                {
                    let (fast_read, needs_names) =
                        ScriptedTriggers::parse_bodies_for_known_opt(&only_target, slice, None);
                    if !needs_names && fast_read.unsettled.is_none() {
                        fast_read
                    } else if fast_read.unsettled.is_none() {
                        let key_names = layers.trigger_key_names()?;
                        let retry = ScriptedTriggers::parse_bodies_for_known(
                            &only_target,
                            slice,
                            &key_names,
                        );
                        if retry.unsettled.is_none() {
                            retry
                        } else {
                            ScriptedTriggers::parse_bodies_for_known(
                                &only_target,
                                &bytes,
                                &key_names,
                            )
                        }
                    } else {
                        let key_names = layers.trigger_key_names()?;
                        ScriptedTriggers::parse_bodies_for_known(
                            &only_target,
                            &bytes,
                            &key_names,
                        )
                    }
                } else {
                    let (fast_read, needs_names) =
                        ScriptedTriggers::parse_bodies_for_known_opt(&only_target, &bytes, None);
                    if needs_names || fast_read.unsettled.is_some() {
                        let key_names = layers.trigger_key_names()?;
                        ScriptedTriggers::parse_bodies_for_known(&only_target, &bytes, &key_names)
                    } else {
                        fast_read
                    }
                };
                let mut mini = ScriptedTriggers::default();
                mini.templates.insert(
                    folded.clone(),
                    Template {
                        name: orig_name.clone(),
                        body: Ok(Vec::new()),
                    },
                );
                mini.apply_bodies(&path.text(), read, false);
                mini.templates.remove(&folded).map(Arc::new)
            }
        };

        let mut cache = self.lookup_cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert(folded, found.clone());
        Ok(found)
    }
}
