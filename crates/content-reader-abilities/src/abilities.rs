use content_reader_key_names::key_name_products::KeyNamesExt as _;

use crate::key_names::KeyNames;
use std::{collections::BTreeMap, io};

use content_reader_script::native::{self, Shape};
use crate::{
    ResolvedLayers,
    fields::{block, invalid},
    modifiers::{self, Modifiers},
    parser::Item,
    scope::ScopeKind,
};

const DEFAULT_TOKEN_KEY: &[u8] = b"none";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AbilitySprites {
    pub by_token: BTreeMap<Vec<u8>, String>,
    pub definitions: BTreeMap<Vec<u8>, Definition>,
    pub warnings: Vec<crate::Diagnostic>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Definition {
    pub name: Vec<u8>,
    pub description: Vec<u8>,
    pub modifiers: [Modifiers; 3],
    pub adjusters: Vec<crate::unit_leader::Adjuster>,
    pub effects: [Vec<Item>; 3],
}

impl AbilitySprites {
    pub fn sprite(&self, token: &[u8]) -> Option<&str> {
        self.by_token.get(token).map(String::as_str)
    }


    pub fn name_key(&self, token: &[u8]) -> Option<&str> {
        std::str::from_utf8(&self.definition(token)?.name).ok()
    }

    pub fn definition(&self, token: &[u8]) -> Option<&Definition> {
        self.definitions.get(token)
    }
}

fn apply_with_terrain(
    input: &[u8],
    sprites: &mut AbilitySprites,
    terrains: &BTreeMap<Vec<u8>, Vec<u8>>,
    names: &KeyNames,
) -> io::Result<Vec<crate::Diagnostic>> {
    #[derive(Clone, Copy)]
    enum Node {
        File,
        Abilities,
        Ability(usize),
        Mtth,
        UnitModifiers(usize),
        Adjuster,
        Modifier(modifiers::Node),
    }
    let mut undecided = Vec::new();
    let mut declared = 0;
    let mut ability_scopes = Vec::new();
    let mut adjusters: BTreeMap<usize, Vec<Vec<u8>>> = BTreeMap::new();
    let document = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        &mut |node, field| match node {
            Node::File if field.keyword_is("ability") => Shape::Object(Node::Abilities),
            Node::File => Shape::Skip,
            Node::Abilities => {
                declared += 1;
                ability_scopes.push(ScopeKind::Country.bit());
                Shape::Object(Node::Ability(declared))
            }
            Node::Ability(ability) => match field.keyword().as_deref() {
                Some(b"allowed") => Shape::Trigger,
                Some(b"ai_will_do") => Shape::Object(Node::Mtth),
                Some(b"one_time_effect" | b"hourly_effect" | b"daily_effect" | b"end_effect") => {
                    Shape::EffectIn(ability_scopes[ability - 1])
                }
                Some(b"country_modifiers" | b"leader_modifiers") => {
                    Shape::Object(Node::Modifier(modifiers::Node::Modifier))
                }
                Some(b"unit_modifiers") => Shape::Object(Node::UnitModifiers(ability)),
                Some(b"type") => match field.value_keyword().as_deref() {
                    Some(
                        kind @ (b"army_leader" | b"navy_leader" | b"target" | b"state" | b"country"
                        | b"air_zone" | b"naval_zone"),
                    ) => {
                        ability_scopes[ability - 1] = match kind {
                            b"army_leader" | b"navy_leader" => ScopeKind::Character.bit(),
                            b"state" => ScopeKind::State.bit(),
                            b"air_zone" | b"naval_zone" => ScopeKind::StrategicRegion.bit(),
                            _ => ScopeKind::Country.bit(),
                        };
                        Shape::One
                    }
                    _ => Shape::Skip,
                },
                _ => Shape::One,
            },
            Node::Mtth => native::mean_time_to_happen(field),
            Node::UnitModifiers(ability)
                if field.keyword().is_some_and(|key| {
                    matches!(
                        key.as_slice(),
                        b"night" | b"amphibious" | b"river" | b"fort" | b"snow"
                    ) || terrains.contains_key(&key)
                }) =>
            {
                let key = field.keyword().unwrap_or_default();
                let seen = adjusters.entry(ability).or_default();
                let repeated = seen.contains(&key);
                let default = key.as_slice() == DEFAULT_TOKEN_KEY;
                seen.push(key);
                match (repeated, default) {
                    (true, true) | (false, false) => Shape::Object(Node::Adjuster),
                    (true, false) => Shape::One,
                    (false, true) => Shape::Twice(Node::Adjuster),
                }
            }
            Node::UnitModifiers(_) => modifiers::shape(
                modifiers::Node::Modifier,
                field,
                modifiers::UNKNOWN,
                &mut undecided,
            )
            .map(Node::Modifier),
            Node::Adjuster => match field.keyword().as_deref() {
                Some(b"attack" | b"defence" | b"movement") => Shape::One,
                _ => Shape::Skip,
            },
            Node::Modifier(node) => {
                modifiers::shape(node, field, modifiers::UNKNOWN, &mut undecided)
                    .map(Node::Modifier)
            }
        },
    );
    if let Some(cause) = document.unsettled {
        return Err(invalid(format!("abilities: {cause}")));
    }
    if let Some(cause) = undecided.first() {
        return Err(invalid(format!("abilities: {cause}")));
    }
    for root in document
        .items
        .iter()
        .filter(|item| item.keyword_is("ability"))
    {
        for item in block(&root.value, "ability")? {
            let token = crate::parser::c_string(
                item.key
                    .as_deref()
                    .ok_or_else(|| invalid("ability has no token"))?,
            );
            let name =
                std::str::from_utf8(token).map_err(|_| invalid("ability token is not UTF-8"))?;
            let fields = block(&item.value, "ability definition")?;
            let mut base = format!("GFX_ability_{name}");
            let mut definition = Definition {
                name: token.to_vec(),
                description: [token, b"_desc"].concat(),
                ..Default::default()
            };
            for field in fields {
                if field.keyword_is("name") || field.keyword_is("desc") {
                    let value = field.value.read_string().ok_or_else(|| {
                        invalid(format!("ability {name} display key is not a string"))
                    })?;
                    if field.keyword_is("name") {
                        definition.name = value.to_vec();
                    } else {
                        definition.description = value.to_vec();
                    }
                } else if field.keyword_is("icon") {
                    let value = field
                        .value
                        .read_str()
                        .map_err(|error| invalid(format!("ability {name} icon: {error}")))?;
                    if value.is_empty() || value == "{" {
                        return Err(invalid(format!(
                            "ability {name} icon {value:?} is not a supported sprite name"
                        )));
                    }
                    base = value.to_owned();
                } else if let Some(slot) =
                    ["country_modifiers", "leader_modifiers", "unit_modifiers"]
                        .iter()
                        .position(|key| field.keyword_is(key))
                {
                    for entry in field.value.items().unwrap_or_default() {
                        if slot == 2 {
                            let adjuster_key = entry.keyword().and_then(|key| {
                                let key = key.folded();
                                if matches!(
                                    key.as_slice(),
                                    b"night" | b"amphibious" | b"river" | b"fort" | b"snow"
                                ) {
                                    Some(key)
                                } else {
                                    terrains.get(&key).cloned()
                                }
                            });
                            if let Some(key) = adjuster_key {
                                let key = String::from_utf8(key)
                                    .map_err(|_| invalid("ability adjuster token is not UTF-8"))?;
                                let index = definition
                                    .adjusters
                                    .iter()
                                    .position(|old| old.key == key)
                                    .unwrap_or_else(|| {
                                        definition.adjusters.push(crate::unit_leader::Adjuster {
                                            key,
                                            ..Default::default()
                                        });
                                        definition.adjusters.len() - 1
                                    });
                                let adjuster = &mut definition.adjusters[index];
                                for component in entry.value.items().unwrap_or_default() {
                                    let target = match component
                                        .keyword()
                                        .map(|key| key.folded())
                                        .as_deref()
                                    {
                                        Some(b"attack") => &mut adjuster.attack,
                                        Some(b"defence") => &mut adjuster.defence,
                                        Some(b"movement") => &mut adjuster.movement,
                                        _ => continue,
                                    };
                                    if let Some(value) = modifiers::read_fixed5(component) {
                                        *target = value;
                                    }
                                }
                                continue;
                            }
                        }
                        definition.modifiers[slot].read(entry);
                    }
                } else if let Some(slot) = ["one_time_effect", "hourly_effect", "daily_effect"]
                    .iter()
                    .position(|key| field.keyword_is(key))
                {
                    definition.effects[slot]
                        .extend(field.value.items().unwrap_or_default().iter().cloned());
                }
            }
            sprites
                .by_token
                .entry(token.to_vec())
                .or_insert_with(|| format!("{base}_animated"));
            sprites
                .definitions
                .entry(token.to_vec())
                .or_insert(definition);
        }
    }
    Ok(document
        .misreads
        .iter()
        .map(|note| (note.kind, note.to_string()))
        .collect())
}

pub fn read(layers: &ResolvedLayers) -> io::Result<AbilitySprites> {
    let paths = content_reader_layers::script_files::database_paths(layers, "common/abilities/")?;
    let terrains = crate::terrain::read_definitions(layers)?
        .categories
        .into_iter()
        .map(|category| (category.name.to_ascii_lowercase(), category.name))
        .collect();
    let mut sprites = AbilitySprites::default();
    let names = layers.key_names(content_reader_defines::defines::read)?;
    for path in paths {
        let notes = apply_with_terrain(&path.read(layers)?, &mut sprites, &terrains, &names)
            .map_err(|error| invalid(format!("{path}: {error}")))?;
        for (kind, note) in notes {
            sprites.warnings.push((kind, format!("{path}: {note}")));
        }
    }
    Ok(sprites)
}
