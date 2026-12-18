
use std::{collections::BTreeSet, io, sync::Arc};

use content_reader_layers::ResolvedLayers;
use crate::{equipment, modifier_definitions, terrain};
use content_reader_parser::tokens::Token;

use super::KeyNames;
use content_reader_script::effect_names::EffectNames;

pub(super) fn read(layers: &ResolvedLayers, names: &KeyNames) -> io::Result<(EffectNames, Arc<equipment::Database>)> {
        let fallback;
        let sub_units = if let Some(sub_units) = &names.sub_units {
            sub_units
        } else {
            fallback = crate::unit_leader::sub_units(layers)?;
            &fallback
        };
        let (modifiers, _) = modifier_definitions::read(layers)?;
        let early_modifiers = token_names(modifiers.registered_names());
        let mut result = EffectNames {
            modifiers: early_modifiers.clone(),
            modifiers_gap: modifiers.gap().or(sub_units.gap()).map(str::to_owned),
            early_modifiers,
            early_modifiers_gap: modifiers.gap().map(str::to_owned),
            ..EffectNames::default()
        };
        result
            .modifiers
            .extend(sub_units.modifiers().iter().cloned());
        let mut definitions = terrain::TerrainDefinitions::default();
        for path in layers.directory_files(terrain::DEFINITIONS_DIRECTORY, ".txt")? {
            if let Err(error) = definitions.append(&path.read(layers)?) {
                result.terrains_gap = Some(format!("{path}: {error}"));
                break;
            }
        }
        result.terrains = token_names(
            definitions
                .categories
                .iter()
                .map(|category| category.name.as_slice()),
        );
        let database = layers.product("equipment database", 1, &content_reader_script::availability(), |layers| {
            equipment::Database::load_with_names(layers, &names.at(content_reader_script::key_names::Point::BeforeBuildings))
        })?;
        result.equipment = crate::equipment::equipment_pool_roster(&database);
        result.equipment_upgrades = token_names(database.registered_upgrades());
        result.equipment_gap = database.lost.clone();
        result.equipment_upgrades_gap = database.lost.clone();
        Ok((result, database))
}

fn token_names<'a>(names: impl IntoIterator<Item = &'a [u8]>) -> BTreeSet<Vec<u8>> {
    names
        .into_iter()
        .filter_map(|name| match Token::c_str(name) {
            Token::Name(name) => Some(name),
            Token::Rejected => None,
        })
        .collect()
}
