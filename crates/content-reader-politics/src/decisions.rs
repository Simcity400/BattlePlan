use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_layers::ResolvedLayers;
use content_reader_script::{key_names::KeyNames, modifiers, native::{self, Field, Shape}};
use content_reader_parser::parser::{self, Item};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TriggeredIcon {
    pub text: String,
    pub trigger: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub id: Vec<u8>,
    pub name: Vec<u8>,
    pub category: Vec<u8>,
    pub cost: Vec<u8>,
    pub selectable_mission: bool,
    pub targeted: bool,
    pub state_target: bool,
    pub icons: Vec<TriggeredIcon>,
    pub icon_refusal: Option<String>,
    pub source: String,
    pub seed_component: i32,
    pub mission: bool,
    pub fixed_random_seed: bool,
    pub has_state_targets: bool,
    pub highlight_conditions: Vec<Item>,
    pub target_root_trigger: Vec<Item>,
    pub target_trigger: Vec<Item>,
    pub target_arrays: Vec<Vec<u8>>,
    pub target_states: Vec<Vec<u8>>,
    pub complete_effect: Vec<Item>,
    pub remove_effect: Vec<Item>,
    pub cancel_effect: Vec<Item>,
    pub timeout_effect: Vec<Item>,
    pub days_remove: Vec<u8>,
    pub modifier: Vec<Item>,
    pub targeted_modifier: Vec<Vec<Item>>,
    pub power_balance: bool,
    pub refused: Option<String>,
}

impl Decision {
    pub fn name_selects_state(
        &self,
        has_children: impl FnOnce(&[Item]) -> Result<bool, String>,
    ) -> Result<bool, String> {
        if self.has_state_targets {
            Ok(true)
        } else if self.highlight_conditions.is_empty() {
            Ok(false)
        } else {
            has_children(&self.highlight_conditions)
        }
    }

    pub fn name_key(
        &self,
        tag: &str,
        cosmetic: &str,
        ideology: &str,
        mut defines: impl FnMut(&str) -> bool,
    ) -> Result<String, String> {
        let base = std::str::from_utf8(&self.name)
            .map_err(|why| format!("{} decision name: {why}", self.source))?;
        for prefix in [cosmetic, tag] {
            if prefix.is_empty() {
                continue;
            }
            let own = format!("{prefix}_{base}");
            let ruling = format!("{own}_{ideology}");
            if defines(&ruling) {
                return Ok(ruling);
            }
            if defines(&own) {
                return Ok(own);
            }
        }
        let ruling = format!("{base}_{ideology}");
        Ok(if defines(&ruling) {
            ruling
        } else {
            base.to_owned()
        })
    }

    pub fn select_icon(
        &self,
        mut evaluate: impl FnMut(&[Item]) -> Result<bool, String>,
    ) -> Result<Option<&str>, String> {
        if let Some(reason) = &self.icon_refusal {
            return Err(reason.clone());
        }
        match self.icons.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(&one.text)),
            icons => {
                for icon in icons {
                    if evaluate(&icon.trigger)? {
                        return Ok(Some(&icon.text));
                    }
                }
                Ok(Some(&icons[0].text))
            }
        }
    }

    pub fn sprite_candidates(&self, selected: Option<&str>) -> Result<Vec<String>, String> {
        let token = std::str::from_utf8(&self.id)
            .map_err(|why| format!("{} decision identifier: {why}", self.source))?;
        let mut names = vec![format!("GFX_decision_{token}")];
        if let Some(selected) = selected.filter(|text| !text.is_empty()) {
            names.push(format!("GFX_decision_{selected}"));
            names.push(selected.to_owned());
        }
        names.push("GFX_decision_unknown".to_owned());
        Ok(names)
    }
}

#[derive(Clone, Debug)]
struct Cut {
    file: usize,
    why: String,
    partial: Option<Vec<u8>>,
    tail: Vec<u8>,
}

impl Cut {
    fn withholds(&self, key: &[u8]) -> bool {
        self.partial.as_deref() == Some(key)
            || self.tail.windows(key.len().max(1)).enumerate().any(|(at, window)| {
                let word = |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
                window == key && !word(at.checked_sub(1).and_then(|before| self.tail.get(before))) && !word(self.tail.get(at + key.len()))
            })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Database {
    pub entries: BTreeMap<Vec<u8>, Decision>,
    pub categories: BTreeMap<Vec<u8>, Vec<u8>>,
    power_balance_categories: BTreeSet<Vec<u8>>,
    pub notes: Vec<String>,
    unread: Option<String>,
    cuts: Vec<Cut>,
    files: BTreeMap<Vec<u8>, usize>,
}

impl Database {
    pub fn strip_scripts(&mut self) {
        self.categories.clear();
        self.power_balance_categories.clear();
        self.notes = Vec::new();
        for decision in self.entries.values_mut() {
            decision.days_remove = Vec::new();
            decision.highlight_conditions = Vec::new();
            decision.target_root_trigger = Vec::new();
            decision.target_trigger = Vec::new();
            decision.target_arrays = Vec::new();
            decision.target_states = Vec::new();
            decision.complete_effect = Vec::new();
            decision.remove_effect = Vec::new();
            decision.cancel_effect = Vec::new();
            decision.timeout_effect = Vec::new();
            decision.modifier = Vec::new();
            decision.targeted_modifier = Vec::new();
            for icon in &mut decision.icons {
                icon.trigger = Vec::new();
            }
        }
    }

    pub fn roster(&self) -> Result<impl Iterator<Item = &Decision>, String> {
        if let Some(why) = self.unread.as_ref().or_else(|| self.cuts.first().map(|cut| &cut.why)) {
            return Err(why.clone());
        }
        Ok(self.entries.values())
    }

    pub fn category(&self, token: &[u8]) -> Result<Option<&[u8]>, String> {
        if let Some(why) = &self.unread {
            return Err(why.clone());
        }
        Ok(self
            .categories
            .get(&parser::c_string(token).to_ascii_lowercase())
            .map(Vec::as_slice))
    }
    pub fn decision(&self, token: &[u8]) -> Result<Option<&Decision>, String> {
        if let Some(why) = &self.unread {
            return Err(why.clone());
        }
        let key = parser::c_string(token).to_ascii_lowercase();
        let file = self.files.get(&key);
        if let Some(cut) = self.cuts.iter().find(|cut| file.is_none_or(|file| *file > cut.file) && cut.withholds(&key)) {
            return Err(format!("decision {} may be defined where its file is not read: {}", String::from_utf8_lossy(parser::c_string(token)), cut.why));
        }
        Ok(self.entries.get(&key))
    }
}

pub fn seed_component(id: &[u8]) -> i32 {
    parser::c_string(id)
        .iter()
        .fold(0x811C9DC5_u32, |hash, byte| {
            (hash ^ u32::from(byte.to_ascii_lowercase())).wrapping_mul(0x01000193)
        }) as i32
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Category,
    Decision,
    Icon,
    Highlight,
    Targets,
    Mtth,
    Modifier(modifiers::Node),
}

fn targets(field: &Field<'_>) -> Option<Shape<Node>> {
    Some(match field.keyword().as_deref()? {
        b"targets" => Shape::List,
        b"target_array"
        | b"state"
        | b"country"
        | b"targets_dynamic"
        | b"target_non_existing"
        | b"state_target" => Shape::One,
        b"target_trigger" | b"target_root_trigger" => Shape::Trigger,
        _ => return None,
    })
}

struct ParsedDecisionFile {
    read: native::Read,
    positions: Vec<u32>,
    undecided: Vec<modifiers::Undecided>,
}

fn parse_decision_file(bytes: &[u8], names: &KeyNames) -> ParsedDecisionFile {
    let mut positions = Vec::new();
    let mut undecided = Vec::new();
    let registry = &|name: &[u8]| modifiers::registered(name, Some(names));
    let read = native::read_in_effect_scope(
        bytes,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        content_reader_script::scope::ScopeKind::Country.bit(),
        &mut |node, field| match node {
            Node::File => Shape::Object(Node::Category),
            Node::Category => {
                positions.push(field.key.line);
                Shape::Object(Node::Decision)
            }
            Node::Decision => {
                if let Some(shape) = targets(field) {
                    return shape;
                }
                match field.keyword().as_deref() {
                    Some(
                        b"allowed"
                        | b"available"
                        | b"visible"
                        | b"activation"
                        | b"remove_trigger"
                        | b"cancel_trigger"
                        | b"custom_cost_trigger",
                    ) => Shape::Trigger,
                    Some(
                        b"remove_effect" | b"complete_effect" | b"timeout_effect"
                        | b"cancel_effect",
                    ) => Shape::Effect,
                    Some(b"modifier") => Shape::Object(Node::Modifier(modifiers::Node::Modifier)),
                    Some(b"targeted_modifier") => {
                        Shape::Object(Node::Modifier(modifiers::Node::Targeted))
                    }
                    Some(b"ai_will_do") => Shape::Object(Node::Mtth),
                    Some(b"highlight_states") => Shape::Object(Node::Highlight),
                    Some(b"icon") => Shape::ObjectIfOpen(Node::Icon),
                    Some(
                        b"war_with_on_remove" | b"war_with_on_complete" | b"war_with_on_timeout",
                    ) => Shape::One,
                    Some(
                        b"name"
                        | b"priority"
                        | b"cost"
                        | b"alert_days"
                        | b"fire_only_once"
                        | b"desc"
                        | b"cosmetic_tag"
                        | b"days_remove"
                        | b"days_re_enable"
                        | b"days_mission_timeout"
                        | b"days_decision_timeout"
                        | b"is_good"
                        | b"fixed_random_seed"
                        | b"selectable_mission"
                        | b"custom_cost_text"
                        | b"war_with_target_on_remove"
                        | b"war_with_target_on_complete"
                        | b"war_with_target_on_timeout"
                        | b"cancel_if_not_visible"
                        | b"on_map_mode"
                        | b"power_balance"
                        | b"cosmetic_ideology",
                    ) => Shape::One,
                    _ => Shape::Skip,
                }
            }
            Node::Highlight => match field.keyword().as_deref() {
                Some(b"highlight_state_targets") => Shape::Object(Node::Targets),
                Some(b"highlight_states_trigger") => Shape::Trigger,
                Some(b"highlight_provinces") => Shape::RawList,
                Some(
                    b"highlight_only_provinces"
                    | b"highlight_color_before_active"
                    | b"highlight_color_while_active",
                ) => Shape::One,
                _ => Shape::One,
            },
            Node::Icon => match field.keyword().as_deref() {
                Some(b"text" | b"key") => Shape::One,
                Some(b"trigger") => Shape::Trigger,
                _ => Shape::Skip,
            },
            Node::Targets => targets(field).unwrap_or(Shape::Skip),
            Node::Mtth => native::mean_time_to_happen(field),
            Node::Modifier(node) => {
                modifiers::shape(node, field, registry, &mut undecided).map(Node::Modifier)
            }
        },
    );
    ParsedDecisionFile { read, positions, undecided }
}

#[cfg(test)]
fn append(
    database: &mut Database,
    file: usize,
    bytes: &[u8],
    source: &str,
    names: &KeyNames,
) {
    let parsed = parse_decision_file(bytes, names);
    append_parsed(database, file, bytes, source, parsed);
}

fn append_parsed(
    database: &mut Database,
    file: usize,
    bytes: &[u8],
    source: &str,
    parsed: ParsedDecisionFile,
) {
    let ParsedDecisionFile { read, positions, undecided } = parsed;
    database
        .notes
        .extend(read.misreads.iter().map(|note| format!("{source}: {note}")));
    database
        .notes
        .extend(undecided.iter().map(|note| format!("{source}: {note}")));
    if let Some(why) = undecided.first() {
        database.unread = Some(format!("{source}: unread decisions: {why}"));
    }
    let partial = read.unsettled.as_ref().and_then(|_| {
        let last = read.items.last()?.value.items()?.last()?;
        Some(parser::c_string(last.key.as_deref().unwrap_or_default()).to_ascii_lowercase())
    });
    if let Some(why) = &read.unsettled {
        let from = bytes
            .split_inclusive(|byte| *byte == b'\n')
            .take(why.line.saturating_sub(1) as usize)
            .map(<[u8]>::len)
            .sum::<usize>();
        database.cuts.push(Cut {
            file,
            why: format!("{source} is read only up to {why}"),
            partial: partial.clone(),
            tail: bytes[from..].to_ascii_lowercase(),
        });
    }
    let mut ordinal = 0;
    for (at, category) in read.items.iter().enumerate() {
        let category_key =
            parser::c_string(category.key.as_deref().unwrap_or_default()).to_ascii_lowercase();
        let items = category.value.items().unwrap_or_default();
        for (place, item) in items.iter().enumerate() {
            let id = parser::c_string(item.key.as_deref().unwrap_or_default()).to_vec();
            let source = format!("{source}:{}", positions.get(ordinal).copied().unwrap_or(1));
            ordinal += 1;
            if partial.is_some() && at + 1 == read.items.len() && place + 1 == items.len() {
                continue;
            }
            let Some(spelled) = database.categories.get(&category_key) else {
                database.notes.push(format!(
                    "{source}: decision {} ignored: category {} is not registered",
                    String::from_utf8_lossy(&id),
                    String::from_utf8_lossy(&category_key)
                ));
                continue;
            };
            let mut decision = Decision {
                name: id.clone(),
                category: spelled.clone(),
                seed_component: seed_component(&id),
                id: id.clone(),
                source,
                ..Default::default()
            };
            let fields = item.value.items().unwrap_or_default();
            decision.power_balance = database.power_balance_categories.contains(&category_key);
            decision.targeted = fields.iter().any(|field| {
                field.keyword().is_some_and(|keyword| {
                    [
                        "target_trigger",
                        "target_root_trigger",
                        "target_array",
                        "targets",
                        "country",
                        "state",
                        "targets_dynamic",
                        "target_non_existing",
                        "state_target",
                    ]
                    .iter()
                    .any(|name| keyword.is(name))
                })
            });
            decision.state_target = parser::read_bool_field(fields, "state_target", false);
            decision.selectable_mission =
                parser::read_bool_field(fields, "selectable_mission", false);
            decision.fixed_random_seed =
                parser::read_bool_field(fields, "fixed_random_seed", false);
            for field in fields {
                if field.keyword_is("cost") {
                    decision.cost = field.value.scalar().unwrap_or_default().to_vec();
                }
                if field.keyword_is("icon") {
                    match triggered_icon(&field.value) {
                        Ok(icon) => decision.icons.push(icon),
                        Err(reason) => {
                            let reason = format!("{}: decision icon: {reason}", decision.source);
                            database.notes.push(reason.clone());
                            decision.icon_refusal.get_or_insert(reason);
                        }
                    }
                }
                if field.keyword_is("complete_effect") {
                    decision
                        .complete_effect
                        .extend_from_slice(field.value.items().unwrap_or_default());
                } else if field.keyword_is("remove_effect") {
                    decision
                        .remove_effect
                        .extend_from_slice(field.value.items().unwrap_or_default());
                } else if field.keyword_is("cancel_effect") {
                    decision
                        .cancel_effect
                        .extend_from_slice(field.value.items().unwrap_or_default());
                } else if field.keyword_is("timeout_effect") {
                    decision
                        .timeout_effect
                        .extend_from_slice(field.value.items().unwrap_or_default());
                } else if field.keyword_is("modifier") {
                    decision
                        .modifier
                        .extend_from_slice(field.value.items().unwrap_or_default());
                } else if field.keyword_is("targeted_modifier") {
                    decision
                        .targeted_modifier
                        .push(field.value.items().unwrap_or_default().to_vec());
                } else if field.keyword_is("days_remove") {
                    decision.days_remove = field.value.scalar().unwrap_or_default().to_vec();
                }
                if field.keyword_is("name") {
                    let name = field.value.read_string().unwrap_or_default();
                    decision.name = if name.is_empty() {
                        id.clone()
                    } else {
                        name.to_vec()
                    };
                }
                if field.keyword_is("days_mission_timeout")
                    || field.keyword_is("days_decision_timeout")
                {
                    decision.mission = true;
                }
            }
            let highlights = fields
                .iter()
                .filter(|field| field.keyword_is("highlight_states"))
                .flat_map(|field| field.value.items().unwrap_or_default());
            for field in highlights {
                if field.keyword_is("highlight_states_trigger") {
                    decision
                        .highlight_conditions
                        .extend_from_slice(field.value.items().unwrap_or_default());
                }
                if field.keyword_is("highlight_state_targets") {
                    decision.has_state_targets = true;
                    for target in field.value.items().unwrap_or_default() {
                        match target.keyword().map(|key| key.folded()).as_deref() {
                            Some(b"state") => decision
                                .target_states
                                .push(target.value.scalar().unwrap_or_default().to_vec()),
                            Some(b"targets") => {
                                decision.target_states.extend(
                                    target.value.items().unwrap_or_default().iter().map(|item| {
                                        item.value.scalar().unwrap_or_default().to_vec()
                                    }),
                                )
                            }
                            Some(b"target_array") => decision
                                .target_arrays
                                .push(target.value.scalar().unwrap_or_default().to_vec()),
                            Some(b"target_trigger") => decision
                                .target_trigger
                                .extend_from_slice(target.value.items().unwrap_or_default()),
                            Some(b"target_root_trigger") => decision
                                .target_root_trigger
                                .extend_from_slice(target.value.items().unwrap_or_default()),
                            Some(
                                b"country"
                                | b"targets_dynamic"
                                | b"target_non_existing"
                                | b"state_target",
                            ) => {
                                let why = decision.refused.get_or_insert_with(String::new);
                                if !why.is_empty() {
                                    why.push_str("; ");
                                }
                                why.push_str(&format!(
                                    "{}: highlight script-target {} is not ported",
                                    decision.source,
                                    String::from_utf8_lossy(
                                        target.key.as_deref().unwrap_or_default()
                                    )
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
            let key = id.to_ascii_lowercase();
            if let std::collections::btree_map::Entry::Vacant(entry) = database.entries.entry(key) {
                database.files.insert(entry.key().clone(), file);
                entry.insert(decision);
            } else {
                database.notes.push(format!(
                    "{}: duplicate decision {} ignored",
                    decision.source,
                    String::from_utf8_lossy(&id)
                ));
            }
        }
    }
}

fn triggered_icon(value: &parser::Value) -> Result<TriggeredIcon, String> {
    let mut icon = TriggeredIcon::default();
    if let Some(body) = value.items() {
        for item in body {
            if item.keyword_is("text") || item.keyword_is("key") {
                icon.text = item
                    .value
                    .read_str()
                    .map_err(|why| why.to_string())?
                    .to_owned();
            } else if item.keyword_is("trigger") {
                icon.trigger
                    .extend_from_slice(item.value.items().unwrap_or_default());
            }
        }
    } else {
        icon.text = std::str::from_utf8(parser::c_string(value.scalar().unwrap_or_default()))
            .map_err(|why| why.to_string())?
            .to_owned();
    }
    Ok(icon)
}

fn encode_stripped(db: &Database) -> Option<Vec<u8>> {
    use content_reader_layers::kept::put_bytes;
    if db.unread.is_some() || !db.cuts.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(db.entries.len() * 96);
    out.extend((db.entries.len() as u64).to_le_bytes());
    for (key, d) in &db.entries {
        put_bytes(&mut out, key);
        put_bytes(&mut out, &d.id);
        put_bytes(&mut out, &d.name);
        put_bytes(&mut out, &d.category);
        put_bytes(&mut out, d.source.as_bytes());
        out.extend(d.seed_component.to_le_bytes());
        let mut flags = 0u8;
        if d.selectable_mission { flags |= 1 << 0; }
        if d.targeted { flags |= 1 << 1; }
        if d.state_target { flags |= 1 << 2; }
        if d.mission { flags |= 1 << 3; }
        if d.fixed_random_seed { flags |= 1 << 4; }
        if d.has_state_targets { flags |= 1 << 5; }
        if d.power_balance { flags |= 1 << 6; }
        out.push(flags);
        out.extend((d.icons.len() as u32).to_le_bytes());
        for icon in &d.icons {
            put_bytes(&mut out, icon.text.as_bytes());
        }
        match &d.icon_refusal {
            Some(why) => { out.push(1); put_bytes(&mut out, why.as_bytes()); }
            None => out.push(0),
        }
        match &d.refused {
            Some(why) => { out.push(1); put_bytes(&mut out, why.as_bytes()); }
            None => out.push(0),
        }
    }
    Some(out)
}

fn decode_stripped(bytes: &[u8]) -> Option<Database> {
    use content_reader_layers::kept::Input;
    let mut input = Input::new(bytes, 0);
    let count = usize::try_from(input.u64().ok()?).ok()?;
    let mut entries = BTreeMap::new();
    let mut files = BTreeMap::new();
    for _ in 0..count {
        let key = input.bytes().ok()?.to_vec();
        let id = input.bytes().ok()?.to_vec();
        let name = input.bytes().ok()?.to_vec();
        let category = input.bytes().ok()?.to_vec();
        let source = input.text().ok()?;
        let seed_component = i32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        let flags = input.take(1).ok()?[0];
        let icon_count = usize::try_from(u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?)).ok()?;
        let mut icons = Vec::with_capacity(icon_count);
        for _ in 0..icon_count {
            icons.push(TriggeredIcon { text: input.text().ok()?, trigger: Vec::new() });
        }
        let icon_refusal = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(input.text().ok()?),
            _ => return None,
        };
        let refused = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(input.text().ok()?),
            _ => return None,
        };
        files.insert(key.clone(), 0);
        entries.insert(
            key,
            Decision {
                id,
                name,
                category,
                source,
                seed_component,
                selectable_mission: flags & (1 << 0) != 0,
                targeted: flags & (1 << 1) != 0,
                state_target: flags & (1 << 2) != 0,
                mission: flags & (1 << 3) != 0,
                fixed_random_seed: flags & (1 << 4) != 0,
                has_state_targets: flags & (1 << 5) != 0,
                power_balance: flags & (1 << 6) != 0,
                icons,
                icon_refusal,
                refused,
                ..Default::default()
            },
        );
    }
    if input.at() != bytes.len() {
        return None;
    }
    Some(Database {
        entries,
        files,
        ..Default::default()
    })
}

pub fn read_stripped(layers: &ResolvedLayers) -> io::Result<Database> {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("decisions_stripped/v1");
    hasher.update_fixed(&layers.context_digest());
    let key = hasher.finish();
    layers.cached_bytes(
        "politics",
        "decisions_stripped",
        1,
        key,
        |layers| {
            let mut db = read(layers)?;
            db.strip_scripts();
            Ok(db)
        },
        encode_stripped,
        decode_stripped,
    )
}

pub fn read_shared(layers: &ResolvedLayers) -> io::Result<Arc<Database>> {
    layers.retained_product("decision database", 1, &[], read)
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Database> {
    read_sources(layers, true)
}

pub fn check_sources(layers: &ResolvedLayers) -> io::Result<()> {
    read_sources(layers, false).map(drop)
}

fn read_sources(layers: &ResolvedLayers, parse: bool) -> io::Result<Database> {
    let names = layers.key_names()?;
    let mut database = Database::default();
    for path in layers.directory_files("common/decisions/categories", ".txt")? {
        let bytes = path.read(layers)?;
        if !parse {
            continue;
        }
        let read = native::read(
            &bytes,
            native::Mode::KeepMark,
            native::Top::File(false),
            Some(&names),
            &mut |category, field| {
                if !category {
                    Shape::Object(true)
                } else if matches!(
                    field.keyword().as_deref(),
                    Some(b"allowed" | b"visible" | b"available")
                ) {
                    Shape::Trigger
                } else {
                    Shape::SkipIfOpen
                }
            },
        );
        database
            .notes
            .extend(read.misreads.iter().map(|note| format!("{path}: {note}")));
        if let Some(why) = read.unsettled {
            database.unread = Some(format!("{path}: unread decision categories: {why}"));
        }
        for item in &read.items {
            let id = parser::c_string(item.key.as_deref().unwrap_or_default());
            database
                .categories
                .entry(id.to_ascii_lowercase())
                .or_insert_with(|| id.to_vec());
        }
    }
    let mut balances = BTreeMap::new();
    for path in layers.directory_files("common/bop", ".txt")? {
        let bytes = path.read_uncovered(layers)?;
        if !parse {
            continue;
        }
        let read = native::read(
            &bytes,
            native::Mode::KeepMark,
            native::Top::File(false),
            Some(&names),
            &mut |balance, field| {
                if !balance {
                    Shape::Object(true)
                } else if field.keyword_is("decision_category") {
                    Shape::Current
                } else {
                    Shape::SkipIfOpen
                }
            },
        );
        database
            .notes
            .extend(read.misreads.iter().map(|note| format!("{path}: {note}")));
        if let Some(why) = read.unsettled {
            database.unread = Some(format!("{path}: unread balance decision category: {why}"));
        }
        for item in read.items {
            let token =
                parser::c_string(item.key.as_deref().unwrap_or_default()).to_ascii_lowercase();
            let category = item
                .value
                .items()
                .unwrap_or_default()
                .iter()
                .rfind(|item| item.keyword_is("decision_category"))
                .and_then(|item| item.value.scalar())
                .unwrap_or_default()
                .to_ascii_lowercase();
            balances.insert(token, category);
        }
    }
    database.power_balance_categories.extend(
        balances
            .into_values()
            .filter(|category| !category.is_empty()),
    );
    let decision_paths = layers.directory_files("common/decisions", ".txt")?;
    if !parse {
        for path in decision_paths {
            let _ = path.read(layers)?;
        }
    } else if decision_paths.len() > 1 {
        let parsed: Vec<io::Result<(content_reader_layers::content::Bytes, String, ParsedDecisionFile)>> =
            content_reader_layers::parallel::map(&decision_paths, |path| {
                let bytes = path.read(layers)?;
                let parsed = parse_decision_file(&bytes, &names);
                Ok((bytes, path.text().into_owned(), parsed))
            });
        for (file, item) in parsed.into_iter().enumerate() {
            let (bytes, source, parsed) = item?;
            append_parsed(&mut database, file, &bytes, &source, parsed);
        }
    } else {
        for (file, path) in decision_paths.into_iter().enumerate() {
            let bytes = path.read(layers)?;
            let parsed = parse_decision_file(&bytes, &names);
            append_parsed(&mut database, file, &bytes, &path.text(), parsed);
        }
    }
    Ok(database)
}

#[cfg(test)]
mod tests;
