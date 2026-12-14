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

#[derive(serde::Serialize, serde::Deserialize)]
struct ScriptedTriggerIndex {
    /// Folded name -> (first original name, last defining file index in `body_paths`).
    names: BTreeMap<Vec<u8>, (Vec<u8>, Option<usize>)>,
    body_paths: Vec<Vec<u8>>,
}

/// On-demand scripted trigger loader: indexes trigger names across `common/scripted_triggers/`
/// once (~4 ms, disk-cached) and parses individual files on first lookup of a trigger they define.
pub struct LazyScriptedTriggers {
    names: BTreeMap<Vec<u8>, (Vec<u8>, Option<usize>)>,
    known: BTreeSet<Vec<u8>>,
    body_paths: Vec<content_reader_layers::script_files::ScriptPath>,
    parsed_files: Mutex<HashMap<usize, HashMap<Vec<u8>, Arc<Template>>>>,
}

impl LazyScriptedTriggers {
    pub fn load(layers: &ResolvedLayers) -> io::Result<Self> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("scripted_trigger_index/v1");
        hasher.update_fixed(&layers.context_digest());
        let key = hasher.finish();
        let index: ScriptedTriggerIndex = layers.cached_serde(
            "combat",
            "scripted_trigger_index",
            1,
            key,
            Self::build_index,
        )?;
        let known: BTreeSet<Vec<u8>> = index.names.keys().cloned().collect();
        let body_paths = index
            .body_paths
            .into_iter()
            .map(content_reader_layers::script_files::ScriptPath::new)
            .collect();
        Ok(Self {
            names: index.names,
            known,
            body_paths,
            parsed_files: Mutex::new(HashMap::new()),
        })
    }

    fn build_index(layers: &ResolvedLayers) -> io::Result<ScriptedTriggerIndex> {
        let listed = layers.listed_layer_paths(DIRECTORY.as_bytes())?;
        let body_path_bytes: Vec<Vec<u8>> = content_reader_defines::defines::load_order_paths(
            DIRECTORY.as_bytes(),
            b".txt",
            listed.iter().map(Vec::as_slice),
        );
        let body_paths: Vec<content_reader_layers::script_files::ScriptPath> = body_path_bytes
            .iter()
            .cloned()
            .map(content_reader_layers::script_files::ScriptPath::new)
            .collect();
        let parsed: Vec<io::Result<Vec<Vec<u8>>>> =
            content_reader_layers::parallel::map(&body_paths, |path| {
                let bytes = path.read(layers)?;
                let read = ScriptedTriggers::parse_names(&bytes);
                Ok(read
                    .items
                    .iter()
                    .map(|item| c_string(item.key.as_deref().unwrap_or_default()).to_vec())
                    .collect())
            });
        let mut names: BTreeMap<Vec<u8>, (Vec<u8>, Option<usize>)> = BTreeMap::new();
        for (file_idx, read) in parsed.into_iter().enumerate() {
            for key in read? {
                let folded = key.to_ascii_lowercase();
                names
                    .entry(folded)
                    .and_modify(|(_, last_file)| *last_file = Some(file_idx))
                    .or_insert((key, Some(file_idx)));
            }
        }
        Ok(ScriptedTriggerIndex {
            names,
            body_paths: body_path_bytes,
        })
    }

    pub fn lookup(
        &self,
        layers: &ResolvedLayers,
        text: &[u8],
    ) -> io::Result<Option<Arc<Template>>> {
        let folded = c_string(text).to_ascii_lowercase();
        let Some((orig_name, file_idx)) = self.names.get(&folded) else {
            return Ok(None);
        };
        let Some(file_idx) = *file_idx else {
            return Ok(Some(Arc::new(Template {
                name: orig_name.clone(),
                body: Ok(Vec::new()),
            })));
        };
        {
            let guard = self.parsed_files.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(file_map) = guard.get(&file_idx) {
                return Ok(file_map.get(&folded).cloned());
            }
        }
        let key_names = layers.key_names()?;
        let path = &self.body_paths[file_idx];
        let bytes = path.read(layers)?;
        let read = ScriptedTriggers::parse_bodies_for_known(&self.known, &bytes, &key_names);
        let mut mini = ScriptedTriggers::default();
        for item in &read.items {
            let key = c_string(item.key.as_deref().unwrap_or_default()).to_vec();
            let key_folded = key.to_ascii_lowercase();
            if let Some((canonical, _)) = self.names.get(&key_folded) {
                mini.templates.entry(key_folded).or_insert(Template {
                    name: canonical.clone(),
                    body: Ok(Vec::new()),
                });
            }
        }
        mini.apply_bodies(&path.text(), read, false);
        let file_map: HashMap<Vec<u8>, Arc<Template>> = mini
            .templates
            .into_iter()
            .map(|(k, v)| (k, Arc::new(v)))
            .collect();
        let found = file_map.get(&folded).cloned();
        let mut guard = self.parsed_files.lock().unwrap_or_else(PoisonError::into_inner);
        guard.entry(file_idx).or_insert(file_map);
        Ok(found)
    }
}
