use crate::key_name_products::KeyNamesExt;
use content_reader_layers::ResolvedLayers;
use content_reader_script::scripted_trigger_grammar::ScriptedTriggers;
use std::{collections::BTreeSet, io};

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
    let cached = layers.retained_product(
        "scripted-triggers-v1",
        1,
        &[u8::from(tooltip_bindings)],
        |layers| {
            let cache_dir = layers.cache_dir();
            let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
            hasher.update_str("scripted_triggers/v1");
            hasher.update_u8(u8::from(tooltip_bindings));
            hasher.update_fixed(&layers.context_digest());
            let key = hasher.finish();
            content_reader_layers::disk_cache::load_or_build(
                cache_dir.as_deref(),
                "scripted-triggers-v1",
                if tooltip_bindings { "descriptions" } else { "triggers" },
                1,
                key,
                || read_with_bindings_uncached(layers, tooltip_bindings),
                encode_scripted_triggers,
                decode_scripted_triggers,
            )
        },
    )?;
    Ok(cached.as_ref().clone())
}

fn read_with_bindings_uncached(
    layers: &ResolvedLayers,
    tooltip_bindings: bool,
) -> io::Result<ScriptedTriggers> {
    let names = layers.key_names()?;
    let mut triggers = ScriptedTriggers::default();
    let listed = layers.listed_layer_paths(DIRECTORY.as_bytes())?;
    let name_paths = content_reader_layers::script_files::paths(layers, DIRECTORY, Some(".txt"))?;
    let load_paths: Vec<content_reader_layers::script_files::ScriptPath> =
        content_reader_defines::defines::load_order_paths(
            DIRECTORY.as_bytes(),
            b".txt",
            listed.iter().map(Vec::as_slice),
        )
        .into_iter()
        .map(content_reader_layers::script_files::ScriptPath::new)
        .collect();
    let mut unique_paths: std::collections::BTreeMap<String, Option<content_reader_layers::content::Bytes>> =
        std::collections::BTreeMap::new();
    let mut to_read: Vec<content_reader_layers::script_files::ScriptPath> = Vec::new();
    for p in name_paths.iter().chain(&load_paths) {
        if unique_paths.insert(p.text().into_owned(), None).is_none() {
            to_read.push(p.clone());
        }
    }
    let read_results: Vec<io::Result<(String, content_reader_layers::content::Bytes)>> =
        content_reader_layers::parallel::map(&to_read, |p| Ok((p.text().into_owned(), p.read(layers)?)));
    for res in read_results {
        let (text, bytes) = res?;
        unique_paths.insert(text, Some(bytes));
    }
    for path in &name_paths {
        let text = path.text();
        if let Some(bytes) = unique_paths[text.as_ref()].as_ref() {
            triggers.read_names(bytes, &text);
        }
    }
    for path in &load_paths {
        let text = path.text();
        if let Some(bytes) = unique_paths[text.as_ref()].as_ref() {
            triggers.read_bodies(bytes, &text, &names, tooltip_bindings);
        }
    }
    Ok(triggers)
}

fn encode_scripted_triggers(
    triggers: &ScriptedTriggers,
    out: &mut content_reader_layers::disk_cache::BinWriter,
) {
    out.usize(triggers.templates.len());
    for (key, tpl) in &triggers.templates {
        out.bytes(key);
        out.bytes(&tpl.name);
        match &tpl.body {
            Ok(items) => {
                out.u8(1);
                out.items(items);
            }
            Err(err) => {
                out.u8(0);
                out.str(err);
            }
        }
    }
    out.usize(triggers.logged.len());
    for line in &triggers.logged {
        out.str(line);
    }
}

fn decode_scripted_triggers(
    input: &mut content_reader_layers::disk_cache::BinReader<'_>,
) -> Option<ScriptedTriggers> {
    let tpl_len = input.usize()?;
    let mut templates = std::collections::BTreeMap::new();
    for _ in 0..tpl_len {
        let key = input.bytes()?.to_vec();
        let name = input.bytes()?.to_vec();
        let body = match input.u8()? {
            1 => Ok(input.items()?),
            0 => Err(input.string()?),
            _ => return None,
        };
        templates.insert(
            key,
            content_reader_script::scripted_trigger_grammar::Template { name, body },
        );
    }
    let log_len = input.usize()?;
    let mut logged = Vec::with_capacity(log_len);
    for _ in 0..log_len {
        logged.push(input.string()?);
    }
    Some(ScriptedTriggers { templates, logged })
}

fn read_all_names(triggers: &mut ScriptedTriggers, layers: &ResolvedLayers) -> io::Result<()> {
    let paths = content_reader_layers::script_files::paths(layers, DIRECTORY, Some(".txt"))?;
    let files: Vec<io::Result<(String, content_reader_layers::content::Bytes)>> =
        content_reader_layers::parallel::map(&paths, |path| Ok((path.text().into_owned(), path.read(layers)?)));
    for res in files {
        let (text, bytes) = res?;
        triggers.read_names(&bytes, &text);
    }
    Ok(())
}

pub fn names(layers: &ResolvedLayers) -> io::Result<BTreeSet<Vec<u8>>> {
    let cache_dir = layers.cache_dir();
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("scripted_trigger_names/v1");
    hasher.update_fixed(&layers.context_digest());
    let key = hasher.finish();
    content_reader_layers::disk_cache::load_or_build(
        cache_dir.as_deref(),
        "scripted-triggers-v1",
        "names",
        1,
        key,
        || {
            let mut triggers = ScriptedTriggers::default();
            read_all_names(&mut triggers, layers)?;
            Ok(triggers.templates.into_keys().collect())
        },
        |names: &BTreeSet<Vec<u8>>, out| {
            out.usize(names.len());
            for name in names {
                out.bytes(name);
            }
        },
        |input| {
            let len = input.usize()?;
            let mut names = BTreeSet::new();
            for _ in 0..len {
                names.insert(input.bytes()?.to_vec());
            }
            Some(names)
        },
    )
}
