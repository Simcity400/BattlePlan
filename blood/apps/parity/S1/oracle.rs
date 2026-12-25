use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use app_details::details::game_text;
use app_details::details::reading::Handle;
use content_reader_key_names::key_name_products::shared_key_names;
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::{GatherOptions, ResolvedContent, gather};
use content_reader_localisation::localisation::{self, Localisation};
use content_reader_parser::parser::{Item, Kind, Operator, Value, parse_unclosed};
use content_reader_military::mio_traits;
use content_reader_politics::{collections, country_scorers};
use content_reader_script::scope::Scope as Parsed;
use dashboard_text::scripted_text::{EventObject, EventScope, EventScopes, Link, ScriptedContent, ScriptedText};
use dashboard_text::triggers::description::{self, Host};
use dashboard_text::triggers::{self, Eval, Evaluator, Scope, Scopes, World};
use recorder_forms::recorded::open_immediate;
use replay::campaign::recorded::Threads;
use replay_data::rows::{TableId, tables};
use replay_frame::frame::DecodedFrame;

use crate::out::Out;
use crate::{answers, hours};

const CONDITIONS: [&str; 19] = [
    "activation", "allow", "allow_branch", "allowed", "allowed_civil_war", "allowed_to_remove", "available", "bypass", "can_start",
    "cancel", "cancel_trigger", "enable", "limit", "potential", "remove_trigger", "show_trigger", "target_trigger", "trigger", "visible",
];
const WEIGHTS: [&str; 6] = ["ai_will_do", "mean_time_to_happen", "ai_chance", "base_weight", "weight", "chance"];
const STACK: usize = 256 << 20;

pub struct Wanted<'a> {
    pub recording: &'a Path,
    pub hours: &'a Path,
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
    pub stack: Option<PathBuf>,
    pub only: Option<BTreeSet<String>>,
    pub linked: bool,
    pub speed: bool,
    pub threads: usize,
}

struct Block {
    name: String,
    items: Vec<Item>,
}

fn text(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn write_items(out: &mut Vec<u8>, items: &[Item]) {
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for item in items {
        out.push(u8::from(item.key.is_some()));
        text(out, item.key.as_deref().unwrap_or_default());
        out.push(u8::from(item.key_quoted));
        out.push(match item.operator {
            Operator::Equals => 0,
            Operator::Less => 1,
            Operator::Greater => 2,
        });
        out.push(match item.kind {
            Kind::Bare => 0,
            Kind::Quoted => 1,
            Kind::Equals => 2,
            Kind::Less => 3,
            Kind::Greater => 4,
            Kind::Open => 5,
            Kind::Close => 6,
            Kind::Other => 7,
            Kind::End => 8,
            Kind::Comment => 9,
            Kind::Code => 10,
        });
        match &item.value {
            Value::Scalar(bytes) => {
                out.push(0);
                text(out, bytes);
            }
            Value::Block(inner) => {
                out.push(1);
                write_items(out, inner);
            }
            Value::Tagged { tag, items } => {
                out.push(2);
                text(out, tag);
                write_items(out, items);
            }
        }
    }
}

#[derive(Default)]
struct Group {
    held: Vec<Block>,
    known: HashMap<Vec<u8>, usize>,
}

impl Group {
    fn add(&mut self, name: String, items: Vec<Item>) {
        let mut bytes = Vec::new();
        write_items(&mut bytes, &items);
        if items.is_empty() {
            text(&mut bytes, name.as_bytes());
        }
        let next = self.held.len();
        if *self.known.entry(bytes).or_insert(next) == next {
            self.held.push(Block { name, items });
        }
    }
}

const GROUPS: [char; 5] = ['c', 'w', 't', 'l', 'o'];

#[derive(Default)]
struct Blocks {
    conditions: Group,
    weights: Group,
    targets: Group,
    collections: Group,
    operands: Group,
}

impl Blocks {
    fn groups(&self) -> [&Group; 5] {
        [&self.conditions, &self.weights, &self.targets, &self.collections, &self.operands]
    }

    fn operand(&mut self, bytes: &[u8]) {
        if let Ok(text) = std::str::from_utf8(bytes)
            && text.len() < 200
            && !text.contains(['\n', '\r', ' ', '\t'])
            && text.contains(['@', ':', '^', '?', '.'])
            && !text.contains(['/', '\\', '[', '"'])
        {
            self.operands.add(text.to_owned(), Vec::new());
        }
    }

    fn gather(&mut self, path: &str, around: &str, items: &[Item], count: &mut usize, inside_condition: bool) {
        for item in items {
            if let Some(key) = item.key.as_deref() {
                self.operand(key);
            }
            if let Some(scalar) = item.value.scalar() {
                self.operand(scalar);
            }
            let Some(key) = item.key.as_deref() else { continue };
            let key = String::from_utf8_lossy(key);
            let at = if around.is_empty() { key.to_string() } else { format!("{around}.{key}") };
            if key.eq_ignore_ascii_case("collection") {
                self.collections.add(format!("{path} {at}"), vec![item.clone()]);
            }
            let Some(inside) = item.value.items() else { continue };
            *count += 1;
            let name = format!("{path}:{count} {at}");
            let condition = CONDITIONS.iter().any(|name| key.eq_ignore_ascii_case(name));
            if condition && !inside_condition {
                self.conditions.add(name.clone(), inside.to_vec());
            }
            if WEIGHTS.iter().any(|name| key.eq_ignore_ascii_case(name)) {
                self.weights.add(name.clone(), inside.to_vec());
            }
            if inside.iter().any(|item| ["targets", "target_array", "target_root_trigger", "target_trigger", "target_non_existing"].iter().any(|name| item.keyword_is(name))) {
                self.targets.add(name, inside.to_vec());
            }
            self.gather(path, &at, inside, count, condition || inside_condition);
        }
    }

    fn read(layers: &ResolvedLayers) -> Result<Self, String> {
        let mut blocks = Self::default();
        let mut paths: Vec<Vec<u8>> = layers.paths().map_err(|why| why.to_string())?.map(<[u8]>::to_vec).collect();
        paths.retain(|path| (path.starts_with(b"common/") || path.starts_with(b"events/") || path.starts_with(b"history/")) && path.ends_with(b".txt"));
        paths.sort();
        paths.dedup();
        let bare = |key: &[u8], said: &str| Item { key: Some(key.to_vec()), key_quoted: false, operator: Operator::Equals, value: Value::Scalar(said.into()), kind: Kind::Bare };
        for path in paths {
            let name = String::from_utf8_lossy(&path).into_owned();
            let bytes = layers.read_path(&path).map_err(|why| format!("{name}: {why}"))?;
            let Ok((document, _)) = parse_unclosed(&bytes) else { continue };
            let keys = document.items.iter().filter_map(|item| Some((item.key.clone()?, item)));
            if name.starts_with("common/scripted_triggers/") {
                for (key, item) in keys {
                    let shown = String::from_utf8_lossy(&key).into_owned();
                    for said in ["yes", "no"] {
                        blocks.conditions.add(format!("{name} {shown} = {said}"), vec![bare(&key, said)]);
                    }
                    if let Some(inside) = item.value.items() {
                        blocks.conditions.add(format!("{name} {shown}"), inside.to_vec());
                    }
                }
            } else if name.starts_with("common/collections/") {
                for (key, _) in keys {
                    let shown = String::from_utf8_lossy(&key).into_owned();
                    blocks.collections.add(format!("{name} {shown}"), vec![bare(b"collection", &format!("collection:{shown}"))]);
                }
            }
            blocks.gather(&name, "", &document.items, &mut 0, false);
        }
        Ok(blocks)
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for group in self.groups() {
            out.extend_from_slice(&(group.held.len() as u32).to_le_bytes());
            for block in &group.held {
                text(&mut out, block.name.as_bytes());
                write_items(&mut out, &block.items);
            }
        }
        out
    }
}

fn hash(words: &str) -> u64 {
    words.bytes().fold(0xcbf2_9ce4_8422_2325, |held, byte| (held ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

fn spread<T: Copy>(all: &[T], many: usize) -> Vec<T> {
    let mut places: Vec<usize> = (0..many).map(|at| if many < 2 { all.len() / 2 } else { at * all.len().saturating_sub(1) / (many - 1) }).collect();
    places.dedup();
    places.into_iter().filter_map(|at| all.get(at)).copied().collect()
}

fn scopes(frame: &DecodedFrame) -> Vec<Scope> {
    let mut out = Vec::new();
    if let Ok(rows) = frame.complete::<tables::CountryLinks>() {
        let mut all: Vec<u32> = rows.iter().map(|row| row.canonical_slot).collect();
        all.sort_unstable();
        all.dedup();
        out.extend(spread(&all, 5).into_iter().map(Scope::Country));
    }
    if let Ok(rows) = frame.complete::<tables::States>() {
        let all: Vec<u32> = rows.iter().map(|row| row.id).collect();
        out.extend(spread(&all, 4).into_iter().map(Scope::State));
    }
    if let Ok(rows) = frame.complete::<tables::Characters>() {
        let all: Vec<u32> = rows.iter().map(|row| row.id).collect();
        out.extend(spread(&all, 3).into_iter().map(Scope::Character));
    }
    if let Ok(rows) = frame.complete::<tables::UnitLeaders>() {
        let all: Vec<(u64, u32)> = rows.iter().map(|row| (u64::from(row.id) << 32 | u64::from(row.reference_type), row.owner)).collect();
        for (at, (leader, _)) in spread(&all, 4).into_iter().enumerate() {
            out.push(if at % 2 == 0 { Scope::Leader(leader) } else { Scope::CountryLeader { country: 1, leader } });
        }
    }
    if let Ok(rows) = frame.complete::<tables::IndustrialOrganisations>() {
        let all: Vec<u64> = rows.iter().map(|row| row.organisation).collect();
        out.extend(spread(&all, 3).into_iter().map(Scope::IndustrialOrganisation));
    }
    if let Ok(rows) = frame.complete::<tables::Projects>() {
        let all: Vec<(u32, u32)> = rows.iter().map(|row| (row.owner, row.local_id)).collect();
        out.extend(spread(&all, 1).into_iter().map(|(owner, id)| Scope::Project { owner, id }));
    }
    if let Ok(rows) = frame.complete::<tables::Divisions>() {
        let all: Vec<u64> = rows.iter().map(|row| row.id).collect();
        out.extend(spread(&all, 1).into_iter().map(Scope::Unit));
    }
    out.extend([Scope::Province(300), Scope::Combat, Scope::State(0)]);
    let turn = frame.hour.unsigned_abs() as usize % 3;
    out.into_iter().enumerate().filter(|(at, _)| (at + turn) % 3 == 0).map(|(_, scope)| scope).collect()
}

fn linked_scopes(frame: &DecodedFrame) -> Vec<Scopes> {
    let hour = frame.hour.unsigned_abs() as usize;
    let mut out = Vec::new();
    let Ok(states) = frame.complete::<tables::States>() else { return out };
    let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
    for row in states.iter().filter(|row| row.owner != 0) {
        *counts.entry(row.owner).or_default() += 1;
    }
    let mut top: Vec<(u32, u32)> = counts.into_iter().collect();
    top.sort_by_key(|&(slot, count)| (std::cmp::Reverse(count), slot));
    if top.is_empty() {
        return out;
    }
    let of = |slot: u32| states.iter().filter(|row| row.owner == slot).map(|row| row.id).collect::<Vec<u32>>();
    let pick = |at: usize| top[(hour + at) % top.len().min(12)].0;
    let (a, b, c) = (pick(0), pick(5), top[top.len() - 1 - hour % top.len().min(10)].0);
    let (own, other) = (of(a), of(b));
    let mut leaders: Vec<(u64, u32)> = Vec::new();
    if let Ok(rows) = frame.complete::<tables::UnitLeaders>() {
        leaders = rows.iter().map(|row| (u64::from(row.id) << 32 | u64::from(row.reference_type), row.owner)).collect();
    }
    let led = |slot: u32| leaders.iter().filter(|(_, owner)| *owner == slot).map(|(leader, _)| *leader).nth(hour % 3);
    out.push(Scopes { from: Some(Scope::Country(b)), prev: Some(Scope::State(own[0])), target_state: Some(other[0]), target_province: Some(300), target_leader: led(b), ..Scopes::of(Scope::Country(a)) });
    out.push(Scopes { from: Some(Scope::State(own[own.len() - 1])), prev: Some(Scope::Country(a)), bare: true, ..Scopes::of(Scope::Country(b)) });
    out.push(Scopes::of(Scope::Country(c)));
    out.push(Scopes { root: Scope::Country(a), from: Some(Scope::Country(b)), prev: Some(Scope::Country(a)), bare: true, ..Scopes::of(Scope::State(own[own.len() / 2])) });
    if let Some(leader) = led(a) {
        out.push(Scopes { root: Scope::Country(b), from: Some(Scope::Country(a)), ..Scopes::of(Scope::Leader(leader)) });
    }
    if let Some(leader) = led(b) {
        out.push(Scopes { root: Scope::Country(b), prev: Some(Scope::Country(b)), ..Scopes::of(Scope::CountryLeader { country: b, leader }) });
    }
    if let Ok(rows) = frame.complete::<tables::CountryCharacters>() {
        let all: Vec<u32> = rows.iter().filter(|row| row.country == a).filter_map(|row| row.character).collect();
        if !all.is_empty() {
            out.push(Scopes { root: Scope::Country(a), prev: Some(Scope::Country(a)), ..Scopes::of(Scope::Character(all[hour % all.len()])) });
        }
    }
    if let Ok(rows) = frame.complete::<tables::IndustrialOrganisations>() {
        if let Some(row) = rows.iter().find(|row| row.owner == a).or_else(|| rows.iter().next()) {
            out.push(Scopes { from: Some(Scope::Country(a)), ..Scopes::of(Scope::IndustrialOrganisation(row.organisation)) });
        }
    }
    if let Ok(rows) = frame.complete::<tables::Raids>() {
        if let Some(row) = rows.iter().next() {
            out.push(Scopes::of(Scope::Raid(u64::from(row.id) << 32 | u64::from(row.reference_type))));
        }
    }
    if let Ok(rows) = frame.complete::<tables::Projects>() {
        if let Some(row) = rows.iter().find(|row| row.owner == a).or_else(|| rows.iter().next()) {
            out.push(Scopes { root: Scope::Country(row.owner), ..Scopes::of(Scope::Project { owner: row.owner, id: row.local_id }) });
        }
    }
    out
}

struct Made;

const NO_TEXT: &str = "no scripted text here";

impl<'a> Host<'a> for Made {
    fn country_name(&self, country: u32) -> Result<String, String> {
        if country % 7 == 3 { Err(format!("country {country} has no name")) } else { Ok(format!("C{country}")) }
    }
    fn country_tag(&self, country: u32) -> Result<String, String> {
        Ok(format!("T{country}"))
    }
    fn state_name(&self, state: u32) -> Result<String, String> {
        if state % 7 == 3 { Err(format!("state {state} has no name")) } else { Ok(format!("S{state}")) }
    }
    fn scripted_text(&self) -> Result<&ScriptedText<'a>, String> {
        Err(NO_TEXT.into())
    }
    fn expand(&self, text: &str, scopes: Scopes, evaluator: &Evaluator<'_, 'a>) -> Result<String, String> {
        Ok(format!("{text}<{}>", evaluator.describe(scopes.this)))
    }
    fn enter_scope(&self, _parsed: &Parsed, _entered: Scopes) {}
    fn project_name(&self, name: &str, country: u32) -> Result<String, String> {
        Ok(format!("P{name}/{country}"))
    }
    fn tactic_name(&self, stored: &[u8]) -> Result<Vec<u8>, String> {
        Ok([stored, b"_made"].concat())
    }
}

fn ended(value: &Eval, words: &mut String) -> char {
    match value {
        Eval::True => 'T',
        Eval::False => 'F',
        Eval::Unknown(reasons) => {
            for why in reasons {
                let _ = writeln!(words, "  unknown: {why}");
            }
            'U'
        }
    }
}

/// The scope as one of an event: FROM is another country, PREV a state, and one target is saved.
fn event(scope: Scope) -> Option<EventScopes> {
    let this = match scope {
        Scope::Country(slot) => EventObject::Country(slot),
        Scope::State(id) => EventObject::State(id),
        _ => return None,
    };
    let mut graph = EventScopes::new(vec![EventScope::of(this), EventScope::of(EventObject::Country(2)), EventScope::of(EventObject::State(3))]);
    graph.scopes[0].from = Link::Scope(1);
    graph.scopes[0].prev = Link::Scope(2);
    graph.saved_targets.insert(1, vec![(b"sender".to_vec(), EventObject::Country(1))]);
    Some(graph)
}

fn linked_event(scopes: Scopes) -> Option<EventScopes> {
    let object = |scope: Scope| match scope {
        Scope::Country(slot) => Some(EventObject::Country(slot)),
        Scope::State(id) => Some(EventObject::State(id)),
        Scope::Leader(leader) => Some(EventObject::UnitLeader(leader)),
        Scope::Character(id) => Some(EventObject::Character(id)),
        _ => None,
    };
    let this = object(scopes.this)?;
    let from = scopes.from.and_then(object).unwrap_or(EventObject::State(3));
    let prev = scopes.prev.and_then(object).unwrap_or(EventObject::Country(2));
    let mut graph = EventScopes::new(vec![EventScope::of(this), EventScope::of(from), EventScope::of(prev)]);
    graph.scopes[0].from = Link::Scope(1);
    graph.scopes[0].prev = Link::Scope(2);
    graph.scopes[1].from = Link::Scope(2);
    graph.scopes[2].prev = Link::Scope(0);
    graph.saved_targets.insert(1, vec![(b"sender".to_vec(), prev)]);
    Some(graph)
}

fn ask_linked(world: &World<'_>, words: &Localisation, block: &Block, scopes: Scopes, truth: &mut String, said: &mut String) {
    let evaluator = Evaluator::new(world, None);
    let _ = writeln!(said, " in {}", evaluator.describe(scopes.this));
    truth.push(ended(&evaluator.evaluate(&block.items, scopes), said));
    let _ = match evaluator.has_children(&block.items) {
        Ok(has) => writeln!(said, "  children {has}"),
        Err(why) => writeln!(said, "  children refused: {why}"),
    };
    let evaluator = Evaluator::new(world, None);
    truth.push(ended(&evaluator.evaluate_colour(&block.items, scopes, &[(b"seeded".as_slice(), 250_000)]), said).to_ascii_lowercase());
    if let Some(graph) = linked_event(scopes) {
        let evaluator = Evaluator::new(world, None).with_event_scopes(Rc::new(RefCell::new(graph)));
        if let Ok(inside) = evaluator.event_scopes(0) {
            truth.push(ended(&evaluator.evaluate(&block.items, inside), said));
            lines(world, &evaluator, words, block, inside, "event ", said);
        }
    }
    lines(world, &Evaluator::new(world, None), words, block, scopes, "", said);
}

fn lines<'a>(_world: &World<'a>, evaluator: &Evaluator<'_, 'a>, words: &Localisation, block: &Block, scopes: Scopes, what: &str, said: &mut String) {
    for (key, line) in description::describe_lines(&block.items, evaluator, &Made, words, scopes, 0, 1) {
        let _ = match line {
            Ok(text) => writeln!(said, "  {what}{key}: {text:?}"),
            Err(why) => writeln!(said, "  {what}{key} refused: {why}"),
        };
    }
}

fn ask(world: &World<'_>, words: &Localisation, block: &Block, scope: Scope, truth: &mut String, said: &mut String) {
    let evaluator = Evaluator::new(world, None);
    let asked = match scope {
        Scope::Country(slot) => evaluator.fresh_country_scope(Some(slot), None).unwrap_or_else(|_| Scopes::of(scope)),
        _ => Scopes::of(scope),
    };
    let _ = writeln!(said, " in {}", evaluator.describe(scope));
    truth.push(ended(&evaluator.evaluate(&block.items, asked), said));
    let evaluator = Evaluator::new(world, None);
    truth.push(ended(&evaluator.evaluate_colour(&block.items, Scopes::of(scope), &[(b"seeded".as_slice(), 250_000)]), said).to_ascii_lowercase());
    if let Some(graph) = event(scope) {
        let evaluator = Evaluator::new(world, None).with_event_scopes(Rc::new(RefCell::new(graph)));
        if let Ok(inside) = evaluator.event_scopes(0) {
            truth.push(ended(&evaluator.evaluate(&block.items, inside), said));
        }
    }
    lines(world, &Evaluator::new(world, None), words, block, Scopes::of(scope), "", said);
}

fn said<T, E: std::fmt::Display>(out: &mut String, what: &str, answer: Result<T, E>, show: impl FnOnce(T) -> String) {
    let _ = match answer {
        Ok(value) => writeln!(out, "  {what}: {}", show(value)),
        Err(why) => writeln!(out, "  {what} refused: {why}"),
    };
}

fn listed(all: Vec<u32>) -> String {
    all.iter().map(u32::to_string).collect::<Vec<_>>().join(" ")
}

fn ask_other(kind: char, world: &World<'_>, database: &collections::Database, block: &Block, scopes: Scopes, linked: bool, out: &mut String) {
    let evaluator = || Evaluator::new(world, None);
    let scope = scopes.this;
    let who = |entered: Option<Scopes>| entered.map_or("nobody".into(), |entered| format!("{} from {} bare {}", evaluator().describe(entered.this), entered.prev.map_or("-".into(), |prev| evaluator().describe(prev)), entered.bare));
    let _ = writeln!(out, " in {}", evaluator().describe(scope));
    match kind {
        'w' => said(out, "weight", evaluator().mean_time_to_happen("weight", &block.items, scopes), |value| value.to_string()),
        't' => {
            let targets = country_scorers::script_targets(&block.items);
            said(out, "countries", evaluator().script_target_candidates(&targets, scopes), listed);
            said(out, "states", evaluator().script_state_target_candidates(&targets, scopes), listed);
        }
        'l' => match collections::compile(&block.items[0], Some(database)) {
            Err(why) => {
                let _ = writeln!(out, "  refused: {why}");
            }
            Ok(collection) => {
                let evaluator = Evaluator::new(world, None);
                let evaluator = match if linked { linked_event(scopes) } else { event(scope) } {
                    Some(graph) => evaluator.with_event_scopes(Rc::new(RefCell::new(graph))),
                    None => evaluator,
                };
                let inside = evaluator.event_scopes(0).unwrap_or(scopes);
                said(out, "first", evaluator.collection_representative(&collection, inside), who);
            }
        },
        _ => {
            let text = block.name.as_bytes();
            let value = evaluator().scoped_value(text, scopes);
            let walked = !matches!(value, Ok(value) if value > 500_000_000);
            said(out, "value", value, |value| value.to_string());
            said(out, "exists", evaluator().scoped_exists(text, scopes), |value| value.to_string());
            said(out, "state", evaluator().scoped_state_id(text, scopes), |value| value.to_string());
            said(out, "scope", evaluator().scoped_scope(text, scopes), |value| value.map_or("-".into(), |scope| evaluator().describe(scope)));
            if walked {
                said(out, "array", evaluator().scoped_array_scopes(text, scopes), |all| all.into_iter().map(|one| one.map_or("-".into(), |scope| evaluator().describe(scope))).collect::<Vec<_>>().join(", "));
            }
        }
    }
}

fn organisations(world: &World<'_>, catalog: &mio_traits::Catalog, frame: &DecodedFrame, only: Option<&BTreeSet<String>>, out: &mut String) {
    use dashboard_text::triggers::OrganisationCondition::{Available, Visible};
    let Ok(rows) = frame.complete::<tables::IndustrialOrganisations>() else { return };
    let Ok(tokens) = frame.complete::<tables::LexicalTokens>() else { return };
    let names: HashMap<u32, String> = tokens.iter().map(|row| (row.token, String::from_utf8_lossy(&row.literal).into_owned())).collect();
    for row in rows.iter() {
        let id = format!("m{:x}", row.organisation);
        if only.is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let mut words = String::new();
        let evaluator = || Evaluator::new(world, None);
        let name = names.get(&row.token).cloned().unwrap_or_default();
        if let Ok(Some(tree)) = catalog.tree(&name) {
            for (what, order) in [("available", vec![(Available, tree.available), (Visible, tree.visible)]), ("visible", vec![(Visible, tree.visible)])] {
                said(&mut words, what, evaluator().organisation_conditions(row.organisation, &order), |held| held.to_string());
            }
            for own in tree.traits {
                for (what, condition) in [("available", Available), ("visible", Visible)] {
                    said(&mut words, &format!("{} {what}", own.token), evaluator().trait_condition(row.organisation, &own.token, condition), |held| held.to_string());
                }
            }
        }
        let _ = if only.is_some() { writeln!(out, "{id} - {name}\n{words}") } else { writeln!(out, "{id} - {:016x}", hash(&words)) };
    }
}

fn commanders(world: &World<'_>, frame: &DecodedFrame, only: Option<&BTreeSet<String>>, out: &mut String) {
    let Ok(rows) = frame.complete::<tables::UnitLeaders>() else { return };
    for row in rows.iter() {
        let id = format!("k{:x}", u64::from(row.id) << 32 | u64::from(row.reference_type));
        if only.is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let mut words = String::new();
        let truth = ended(&Evaluator::new(world, None).leader_visible(&*row), &mut words);
        let _ = if only.is_some() { writeln!(out, "{id} {truth} commander\n{words}") } else { writeln!(out, "{id} {truth} {:016x}", hash(&words)) };
    }
}

struct Beside<'a> {
    collections: &'a collections::Database,
    organisations: &'a mio_traits::Catalog,
}

fn hour_of(blocks: &Blocks, linked: bool, only: Option<&BTreeSet<String>>, world: &World<'_>, words: &Localisation, beside: &Beside<'_>, frame: &DecodedFrame) -> String {
    let mut out = String::new();
    let scopes: Vec<Scopes> = if linked { linked_scopes(frame) } else { scopes(frame).into_iter().map(Scopes::of).collect() };
    for (kind, group) in GROUPS.into_iter().zip(blocks.groups()) {
        for (at, block) in group.held.iter().enumerate() {
            let id = format!("{kind}{at}");
            if only.is_some_and(|only| !only.contains(&id)) {
                continue;
            }
            let (mut truth, mut said) = (String::new(), String::new());
            for &scope in &scopes {
                if kind != 'c' {
                    ask_other(kind, world, beside.collections, block, scope, linked, &mut said);
                } else if linked {
                    ask_linked(world, words, block, scope, &mut truth, &mut said);
                } else {
                    ask(world, words, block, scope.this, &mut truth, &mut said);
                }
            }
            if truth.is_empty() {
                truth.push('-');
            }
            let _ = if only.is_some() { writeln!(out, "{id} {truth} {}\n{said}", block.name) } else { writeln!(out, "{id} {truth} {:016x}", hash(&said)) };
        }
    }
    organisations(world, beside.organisations, frame, only, &mut out);
    commanders(world, frame, only, &mut out);
    out
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetCurrentProcess() -> isize;
    fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    fn GetProcessTimes(process: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

fn thread_cycles() -> u64 {
    let mut cycles = 0;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) };
    cycles
}

fn process_ns() -> u64 {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
    (kernel + user) * 100
}

fn question(turn: usize, part: usize, count: usize) -> usize {
    (turn * 4 + part) * 7919 % count
}

fn opening(wanted: &Wanted<'_>, frame: &DecodedFrame, scripted: &ScriptedContent, held: &[Block]) -> Result<(), String> {
    let gathered = gather(&GatherOptions { game_dir: wanted.game.clone(), user_dir: wanted.stack.clone().unwrap_or_else(|| wanted.user.clone()), cache_dir: wanted.cache.join("stack"), dlc_order: None }).map_err(|why| why.to_string())?;
    let begun = process_ns();
    let _ = shared_key_names(&gathered.layers, content_reader_defines::defines::read).map_err(|why| why.to_string())?;
    let names = process_ns() - begun;
    let content = ResolvedContent { layers: gathered.layers, stats: gathered.stats, changed: gathered.changed, notes: gathered.notes };
    let begun = process_ns();
    let fresh = ScriptedContent::read_triggers_only(Arc::new(content), scripted.recorded_language.clone())?;
    let read = process_ns() - begun;
    triggers::inputs::unrecorded(|| {
        let world = fresh.recorded_world(frame)?;
        let scope = Scopes::of(scopes(frame)[0]);
        let pass = || {
            let begun = process_ns();
            for block in held {
                let _ = Evaluator::new(&world, None).evaluate(&block.items, scope);
            }
            process_ns() - begun
        };
        let (first, second, third) = (pass(), pass(), pass());
        let warm = second.min(third);
        eprintln!("opening, nothing read before but the names of keys ({} ms): {} ms of processor time to read the content, {} ms more for what the first questions load ({} and {warm} ns over all blocks)", names / 1_000_000, read / 1_000_000, first.saturating_sub(warm) / 1_000_000, first);
        Ok(())
    })
}

fn kept_over(before: &DecodedFrame, frame: &DecodedFrame, scripted: &ScriptedContent, held: &[Block]) -> Result<(), String> {
    use triggers::inputs;
    let (then, world) = inputs::unrecorded(|| Ok::<_, String>((scripted.recorded_world(before)?, scripted.recorded_world(frame)?)))?;
    let scope = Scopes::of(scopes(before)[0]);
    let between = inputs::Between::new(before, frame);
    let since = inputs::Since::span(frame.branch, before.hour, frame.hour, Some(frame), &between);
    let (mut same, mut confirm, mut again, mut warm, mut reads) = (0_u64, 0_u64, 0_u64, 0_u64, 0_usize);
    for block in held {
        let ask = |world: &World<'_>| Evaluator::new(world, None).evaluate(&block.items, scope);
        let (_, kept) = inputs::capture(before, || ask(&then));
        let _ = inputs::unrecorded(|| ask(&world));
        reads += kept.keys().count();
        let mut spent = [u64::MAX; 2];
        let mut confirmed = false;
        for _ in 0..3 {
            let mut kept = kept.clone();
            let begun = thread_cycles();
            confirmed = kept.confirm_since(frame, Some(&since), |key| match key {
                inputs::Key::World(query) => Some(world.reread(query)),
                inputs::Key::Scopes(query) => Some(world.recorded().reread(query)),
                _ => None,
            });
            let done = thread_cycles();
            let _ = inputs::unrecorded(|| ask(&world));
            let asked = thread_cycles();
            spent = [spent[0].min(done - begun), spent[1].min(asked - done)];
        }
        same += u64::from(confirmed);
        confirm += spent[0];
        warm += spent[1];
        again += if confirmed { 0 } else { spent[1] };
    }
    eprintln!("kept over the hour: {reads} reads noted, {same} of {} answers confirmed, {confirm} cycles to find out and {again} to ask the others again, against {warm} to ask them all", held.len());
    Ok(())
}

pub fn write(out: &Out, wanted: &Wanted<'_>) -> Result<(), String> {
    content_reader_layers::set_install_dirs(wanted.game.clone(), wanted.user.clone());
    content_reader_layers::content::set_hash_cache_dir(wanted.cache.join("hashes"));
    let (_, reader) = app_details::io::open(wanted.recording, &app_state::session::Joins::new())?;
    let viewed = open_immediate(wanted.recording, Threads::Global, None).map_err(|error| error.to_string())?;
    let histories = answers::histories(viewed.recorded.reader(), &hours::read(wanted.hours)?)?;
    drop(viewed);

    let every: Vec<TableId> = TableId::ALL.into_iter().collect();
    let mut kept: Option<(Blocks, Option<(ScriptedContent, Arc<Localisation>)>)> = None;
    let mut done: BTreeMap<i32, ()> = BTreeMap::new();
    let mut written = false;
    for (branch, hours) in histories {
        let hours: Vec<i32> = hours.into_iter().filter(|hour| done.insert(*hour, ()).is_none()).collect();
        if hours.is_empty() {
            continue;
        }
        let handle = Handle::over(&*reader.live(branch)?);
        let text = game_text::of(handle.facts())?;
        let made = game_text::scoped(&text, || -> Result<_, String> {
            if let Some(kept) = kept.take() {
                return Ok(kept);
            }
            let Some(user) = &wanted.stack else { return Ok((Blocks::read(&text.catalogue.content.layers)?, None)) };
            let gathered = gather(&GatherOptions { game_dir: wanted.game.clone(), user_dir: user.clone(), cache_dir: wanted.cache.join("stack"), dlc_order: None }).map_err(|why| why.to_string())?;
            let language = text.catalogue.scripted_content()?.recorded_language.clone();
            let words = localisation::read(&gathered.layers, &language).map_err(|why| why.to_string())?;
            let blocks = Blocks::read(&gathered.layers)?;
            let content = ResolvedContent { layers: gathered.layers, stats: gathered.stats, changed: gathered.changed, notes: gathered.notes };
            Ok((blocks, Some((ScriptedContent::read(Arc::new(content), language)?, Arc::new(words)))))
        })?;
        let (blocks, own) = &made;
        let begun = process_ns();
        let recorded = game_text::scoped(&text, || text.catalogue.scripted_content())?;
        eprintln!("the scripted content took {} ms of processor time", (process_ns() - begun) / 1_000_000);
        let layers = own.as_ref().map_or(&text.catalogue.content.layers, |(scripted, _)| &scripted.layers.layers);
        let (database, catalog) = game_text::scoped(&text, || -> Result<_, String> {
            let names = shared_key_names(layers, content_reader_defines::defines::read).map_err(|why| why.to_string())?;
            Ok((collections::read(layers, &names).map_err(|why| why.to_string())?, mio_traits::read(layers).map_err(|why| why.to_string())?))
        })?;
        let beside = Beside { collections: &database, organisations: &catalog };
        let (scripted, words) = match own {
            Some((scripted, words)) => (scripted, &**words),
            None => (recorded, &*text.catalogue.localisation),
        };
        if !written {
            out.put("blocks.bin", blocks.bytes()).map_err(|error| error.to_string())?;
            out.put("language.txt", &scripted.recorded_language).map_err(|error| error.to_string())?;
            written = true;
        }
        if wanted.speed {
            let mut costs = Vec::new();
            let (mut before, mut last) = (None, None);
            for (turn, &hour) in hours.iter().enumerate() {
                let some: Vec<TableId> = triggers::RECORDED_TABLES.to_vec();
                let begun = process_ns();
                let frame = handle.rows(&[(hour, &some)]).pop().ok_or("the hour was not read")?.map_err(|why| format!("{why:?}"))?;
                let read = process_ns() - begun;
                game_text::scoped(&text, || {
                    triggers::inputs::unrecorded(|| -> Result<(), String> {
                        let held = &blocks.conditions.held;
                        let scope = Scopes::of(scopes(&frame)[0]);
                        let begun = thread_cycles();
                        let world = scripted.recorded_world(&frame)?;
                        let made = thread_cycles();
                        let answers = [0, 1, 2, 3].map(|part| Evaluator::new(&world, None).evaluate(&held[question(turn, part, held.len())].items, scope));
                        let asked = thread_cycles();
                        costs.push([read, made - begun, asked - made]);
                        if turn + 1 == hours.len() {
                            let mut least = vec![[u64::MAX; 3]; held.len()];
                            for round in 0..5 {
                                let started = process_ns();
                                for (at, block) in held.iter().enumerate().flat_map(|own| [own, own]) {
                                    let begun = thread_cycles();
                                    let _ = Evaluator::new(&world, None).evaluate(&block.items, scope);
                                    let evaluated = thread_cycles();
                                    let _ = Evaluator::new(&world, None).evaluate_colour(&block.items, scope, &[]);
                                    let coloured = thread_cycles();
                                    let _ = description::describe_lines(&block.items, &Evaluator::new(&world, None), &Made, words, scope, 0, 1);
                                    let described = thread_cycles();
                                    for (least, spent) in least[at].iter_mut().zip([evaluated - begun, coloured - evaluated, described - coloured]) {
                                        *least = (*least).min(spent);
                                    }
                                }
                                eprintln!("round {round} over all blocks took {} ms of processor time", (process_ns() - started) / 1_000_000);
                            }
                            let mut told = String::new();
                            for (at, (block, least)) in held.iter().zip(&least).enumerate() {
                                let _ = writeln!(told, "c{at} {} {} {} {}", least[0], least[1], least[2], block.name);
                            }
                            out.put("costs.txt", told).map_err(|error| error.to_string())?;
                        }
                        eprintln!("speed {hour}: read {read} ns, world {}, four questions {} ({})", made - begun, asked - made, answers.iter().map(|value| ended(value, &mut String::new())).collect::<String>());
                        Ok(())
                    })
                })?;
                before = last.replace(frame);
            }
            if let (Some(before), Some(last)) = (&before, &last) {
                game_text::scoped(&text, || {
                    opening(wanted, last, scripted, &blocks.conditions.held)?;
                    kept_over(before, last, scripted, &blocks.conditions.held)
                })?;
            }
            for (at, what) in ["nanoseconds of all threads to read an hour", "cycles for its world", "cycles for the first four questions"].into_iter().enumerate() {
                let mut own: Vec<u64> = costs.iter().skip(1).map(|cost| cost[at]).collect();
                own.sort_unstable();
                let mean = own.iter().sum::<u64>() / own.len().max(1) as u64;
                eprintln!("{what}: middle {}, mean {mean}, largest {}", own.get(own.len() / 2).copied().unwrap_or_default(), own.last().copied().unwrap_or_default());
            }
            kept = Some(made);
            continue;
        }
        let (next, failed) = (AtomicUsize::new(0), Mutex::new(None));
        std::thread::scope(|scope| {
            for _ in 0..wanted.threads.min(hours.len()) {
                let work = || {
                    while let Some(&hour) = hours.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let told = (|| {
                            let frame = handle.rows(&[(hour, &every)]).pop().ok_or("the hour was not read")?.map_err(|why| format!("{why:?}"))?;
                            let said = game_text::scoped(&text, || {
                                triggers::inputs::unrecorded(|| {
                                    let world = scripted.recorded_world(&frame)?;
                                    Ok::<_, String>(hour_of(blocks, wanted.linked, wanted.only.as_ref(), &world, words, &beside, &frame))
                                })
                            })?;
                            out.put(&format!("{hour}.txt"), said).map_err(|error| error.to_string())
                        })();
                        if let Err(why) = told {
                            *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("hour {hour} of branch {branch}: {why}"));
                            return;
                        }
                    }
                };
                let started = std::thread::Builder::new().name("triggers".into()).stack_size(STACK).spawn_scoped(scope, work);
                if let Err(why) = started {
                    *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.to_string());
                }
            }
        });
        if let Some(why) = failed.into_inner().unwrap_or_else(PoisonError::into_inner) {
            return Err(why);
        }
        kept = Some(made);
    }
    Ok(())
}
