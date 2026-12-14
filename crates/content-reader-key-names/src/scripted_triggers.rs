use crate::key_name_products::KeyNamesExt;
use content_reader_layers::ResolvedLayers;
use content_reader_parser::parser::c_string;
use content_reader_script::scripted_trigger_grammar::{ScriptedTriggers, Template};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
    sync::{Arc, Mutex, PoisonError},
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

pub fn names(layers: &ResolvedLayers) -> io::Result<BTreeSet<Vec<u8>>> {
    let paths = content_reader_layers::script_files::paths(layers, DIRECTORY, Some(".txt"))?;
    let per_file: Vec<io::Result<Vec<Vec<u8>>>> =
        content_reader_layers::parallel::map(&paths, |path| {
            let bytes = path.read(layers)?;
            let read = content_reader_script::native::read(
                &bytes,
                content_reader_script::native::Mode::KeepMark,
                content_reader_script::native::Top::File(()),
                None,
                &mut |(), _| content_reader_script::native::Shape::SkipIfOpen,
            );
            Ok(read
                .items
                .iter()
                .map(|item| {
                    content_reader_parser::parser::c_string(item.key.as_deref().unwrap_or_default())
                        .to_ascii_lowercase()
                })
                .collect())
        });
    let mut out = BTreeSet::new();
    for found in per_file {
        out.extend(found?);
    }
    Ok(out)
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    let nlen = needle_lower.len();
    if nlen == 0 {
        return true;
    }
    if haystack.len() < nlen {
        return false;
    }
    let first_lo = needle_lower[0];
    let first_hi = first_lo.to_ascii_uppercase();
    let last = haystack.len() - nlen;
    let mut i = 0;
    while i <= last {
        let b = haystack[i];
        if (b == first_lo || b == first_hi)
            && haystack[i..i + nlen].eq_ignore_ascii_case(needle_lower)
        {
            return true;
        }
        i += 1;
    }
    false
}

/// On-demand scripted trigger loader: lists `common/scripted_triggers/*.txt` in load order
/// without parsing any files upfront, then locates and parses only the winning file for each
/// looked-up trigger name.
pub struct LazyScriptedTriggers {
    body_paths: Vec<content_reader_layers::script_files::ScriptPath>,
    parsed_files: Mutex<HashMap<usize, HashMap<Vec<u8>, Arc<Template>>>>,
    lookup_cache: Mutex<HashMap<Vec<u8>, Option<Arc<Template>>>>,
}

impl LazyScriptedTriggers {
    pub fn load(layers: &ResolvedLayers) -> io::Result<Self> {
        let listed = layers.listed_layer_paths(DIRECTORY.as_bytes())?;
        let body_paths = content_reader_defines::defines::load_order_paths(
            DIRECTORY.as_bytes(),
            b".txt",
            listed.iter().map(Vec::as_slice),
        )
        .into_iter()
        .map(content_reader_layers::script_files::ScriptPath::new)
        .collect();
        Ok(Self {
            body_paths,
            parsed_files: Mutex::new(HashMap::new()),
            lookup_cache: Mutex::new(HashMap::new()),
        })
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
        // Fast parallel byte filter across common/scripted_triggers/*.txt: any file defining
        // `folded` at top level must contain its ASCII bytes case-insensitively.
        let candidates: Vec<io::Result<Option<(usize, content_reader_layers::content::Bytes)>>> =
            content_reader_layers::parallel::map(&self.body_paths, |path| {
                let bytes = path.read(layers)?;
                if contains_ascii_ci(&bytes, &folded) {
                    Ok(Some(bytes))
                } else {
                    Ok(None)
                }
            })
            .into_iter()
            .enumerate()
            .map(|(idx, res)| res.map(|opt| opt.map(|bytes| (idx, bytes))))
            .collect();

        let mut winning: Option<(usize, content_reader_layers::content::Bytes, BTreeMap<Vec<u8>, Vec<u8>>)> = None;
        let mut first_orig_name: Option<Vec<u8>> = None;
        for cand in candidates {
            let Some((file_idx, bytes)) = cand? else { continue };
            let read = ScriptedTriggers::parse_names(&bytes);
            let mut file_names: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
            for item in &read.items {
                let key = c_string(item.key.as_deref().unwrap_or_default()).to_vec();
                let kf = key.to_ascii_lowercase();
                file_names.entry(kf).or_insert(key);
            }
            if let Some(orig) = file_names.get(&folded) {
                if first_orig_name.is_none() {
                    first_orig_name = Some(orig.clone());
                }
                winning = Some((file_idx, bytes, file_names));
            }
        }

        let found = match winning {
            None => None,
            Some((file_idx, bytes, file_names)) => {
                let cached_in_file = {
                    let guard = self.parsed_files.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.get(&file_idx).and_then(|m| m.get(&folded).cloned())
                };
                if let Some(hit) = cached_in_file {
                    Some(hit)
                } else {
                    let path = &self.body_paths[file_idx];
                    let known: BTreeSet<Vec<u8>> = file_names.keys().cloned().collect();
                    let (fast_read, needs_names) =
                        ScriptedTriggers::parse_bodies_for_known_opt(&known, &bytes, None);
                    let read = if needs_names || fast_read.unsettled.is_some() {
                        let key_names = layers.trigger_key_names()?;
                        ScriptedTriggers::parse_bodies_for_known(&known, &bytes, &key_names)
                    } else {
                        fast_read
                    };
                    let mut mini = ScriptedTriggers::default();
                    for (kf, orig) in file_names {
                        let name = if kf == folded {
                            first_orig_name.clone().unwrap_or(orig)
                        } else {
                            orig
                        };
                        mini.templates.insert(kf, Template { name, body: Ok(Vec::new()) });
                    }
                    mini.apply_bodies(&path.text(), read, false);
                    let file_map: HashMap<Vec<u8>, Arc<Template>> = mini
                        .templates
                        .into_iter()
                        .map(|(k, v)| (k, Arc::new(v)))
                        .collect();
                    let hit = file_map.get(&folded).cloned();
                    let mut guard = self.parsed_files.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.entry(file_idx).or_insert(file_map);
                    hit
                }
            }
        };

        let mut cache = self.lookup_cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert(folded, found.clone());
        Ok(found)
    }
}
