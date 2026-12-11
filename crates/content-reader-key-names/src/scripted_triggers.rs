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
    let name = if tooltip_bindings {
        "scripted_triggers_desc"
    } else {
        "scripted_triggers"
    };
    content_reader_layers::disk_cache::cached_content(layers, "combat", name, 1, || {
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
