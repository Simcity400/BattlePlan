use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_layers::content::diagnostics::Once as OnceLock;
use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_parser::{coverage::Coverage, parser::Item, tokens::Token};
use content_reader_script::{key_names::KeyNames, native::{self, Shape}};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Default, Debug, Clone)]
pub struct Upgrade {
    pub name: Option<Vec<u8>>,
    pub bonus_raw: i64,
    pub cost_raw: i64,
}
#[derive(Default, Debug, Clone)]
pub struct Group {
    pub name: Option<Vec<u8>>,
    pub upgrade_type: Option<Vec<u8>>,
    pub upgrades: Vec<Vec<u8>>,
}
#[derive(Default, Debug)]
pub struct Catalog {
    pub upgrades: BTreeMap<Token, Upgrade>,
    pub groups: BTreeMap<Token, Group>,
    pub warnings: Vec<String>,
    coverage: Coverage,
    inline: BTreeSet<Token>,
    ambiguous: BTreeSet<Token>,
}
impl Catalog {
    pub fn upgrade(&self, name: &[u8]) -> Result<&Upgrade, String> {
        let identity = String::from_utf8_lossy(name);
        let token = Token::c_str(name);
        if self.ambiguous.contains(&token) {
            return Err(format!(
                "upgrade {identity} has distinct inline definitions"
            ));
        }
        if let Some(why) = self.coverage.unknown(&identity) {
            return Err(why.to_string());
        }
        self.upgrades
            .get(&token)
            .ok_or_else(|| format!("upgrade {identity} definition missing"))
    }
    pub fn group(&self, name: &[u8]) -> Result<&Group, String> {
        let identity = String::from_utf8_lossy(name);
        if let Some(why) = self.coverage.unknown(&identity) {
            return Err(why.to_string());
        }
        if let Some(group) = self.groups.get(&Token::c_str(name)) {
            return Ok(group);
        }
        let mut typed = self.groups.values().filter(|group| group.upgrade_type.as_deref() == Some(name));
        match (typed.next(), typed.next()) {
            (Some(group), None) => Ok(group),
            (Some(_), Some(_)) => Err(format!("upgrade type {identity} is declared by more than one upgrade group")),
            (None, _) => Err(format!("upgrade group {identity} definition missing")),
        }
    }
    pub fn screen_name(&self, upgrade: &[u8]) -> Result<&[u8], String> {
        if let Some(name) = self.upgrade(upgrade)?.name.as_deref() {
            return Ok(name);
        }
        let identity = String::from_utf8_lossy(upgrade);
        let mut holding = self.groups.values().filter(|group| group.upgrades.iter().any(|listed| listed.as_slice() == upgrade));
        match (holding.next(), holding.next()) {
            (Some(group), None) => group.name.as_deref().ok_or_else(|| format!("upgrade {identity} has no name, and neither has its group")),
            (Some(_), Some(_)) => Err(format!("upgrade {identity} has no name and is listed by more than one upgrade group")),
            (None, _) => Err(format!("upgrade {identity} has no name and no upgrade group lists it")),
        }
    }
}
#[derive(Clone, Copy)]
enum Node {
    File,
    Upgrade,
    Group,
    Uniform,
    Mtth,
}
fn parse(bytes: &[u8], names: &KeyNames, groups: bool) -> native::Read {
    native::read(
        bytes,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        &mut |node, field| match node {
            Node::File => Shape::Object(if groups { Node::Group } else { Node::Upgrade }),
            Node::Upgrade => match field.keyword().as_deref() {
                Some(b"name" | b"desc" | b"icon" | b"upgrade_cost" | b"bonus") => Shape::One,
                Some(b"ai_will_do") => Shape::Object(Node::Mtth),
                _ => Shape::Skip,
            },
            Node::Group => match field.keyword().as_deref() {
                Some(
                    b"name"
                    | b"desc"
                    | b"icon"
                    | b"upgrade_type"
                    | b"default_upgrade"
                    | b"display_as_percentage",
                ) => Shape::One,
                Some(b"upgrades") => Shape::Statements(Node::Uniform),
                _ => Shape::Skip,
            },
            Node::Uniform if groups && field.opens() => Shape::Object(Node::Upgrade),
            Node::Uniform if groups => Shape::One,
            Node::Uniform => Shape::One,
            Node::Mtth => native::mean_time_to_happen(field),
        },
    )
}
fn upgrade(catalog: &mut Catalog, item: &Item) {
    let Some(fields) = item.value.items() else {
        return;
    };
    let name = item.key.as_deref().unwrap_or_default();
    catalog.coverage.add(&String::from_utf8_lossy(name));
    let target = catalog
        .upgrades
        .entry(Token::c_str(item.key.as_deref().unwrap_or_default()))
        .or_default();
    for field in fields {
        if field.keyword_is("name") {
            target.name = field.value.scalar().map(<[u8]>::to_vec);
        }
        if field.keyword_is("bonus") {
            target.bonus_raw = content_reader_script::modifiers::stored(field);
        }
        if field.keyword_is("upgrade_cost") {
            target.cost_raw = content_reader_script::modifiers::stored(field);
        }
    }
}
pub fn cached(layers: &ResolvedLayers) -> Result<Arc<Catalog>, String> {
    let memo = layers.derived::<OnceLock<Result<Arc<Catalog>, String>>>();
    memo.get_or_init(|| {
        let names = layers.key_names(content_reader_defines::defines::read).map_err(|why| why.to_string())?;
        let mut catalog = Catalog::default();
        for (folder, groups) in [
            ("common/factions/member_upgrades/", false),
            ("common/factions/member_upgrades/member_groups/", true),
        ] {
            for path in
                script_files::paths(layers, folder, Some(".txt")).map_err(|why| why.to_string())?
            {
                catalog.coverage.next_file();
                let read = parse(
                    &path.read(layers).map_err(|why| why.to_string())?,
                    &names,
                    groups,
                );
                for item in &read.items {
                    if groups {
                        let Some(fields) = item.value.items() else {
                            continue;
                        };
                        let token = Token::c_str(item.key.as_deref().unwrap_or_default());
                        let mut selected = Vec::new();
                        for field in fields {
                            if field.keyword_is("upgrades") {
                                for value in field.value.items().unwrap_or_default() {
                                    if value.value.items().is_some() {
                                        let token =
                                            Token::c_str(value.key.as_deref().unwrap_or_default());
                                        if catalog.upgrades.contains_key(&token) {
                                            catalog.ambiguous.insert(token.clone());
                                        }
                                        catalog.inline.insert(token);
                                        upgrade(&mut catalog, value);
                                        if let Some(key) = &value.key {
                                            selected.push(key.clone());
                                        }
                                    } else if let Some(name) = value.value.scalar() {
                                        selected.push(name.to_vec());
                                    }
                                }
                            }
                        }
                        catalog.coverage.add(&String::from_utf8_lossy(
                            item.key.as_deref().unwrap_or_default(),
                        ));
                        let group = catalog.groups.entry(token).or_default();
                        group.upgrades.extend(selected);
                        for field in fields {
                            if field.keyword_is("name") {
                                group.name = field.value.scalar().map(<[u8]>::to_vec);
                            }
                            if field.keyword_is("upgrade_type") {
                                group.upgrade_type = field.value.scalar().map(<[u8]>::to_vec);
                            }
                        }
                    } else {
                        let token = Token::c_str(item.key.as_deref().unwrap_or_default());
                        if catalog.inline.contains(&token) {
                            catalog.ambiguous.insert(token);
                        }
                        upgrade(&mut catalog, item);
                    }
                }
                if let Some(why) = read.unsettled {
                    return Err(format!("faction upgrades in {path}: {why}"));
                }
                catalog.warnings.extend(
                    read.misreads
                        .iter()
                        .map(|why| format!("faction upgrades in {path}: {why}")),
                );
            }
        }
        Ok(Arc::new(catalog))
    })
    .clone()
}
