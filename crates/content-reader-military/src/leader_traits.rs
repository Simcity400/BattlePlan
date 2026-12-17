use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_parser::{coverage::{Coverage, Gap}, parser::{Item, Unheld}, tokens::{self, Token}};
use content_reader_script::{key_names::KeyNames, modifiers::{self, EquipmentBonus, Modifier, Modifiers, TargetedModifier}, native::{self, Shape}};
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LeaderTrait {
    pub token: String,
    pub modifiers: Modifiers,
    pub command: Vec<Modifier>,
    pub equipment_bonuses: Vec<EquipmentBonus>,
    pub targeted: Vec<TargetedModifier>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TraitFile {
    pub traits: Vec<LeaderTrait>,
    pub refused: Option<String>,
    pub refused_tokens: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Top,
    Table,
    Trait,
    Strategy,
    Mtth,
    Modifier(modifiers::Node),
}

pub fn parse(input: &[u8], names: &KeyNames) -> TraitFile {
    let mut undecided = Vec::new();
    let mut entries = 0_usize;
    let mut stop: Option<(usize, String)> = None;
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::Top),
        Some(names),
        &mut |node, field| {
            let shape = match node {
                Node::Top if field.keyword_is("leader_traits") => Shape::Object(Node::Table),
                Node::Top => Shape::Skip,
                Node::Table => {
                    entries += 1;
                    Shape::Object(Node::Trait)
                }
                Node::Trait => match field.keyword().as_deref() {
                    Some(b"equipment_bonus") => {
                        Shape::Object(Node::Modifier(modifiers::Node::EquipmentBonuses))
                    }
                    Some(
                        b"sprite"
                        | b"random"
                        | b"command_power"
                        | b"command_cap_increase"
                        | b"command_cap_cost",
                    ) => Shape::One,
                    Some(b"ai_will_do") => Shape::Object(Node::Mtth),
                    Some(b"available") => Shape::Trigger,
                    Some(b"ai_strategy") => Shape::Object(Node::Strategy),
                    Some(b"targeted_modifier") => {
                        Shape::Object(Node::Modifier(modifiers::Node::Targeted))
                    }
                    _ => modifiers::shape(
                        modifiers::Node::Modifier,
                        field,
                        modifiers::UNKNOWN,
                        &mut undecided,
                    )
                    .map(Node::Modifier),
                },
                Node::Strategy => match field.keyword().as_deref() {
                    Some(b"id" | b"target" | b"type" | b"value" | b"target_country") => Shape::One,
                    _ => {
                        undecided.push(modifiers::Undecided::untraced(
                            field,
                            "the strategy type's own reader",
                        ));
                        Shape::Skip
                    }
                },
                Node::Mtth => native::mean_time_to_happen(field),
                Node::Modifier(modifier) => {
                    modifiers::shape(modifier, field, modifiers::UNKNOWN, &mut undecided)
                        .map(Node::Modifier)
                }
            };
            if stop.is_none()
                && let Some(first) = undecided.first()
            {
                stop = Some((entries.saturating_sub(1), first.to_string()));
            }
            shape
        },
    );
    let mut file = TraitFile {
        notes: read.misreads.iter().map(ToString::to_string).collect(),
        ..TraitFile::default()
    };
    if stop.is_none()
        && let Some(unsettled) = &read.unsettled
    {
        stop = Some((
            entries.saturating_sub(1),
            format!("{unsettled}; any trait the rest of the file defines is unknown"),
        ));
    }
    let entries = read
        .items
        .iter()
        .filter(|item| item.keyword_is("leader_traits"))
        .flat_map(|item| item.value.items().unwrap_or_default());
    let mut read_traits = Vec::new();
    let mut scans = modifiers::ScanFailures::default();
    for (index, entry) in entries.enumerate() {
        let token = match entry.key_str() {
            Ok(token) => token.to_owned(),
            Err(_) => entry
                .key
                .as_deref()
                .unwrap_or_default()
                .escape_ascii()
                .to_string(),
        };
        let found = read_trait(entry, entry.value.items().unwrap_or_default());
        if let Err(cause) = &found
            && stop.as_ref().is_none_or(|(at, _)| index < *at)
        {
            stop = Some((index, cause.clone()));
        }
        if let Ok(trait_) = &found {
            scans.modifiers(&token, &trait_.modifiers);
            for group in &trait_.targeted {
                scans.modifiers(&token, &group.modifiers);
            }
            for bonus in &trait_.equipment_bonuses {
                scans.scan(&token, &bonus.values);
            }
        }
        read_traits.push((token, found));
    }
    for (index, (token, found)) in read_traits.into_iter().enumerate() {
        match &stop {
            Some((at, _)) if index >= *at => file.refused_tokens.push(token),
            _ => file.traits.extend(found.ok()),
        }
    }
    file.notes.extend(scans.warning());
    file.refused = stop.map(|(_, reason)| reason);
    file
}

fn read_trait(entry: &Item, fields: &[Item]) -> Result<LeaderTrait, String> {
    let mut unheld = Unheld::default();
    let mut found = LeaderTrait {
        token: unheld
            .keep("a trait's token", entry.key_str())
            .unwrap_or_default()
            .to_owned(),
        ..LeaderTrait::default()
    };
    for field in fields {
        match field.keyword().map(|keyword| keyword.folded()).as_deref() {
            Some(b"equipment_bonus") => found.equipment_bonuses.extend(
                modifiers::equipment_bonuses(field.value.items().unwrap_or_default(), &mut unheld),
            ),
            Some(b"targeted_modifier") => {
                let targeted = modifiers::targeted(field.value.items().unwrap_or_default());
                unheld.absorb(&targeted.modifiers.unheld);
                found.targeted.push(targeted);
            }
            Some(b"available" | b"ai_will_do" | b"ai_strategy" | b"random" | b"sprite") => {}
            Some(keyword @ (b"command_power" | b"command_cap_increase" | b"command_cap_cost")) => {
                let Some(value) = modifiers::read_fixed5(field) else {
                    continue;
                };
                let name = String::from_utf8_lossy(keyword).into_owned();
                let (Some(key), Some(text)) = (
                    unheld.keep("a command field's key", field.key_str()),
                    unheld.keep(
                        "a command field's value",
                        content_reader_parser::parser::text(field.value.scalar().unwrap_or_default()),
                    ),
                ) else {
                    continue;
                };
                found.command.retain(|entry| entry.name != name);
                found.command.push(Modifier {
                    key: key.to_owned(),
                    name,
                    text: text.to_owned(),
                    value,
                });
            }
            _ => found.modifiers.read(field),
        }
    }
    unheld.absorb(&found.modifiers.unheld);
    match unheld.cause() {
        Some(cause) => Err(format!("trait {}: {cause}", found.token)),
        None => Ok(found),
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LeaderTraits {
    definitions: Vec<(Token, LeaderTrait)>,
    files: Vec<usize>,
    traits: BTreeMap<String, usize>,
    coverage: Coverage,
    tokens: Coverage,
}

impl LeaderTraits {
    pub fn get(&self, token: &str) -> Result<Option<&LeaderTrait>, &Gap> {
        let name = token.to_ascii_lowercase();
        match self.coverage.before_first(&name) {
            Some(gap) => Err(gap),
            None => Ok(self.traits.get(&name).map(|at| &self.definitions[*at].1)),
        }
    }

    pub fn first_ordinal(&self, token: &str) -> Result<Option<u32>, &Gap> {
        let name = token.to_ascii_lowercase();
        match self.coverage.before_first(&name) {
            Some(gap) => Err(gap),
            None => Ok(self.traits.get(&name).map(|at| *at as u32 + 1)),
        }
    }

    pub fn by_ordinal(&self, ordinal: u32) -> Option<&LeaderTrait> {
        let index = usize::try_from(ordinal).ok()?.checked_sub(1)?;
        let (_, found) = self.definitions.get(index)?;
        self.coverage
            .gap_before(self.files[index])
            .is_none()
            .then_some(found)
    }

    pub fn by_token(&self, token: &Token) -> Result<Option<&LeaderTrait>, &Gap> {
        if let Some(gap) = self.tokens.before_first(&token_key(token)) {
            return Err(gap);
        }
        Ok(tokens::first(
            self.definitions.iter().map(|(token, found)| (token, found)),
            token,
        ))
    }
}

fn token_key(token: &Token) -> String {
    match token {
        Token::Rejected => "\0".to_owned(),
        Token::Name(name) => String::from_utf8_lossy(name).into_owned(),
    }
}

pub fn read(layers: &ResolvedLayers) -> io::Result<(LeaderTraits, Vec<content_reader_parser::Diagnostic>)> {
    let cached = layers.retained_product("leader-traits-v1", 1, &[], |layers| {
        layers.cached_content("combat", "leader_traits", 1, |layers| {
            let mut warnings = Vec::new();
            let mut result = LeaderTraits::default();
            let names = layers.key_names()?;
            let paths = script_files::paths(layers, "common/country_leader/", Some(".txt"))?;
            let parsed: Vec<io::Result<_>> = content_reader_layers::parallel::map(&paths, |path| {
                Ok(parse(&path.read(layers)?, &names))
            });
            for (path, file) in paths.iter().zip(parsed) {
                result.coverage.next_file();
                result.tokens.next_file();
                let file = file?;
                warnings.extend(file.notes.iter().map(|note| {
                    (
                        content_reader_parser::DiagnosticKind::Misread,
                        format!("Leader traits in {path}: {note}."),
                    )
                }));
                for found in file.traits {
                    let token = Token::c_str(found.token.as_bytes());
                    let name = found.token.to_ascii_lowercase();
                    result.coverage.add(&name);
                    result.tokens.add(&token_key(&token));
                    result
                        .traits
                        .entry(name)
                        .or_insert(result.definitions.len());
                    result.definitions.push((token, found));
                    result.files.push(result.coverage.file());
                }
                if let Some(reason) = file.refused {
                    result.coverage.gap(&path.text(), reason.clone());
                    result.tokens.gap(&path.text(), reason.clone());
                    warnings.push((content_reader_parser::DiagnosticKind::Unsettled, format!(
                        "Leader traits unavailable in {path}: {reason}, so the rest of the file cannot be determined; refused traits: {}",
                        if file.refused_tokens.is_empty() {
                            "none".to_owned()
                        } else {
                            file.refused_tokens.join(", ")
                        }
                    )));
                }
            }
            Ok((result, warnings))
        })
    })?;
    Ok(cached.as_ref().clone())
}
