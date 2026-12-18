
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use content_reader_parser::parser::c_string;
use crate::{native::{self, Field, Kind, Shape}, scope::{self, Names, Scope}, trigger_keys::{self, CountTriggerNames, Reader, ScopeStep}};

use crate::effect_names::EffectNames;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyNames {
    pub scripted: BTreeSet<Vec<u8>>,
    pub scripted_effects: BTreeSet<Vec<u8>>,
    pub counts: CountTriggerNames,
    pub countries: BTreeSet<Vec<u8>>,
    pub aliases: BTreeSet<Vec<u8>>,
    pub characters: BTreeSet<Vec<u8>>,
    pub province_buildings: BTreeMap<Vec<u8>, Option<bool>>,
    pub effects: EffectNames,
    pub sub_units: Option<crate::sub_units::SubUnits>,
    pub template_columns: Option<Result<[i32; 3], String>>,
}

pub type SharedKeyNames = std::sync::Arc<dyn std::ops::Deref<Target = KeyNames> + Send + Sync>;

pub type KeyNamesSource<'a, L> = &'a (dyn Fn(&L) -> std::io::Result<SharedKeyNames> + Sync);
pub type TriggerNamesRead<L> = fn(&L) -> std::io::Result<std::sync::Arc<KeyNames>>;
pub type KeyNamesRead<L> = fn(&L) -> std::io::Result<SharedKeyNames>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    IdeaTags,
    StaticModifiers,
    BeforeBuildings,
    Late,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Load {
    Conditional,
    Coded(u32, Reader),
    Scope,
    OneValue,
    Invalid,
    Unknown(String),
}

impl Load {
    pub fn adds_child(&self) -> Option<bool> {
        match self {
            Self::Coded(..) | Self::Scope | Self::OneValue => Some(true),
            Self::Conditional | Self::Invalid => Some(false),
            Self::Unknown(_) => None,
        }
    }
}

fn is_scope_prefix(text: &str) -> bool {
    ["mio", "sp", "scope"]
        .iter()
        .any(|prefix| text.eq_ignore_ascii_case(prefix))
}

struct ScopeNames<'a> {
    names: &'a KeyNames,
    unknown: RefCell<Option<String>>,
}

impl Names for ScopeNames<'_> {
    fn is_country(&self, tag: &str) -> bool {
        self.names.countries.contains(tag.as_bytes())
            || native::fold_ascii(tag.as_bytes(), |folded| self.names.aliases.contains(folded))
    }

    fn is_character(&self, token: &str) -> bool {
        native::fold_ascii(token.as_bytes(), |folded| self.names.characters.contains(folded))
    }

    fn is_keyword(&self, text: &str) -> bool {
        if is_scope_prefix(text) {
            return true;
        }
        self.unknown.replace(Some(format!(
            "whether its prefix {text} is a lexer token is not known to the content read"
        )));
        false
    }
}

fn token_only_scope(text: &[u8], quoted: bool) -> ScopeStep {
    struct TokenOnly;

    impl Names for TokenOnly {
        fn is_country(&self, _tag: &str) -> bool {
            false
        }

        fn is_character(&self, _token: &str) -> bool {
            false
        }

        fn is_keyword(&self, text: &str) -> bool {
            is_scope_prefix(text)
        }
    }

    let Ok(text) = std::str::from_utf8(text) else {
        return ScopeStep::Unknown(UNNAMED.into());
    };
    match scope::parse(text, quoted, &TokenOnly) {
        Scope::Unknown(_) => ScopeStep::Unknown(UNNAMED.into()),
        scope => ScopeStep::Scope(scope),
    }
}

impl KeyNames {
    pub fn at(&self, point: Point) -> Self {
        let mut names = self.clone();
        match point {
            Point::IdeaTags => {
                names.scripted_effects.clear();
                names.aliases.clear();
                names.characters.clear();
                names.sub_units = None;
                names.counts = CountTriggerNames::default();
                names.province_buildings.clear();
                names.effects.terrains.clear();
                names.effects.terrains_gap = None;
                names.effects.equipment.clear();
                names.effects.equipment_gap = None;
                names.effects.equipment_upgrades.clear();
                names.effects.equipment_upgrades_gap = None;
                names.effects.modifiers = names.effects.early_modifiers.clone();
                names.effects.modifiers_gap = names.effects.early_modifiers_gap.clone();
            }
            Point::StaticModifiers | Point::BeforeBuildings => {
                names.sub_units = None;
                names.counts.buildings.clear();
                names.province_buildings.clear();
                if point == Point::StaticModifiers {
                    names.counts.resources.clear();
                    names.counts.resources_gap = None;
                }
            }
            Point::Late => {}
        }
        names
    }

    pub(crate) fn scope(&self, text: &[u8], quoted: bool) -> ScopeStep {
        let Ok(text) = std::str::from_utf8(text) else {
            return ScopeStep::Unknown(format!(
                "key {} is not UTF-8, so whether it is a scope is not read",
                String::from_utf8_lossy(text)
            ));
        };
        let names = ScopeNames {
            names: self,
            unknown: RefCell::new(None),
        };
        match scope::parse(text, quoted, &names) {
            Scope::Unknown(_) => match names.unknown.into_inner() {
                Some(why) => {
                    ScopeStep::Unknown(format!("whether key {text} is a scope is unknown: {why}"))
                }
                None => ScopeStep::NotScope,
            },
            scope => ScopeStep::Scope(scope),
        }
    }
}

pub fn file_tags(input: &[u8]) -> Vec<Vec<u8>> {
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(()),
        None,
        &mut |(), _| Shape::One,
    );
    read.items
        .iter()
        .take_while(|item| item.key.as_deref() != Some(b"}".as_slice()) || item.key_quoted)
        .filter_map(|item| {
            let key = c_string(item.key.as_deref().unwrap_or_default());
            (key.len() == 3).then(|| key.to_vec())
        })
        .collect()
}

const UNNAMED: &str = "the reader was given no content names, so whether it names a scope, a content count or a scripted trigger is not known";

pub fn load_key(names: Option<&KeyNames>, field: &Field<'_>) -> Load {
    match field.keyword_bytes() {
        Some(bytes) => native::fold_ascii(bytes, |folded| load_key_with(names, field, Some(folded))),
        None => load_key_with(names, field, None),
    }
}

pub(crate) fn load_key_with(names: Option<&KeyNames>, field: &Field<'_>, keyword: Option<&[u8]>) -> Load {
    if matches!(keyword, Some(b"else" | b"else_if")) {
        return Load::Conditional;
    }
    if let Some(keyword) = keyword {
        match trigger_keys::registered_trigger(keyword).and_then(|token| match token {
            Some(token) => trigger_keys::trigger_class(token).map(|class| Some((token, class))),
            None => Ok(None),
        }) {
            Ok(Some((token, Some((_, reader))))) => return Load::Coded(token, reader),
            Ok(Some((token, None))) => {
                return Load::Unknown(format!(
                    "trigger {token} has no class reader in the recorded trigger registry"
                ));
            }
            Ok(None) => {}
            Err(why) => return Load::Unknown(why),
        }
    }
    let text = c_string(&field.key.text);
    let mut unless_scope = None;
    if field.opens() {
        let step = match names {
            Some(names) => names.scope(text, field.key.kind == Kind::Quoted),
            None => token_only_scope(text, field.key.kind == Kind::Quoted),
        };
        match step {
            ScopeStep::Scope(_) => return Load::Scope,
            ScopeStep::NotScope => {}
            ScopeStep::Unknown(why) => unless_scope = Some(why),
        }
    }
    if let Some(keyword) = keyword {
        let count = match names {
            Some(names) => names.counts.count_kind(keyword),
            None => Err(UNNAMED.into()),
        };
        match count {
            Ok(Some(_)) => {
                return match unless_scope {
                    Some(why) => Load::Unknown(why),
                    None => Load::OneValue,
                };
            }
            Ok(None) => {}
            Err(why) => return Load::Unknown(why),
        }
    }
    if let Some(why) = unless_scope {
        return Load::Unknown(why);
    }
    let is_scripted = names.is_some_and(|names| {
        native::fold_ascii(text, |folded| names.scripted.contains(folded))
    });
    if is_scripted {
        Load::OneValue
    } else if names.is_none() {
        Load::Unknown(UNNAMED.into())
    } else {
        Load::Invalid
    }
}
