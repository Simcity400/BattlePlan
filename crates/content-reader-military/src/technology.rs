use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_script::key_names::KeyNames;
use content_reader_layers::ResolvedLayers;
use content_reader_parser::{fields::invalid, parser::{self, Item, fold_token}};
use content_reader_script::{modifiers, native::{self, Shape}, scope::ScopeKind};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
mod descriptions;
pub(crate) mod units;
pub use descriptions::{Catalog, Definition};


pub type EquipmentLinks = BTreeMap<String, Option<String>>;
type ParsedPresentation = (Vec<Template>, Vec<content_reader_parser::Diagnostic>);
type ParseError = (content_reader_parser::DiagnosticKind, io::Error, bool);

#[derive(Debug)]
struct NativeEnabler {
    candidate: EquipmentName,
    unresolved: bool,
}

#[derive(Debug)]
pub struct Template {
    pub token: String,
    pub database_index: Option<u32>,
    pub presentation: Result<PresentationName, String>,
    pub parent: Result<Option<String>, String>,
    pub equipment: Option<String>,
    pub folders: Vec<String>,
    enablers: Vec<NativeEnabler>,
}

fn equipment_links(definitions: &[Template]) -> EquipmentLinks {
    let mut links = EquipmentLinks::new();
    let mut seen = BTreeSet::new();
    for definition in definitions {
        if seen.insert(definition.token.to_ascii_lowercase()) {
            links.insert(definition.token.clone(), definition.equipment.clone());
        }
    }
    links
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Technologies,
    Technology,
    Path,
    Folder,
    Scalars,
    Building,
    Mtth,
    Uniform,
    Effect,
    Unit(units::Node),
    Modifier(modifiers::Node),
}

pub fn parse_equipment(
    input: &[u8],
    names: &KeyNames,
) -> io::Result<(EquipmentLinks, Vec<content_reader_parser::Diagnostic>)> {
    parse_with_registry(input, &units::Registry::default(), names)
        .map(|(definitions, notes)| (equipment_links(&definitions), notes))
        .map_err(|(_, error, _)| error)
}

fn parse_with_registry(
    input: &[u8],
    registry: &units::Registry,
    names: &KeyNames,
) -> Result<ParsedPresentation, ParseError> {
    parse_with_tokens_opt(input, registry, Some(names), &mut Vec::new())
}

fn parse_with_registry_opt(
    input: &[u8],
    registry: &units::Registry,
    names: Option<&KeyNames>,
) -> Result<ParsedPresentation, ParseError> {
    parse_with_tokens_opt(input, registry, names, &mut Vec::new())
}

fn parse_with_tokens(
    input: &[u8],
    registry: &units::Registry,
    names: &KeyNames,
    tokens: &mut Vec<String>,
) -> Result<ParsedPresentation, ParseError> {
    parse_with_tokens_opt(input, registry, Some(names), tokens)
}

fn parse_with_tokens_opt(
    input: &[u8],
    registry: &units::Registry,
    names: Option<&KeyNames>,
    tokens: &mut Vec<String>,
) -> Result<ParsedPresentation, ParseError> {
    let (read, undecided, refused) = read_templates_with_tokens_opt(input, registry, names, tokens);
    if let Some(cause) = read.unsettled {
        return Err((cause.kind, invalid(format!("technology: {cause}")), true));
    }
    if let Some(cause) = refused.first() {
        return Err((content_reader_parser::DiagnosticKind::Refused, invalid(cause), false));
    }
    if let Some(cause) = undecided.first() {
        return Err((
            content_reader_parser::DiagnosticKind::Unsettled,
            invalid(format!("technology: {cause}")),
            false,
        ));
    }
    let mut definitions = Vec::new();
    let mut folder_notes = Vec::new();
    for root in read
        .items
        .iter()
        .filter(|item| item.keyword_is("technologies"))
    {
        for technology in root.value.items().unwrap_or_default() {
            let token = std::str::from_utf8(content_reader_parser::parser::c_string(
                technology.key.as_deref().unwrap_or_default(),
            ))
            .map_err(|_| {
                (
                    content_reader_parser::DiagnosticKind::Refused,
                    invalid("technology token is not UTF-8"),
                    false,
                )
            })?;
            let parent = technology
                .value
                .items()
                .unwrap_or_default()
                .iter()
                .rfind(|field| field.keyword_is("parent"))
                .map(|parent| {
                    parent
                        .value
                        .c_str()
                        .map_err(|error| format!("technology {token} parent: {error}"))
                        .map(str::to_owned)
                })
                .transpose();
            let mut unlocks: Vec<String> = Vec::new();
            let mut conditional = false;
            let mut candidates = Vec::new();
            let mut native_enablers = Vec::new();
            let mut placed: Vec<String> = Vec::new();
            for field in technology.value.items().unwrap_or_default() {
                if field.keyword_is("folder") {
                    if let Some(name) = field
                        .value
                        .items()
                        .unwrap_or_default()
                        .iter()
                        .rfind(|item| item.keyword_is("name"))
                    {
                        match name.value.read_str() {
                            Ok(name) => {
                                if !placed.iter().any(|old| old == name) {
                                    placed.push(name.to_owned());
                                }
                            }
                            Err(error) => folder_notes.push((
                                content_reader_parser::DiagnosticKind::Refused,
                                format!("technology {token} folder name: {error}"),
                            )),
                        }
                    }
                    for position in field
                        .value
                        .items()
                        .unwrap_or_default()
                        .iter()
                        .filter(|i| i.keyword_is("position"))
                    {
                        let values = position.value.items().unwrap_or_default();
                        let valid = values.len() == 2 && values.iter().all(Item::number)
                            || values.len() == 6
                                && values[0].value_keyword().as_deref() == Some("x")
                                && values[1].value.scalar() == Some(b"=")
                                && values[2].number()
                                && values[3].value_keyword().as_deref() == Some("y")
                                && values[4].value.scalar() == Some(b"=")
                                && values[5].number();
                        if !valid {
                            return Err((
                                content_reader_parser::DiagnosticKind::Unsupported,
                                invalid(format!(
                                    "technology {token} folder position: unsupported vector form"
                                )),
                                false,
                            ));
                        }
                    }
                }
                if !field.keyword_is("enable_equipments") {
                    continue;
                }
                let mut limits = Vec::new();
                for equipment in field.value.items().unwrap_or_default() {
                    if equipment.keyword_is("limit") {
                        conditional = true;
                        limits.push(equipment.value.items().unwrap_or_default().to_vec());
                        continue;
                    }
                    if equipment.value_keyword().as_deref() == Some("limit")
                        || matches!(equipment.kind, native::Kind::Open | native::Kind::Equals)
                    {
                        return Err((
                            content_reader_parser::DiagnosticKind::Unsupported,
                            invalid(format!(
                                "technology {token} enable_equipments: unsupported conditional or nested unlock"
                            )),
                            false,
                        ));
                    }
                    let name = equipment
                        .value
                        .read_str()
                        .map_err(|e| invalid(format!("technology {token} enable_equipments: {e}")))
                        .map_err(|error| (content_reader_parser::DiagnosticKind::Refused, error, false))?;
                    if !unlocks.iter().any(|old| old.eq_ignore_ascii_case(name)) {
                        unlocks.push(name.into());
                    }
                    let candidate = EquipmentName {
                        name: name.into(),
                        limits: limits.clone(),
                    };
                    native_enablers.push(NativeEnabler {
                        candidate: candidate.clone(),
                        unresolved: !equipment.quoted() && name.starts_with('@'),
                    });
                    candidates.push(candidate);
                }
            }
            let fields = technology.value.items().unwrap_or_default();
            let force_small = parser::read_bool_field(fields, "force_use_small_tech_layout", false);
            let presentation = parent.clone().map(|parent| {
                let template_key = parent.unwrap_or_else(|| token.into());
                let template_key = if template_key.is_empty() {
                    token.to_owned()
                } else {
                    template_key
                };
                PresentationName {
                    template: template_key,
                    equipment: candidates,
                    force_small,
                }
            });
            let equipment = (!conditional && unlocks.len() == 1).then(|| unlocks.remove(0));
            definitions.push(Template {
                token: token.to_owned(),
                database_index: None,
                presentation,
                parent,
                equipment,
                folders: placed,
                enablers: native_enablers,
            });
        }
    }
    Ok((
        definitions,
        read.misreads
            .iter()
            .map(|note| (note.kind, note.to_string()))
            .chain(folder_notes)
            .collect(),
    ))
}

#[derive(Debug, PartialEq)]
pub struct PresentationName {
    pub template: String,
    pub equipment: Vec<EquipmentName>,
    pub force_small: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentName {
    pub name: String,
    pub limits: Vec<Vec<Item>>,
}

impl EquipmentName {
    pub fn admitted(
        &self,
        evaluate: &mut impl FnMut(&[Item]) -> Result<bool, String>,
    ) -> Result<bool, String> {
        for limit in &self.limits {
            if !evaluate(limit).map_err(|why| {
                format!(
                    "enable_equipments limit for {} at content load: {why}",
                    self.name
                )
            })? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl PresentationName {
    pub fn name(
        &self,
        evaluate: impl FnMut(&[Item]) -> Result<bool, String>,
        resolve: impl FnMut(&str) -> Result<Option<String>, String>,
    ) -> Result<String, String> {
        let mut children = self.children(evaluate, resolve)?;
        Ok(if children.len() == 1 {
            children.remove(0)
        } else {
            self.template.clone()
        })
    }

    pub fn children(
        &self,
        mut evaluate: impl FnMut(&[Item]) -> Result<bool, String>,
        mut resolve: impl FnMut(&str) -> Result<Option<String>, String>,
    ) -> Result<Vec<String>, String> {
        if self.force_small {
            return Ok(Vec::new());
        }
        let mut decided: Vec<(&[Item], Result<bool, usize>)> = Vec::new();
        let mut undecided: Vec<String> = Vec::new();
        let mut entries: Vec<(String, &str, BTreeSet<usize>)> = Vec::new();
        'entries: for candidate in &self.equipment {
            let mut waits = BTreeSet::new();
            for limit in &candidate.limits {
                let outcome = match decided.iter().find(|(seen, _)| *seen == limit.as_slice()) {
                    Some((_, outcome)) => *outcome,
                    None => {
                        let outcome = evaluate(limit).map_err(|why| {
                            undecided.push(format!(
                                "enable_equipments limit for {} at content load: {why}",
                                candidate.name
                            ));
                            undecided.len() - 1
                        });
                        decided.push((limit.as_slice(), outcome));
                        outcome
                    }
                };
                match outcome {
                    Ok(false) => continue 'entries,
                    Ok(true) => {}
                    Err(variable) => {
                        waits.insert(variable);
                    }
                }
            }
            entries.push((
                candidate.name.to_ascii_lowercase(),
                candidate.name.as_str(),
                waits,
            ));
        }
        let mut names: Vec<(&str, Vec<usize>)> = Vec::new();
        for (at, (folded, _, _)) in entries.iter().enumerate() {
            match names.iter_mut().find(|(name, _)| name == folded) {
                Some((_, places)) => places.push(at),
                None => names.push((folded.as_str(), vec![at])),
            }
        }
        let why = |places: &mut dyn Iterator<Item = usize>| {
            places
                .filter_map(|at| entries[at].2.first().copied())
                .min()
                .map_or_else(String::new, |variable| undecided[variable].clone())
        };
        let first: Vec<Vec<usize>> = names
            .iter()
            .map(|(_, places)| {
                places
                    .iter()
                    .enumerate()
                    .filter(|&(index, &at)| {
                        !places[..index]
                            .iter()
                            .any(|&earlier| entries[earlier].2.is_subset(&entries[at].2))
                    })
                    .map(|(_, &at)| at)
                    .collect()
            })
            .collect();
        let absent: Vec<bool> = names
            .iter()
            .map(|(_, places)| places.iter().all(|&at| !entries[at].2.is_empty()))
            .collect();
        let can_precede = |later: &[usize], first: &[usize]| {
            later.iter().any(|&at| {
                first
                    .iter()
                    .filter(|&&earlier| earlier < at)
                    .all(|&earlier| !entries[earlier].2.is_subset(&entries[at].2))
            })
        };
        let mut swaps = Vec::new();
        for a in 0..names.len() {
            for b in a + 1..names.len() {
                let (one, other) = (names[a].1.as_slice(), names[b].1.as_slice());
                if can_precede(one, other) && can_precede(other, one) {
                    swaps.push((a, b));
                }
            }
        }
        let settled = swaps.is_empty()
            && (0..names.len()).all(|name| {
                !absent[name]
                    && first[name]
                        .iter()
                        .all(|&at| entries[at].1 == entries[first[name][0]].1)
            });
        let mut child: Vec<Option<String>> = Vec::with_capacity(names.len());
        if !settled {
            let mut resolved: BTreeMap<&str, Option<String>> = BTreeMap::new();
            let variables: BTreeSet<usize> = entries
                .iter()
                .flat_map(|(_, _, waits)| waits.iter().copied())
                .collect();
            if let (1, Some(&variable)) = (variables.len(), variables.first()) {
                let mut outcomes: Vec<Vec<String>> = Vec::with_capacity(2);
                for holds in [false, true] {
                    let mut seen: Vec<&str> = Vec::new();
                    let mut shown = Vec::new();
                    for (folded, spelling, waits) in &entries {
                        if !(holds || waits.is_empty()) || seen.contains(&folded.as_str()) {
                            continue;
                        }
                        seen.push(folded.as_str());
                        let spelling: &str = *spelling;
                        let value = match resolved.get(spelling) {
                            Some(value) => value.clone(),
                            None => {
                                let value = resolve(spelling)?;
                                resolved.insert(spelling, value.clone());
                                value
                            }
                        };
                        shown.extend(value);
                    }
                    outcomes.push(shown);
                }
                return if outcomes[0] == outcomes[1] {
                    Ok(outcomes.swap_remove(1))
                } else {
                    Err(undecided[variable].clone())
                };
            }
            for (name, (_, places)) in names.iter().enumerate() {
                let mut shown: Vec<Option<String>> = Vec::new();
                if absent[name] {
                    shown.push(None);
                }
                for &at in &first[name] {
                    let spelling = entries[at].1;
                    let value = match resolved.get(spelling) {
                        Some(value) => value.clone(),
                        None => {
                            let value = resolve(spelling)?;
                            resolved.insert(spelling, value.clone());
                            value
                        }
                    };
                    if !shown.contains(&value) {
                        shown.push(value);
                    }
                }
                if shown.len() > 1 {
                    return Err(why(&mut places.iter().copied()));
                }
                child.push(shown.pop().flatten());
            }
            for &(a, b) in &swaps {
                if child[a].is_some() && child[b].is_some() && child[a] != child[b] {
                    return Err(why(&mut names[a].1.iter().chain(&names[b].1).copied()));
                }
            }
        }
        let mut order: Vec<(usize, usize)> = (0..names.len())
            .filter_map(|name| {
                names[name]
                    .1
                    .iter()
                    .copied()
                    .find(|&entry| entries[entry].2.is_empty())
                    .map(|entry| (entry, name))
            })
            .collect();
        order.sort();
        let mut children = Vec::with_capacity(order.len());
        for (entry, name) in order {
            let shown = if settled {
                resolve(entries[entry].1)?
            } else {
                child[name].take()
            };
            children.extend(shown);
        }
        Ok(children)
    }
}

#[derive(Debug)]
pub struct Database {
    pub definitions: Vec<Template>,
    pub tokens: Vec<String>,
    pub equipment_warnings: Vec<content_reader_parser::Diagnostic>,
    pub inventory_warnings: Vec<content_reader_parser::Diagnostic>,
    pub unread: Vec<UnreadFile>,
}

#[derive(Debug)]
pub struct UnreadFile {
    pub why: String,
    pub tokens: Option<BTreeSet<String>>,
}

impl Database {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let registry = units::Registry::read(layers)?;
        let names = layers.key_names(content_reader_defines::defines::read)?;
        let mut definitions = Vec::new();
        let mut tokens = Vec::new();
        let mut equipment_warnings = Vec::new();
        let mut inventory_warnings = Vec::new();
        let mut unread = Vec::new();
        let mut placed = true;
        let paths = layers.directory_files("common/technologies", ".txt")?;
        let parsed: Vec<io::Result<_>> =
            content_reader_layers::parallel::map(&paths, |path| {
                let bytes = path.read(layers)?;
                let mut file_tokens = Vec::new();
                let res = parse_with_tokens(&bytes, &registry, &names, &mut file_tokens);
                Ok((res, file_tokens))
            });
        for (path, item) in paths.iter().zip(parsed) {
            let (res, file_tokens) = item?;
            let before = tokens.len();
            tokens.extend(file_tokens);
            match res {
                Ok((read, notes)) => {
                    placed &= read.len() == tokens.len() - before;
                    for mut definition in read {
                        definition.database_index = placed
                            .then(|| u32::try_from(definitions.len() + 1).ok())
                            .flatten();
                        definitions.push(definition);
                    }
                    let notes: Vec<_> = notes
                        .into_iter()
                        .map(|(kind, note)| (kind, format!("{path}: {note}")))
                        .collect();
                    equipment_warnings.extend(notes.iter().cloned());
                    inventory_warnings.extend(notes);
                }
                Err((kind, error, stopped)) => {
                    placed = false;
                    unread.push(UnreadFile {
                        why: format!("{path}: {error}"),
                        tokens: (!stopped).then(|| {
                            tokens[before..]
                                .iter()
                                .map(|token| token.to_ascii_lowercase())
                                .collect()
                        }),
                    });
                    equipment_warnings.push((
                        kind,
                        format!("Technology equipment links unavailable in {path}: {error}"),
                    ));
                    inventory_warnings.push((
                        kind,
                        format!("{path}: technology inventory may be incomplete: {error}"),
                    ));
                }
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        tokens.retain(|token| seen.insert(token.clone()));
        Ok(Self {
            definitions,
            tokens,
            equipment_warnings,
            inventory_warnings,
            unread,
        })
    }

    pub fn equipment(&self) -> BTreeMap<String, String> {
        equipment_links(&self.definitions)
            .into_iter()
            .filter_map(|(token, equipment)| equipment.map(|equipment| (token, equipment)))
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct FolderDefinition {
    pub key: String,
    pub available: Option<Vec<Item>>,
}

impl FolderDefinition {
    pub fn shown(&self, dlcs: &std::collections::BTreeSet<String>) -> Option<bool> {
        self.available.as_deref().map_or(Some(true), |items| content_reader_script::triggers::dlc_decided(items, dlcs))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Folders {
    pub folders: Vec<FolderDefinition>,
    pub warnings: Vec<content_reader_parser::Diagnostic>,
}

pub fn read_folders(layers: &ResolvedLayers) -> io::Result<Folders> {
    let names = layers.key_names(content_reader_defines::defines::read)?;
    let mut read = Folders::default();
    for path in layers.directory_files("common/technology_tags", ".txt")? {
        match parse_folders(&path.read(layers)?, &names) {
            Ok((folders, notes)) => {
                read.warnings.extend(
                    notes
                        .into_iter()
                        .map(|(kind, note)| (kind, format!("{path}: {note}"))),
                );
                for folder in folders {
                    if read.folders.iter().any(|old| old.key == folder.key) {
                        read.warnings.push((
                            content_reader_parser::DiagnosticKind::Refused,
                            format!(
                                "{path}: research folder {} is defined again; its first definition is used",
                                folder.key
                            ),
                        ));
                    } else {
                        read.folders.push(folder);
                    }
                }
            }
            Err(error) => read.warnings.push((
                content_reader_parser::DiagnosticKind::Unsettled,
                format!("{path}: research folders unavailable: {error}"),
            )),
        }
    }
    Ok(read)
}

pub(crate) fn parse_folders(
    input: &[u8],
    names: &KeyNames,
) -> io::Result<(Vec<FolderDefinition>, Vec<content_reader_parser::Diagnostic>)> {
    #[derive(Clone, Copy)]
    enum Tag {
        File,
        Folders,
        Folder,
    }
    let read = native::read_in_effect_scope(
        input,
        native::Mode::KeepMark,
        native::Top::File(Tag::File),
        Some(names),
        ScopeKind::Country.bit(),
        &mut |node, field| match (node, field.keyword().as_deref()) {
            (Tag::File, Some(b"technology_folders")) => Shape::Object(Tag::Folders),
            (Tag::File, Some(b"technology_categories")) => Shape::RawList,
            (Tag::File, _) => Shape::Skip,
            (Tag::Folders, _) => Shape::Object(Tag::Folder),
            (Tag::Folder, Some(b"available")) => Shape::Trigger,
            (Tag::Folder, Some(b"ledger")) => Shape::One,
            (Tag::Folder, _) => Shape::Skip,
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(format!("technology folders: {cause}")));
    }
    let mut folders: Vec<FolderDefinition> = Vec::new();
    let mut notes: Vec<content_reader_parser::Diagnostic> = read
        .misreads
        .iter()
        .map(|note| (note.kind, note.to_string()))
        .collect();
    for root in read
        .items
        .iter()
        .filter(|item| item.keyword_is("technology_folders"))
    {
        for folder in root.value.items().unwrap_or_default() {
            let Ok(key) = std::str::from_utf8(content_reader_parser::parser::c_string(
                folder.key.as_deref().unwrap_or_default(),
            )) else {
                notes.push((
                    content_reader_parser::DiagnosticKind::Refused,
                    "research folder key is not UTF-8".into(),
                ));
                continue;
            };
            if key.is_empty() {
                continue;
            }
            if folders.iter().any(|old| old.key == key) {
                notes.push((
                    content_reader_parser::DiagnosticKind::Refused,
                    format!("research folder {key} is defined again; its first definition is used"),
                ));
                continue;
            }
            let available = folder
                .value
                .items()
                .unwrap_or_default()
                .iter()
                .rfind(|field| field.keyword_is("available"))
                .map(|field| field.value.items().unwrap_or_default().to_vec());
            folders.push(FolderDefinition {
                key: key.to_owned(),
                available,
            });
        }
    }
    Ok((folders, notes))
}

pub fn read_equipment(
    layers: &ResolvedLayers,
) -> io::Result<(BTreeMap<String, String>, Vec<content_reader_parser::Diagnostic>)> {
    let read = Database::read(layers)?;
    Ok((read.equipment(), read.equipment_warnings))
}

fn read_templates(
    input: &[u8],
    registry: &units::Registry,
    names: &KeyNames,
) -> (native::Read, Vec<modifiers::Undecided>, Vec<String>) {
    read_templates_with_tokens(input, registry, names, &mut Vec::new())
}

fn read_templates_with_tokens(
    input: &[u8],
    registry: &units::Registry,
    names: &KeyNames,
    tokens: &mut Vec<String>,
) -> (native::Read, Vec<modifiers::Undecided>, Vec<String>) {
    read_templates_with_tokens_opt(input, registry, Some(names), tokens)
}

fn read_templates_with_tokens_opt(
    input: &[u8],
    registry: &units::Registry,
    names: Option<&KeyNames>,
    tokens: &mut Vec<String>,
) -> (native::Read, Vec<modifiers::Undecided>, Vec<String>) {
    use Node::*;
    let mut undecided = Vec::new();
    let mut refused = Vec::new();
    let mut leading_limit = true;
    let modifier_registry = &|key: &[u8]| modifiers::registered(key, names);
    let read = native::read_in_effect_scope(
        input,
        native::Mode::KeepMark,
        native::Top::File(File),
        names,
        ScopeKind::Country.bit(),
        &mut |node, field| {
            match (node, field.keyword().as_deref()) {
                (File, Some(b"technologies")) => Shape::Object(Technologies),
                (File, Some(b"technology_categories")) => Shape::RawList,
                (File, Some(b"technology_folders")) => {
                    refused.push("technology_folders: unsupported folder database reader".into());
                    Shape::Skip
                }
                (File, _) => Shape::Skip,
                (Technologies, _) => {
                    if let Ok(token) = std::str::from_utf8(content_reader_parser::parser::c_string(&field.key.text))
                    {
                        tokens.push(token.to_owned());
                    } else {
                        refused.push("technology token is not UTF-8".into());
                    }
                    Shape::Object(Technology)
                }
                (
                    Technology,
                    Some(b"allow" | b"unlock" | b"allow_branch" | b"on_research_complete_limit"),
                ) => Shape::Trigger,
                (Technology, Some(b"ai_will_do")) => Shape::Object(Mtth),
                (Technology, Some(b"modifier")) => {
                    Shape::Object(Modifier(modifiers::Node::Modifier))
                }
                (Technology, Some(b"path")) => Shape::Object(Path),
                (Technology, Some(b"folder")) => Shape::Object(Folder),
                (Technology, Some(b"dependencies" | b"ai_research_weights")) => {
                    Shape::Object(Scalars)
                }
                (Technology, Some(b"enable_building")) => Shape::Object(Building),
                (
                    Technology,
                    Some(
                        b"categories"
                        | b"xor"
                        | b"sub_technologies"
                        | b"enable_equipment_modules"
                        | b"special_project_specialization",
                    ),
                ) => Shape::RawList,
                (Technology, Some(b"enable_equipments")) => Shape::TechnologyEquipment,
                (Technology, Some(b"enable_subunits")) if field.opens() => {
                    leading_limit = true;
                    Shape::Statements(Uniform)
                }
                (Technology, Some(b"enable_subunits")) => Shape::One,
                (Uniform, Some(b"limit")) if leading_limit => Shape::Trigger,
                (Uniform, _) => {
                    if field.key.text.is_empty() {
                        leading_limit = false;
                    }
                    if registry
                        .units
                        .contains(&content_reader_parser::parser::c_string(&field.value.text).to_ascii_lowercase())
                    {
                        Shape::One
                    } else {
                        Shape::Skip
                    }
                }
                (Technology, Some(b"on_research_complete")) => Shape::LimitedBody(Effect),
                (Effect, _) => content_reader_script::effect_keys::shape(names, field).map(|()| Effect),
                (Technology, Some(b"parent" | b"enable_tactic")) => Shape::Current,
                (
                    Technology,
                    Some(
                        b"is_special_project_tech"
                        | b"desc"
                        | b"research_cost"
                        | b"hidden"
                        | b"start_year"
                        | b"max_level"
                        | b"xp_research_bonus"
                        | b"doctrine"
                        | b"show_equipment_icon"
                        | b"show_effect_as_desc"
                        | b"force_use_small_tech_layout"
                        | b"xp_research_cost"
                        | b"xp_research_type"
                        | b"doctrine_name"
                        | b"sub_tech_index"
                        | b"xp_unlock_cost"
                        | b"xp_boost_cost",
                    ),
                ) => Shape::One,
                (Technology, Some(key))
                    if registry.units.contains(key) || registry.categories.contains(key) =>
                {
                    Shape::Object(Unit(units::Node::Stats))
                }
                (Technology, _) => modifiers::shape(
                    modifiers::Node::Modifier,
                    field,
                    modifier_registry,
                    &mut undecided,
                )
                .map(Modifier),
                (Path, Some(b"leads_to_tech" | b"research_cost_coeff" | b"ignore_for_layout")) => {
                    Shape::One
                }
                (Folder, Some(b"name")) => Shape::One,
                (Folder, Some(b"position")) if field.opens() => Shape::RawList,
                (Folder | Path, _) => Shape::Skip,
                (Scalars | Building, _) => Shape::One,
                (Mtth, _) => native::mean_time_to_happen(field),
                (Modifier(node), _) => {
                    modifiers::shape(node, field, modifier_registry, &mut undecided).map(Modifier)
                }
                (Unit(node), _) => registry
                    .shape(node, field, &mut undecided, &mut refused)
                    .map(Unit),
            }
        },
    );
    (read, undecided, refused)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Enabler {
    pub id: String,
    pub parent: Result<Option<String>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Enables {
    pub id: String,
    pub equipment: Vec<String>,
    pub parent: Result<Option<String>, String>,
    pub scripted: Option<Scripted>,
    pub limited: Vec<EquipmentName>,
}

impl Enables {
    fn from_template(
        native: Template,
        evaluate: &mut impl FnMut(&[Item]) -> Result<bool, String>,
    ) -> Self {
        let mut equipment = Vec::new();
        let mut limited = Vec::new();
        let mut scripted: Option<Scripted> = None;
        for entry in native.enablers {
            if entry.unresolved {
                let admitted = entry.candidate.limits.is_empty()
                    || !matches!(entry.candidate.admitted(&mut *evaluate), Ok(false));
                if admitted {
                    scripted.get_or_insert_with(Scripted::default).any = true;
                }
            } else if entry.candidate.limits.is_empty() {
                equipment.push(entry.candidate.name);
            } else {
                limited.push(entry.candidate);
            }
        }
        Self {
            id: native.token,
            equipment,
            parent: native.parent,
            scripted,
            limited,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scripted {
    pub names: Vec<String>,
    pub any: bool,
}




#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Enablers {
    pub plain: BTreeMap<String, Vec<Enabler>>,
    pub uncertain: BTreeMap<String, BTreeSet<String>>,
    pub any: Vec<(String, BTreeSet<String>)>,
    pub refused: Vec<String>,
    pub unverified: Vec<String>,
}

impl Enablers {
    pub fn single(&self, key: &str) -> Result<Option<&Enabler>, String> {
        let key = fold_token(key);
        let plain = self.plain.get(&key).map(Vec::as_slice).unwrap_or_default();
        if plain.len() > 1 {
            return Ok(None);
        }
        if !self.unverified.is_empty() {
            return Err(format!(
                "technology enablers for {key} are withheld because native technology reading failed: {}",
                self.unverified.join("; ")
            ));
        }
        let uncertain: Vec<&str> = self
            .uncertain
            .get(&key)
            .into_iter()
            .flatten()
            .chain(
                self.any
                    .iter()
                    .filter(|(_, certain)| !certain.contains(&key))
                    .map(|(id, _)| id),
            )
            .map(String::as_str)
            .collect();
        if !uncertain.is_empty() {
            return Err(format!(
                "technology {} may enable {key} through a script, which is not supported",
                uncertain.join(", ")
            ));
        }
        Ok(plain.first())
    }

    fn add(
        &mut self,
        source: &str,
        enables: Enables,
        evaluate: &mut impl FnMut(&[Item]) -> Result<bool, String>,
    ) {
        let Enables {
            id,
            mut equipment,
            parent,
            mut scripted,
            limited,
        } = enables;
        for candidate in &limited {
            match candidate.admitted(&mut *evaluate) {
                Ok(true) => equipment.push(candidate.name.clone()),
                Ok(false) => {}
                Err(_) => scripted
                    .get_or_insert_with(Scripted::default)
                    .names
                    .push(candidate.name.clone()),
            }
        }
        let mut certain = BTreeSet::new();
        for name in equipment {
            let key = fold_token(&name);
            if certain.insert(key.clone()) {
                self.plain.entry(key).or_default().push(Enabler {
                    id: id.clone(),
                    parent: parent.clone(),
                });
            }
        }
        let Some(scripted) = scripted else {
            return;
        };
        let mut unknown = false;
        for name in scripted.names {
            let key = fold_token(&name);
            if !certain.contains(&key) {
                self.uncertain.entry(key).or_default().insert(id.clone());
                unknown = true;
            }
        }
        if scripted.any {
            self.any.push((id.clone(), certain));
            unknown = true;
        }
        if unknown {
            self.refused.push(format!("{source}: {id}"));
        }
    }
}

pub fn read_enablers(
    layers: &ResolvedLayers,
    mut evaluate: impl FnMut(&[Item]) -> Result<bool, String>,
) -> io::Result<Enablers> {
    let paths = layers.directory_files("common/technologies", ".txt")?;
    let mut result = Enablers::default();
    if paths.is_empty() {
        return Ok(result);
    }
    let raw_paths: Vec<&[u8]> = paths.iter().map(|path| path.as_bytes()).collect();
    let (registry_res, raw_files, trig_opt) = std::thread::scope(|scope| {
        let t_files = content_reader_layers::parallel::spawn(scope, || layers.read_paths(&raw_paths));
        let t_trig = content_reader_layers::parallel::spawn(scope, || layers.trigger_key_names(content_reader_defines::defines::read).ok());
        let reg = units::Registry::read(layers);
        (
            reg,
            content_reader_layers::parallel::join(t_files),
            content_reader_layers::parallel::join(t_trig),
        )
    });
    let registry = match registry_res {
        Ok(registry) => registry,
        Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
        Err(error) => {
            result
                .unverified
                .push(format!("native technology unit registry unavailable: {error}"));
            return Ok(result);
        }
    };
    let trig_ref = trig_opt.as_deref();
    let file_items: Vec<(usize, io::Result<content_reader_layers::content::Bytes>)> =
        raw_files.into_iter().enumerate().collect();
    let first: Vec<io::Result<Result<Vec<Template>, Result<Vec<u8>, String>>>> =
        content_reader_layers::parallel::map(&file_items, |(idx, read_res)| {
            let bytes = match read_res {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, error.to_string()));
                }
                Err(error) => return Ok(Err(Err(format!("{}: {error}", paths[*idx])))),
            };
            match parse_with_registry_opt(bytes, &registry, trig_ref) {
                Ok((definitions, _)) => Ok(Ok(definitions)),
                Err((_, _, _)) => Ok(Err(Ok(bytes.to_vec()))),
            }
        });
    let mut parsed: Vec<Result<Vec<Template>, String>> = Vec::with_capacity(paths.len());
    let mut still_retry: Vec<(usize, Vec<u8>)> = Vec::new();
    for (idx, item) in first.into_iter().enumerate() {
        match item? {
            Ok(definitions) => parsed.push(Ok(definitions)),
            Err(Err(why)) => parsed.push(Err(why)),
            Err(Ok(bytes)) => {
                parsed.push(Ok(Vec::new()));
                still_retry.push((idx, bytes));
            }
        }
    }
    if !still_retry.is_empty() {
        let names = match layers.key_names(content_reader_defines::defines::read) {
            Ok(names) => names,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(error) => {
                result
                    .unverified
                    .push(format!("native technology key names unavailable: {error}"));
                return Ok(result);
            }
        };
        let retried: Vec<(usize, Result<Vec<Template>, String>)> =
            content_reader_layers::parallel::map(&still_retry, |(idx, bytes)| {
                let path = &paths[*idx];
                match parse_with_registry(bytes, &registry, &names) {
                    Ok((definitions, _)) => (*idx, Ok(definitions)),
                    Err((_, error, _)) => (*idx, Err(format!("{path}: {error}"))),
                }
            });
        for (idx, res) in retried {
            parsed[idx] = res;
        }
    }
    for (path, item) in paths.iter().zip(parsed) {
        match item {
            Ok(definitions) => {
                let source = path.to_string();
                for definition in definitions {
                    let enables = Enables::from_template(definition, &mut evaluate);
                    result.add(&source, enables, &mut evaluate);
                }
            }
            Err(why) => result.unverified.push(why),
        }
    }
    Ok(result)
}
