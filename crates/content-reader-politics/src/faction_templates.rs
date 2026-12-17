use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_parser::{coverage::Coverage, parser::Item, tokens::Token};
use content_reader_localisation::localisation::{Argument, Localisation};
use content_reader_script::{effect_keys, localization_binding::{BoundLocalization, BoundNode, BoundValue, FormattedLocalization}, key_names::KeyNames, modifiers, native::{self, Shape}};
use std::{collections::BTreeMap, io, sync::Arc};

#[derive(Debug, Default)]
pub struct Catalog {
    definitions: BTreeMap<Token, BoundLocalization>,
    icons: BTreeMap<Token, Vec<u8>>,
    names: Coverage,
    icon_sources: Coverage,
    pub warnings: Vec<String>,
}

impl Catalog {
    pub fn get(&self, token: &str) -> Result<Option<&BoundLocalization>, String> {
        let token = Token::c_str(token.as_bytes());
        if let Some(why) = self.names.unknown(&identity(&token)) {
            return Err(why.to_string());
        }
        Ok(self.definitions.get(&token))
    }
    pub fn icon(&self, token: &str) -> Result<Option<&[u8]>, String> {
        let token = Token::c_str(token.as_bytes());
        if let Some(why) = self.icon_sources.unknown(&identity(&token)) {
            return Err(why.to_string());
        }
        Ok(self.icons.get(&token).map(Vec::as_slice))
    }
}

fn identity(token: &Token) -> String {
    match token {
        Token::Rejected => "\0".into(),
        Token::Name(name) => String::from_utf8_lossy(name).into_owned(),
    }
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Template,
    UniformGoal,
    Goal,
    Ratio,
    MinMax,
    Sections,
    Section,
    Modifier(modifiers::Node),
    Rule(content_reader_script::idea_fields::RuleNode),
    Trigger(content_reader_script::trigger_grammar::Node),
    Mtth,
}

pub(crate) fn parse(bytes: &[u8], names: &KeyNames) -> native::Read {
    parse_top(bytes, names, Node::File)
}

pub(crate) fn parse_goal_file(bytes: &[u8], names: &KeyNames) -> native::Read {
    parse_top(bytes, names, Node::UniformGoal)
}

fn parse_top(bytes: &[u8], names: &KeyNames, top: Node) -> native::Read {
    let registry = |key: &[u8]| modifiers::registered(key, Some(names));
    let mut undecided = Vec::new();
    let mut triggers = content_reader_script::trigger_grammar::Shaper::new(Some(names));
    native::read(
        bytes,
        native::Mode::KeepMark,
        native::Top::File(top),
        Some(names),
        &mut |node, field| match node {
            Node::File => Shape::Object(Node::Template),
            Node::Template => match field.keyword().as_deref() {
                Some(b"name") => {
                    effect_keys::bound_localization_shape(field).map(|()| Node::Template)
                }
                Some(b"icon" | b"can_leader_join_other_factions" | b"manifest") => Shape::One,
                Some(b"color") => Shape::Color,
                Some(b"visible" | b"available") => Shape::Trigger,
                Some(b"default_rules") => Shape::List,
                Some(b"goals") => Shape::Statements(Node::UniformGoal),
                _ => Shape::Skip,
            },
            Node::UniformGoal if field.opens() => Shape::Object(Node::Goal),
            Node::UniformGoal => Shape::One,
            Node::Goal => match field.keyword().as_deref() {
                Some(b"name" | b"description") => {
                    effect_keys::bound_localization_shape(field).map(|()| Node::Goal)
                }
                Some(
                    b"id" | b"group" | b"category" | b"locked_goal" | b"is_manifest"
                    | b"auto_complete",
                ) => Shape::One,
                Some(b"allowed" | b"visible" | b"available" | b"completed" | b"cancel") => {
                    Shape::Trigger
                }
                Some(
                    b"select_effect" | b"complete_effect" | b"cancel_effect" | b"remove_effect",
                ) => Shape::EffectIn(4),
                Some(b"ai_will_do") => Shape::Object(Node::Mtth),
                Some(b"ratio_progress") => Shape::ObjectOrSkip(Node::Ratio),
                _ => Shape::Skip,
            },
            Node::Ratio => match field.keyword().as_deref() {
                Some(b"min" | b"max" | b"total_amount" | b"completed_amount") => Shape::One,
                Some(b"total_amount_custom_tooltip" | b"completed_amount_custom_tooltip") => {
                    effect_keys::bound_localization_shape(field).map(|()| Node::Ratio)
                }
                Some(b"scale" | b"reversed") => {
                    Shape::Object(Node::Modifier(modifiers::Node::Targeted))
                }
                Some(b"range") => Shape::Object(Node::MinMax),
                Some(b"total_amount_collection" | b"completed_amount_collection") => {
                    Shape::ObjectIfOpen(Node::Trigger(content_reader_script::trigger_grammar::Node::KeyReader(
                        crate::collections::COLLECTION_KEY_READER,
                    )))
                }
                Some(b"progress_sections") => Shape::Statements(Node::Sections),
                _ => Shape::Skip,
            },
            Node::MinMax if matches!(field.keyword().as_deref(), Some(b"min" | b"max")) => {
                Shape::One
            }
            Node::MinMax => Shape::Skip,
            Node::Sections if field.key.text.is_empty() => Shape::Skip,
            Node::Sections => Shape::Object(Node::Section),
            Node::Section => match field.keyword().as_deref() {
                Some(b"min" | b"max") => Shape::One,
                Some(b"modifier") => Shape::Object(Node::Modifier(modifiers::Node::Targeted)),
                Some(b"rule") => Shape::Object(Node::Rule(content_reader_script::idea_fields::RuleNode::Rule)),
                Some(b"on_activate" | b"on_deactivate") => Shape::EffectIn(4),
                _ => Shape::Skip,
            },
            Node::Modifier(node) => {
                let shape =
                    modifiers::shape(node, field, &registry, &mut undecided).map(Node::Modifier);
                if let Some(why) = undecided.last() {
                    Shape::Unsettled(why.to_string())
                } else {
                    shape
                }
            }
            Node::Rule(node) => content_reader_script::idea_fields::rule_field(node, field).map(Node::Rule),
            Node::Trigger(node) => triggers.shape(node, field).map(Node::Trigger),
            Node::Mtth => native::mean_time_to_happen(field),
        },
    )
}

fn apply(catalogue: &mut Catalog, items: &[Item]) {
    for item in items {
        let Some(fields) = item.value.items() else {
            continue;
        };
        let token = Token::c_str(item.key.as_deref().unwrap_or_default());
        let found = catalogue.definitions.entry(token.clone()).or_default();
        for field in fields {
            if field.keyword_is("name") {
                *found = BoundLocalization::from_value(&field.value);
                catalogue.names.replace(&identity(&token));
            } else if field.keyword_is("icon")
                && let Some(icon) = field.value.scalar()
            {
                catalogue.icons.insert(token.clone(), icon.to_vec());
                catalogue.icon_sources.replace(&identity(&token));
            }
        }
    }
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Catalog> {
    let names = layers.key_names()?;
    let mut result = Catalog::default();
    for path in script_files::paths(layers, "common/factions/templates/", Some(".txt"))? {
        result.names.next_file();
        result.icon_sources.next_file();
        let file = parse(&path.read(layers)?, &names);
        apply(&mut result, &file.items);
        result.warnings.extend(
            file.misreads
                .iter()
                .map(|why| format!("Faction templates in {path}: {why}")),
        );
        if let Some(why) = file.unsettled {
            result.names.gap(&path.text(), why.to_string());
            result.icon_sources.gap(&path.text(), why.to_string());
        }
    }
    Ok(result)
}

enum BoundArgument {
    Text(String),
    Token(i32),
}

fn formatted(
    value: &FormattedLocalization,
    arguments: &[(&str, Argument<'_>)],
    localisation: &Localisation,
    token_of: &mut impl FnMut(&[u8]) -> Result<Option<u32>, String>,
) -> Result<BoundArgument, String> {
    match value {
        FormattedLocalization::Key(key) => localisation
            .localise_with(key, arguments)
            .map(BoundArgument::Text)
            .map_err(|why| why.to_string()),
        FormattedLocalization::Token(token) => token_of(token)?
            .map(|token| BoundArgument::Token(token as i32))
            .ok_or_else(|| {
                format!(
                    "faction bound localisation token {} is absent from lexical tokens",
                    String::from_utf8_lossy(token)
                )
            }),
        FormattedLocalization::Formatter { formatter, .. } => Err(format!(
            "faction bound localisation formatter {} requires core registry callback",
            String::from_utf8_lossy(formatter)
        )),
    }
}

pub fn bound_name(
    bound: &BoundLocalization,
    localisation: &Localisation,
    mut token_of: impl FnMut(&[u8]) -> Result<Option<u32>, String>,
) -> Result<String, String> {
    enum Work<'a> {
        Node(usize),
        Value(&'a FormattedLocalization),
        CheckName(&'a [u8]),
        Finish(&'a BoundNode),
    }
    let mut work = vec![Work::Node(0)];
    let mut values = Vec::new();
    while let Some(next) = work.pop() {
        match next {
            Work::Node(index) => {
                let node = bound
                    .nodes
                    .get(index)
                    .ok_or("faction bound localisation node is absent")?;
                work.push(Work::Finish(node));
                for argument in node.arguments.iter().rev() {
                    work.push(Work::CheckName(&argument.name));
                    work.push(match &argument.value {
                        BoundValue::Localization(value) => Work::Value(value),
                        BoundValue::Node(child) => {
                            if *child <= index {
                                return Err(
                                    "faction bound localisation child is not a later preorder node"
                                        .into(),
                                );
                            }
                            Work::Node(*child)
                        }
                    });
                }
            }
            Work::Value(value) => values.push(formatted(value, &[], localisation, &mut token_of)?),
            Work::CheckName(name) => {
                std::str::from_utf8(name)
                    .map_err(|_| "faction bound argument name is not UTF-8")?;
            }
            Work::Finish(node) => {
                let first = values
                    .len()
                    .checked_sub(node.arguments.len())
                    .ok_or("faction bound localisation lacks argument values")?;
                let inputs: Vec<_> = values.drain(first..).collect();
                let arguments = node
                    .arguments
                    .iter()
                    .zip(&inputs)
                    .map(|(argument, value)| {
                        let name = std::str::from_utf8(&argument.name)
                            .map_err(|_| "faction bound argument name is not UTF-8")?;
                        Ok((
                            name,
                            match value {
                                BoundArgument::Text(text) => Argument::Text(text),
                                BoundArgument::Token(token) => Argument::Int32(*token),
                            },
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                values.push(formatted(
                    &node.key,
                    &arguments,
                    localisation,
                    &mut token_of,
                )?);
            }
        }
    }
    match values
        .pop()
        .ok_or("faction bound localisation node is absent")?
    {
        BoundArgument::Text(text) => Ok(text),
        BoundArgument::Token(_) => {
            Err("faction bound root returns a token integer, not the string variant".into())
        }
    }
}

pub trait FactionTemplateProducts {
    fn faction_templates(&self) -> Result<Arc<crate::faction_templates::Catalog>, String>;
    fn faction_templates_read(&self) -> bool;
    fn faction_template_diagnostics(&self) -> Vec<String>;
}

impl FactionTemplateProducts for ResolvedLayers {
    fn faction_templates(&self) -> Result<Arc<crate::faction_templates::Catalog>, String> {
        self.retained_product_with_errors("faction templates", 1, &[], true, crate::faction_templates::read)
            .map_err(|error| format!("Faction templates are unreadable: {error}"))
    }

    fn faction_templates_read(&self) -> bool {
        self.retained_value::<crate::faction_templates::Catalog>("faction templates", 1, &[]).is_some()
    }

    fn faction_template_diagnostics(&self) -> Vec<String> {
        self.retained_value::<crate::faction_templates::Catalog>("faction templates", 1, &[])
            .and_then(Result::ok)
            .map_or_else(Vec::new, |templates| templates.warnings.clone())
    }
}
