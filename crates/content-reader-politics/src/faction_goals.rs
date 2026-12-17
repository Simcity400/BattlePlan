use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_layers::content::diagnostics::Once as OnceLock;
use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_parser::{coverage::Coverage, parser::Item, tokens::Token};
use crate::faction_templates;
use content_reader_script::localization_binding::BoundLocalization;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

#[derive(Debug, Default)]
pub struct Definition {
    pub name: BoundLocalization,
    pub description: BoundLocalization,
    pub category: Option<Vec<u8>>,
    pub group: Option<Vec<u8>>,
    pub progress_inputs: Vec<Item>,
    pub progress_sections: Vec<Vec<Item>>,
    pub progress_section_keys: Vec<Option<Vec<u8>>>,
    pub conditions: BTreeMap<String, Vec<Item>>,
    pub effects: BTreeMap<String, Vec<Item>>,
    pub flags: BTreeMap<String, Result<bool, String>>,
}

#[derive(Debug, Default)]
pub struct Catalog {
    definitions: BTreeMap<Token, Definition>,
    coverage: Coverage,
    ambiguous: BTreeSet<Token>,
    pub warnings: Vec<String>,
}
impl Catalog {
    pub fn definitions(&self) -> impl Iterator<Item = (&Token, &Definition)> {
        self.definitions.iter()
    }

    pub fn get(&self, name: &str) -> Result<Option<&Definition>, String> {
        let token = Token::c_str(name.as_bytes());
        if self.ambiguous.contains(&token) {
            return Err(format!(
                "Faction goal {name:?} names distinct inline definitions"
            ));
        }
        if let Some(why) = self.coverage.unknown(&identity(&token)) {
            return Err(why.to_string());
        }
        Ok(self.definitions.get(&token))
    }
}
fn identity(token: &Token) -> String {
    match token {
        Token::Name(name) => String::from_utf8_lossy(name).into_owned(),
        Token::Rejected => "\0".into(),
    }
}
fn apply(catalog: &mut Catalog, key: Option<&[u8]>, fields: &[Item], inline: bool) {
    let token = Token::c_str(key.unwrap_or_default());
    if inline && catalog.definitions.contains_key(&token) {
        catalog.ambiguous.insert(token.clone());
        catalog.warnings.push(format!(
            "Faction goal {:?} names distinct inline definitions",
            identity(&token)
        ));
    }
    catalog.coverage.add(&identity(&token));
    let definition = catalog.definitions.entry(token.clone()).or_default();
    for field in fields {
        if field.keyword_is("name") {
            definition.name = BoundLocalization::from_value(&field.value);
        } else if field.keyword_is("description") {
            definition.description = BoundLocalization::from_value(&field.value);
        } else if let Some(key) = ["allowed", "visible", "available", "completed", "cancel"]
            .into_iter()
            .find(|key| field.keyword_is(key))
        {
            definition
                .conditions
                .entry(key.to_owned())
                .or_default()
                .extend_from_slice(field.value.items().unwrap_or_default());
        } else if let Some(key) = [
            "select_effect",
            "complete_effect",
            "cancel_effect",
            "remove_effect",
        ]
        .into_iter()
        .find(|key| field.keyword_is(key))
        {
            definition
                .effects
                .entry(key.to_owned())
                .or_default()
                .extend_from_slice(field.value.items().unwrap_or_default());
        } else if let Some(key) = ["locked_goal", "is_manifest", "auto_complete"]
            .into_iter()
            .find(|key| field.keyword_is(key))
        {
            definition.flags.insert(
                key.to_owned(),
                content_reader_parser::fields::boolean(&field.value, key).map_err(|why| why.to_string()),
            );
        } else if field.keyword_is("ratio_progress") {
            for input in field.value.items().unwrap_or_default() {
                if input.keyword_is("progress_sections") {
                    for section in input.value.items().unwrap_or_default() {
                        if let Some(body) = section.value.items() {
                            definition.progress_sections.push(body.to_vec());
                            definition
                                .progress_section_keys
                                .push(section.key.as_deref().map(<[u8]>::to_vec));
                        }
                    }
                } else {
                    if let Some(key) = input.key.as_deref() {
                        definition.progress_inputs.retain(|old| {
                            old.key
                                .as_deref()
                                .is_none_or(|old| !old.eq_ignore_ascii_case(key))
                        });
                    }
                    definition.progress_inputs.push(input.clone());
                }
            }
        } else if field.keyword_is("group") {
            definition.group = field.value.scalar().map(<[u8]>::to_vec);
        } else if field.keyword_is("category") {
            let category = field.value.scalar().unwrap_or_default();
            definition.category = [b"short_term".as_slice(), b"medium_term", b"long_term"]
                .into_iter()
                .find(|term| term.eq_ignore_ascii_case(category))
                .map(<[u8]>::to_vec);
            if definition.category.is_none() {
                catalog.warnings.push(format!(
                    "Faction goal {:?}: category {:?} selects no native term",
                    identity(&token),
                    String::from_utf8_lossy(category)
                ));
            }
        }
    }
}
pub fn cached(layers: &ResolvedLayers) -> Result<Arc<Catalog>, String> {
    let memo = layers.derived::<OnceLock<Result<Arc<Catalog>, String>>>();
    memo.get_or_init(|| {
        read(layers)
            .map(Arc::new)
            .map_err(|why| format!("Faction goals are unreadable: {why}"))
    })
    .clone()
}
pub fn read(layers: &ResolvedLayers) -> io::Result<Catalog> {
    let names = layers.key_names()?;
    let mut catalog = Catalog::default();
    for (folder, templates) in [
        ("common/factions/goals/", false),
        ("common/factions/templates/", true),
    ] {
        let paths = script_files::paths(layers, folder, Some(".txt"))?;
        let parsed: Vec<io::Result<_>> =
            content_reader_layers::parallel::map(&paths, |path| {
                let bytes = path.read(layers)?;
                let read = if templates {
                    faction_templates::parse(&bytes, &names)
                } else {
                    faction_templates::parse_goal_file(&bytes, &names)
                };
                Ok(read)
            });
        for (path, item) in paths.iter().zip(parsed) {
            let read = item?;
            catalog.coverage.next_file();
            for item in &read.items {
                let Some(fields) = item.value.items() else {
                    continue;
                };
                if templates {
                    for field in fields.iter().filter(|field| field.keyword_is("goals")) {
                        for goal in field.value.items().unwrap_or_default() {
                            if let Some(fields) = goal.value.items() {
                                apply(&mut catalog, goal.key.as_deref(), fields, true);
                            }
                        }
                    }
                } else {
                    apply(&mut catalog, item.key.as_deref(), fields, false);
                }
            }
            catalog.warnings.extend(
                read.misreads
                    .iter()
                    .map(|why| format!("Faction goals in {path}: {why}")),
            );
            if let Some(why) = read.unsettled {
                catalog.coverage.gap(&path.text(), why.to_string());
            }
        }
    }
    Ok(catalog)
}
