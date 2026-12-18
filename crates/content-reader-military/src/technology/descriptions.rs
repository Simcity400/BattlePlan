use super::*;
use content_reader_parser::tokens::Token;

#[derive(Clone, Debug, Default)]
pub struct Definition {
    pub id: Vec<u8>,
    pub parent: Vec<u8>,
    pub small_layout: bool,
    pub equipment: Vec<Item>,
    pub unit_bonus: Vec<Item>,
    pub modifiers: modifiers::Modifiers,
    pub modules: Vec<Item>,
    pub sub_units: Vec<Item>,
    pub buildings: Vec<(Vec<u8>, i32)>,
    pub tactics: Vec<Item>,
    pub on_research_complete: Vec<Item>,
    pub on_research_complete_limit: Vec<Item>,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub definitions: Vec<Definition>,
    by_name: BTreeMap<Vec<u8>, usize>,
    pub categories: BTreeMap<Token, Vec<u8>>,
    pub equipment: std::sync::Arc<content_reader_key_names::equipment::Database>,
    pub tactics: Option<Result<crate::combat_tactics::Database, String>>,
    pub effect_refusal: Option<String>,
    pub notes: Vec<String>,
    pub refusal: Option<String>,
}

impl Catalog {
    pub fn read(layers: &ResolvedLayers, names: &KeyNames) -> io::Result<Self> {
        let sub_units = names
            .sub_units
            .as_ref()
            .ok_or_else(|| invalid("technology description sub-unit roster absent"))?;
        let registry = units::Registry {
            units: sub_units
                .registered()
                .map(|name| name.to_ascii_lowercase())
                .collect(),
            categories: sub_units.categories().clone(),
            terrains: names.effects.terrains.clone(),
            equipment: names.effects.equipment.clone(),
        };
        let mut catalog = Self {
            equipment: content_reader_key_names::equipment::Database::shared_complete(layers, content_reader_defines::defines::read)?,
            ..Self::default()
        };
        for path in layers.directory_files("common/technology_tags", ".txt")? {
            let read = native::read_in_effect_scope(
                &path.read(layers)?,
                native::Mode::KeepMark,
                native::Top::File(Node::File),
                Some(names),
                ScopeKind::Country.bit(),
                &mut |_, field| match field.keyword().as_deref() {
                    Some(b"technology_categories") => Shape::RawList,
                    _ => Shape::Skip,
                },
            );
            if let Some(why) = &read.unsettled {
                catalog.refusal = Some(format!("{path}: technology categories unread: {why}"));
            }
            catalog.append(&read.items, &registry, names);
        }
        let tech_paths = layers.directory_files("common/technologies", ".txt")?;
        let tech_parsed: Vec<io::Result<_>> =
            content_reader_layers::parallel::map(&tech_paths, |path| {
                let bytes = path.read(layers)?;
                Ok(read_templates(&bytes, &registry, names))
            });
        for (path, item) in tech_paths.iter().zip(tech_parsed) {
            let (read, undecided, refused) = item?;
            catalog
                .notes
                .extend(read.misreads.iter().map(|note| format!("{path}: {note}")));
            if let Some(why) = &read.unsettled {
                catalog.refusal = Some(format!("{path}: technology description unread: {why}"));
            }
            if let Some(why) = undecided
                .first()
                .map(ToString::to_string)
                .or_else(|| {
                    refused
                        .iter()
                        .find(|why| !why.starts_with("technology_folders:"))
                        .cloned()
                })
            {
                catalog.effect_refusal = Some(format!("{path}: technology effects unread: {why}"));
            }
            catalog.append(&read.items, &registry, names);
        }
        if catalog
            .definitions
            .iter()
            .any(|definition| !definition.tactics.is_empty())
        {
            catalog.tactics =
                Some(crate::combat_tactics::read(layers).map_err(|why| why.to_string()));
        }
        Ok(catalog)
    }

    fn append(&mut self, roots: &[Item], registry: &units::Registry, names: &KeyNames) {
        for root in roots {
            if root.keyword_is("technology_categories") {
                for entry in root.value.items().unwrap_or_default() {
                    if let Some(name) = entry.value.scalar() {
                        self.categories
                            .entry(Token::c_str(name))
                            .or_insert_with(|| parser::c_string(name).to_vec());
                    }
                }
            }
            if !root.keyword_is("technologies") {
                continue;
            }
            for item in root.value.items().unwrap_or_default() {
                let id = parser::c_string(item.key.as_deref().unwrap_or_default());
                let identity = id.to_ascii_lowercase();
                let mut definition = Definition {
                    id: id.to_vec(),
                    ..Definition::default()
                };
                let mut max_level = 1;
                for field in item.value.items().unwrap_or_default() {
                    if field.keyword_is("parent") {
                        definition.parent = field.value.read_string().unwrap_or_default().to_vec();
                    } else if field.keyword_is("force_use_small_tech_layout") {
                        if let Some(value) = field.value.scalar().and_then(parser::read_bool) {
                            definition.small_layout = value;
                        }
                    } else if field.keyword_is("enable_equipments") {
                        definition
                            .equipment
                            .extend(field.value.items().unwrap_or_default().iter().cloned());
                    } else if field.keyword_is("enable_equipment_modules") {
                        definition
                            .modules
                            .extend(field.value.items().unwrap_or_default().iter().cloned());
                    } else if field.keyword_is("enable_subunits") {
                        definition.sub_units.push(field.clone());
                    } else if field.keyword_is("max_level") {
                        if let Some(value) = field
                            .value
                            .scalar()
                            .and_then(|value| content_reader_parser::crt::scan_i32(value).stored())
                        {
                            max_level = value;
                        }
                    } else if field.keyword_is("enable_building") {
                        let mut name = Vec::new();
                        let mut level = max_level;
                        for entry in field.value.items().unwrap_or_default() {
                            if entry.keyword_is("building") {
                                name = entry.value.read_string().unwrap_or_default().to_vec();
                            } else if entry.keyword_is("level") {
                                level = content_reader_parser::fixed5::decimal_i32(
                                    entry.value.read_string().unwrap_or_default(),
                                );
                            }
                        }
                        definition.buildings.push((name, level));
                    } else if field.keyword_is("enable_tactic") {
                        definition.tactics.push(field.clone());
                    } else if field.keyword_is("on_research_complete_limit") {
                        definition
                            .on_research_complete_limit
                            .extend(field.value.items().unwrap_or_default().iter().cloned());
                    } else if field.keyword_is("on_research_complete") {
                        let body = field.value.items().unwrap_or_default();
                        let leading = body.first().filter(|item| item.keyword_is("limit"));
                        if let Some(limit) = leading {
                            definition
                                .on_research_complete_limit
                                .extend(limit.value.items().unwrap_or_default().iter().cloned());
                        }
                        definition
                            .on_research_complete
                            .extend(body[usize::from(leading.is_some())..].iter().cloned());
                    } else if field.keyword().is_some_and(|key| {
                        registry.units.contains(&key.folded())
                            || registry.categories.contains(&key.folded())
                    }) {
                        definition.unit_bonus.push(field.clone());
                    } else if field.keyword_is("modifier") {
                        definition
                            .modifiers
                            .read_all(field.value.items().unwrap_or_default());
                    } else if field.keyword_is("custom_modifier_tooltip")
                        || field.keyword_is("hidden_modifier")
                        || field.keyword_is("added_modifier")
                        || field.key.as_deref().is_some_and(|key| {
                            modifiers::registered(key, Some(names)) == Some(true)
                        })
                    {
                        definition.modifiers.read(field);
                    }
                }
                self.by_name
                    .entry(identity)
                    .or_insert(self.definitions.len());
                self.definitions.push(definition);
            }
        }
    }

    pub fn get(&self, operand: &[u8]) -> Result<Option<&Definition>, String> {
        if let Some(why) = &self.refusal {
            return Err(why.clone());
        }
        Ok(self
            .by_name
            .get(&parser::c_string(operand).to_ascii_lowercase())
            .map(|&index| &self.definitions[index]))
    }

    pub fn template(&self, database_index: i32, id: &[u8]) -> Result<Option<&Definition>, String> {
        if let Some(why) = &self.refusal {
            return Err(why.clone());
        }
        let Some(definition) = usize::try_from(database_index)
            .ok()
            .and_then(|index| index.checked_sub(1))
            .and_then(|at| self.definitions.get(at))
        else {
            return Ok(None);
        };
        let id = parser::c_string(id);
        if !parser::c_string(&definition.id).eq_ignore_ascii_case(id) {
            return Err(format!(
                "technology {}: recorded template {database_index} is {} in the content",
                String::from_utf8_lossy(id),
                String::from_utf8_lossy(&definition.id)
            ));
        }
        Ok(Some(definition))
    }


    pub fn category(&self, operand: &[u8]) -> Result<Option<&[u8]>, String> {
        if let Some(why) = &self.refusal {
            return Err(why.clone());
        }
        Ok(self
            .categories
            .get(&Token::c_str(operand))
            .map(Vec::as_slice))
    }
}
