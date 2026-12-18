use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_parser::{Diagnostic, DiagnosticKind, fields::invalid, parser::Item};
use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_script::{key_names::KeyNames, modifiers, native::{self, Field, Shape}};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Operation {
    pub token: String,
    pub name: String,
    pub description: String,
    pub sprite: String,
    pub map_icon: String,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Intelligence {
    pub operations: BTreeMap<String, Operation>,
    pub operation_refusals: Vec<String>,
    pub notes: Vec<Diagnostic>,
    pub warnings: Vec<String>,
}

impl Intelligence {
    pub fn operation(&self, token: &str) -> Result<Option<&Operation>, String> {
        if self.operation_refusals.is_empty() {
            Ok(self.operations.get(&token.to_ascii_lowercase()))
        } else {
            Err(format!(
                "operation {token}: {}",
                self.operation_refusals.join("; ")
            ))
        }
    }
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Operation,
    Phases,
    Mtth,
    Targets,
    Resources,
    Civilian,
}

fn string(item: &Item) -> io::Result<String> {
    item.value.read_str().map(str::to_owned).map_err(|why| {
        invalid(format!(
            "{}: {why} (count: 1)",
            String::from_utf8_lossy(item.key.as_deref().unwrap_or_default())
        ))
    })
}

fn token(item: &Item) -> io::Result<String> {
    item.key_str()
        .map(str::to_owned)
        .map_err(|why| invalid(format!("intelligence definition name: {why} (count: 1)")))
}

fn targets(field: &Field<'_>) -> Shape<Node> {
    match field.keyword().as_deref() {
        Some(b"targets") => Shape::List,
        Some(b"target_array") => Shape::Unsettled(format!(
            "script targets target_array at line {}: the variable-array reader is not ported here",
            field.key.line
        )),
        Some(
            b"state" | b"country" | b"targets_dynamic" | b"target_non_existing" | b"state_target",
        ) => Shape::One,
        Some(b"target_trigger" | b"target_root_trigger") => Shape::Trigger,
        _ => Shape::Skip,
    }
}

fn operation_field(field: &Field<'_>) -> Shape<Node> {
    match field.keyword().as_deref() {
        Some(
            b"name"
            | b"desc"
            | b"icon"
            | b"map_icon"
            | b"difficulty"
            | b"priority"
            | b"days"
            | b"experience"
            | b"operatives"
            | b"network_strength"
            | b"cost_multiplier"
            | b"time_multiplier"
            | b"danger_level"
            | b"will_lead_to_war_with"
            | b"is_staged_coup"
            | b"is_captured_cipher"
            | b"prevent_captured_operative_to_die"
            | b"return_on_complete"
            | b"risk_chance"
            | b"outcome_chance"
            | b"outcome_extra_chance"
            | b"target_type"
            | b"scale_cost_independent_of_target",
        ) => Shape::One,
        Some(b"allowed" | b"available" | b"visible" | b"requirements" | b"optional") => {
            Shape::Trigger
        }
        Some(b"ai_will_do" | b"target_weight") => Shape::Object(Node::Mtth),
        Some(b"phases") => Shape::Object(Node::Phases),
        Some(b"equipment") => Shape::Object(Node::Resources),
        Some(
            b"required_tokens" | b"awarded_tokens" | b"cost_modifiers" | b"risk_modifiers"
            | b"outcome_modifiers",
        ) => Shape::List,
        Some(
            b"on_start" | b"outcome_potential" | b"outcome_execute" | b"outcome_extra_execute",
        ) => Shape::EffectIn(0x80),
        Some(b"operation_target" | b"selection_target") => Shape::Object(Node::Targets),
        Some(b"selection_target_state") => Shape::Trigger,
        _ => Shape::Skip,
    }
}

pub fn parse_operations(
    input: &[u8],
    names: &KeyNames,
    earlier: &BTreeSet<String>,
) -> io::Result<(Vec<Operation>, Vec<String>)> {
    parse_operations_with_notes(input, names, earlier, &mut Vec::new())
}

fn parse_operations_with_notes(
    input: &[u8],
    names: &KeyNames,
    earlier: &BTreeSet<String>,
    notes: &mut Vec<Diagnostic>,
) -> io::Result<(Vec<Operation>, Vec<String>)> {
    let mut seen = earlier.clone();
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::Persistent(Node::File),
        Some(names),
        &mut |node, field| match node {
            Node::File => {
                let token = String::from_utf8_lossy(field.key.c_str()).to_ascii_lowercase();
                if seen.insert(token) {
                    Shape::Object(Node::Operation)
                } else {
                    Shape::Skip
                }
            }
            Node::Operation => operation_field(field),
            Node::Phases => Shape::Object(Node::Mtth),
            Node::Mtth => native::mean_time_to_happen(field),
            Node::Targets => targets(field),
            Node::Resources if field.keyword_is("civilian_factories") => {
                Shape::Object(Node::Civilian)
            }
            Node::Resources => Shape::One,
            Node::Civilian => match field.keyword().as_deref() {
                Some(b"amount" | b"days") => Shape::One,
                _ => Shape::Skip,
            },
        },
    );
    notes.extend(
        read.misreads
            .iter()
            .map(|note| (note.kind, note.to_string())),
    );
    if let Some(cause) = read.unsettled {
        let reason = format!("operation definitions: {cause}");
        notes.push((DiagnosticKind::Unsettled, reason.clone()));
        return Err(invalid(reason));
    }
    let mut operations = Vec::new();
    let mut projected = earlier.clone();
    for item in read.items {
        let Some(fields) = item.value.items() else {
            continue;
        };
        let token = token(&item).map_err(|why| note_refusal(notes, why))?;
        if !projected.insert(token.to_ascii_lowercase()) {
            continue;
        }
        let mut operation = Operation {
            token,
            ..Operation::default()
        };
        for field in fields {
            if field.keyword_is("name") {
                operation.name = string(field).map_err(|why| note_refusal(notes, why))?;
            } else if field.keyword_is("desc") {
                operation.description = string(field).map_err(|why| note_refusal(notes, why))?;
            } else if field.keyword_is("icon") {
                operation.sprite = string(field).map_err(|why| note_refusal(notes, why))?;
            } else if field.keyword_is("map_icon") {
                operation.map_icon = string(field).map_err(|why| note_refusal(notes, why))?;
            }
        }
        operations.push(operation);
    }
    Ok((
        operations,
        read.misreads
            .into_iter()
            .map(|why| why.to_string())
            .collect(),
    ))
}

fn note_refusal(notes: &mut Vec<Diagnostic>, why: io::Error) -> io::Error {
    notes.push((DiagnosticKind::Refused, why.to_string()));
    why
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Intelligence> {
    layers.cached_content("military", "intelligence_operations", 1, |layers| {
        let names = layers.key_names(content_reader_defines::defines::read)?;
        let mut result = Intelligence::default();
        let mut earlier = BTreeSet::new();
        for path in script_files::paths(layers, "common/operations/", Some(".txt"))? {
            let mut notes = Vec::new();
            match parse_operations_with_notes(&path.read(layers)?, &names, &earlier, &mut notes) {
                Ok((operations, warnings)) => {
                    result
                        .warnings
                        .extend(warnings.into_iter().map(|why| format!("{path}: {why}")));
                    for operation in operations {
                        let key = operation.token.to_ascii_lowercase();
                        earlier.insert(key.clone());
                        result.operations.entry(key).or_insert(operation);
                    }
                }
                Err(why) => result.operation_refusals.push(format!("{path}: {why}")),
            }
            result.notes.extend(
                notes
                    .into_iter()
                    .map(|(kind, reason)| (kind, format!("{path}: {reason}"))),
            );
        }
        result
            .warnings
            .extend(result.operation_refusals.iter().cloned());
        Ok(result)
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperationToken {
    pub token: String,
    pub name: String,
    pub icon: String,
}

#[derive(Default)]
pub struct OperationTokens {
    pub definitions: BTreeMap<String, OperationToken>,
    pub refusals: Vec<String>,
    pub warnings: Vec<String>,
}

impl OperationTokens {
    pub fn token(&self, token: &str) -> Result<Option<&OperationToken>, String> {
        if self.refusals.is_empty() {
            Ok(self.definitions.get(&token.to_ascii_lowercase()))
        } else {
            Err(format!(
                "operation token {token}: {}",
                self.refusals.join("; ")
            ))
        }
    }
}

#[derive(Clone, Copy)]
enum TokenNode {
    File,
    Token,
}

pub fn parse_operation_tokens(
    input: &[u8],
    names: &KeyNames,
    earlier: &BTreeSet<String>,
) -> io::Result<(Vec<OperationToken>, Vec<String>)> {
    let mut seen = earlier.clone();
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::Persistent(TokenNode::File),
        Some(names),
        &mut |node, field| match node {
            TokenNode::File => {
                if seen.insert(String::from_utf8_lossy(field.key.c_str()).to_ascii_lowercase()) {
                    Shape::Object(TokenNode::Token)
                } else {
                    Shape::Skip
                }
            }
            TokenNode::Token => match field.keyword().as_deref() {
                Some(
                    b"name" | b"desc" | b"icon" | b"text_icon" | b"intel_source" | b"intel_gain",
                ) => Shape::One,
                Some(b"targeted_modifier") if field.skips_block() => Shape::Unsettled(format!(
                    "operation token targeted_modifier at line {}: block consumption depends on the static-modifier lookup (count: 1)",
                    field.key.line
                )),
                Some(b"targeted_modifier") => Shape::One,
                _ => Shape::Skip,
            },
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(format!("operation token definitions: {cause}")));
    }
    let mut projected = earlier.clone();
    let mut result = Vec::new();
    for item in read.items {
        let Some(fields) = item.value.items() else {
            continue;
        };
        let token = token(&item)?;
        if !projected.insert(token.to_ascii_lowercase()) {
            continue;
        }
        let mut definition = OperationToken {
            token,
            ..OperationToken::default()
        };
        for field in fields {
            if field.keyword_is("name") {
                definition.name = string(field)?;
            } else if field.keyword_is("text_icon") {
                definition.icon = string(field)?;
            }
        }
        result.push(definition);
    }
    Ok((
        result,
        read.misreads
            .into_iter()
            .map(|why| why.to_string())
            .collect(),
    ))
}

pub fn read_operation_tokens(layers: &ResolvedLayers) -> io::Result<OperationTokens> {
    let names = layers.key_names(content_reader_defines::defines::read)?;
    let mut result = OperationTokens::default();
    let mut earlier = BTreeSet::new();
    for path in script_files::paths(layers, "common/operation_tokens/", Some(".txt"))? {
        match parse_operation_tokens(&path.read(layers)?, &names, &earlier) {
            Ok((definitions, warnings)) => {
                result
                    .warnings
                    .extend(warnings.into_iter().map(|why| format!("{path}: {why}")));
                for definition in definitions {
                    let key = definition.token.to_ascii_lowercase();
                    earlier.insert(key.clone());
                    result.definitions.entry(key).or_insert(definition);
                }
            }
            Err(why) => result.refusals.push(format!("{path}: {why}")),
        }
    }
    result.warnings.extend(result.refusals.iter().cloned());
    Ok(result)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperationPhase {
    pub token: String,
    pub icon: String,
    pub map_icon: String,
}

impl OperationPhase {
    pub fn map_sprite(&self) -> &str {
        if self.map_icon.is_empty() {
            &self.icon
        } else {
            &self.map_icon
        }
    }
}

#[derive(Default)]
pub struct OperationPhases {
    pub definitions: BTreeMap<String, OperationPhase>,
    pub refusals: Vec<String>,
    pub warnings: Vec<String>,
}

impl OperationPhases {
    pub fn phase(&self, token: &str) -> Result<Option<&OperationPhase>, String> {
        if self.refusals.is_empty() {
            Ok(self.definitions.get(&token.to_ascii_lowercase()))
        } else {
            Err(format!(
                "operation phase {token}: {}",
                self.refusals.join("; ")
            ))
        }
    }
}

#[derive(Clone, Copy)]
enum PhaseNode {
    File,
    Phase,
}

pub fn parse_operation_phases(
    input: &[u8],
    names: &KeyNames,
    earlier: &BTreeSet<String>,
) -> io::Result<(Vec<OperationPhase>, Vec<String>)> {
    let mut seen = earlier.clone();
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::Persistent(PhaseNode::File),
        Some(names),
        &mut |node, field| match node {
            PhaseNode::File => {
                if seen.insert(String::from_utf8_lossy(field.key.c_str()).to_ascii_lowercase()) {
                    Shape::Object(PhaseNode::Phase)
                } else {
                    Shape::Skip
                }
            }
            PhaseNode::Phase => match field.keyword().as_deref() {
                Some(b"icon" | b"map_icon") => Shape::One,
                _ => Shape::SkipIfOpen,
            },
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(format!("operation phase definitions: {cause}")));
    }
    let mut projected = earlier.clone();
    let mut result = Vec::new();
    for item in read.items {
        let Some(fields) = item.value.items() else {
            continue;
        };
        let token = token(&item)?;
        if !projected.insert(token.to_ascii_lowercase()) {
            continue;
        }
        let mut definition = OperationPhase {
            token,
            ..OperationPhase::default()
        };
        for field in fields {
            if field.keyword_is("icon") {
                definition.icon = string(field)?;
            } else if field.keyword_is("map_icon") {
                definition.map_icon = string(field)?;
            }
        }
        result.push(definition);
    }
    Ok((
        result,
        read.misreads
            .into_iter()
            .map(|why| why.to_string())
            .collect(),
    ))
}

pub fn read_operation_phases(layers: &ResolvedLayers) -> io::Result<OperationPhases> {
    let names = layers.key_names(content_reader_defines::defines::read)?;
    let mut result = OperationPhases::default();
    let mut earlier = BTreeSet::new();
    for path in script_files::paths(layers, "common/operation_phases/", Some(".txt"))? {
        match parse_operation_phases(&path.read(layers)?, &names, &earlier) {
            Ok((definitions, warnings)) => {
                result
                    .warnings
                    .extend(warnings.into_iter().map(|why| format!("{path}: {why}")));
                for definition in definitions {
                    let key = definition.token.to_ascii_lowercase();
                    earlier.insert(key.clone());
                    result.definitions.entry(key).or_insert(definition);
                }
            }
            Err(why) => result.refusals.push(format!("{path}: {why}")),
        }
    }
    result.warnings.extend(result.refusals.iter().cloned());
    Ok(result)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AgencyUpgrade {
    pub token: String,
    pub name: String,
    pub branch: String,
    pub sprite: String,
    pub levels: usize,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct AgencyUpgrades {
    pub branches: Vec<(String, Vec<String>)>,
    pub definitions: BTreeMap<String, AgencyUpgrade>,
    pub branch_definitions: BTreeMap<(String, String), AgencyUpgrade>,
    pub refusals: Vec<String>,
    pub warnings: Vec<String>,
}

impl AgencyUpgrades {
    pub fn upgrade(&self, token: &str) -> Result<Option<&AgencyUpgrade>, String> {
        if self.refusals.is_empty() {
            Ok(self.definitions.get(&token.to_ascii_lowercase()))
        } else {
            Err(format!(
                "agency upgrade {token}: {}",
                self.refusals.join("; ")
            ))
        }
    }
    pub fn branch_upgrade(
        &self,
        branch: &str,
        token: &str,
    ) -> Result<Option<&AgencyUpgrade>, String> {
        self.upgrade(token)?;
        Ok(self
            .branch_definitions
            .get(&(branch.to_ascii_lowercase(), token.to_ascii_lowercase())))
    }

    pub fn global_upgrade(&self, token: &str) -> Result<Option<&AgencyUpgrade>, String> {
        self.upgrade(token)
    }

    pub fn upgrade_branches(&self, token: &str) -> Result<Vec<&AgencyUpgrade>, String> {
        self.upgrade(token)?;
        let token = token.to_ascii_lowercase();
        Ok(self
            .branch_definitions
            .iter()
            .filter(|((_, key), _)| key == &token)
            .map(|(_, definition)| definition)
            .collect())
    }
}

#[derive(Clone, Copy)]
enum UpgradeNode {
    File,
    Branch,
    Upgrade,
    Level,
    Mtth,
    Modifier(modifiers::Node),
}

type UpgradeBranches = Vec<(String, Vec<AgencyUpgrade>)>;

fn parse_agency_upgrades(
    input: &[u8],
    names: &KeyNames,
) -> io::Result<(UpgradeBranches, Vec<String>)> {
    let mut undecided = Vec::new();
    let registry = &|key: &[u8]| modifiers::registered(key, Some(names));
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(UpgradeNode::File),
        Some(names),
        &mut |node, field| match node {
            UpgradeNode::File => Shape::Object(UpgradeNode::Branch),
            UpgradeNode::Branch => Shape::Object(UpgradeNode::Upgrade),
            UpgradeNode::Upgrade => match field.keyword().as_deref() {
                Some(b"frame" | b"picture" | b"sound") => Shape::One,
                Some(b"available" | b"visible") => Shape::Trigger,
                Some(b"ai_will_do") => Shape::Object(UpgradeNode::Mtth),
                Some(b"modifiers_during_progress") => {
                    Shape::Object(UpgradeNode::Modifier(modifiers::Node::Modifier))
                }
                Some(b"level") => Shape::Object(UpgradeNode::Level),
                _ => Shape::Skip,
            },
            UpgradeNode::Level => match field.keyword().as_deref() {
                Some(b"modifier") => {
                    Shape::Object(UpgradeNode::Modifier(modifiers::Node::Modifier))
                }
                Some(b"complete_effect") => Shape::EffectIn(4),
                _ => Shape::Skip,
            },
            UpgradeNode::Mtth => native::mean_time_to_happen(field),
            UpgradeNode::Modifier(node) => {
                modifiers::shape(node, field, registry, &mut undecided).map(UpgradeNode::Modifier)
            }
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(format!(
            "agency upgrade definitions: {cause} (count: 1)"
        )));
    }
    if !undecided.is_empty() {
        return Err(invalid(format!(
            "agency upgrade definitions: {} (count: {})",
            undecided
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
            undecided.len()
        )));
    }
    let mut result = Vec::new();
    for item in read.items {
        let Some(fields) = item.value.items() else {
            continue;
        };
        let branch = token(&item)?;
        let mut upgrades = Vec::new();
        for field in fields {
            let token = token(field)?;
            let mut upgrade = AgencyUpgrade {
                name: token.clone(),
                token,
                branch: branch.clone(),
                ..Default::default()
            };
            for member in field.value.items().unwrap_or_default() {
                if member.keyword_is("picture") {
                    upgrade.sprite = string(member)?;
                } else if member.keyword_is("level") {
                    upgrade.levels += 1;
                }
            }
            upgrades.push(upgrade);
        }
        result.push((branch, upgrades));
    }
    Ok((
        result,
        read.misreads
            .into_iter()
            .map(|why| why.to_string())
            .collect(),
    ))
}

pub fn read_agency_upgrades(layers: &ResolvedLayers) -> io::Result<AgencyUpgrades> {
    layers.cached_content("military", "intelligence_agency_upgrades", 1, |layers| {
        let names = layers.key_names(content_reader_defines::defines::read)?;
        let mut result = AgencyUpgrades::default();
        let mut owners = BTreeMap::new();
        for path in script_files::paths(layers, "common/intelligence_agency_upgrades/", Some(".txt"))? {
            match parse_agency_upgrades(&path.read(layers)?, &names) {
                Ok((branches, warnings)) => {
                    result
                        .warnings
                        .extend(warnings.into_iter().map(|why| format!("{path}: {why}")));
                    for (branch, upgrades) in branches {
                        let branch = branch.to_ascii_lowercase();
                        let at = match result.branches.iter().position(|(kept, _)| kept == &branch) {
                            Some(at) => at,
                            None => {
                                result.branches.push((branch.clone(), Vec::new()));
                                result.branches.len() - 1
                            }
                        };
                        for upgrade in upgrades {
                            let key = upgrade.token.to_ascii_lowercase();
                            if !result.branches[at].1.contains(&key) {
                                result.branches[at].1.push(key.clone());
                            }
                            let owner = owners.entry(key.clone()).or_insert_with(|| branch.clone());
                            result
                                .branch_definitions
                                .insert((branch.clone(), key.clone()), upgrade.clone());
                            if owner == &branch {
                                result.definitions.insert(key, upgrade);
                            }
                        }
                    }
                }
                Err(why) => result.refusals.push(format!("{path}: {why}")),
            }
        }
        result.warnings.extend(result.refusals.iter().cloned());
        Ok(result)
    })
}
