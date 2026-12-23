use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, Facts, HOLDER_TABLES, Holding, Hour, In, Input, Seam, Seed};
use dataset::handover::{self, Kept, Scalars, unit_of};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::log::{Amendment, Birth, LogOut};
use dataset::rows::{label, reason};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape};
use game_model::calendar::HOUR_EPOCH;
use replay_data::rows::{OperationCompletionRow, TableId};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

pub(crate) static OPERATIONS_LOG: Descriptor = Descriptor {
    name: "intelligence.operations-log",
    version: 7,
    title: "Espionage operations",
    shape: Shape::Log,
    key: "One occurrence for every espionage operation episode observed in Operations or OperationCompletions, amended as its preparation, execution, completion or disappearance is recorded, across a load too by the game's operation id, which the save keeps",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour of the operation's current milestone: first seen while preparing, execution start while running, completion hour when completed, or disappearance hour when ended").label("Date"),
        ColumnSpec::new("operation", CellKind::Text, "The operation's name from Operations/OperationCompletions definition_token, LexicalTokens, content operation definitions and localisation; partial or not recorded naming why").label("Operation"),
        ColumnSpec::new("art", CellKind::Art, "The operation's recorded map icon sprite handle when declared in recorded content; empty otherwise").label("Operation Icon"),
        ColumnSpec::new("owner", CellKind::Value, "The owning country's canonical holder slot; not recorded naming why when unrecorded or unheld; indexed by the slot it had when the operation was born").label("Owner").indexed(),
        ColumnSpec::new("target", CellKind::Value, "The target country's canonical holder slot; not recorded naming why when unrecorded or unheld; indexed by the slot it had when the operation was born").label("Target").indexed(),
        ColumnSpec::new("status", CellKind::Text, "Preparing, Running, Completed, Ended, or not recorded naming why when operations or completions were blind").label("Status"),
        ColumnSpec::new("preparation", CellKind::Value, "Preparation progress in whole percent (0 to 100) while preparing; not applicable once running or finished; not recorded when preparation inputs were absent").label("Preparation").unit("%"),
        ColumnSpec::new("start-hour", CellKind::Value, "Execution start game hour once duration_days is non-zero; empty before execution starts").label("Started"),
        ColumnSpec::new("duration-days", CellKind::Value, "Recorded execution duration in game days once running; empty while preparing").label("Duration"),
        ColumnSpec::new("outcome", CellKind::Text, "Completion description and recorded bonus/detected outcome flags when completed; not applicable before completion; not recorded naming why when refused or unrecorded").label("Outcome"),
        ColumnSpec::new("country", CellKind::Value, "Every country party to the operation when it was born, by canonical holder slot: the indexed column a view filters on").indexed(),
        ColumnSpec::new("phases", CellKind::Value, "The number of execution phases recorded while the operation runs and kept once it completes or ends; empty while preparing or when the operation has no phases").label("Phases"),
        ColumnSpec::new("phase", CellKind::Value, "The execution phase in progress at the last hour Operations was read, counted from 1: the elapsed whole days of the run times the phase count divided by its duration in days; empty while preparing, on the run's last day, and once completed or ended").label("Phase"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour where Operations is not complete, or that no session recorded, is dark and placed as a gap; open operations become not recorded while Operations is blind and record Outcome not recorded if they vanish without a complete OperationCompletions record; an operation open when a session joins the one before it goes on in its own episode when the joining session's first complete read of Operations holds the same id, and its status and outcome become not recorded, naming the load, when it does not; operations open across hours no session recorded begin again after them",
};

pub const DATE: usize = 0;
pub const OPERATION: usize = 1;
pub const ART: usize = 2;
pub const OWNER: usize = 3;
pub const TARGET: usize = 4;
pub const STATUS: usize = 5;
pub const PREPARATION: usize = 6;
pub const START_HOUR: usize = 7;
pub const DURATION_DAYS: usize = 8;
pub const OUTCOME: usize = 9;
pub const COUNTRY: usize = 10;
pub const PHASES: usize = 11;
pub const PHASE: usize = 12;

pub(crate) const STATUS_PREPARING: &str = "Preparing";
pub(crate) const STATUS_RUNNING: &str = "Running";
pub(crate) const STATUS_COMPLETED: &str = "Completed";
pub const STATUS_ENDED: &str = "Ended";

pub const NOT_COMPLETED: &str = "Operation has not completed";
pub(crate) const NOT_PREPARING: &str = "Not preparing";
const NO_PARTY: &str = "This operation's country is not known at this hour";
const NO_PREP: &str = "Preparation was not recorded";
const NO_COMP_OUTCOME: &str = "Operation outcome was not recorded because operation completions were not complete";
const BLIND_DISAPPEARED: &str = "Operation outcome was not recorded while operations were not recorded";
const NO_DEF_TOKEN: &str = "This operation's kind was not recorded";
const ENDED_UNSEEN: &str = "Completed or ended";

const OP_FIELDS: [&str; 10] = [
    "owner",
    "target",
    "definition_token",
    "preparation_current",
    "preparation_required",
    "terminal",
    "start_hour",
    "duration_days",
    "phase_count",
    "assigned_slots",
];
const COMP_FIELDS: [&str; 8] = ["id", "target", "definition_token", "completion_hour", "bonus", "detected", "effect_description", "description_error"];

const INPUTS: [Input; 6] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    LEXICON,
    Input { table: TableId::Operations, columns: &OP_FIELDS, keyed: false },
    Input { table: TableId::OperationCompletions, columns: &COMP_FIELDS, keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &OPERATIONS_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::BranchStart,
    open: |_, facts| Box::new(OperationsLog::new(facts)),
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["operation", "outcome"])),
};

fn parties(owner: Option<u64>, target: Option<u64>) -> Vec<(u8, u64)> {
    let mut index: Vec<(u8, u64)> = [owner, target].into_iter().flatten().map(|slot| (COUNTRY as u8, slot)).collect();
    index.extend(owner.map(|slot| (OWNER as u8, slot)));
    index.extend(target.map(|slot| (TARGET as u8, slot)));
    index
}

fn known_text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("fixed operation word"))
}

pub(crate) fn preparation_percent(current: i64, required: i64) -> Option<i32> {
    let ratio = if required == 0 {
        0
    } else if [i64::MIN, i64::MIN + 1, i64::MAX].contains(&current) {
        100_000
    } else {
        current.wrapping_mul(100_000).checked_div(required)?.clamp(0, 100_000)
    };
    Some((ratio / 1000) as i32)
}

fn flag_byte(name: &str, value: Option<i64>) -> Result<Option<bool>, String> {
    match value {
        None => Ok(None),
        Some(0) => Ok(Some(false)),
        Some(1) => Ok(Some(true)),
        Some(other) => Err(format!("Stored operation {name} refused: flag byte {other} is not 0 or 1")),
    }
}

fn completion_description(error: Option<i64>, bytes: Option<&[u8]>) -> Result<String, String> {
    match error {
        Some(0) => match bytes {
            Some(raw) => match std::str::from_utf8(raw) {
                Ok(text) if !text.trim().is_empty() => Ok(text.to_owned()),
                Ok(_) => Err("Stored operation description was empty".to_owned()),
                Err(_) => Err("This operation's description could not be read from the recording".to_owned()),
            },
            None => Err("Stored operation description not recorded".to_owned()),
        },
        Some(code @ 1..=2) => Err(OperationCompletionRow { description_error: code as u8, ..OperationCompletionRow::default() }
            .description_refusal()
            .unwrap_or("This operation's description could not be read from the recording")
            .to_owned()),
        Some(other) => Err(format!("Stored operation description refused: unknown error code {other}")),
        None => Err("Stored operation description not recorded".to_owned()),
    }
}

fn format_outcome(desc: Result<String, String>, bonus: Result<Option<bool>, String>, detected: Result<Option<bool>, String>) -> TextValue {
    let mut parts: Vec<String> = Vec::new();
    let mut first_why: Option<String> = None;
    match desc.and_then(|text| content_reader_localisation::localisation::plain_text(&text).map_err(|why| format!("This operation's description holds {why}"))) {
        Ok(text) => parts.push(text.split_whitespace().collect::<Vec<_>>().join(" ")),
        Err(why) => {
            first_why.get_or_insert(why);
        }
    }
    match bonus {
        Ok(Some(true)) => parts.push("Bonus".to_owned()),
        Ok(_) => {}
        Err(why) => {
            first_why.get_or_insert(why);
        }
    }
    match detected {
        Ok(Some(true)) => parts.push("Detected".to_owned()),
        Ok(_) => {}
        Err(why) => {
            first_why.get_or_insert(why);
        }
    }
    let joined = parts.join(" · ");
    match (Text::new(joined.as_str()), first_why) {
        (Ok(text), None) => TextValue::Known(text),
        (Ok(text), Some(why)) => TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
        (Err(_), Some(why)) => TextValue::NotRecorded(reason(&why)),
        (Err(_), None) => TextValue::NotRecorded(reason("Stored operation outcome not recorded")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawOp {
    owner: u32,
    target: u32,
    def_token: Option<u32>,
    prep_cur: Option<i64>,
    prep_req: Option<i64>,
    terminal: bool,
    start_hour: Option<i32>,
    duration_days: Option<i32>,
    phase_count: Option<u32>,
}

pub fn current_phase(hour: i32, start_hour: i32, duration_days: i32, phase_count: u32) -> Option<u32> {
    let day = |hour: i32| hour.wrapping_sub(HOUR_EPOCH) / 24;
    let elapsed = day(hour).wrapping_sub(day(start_hour));
    if elapsed == -1 || elapsed == duration_days {
        return None;
    }
    let phase = elapsed.wrapping_mul(i32::try_from(phase_count).ok()?).checked_div(duration_days)?;
    u32::try_from(phase).ok().filter(|phase| *phase < phase_count)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OpEpisode {
    born: i32,
    log_id: u64,
    date: i32,
    operation: Cell,
    art: Cell,
    owner: Cell,
    target: Cell,
    status: Cell,
    preparation: Cell,
    start_hour: Cell,
    duration_days: Cell,
    outcome: Cell,
    phases: Cell,
    phase: Cell,
    completions_complete: bool,
    went_blind: bool,
    last_cells: Vec<Cell>,
    named: NameKey,
}

const NONE: u8 = 0;
const FORMATTED: u8 = 1;
const NOT_YET: u8 = 2;
const REFUSED: u8 = 3;
const TEXT_OK: u8 = 0;
const TEXT_REFUSED: u8 = 1;
const FLAG_NONE: u8 = 10;

fn op_cells(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<(Cell, Cell)> {
    let spelled = match key {
        NameKey::Code(NONE) => return Some((Cell::Text(TextValue::NotRecorded(reason(NO_DEF_TOKEN))), Cell::Empty)),
        other => other.spelled()?,
    };
    Some(match spelled {
        Spelled::Spelling(spelling) => match definitions.operation(spelling) {
            Ok(Some(def)) => {
                let name = match names.text(&def.name_key) {
                    TextValue::Known(t) => TextValue::Known(t),
                    TextValue::Partial { text, reason, bound } => TextValue::Partial { text, reason, bound },
                    TextValue::Pending(why) => TextValue::Pending(why),
                    TextValue::NotRecorded(why) => TextValue::NotRecorded(why),
                    TextValue::NotApplicable(why) => match Text::new(spelling) {
                        Ok(text) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
                        Err(_) => TextValue::NotRecorded(why),
                    },
                };
                let art = def.icon.as_deref().filter(|s| !s.is_empty()).map_or(Cell::Empty, |icon| Cell::Art(dataset::art::sprite(icon, spelling)));
                (Cell::Text(name), art)
            }
            Ok(None) => {
                let why = "This operation is not in the recording's game content".to_owned();
                let name = match Text::new(spelling) {
                    Ok(text) => TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
                    Err(_) => TextValue::NotRecorded(reason(&why)),
                };
                (Cell::Text(name), Cell::Empty)
            }
            Err(why) => {
                let name = match Text::new(spelling) {
                    Ok(text) => TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
                    Err(_) => TextValue::NotRecorded(reason(&why)),
                };
                (Cell::Text(name), Cell::Empty)
            }
        },
        Spelled::Unspelled(_) => (Cell::Text(TextValue::NotRecorded(reason("This operation's name was not recorded"))), Cell::Empty),
        Spelled::Unread(why) => (Cell::Text(TextValue::NotRecorded(reason(why))), Cell::Empty),
    })
}

fn text_result_key(result: &Result<String, String>) -> NameKey {
    match result {
        Ok(text) => NameKey::List(vec![NameKey::Code(TEXT_OK), NameKey::Recorded(Arc::from(text.as_str()))]),
        Err(why) => NameKey::List(vec![NameKey::Code(TEXT_REFUSED), NameKey::Recorded(Arc::from(why.as_str()))]),
    }
}

fn flag_key(flag: &Result<Option<bool>, String>) -> NameKey {
    match flag {
        Ok(None) => NameKey::Code(FLAG_NONE),
        Ok(Some(value)) => NameKey::Code(FLAG_NONE + 1 + u8::from(*value)),
        Err(why) => NameKey::Recorded(Arc::from(why.as_str())),
    }
}

fn flag_of(key: &NameKey) -> Option<Result<Option<bool>, String>> {
    Some(match key {
        NameKey::Code(FLAG_NONE) => Ok(None),
        NameKey::Code(code) if *code == FLAG_NONE + 1 || *code == FLAG_NONE + 2 => Ok(Some(*code == FLAG_NONE + 2)),
        NameKey::Recorded(why) => Err(why.to_string()),
        _ => return None,
    })
}

fn outcome_key(desc: &Result<String, String>, bonus: &Result<Option<bool>, String>, detected: &Result<Option<bool>, String>) -> NameKey {
    NameKey::List(vec![NameKey::Code(FORMATTED), text_result_key(desc), flag_key(bonus), flag_key(detected)])
}

fn refused_outcome(why: &str) -> NameKey {
    NameKey::List(vec![NameKey::Code(REFUSED), NameKey::Recorded(Arc::from(why))])
}

fn outcome_cell(key: &NameKey) -> Option<Cell> {
    Some(Cell::Text(match key.list() {
        [NameKey::Code(FORMATTED), desc, bonus, detected] => {
            let desc = match desc.list() {
                [NameKey::Code(TEXT_OK), NameKey::Recorded(text)] => Ok(text.to_string()),
                [NameKey::Code(TEXT_REFUSED), NameKey::Recorded(why)] => Err(why.to_string()),
                _ => return None,
            };
            format_outcome(desc, flag_of(bonus)?, flag_of(detected)?)
        }
        [NameKey::Code(NOT_YET)] => TextValue::NotApplicable(reason(NOT_COMPLETED)),
        [NameKey::Code(REFUSED), NameKey::Recorded(why)] => TextValue::NotRecorded(reason(why)),
        _ => return None,
    }))
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [operation, outcome] = key?.list() else { return None };
    let (operation, art) = op_cells(&facts.names, &facts.definitions, operation)?;
    Some(Named::Cells(vec![operation, art, outcome_cell(outcome)?]))
}

fn renamed(ep: &mut OpEpisode, operation: Option<NameKey>, outcome: Option<NameKey>) -> bool {
    let [kept_operation, kept_outcome] = match ep.named.list() {
        [a, b] => [a.clone(), b.clone()],
        _ => [NameKey::Code(NONE), NameKey::List(vec![NameKey::Code(NOT_YET)])],
    };
    let named = NameKey::List(vec![operation.unwrap_or(kept_operation), outcome.unwrap_or(kept_outcome)]);
    let changed = named != ep.named;
    ep.named = named;
    changed
}

impl OpEpisode {
    fn cells(&self) -> Vec<Cell> {
        vec![
            Cell::Int(i64::from(self.date)),
            self.operation.clone(),
            self.art.clone(),
            self.owner.clone(),
            self.target.clone(),
            self.status.clone(),
            self.preparation.clone(),
            self.start_hour.clone(),
            self.duration_days.clone(),
            self.outcome.clone(),
            Cell::Empty,
            self.phases.clone(),
            self.phase.clone(),
        ]
    }
}

pub(crate) struct OperationsLog {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    link_col: usize,
    op_cols: [usize; 10],
    comp_cols: [usize; 8],
    links: HashMap<u32, u32>,
    links_complete: bool,
    live_ops: BTreeMap<u64, RawOp>,
    ops_complete: bool,
    comps_complete: bool,
    open: Kept<u64, OpEpisode>,
    seen_completions: Kept<u128, ()>,
    next_id: u64,
    joined: Option<Seam>,
    told: Scalars,
    keyed: Keyed,
}

const SCALARS: u8 = handover::OWN;
const OPEN: u8 = handover::OWN + 1;
const SEEN: u8 = handover::OWN + 2;

fn small(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_episode(ep: &OpEpisode, w: &mut Writer) {
    w.i64(i64::from(ep.born));
    w.u64(ep.log_id);
    w.i64(i64::from(ep.date));
    for cell in [&ep.operation, &ep.art, &ep.owner, &ep.target, &ep.status, &ep.preparation, &ep.start_hour, &ep.duration_days, &ep.outcome, &ep.phases, &ep.phase] {
        cell.encode(w);
    }
    w.bool(ep.completions_complete);
    w.bool(ep.went_blind);
    ep.named.put(w);
}

fn episode_of(r: &mut Reader<'_>) -> Result<OpEpisode, CodecError> {
    let born = small(r)?;
    let log_id = r.u64()?;
    let date = small(r)?;
    let [operation, art, owner, target, status, preparation, start_hour, duration_days, outcome, phases, phase] =
        [Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?, Cell::decode(r)?];
    let completions_complete = r.bool()?;
    let went_blind = r.bool()?;
    let named = NameKey::take(r)?;
    let mut ep = OpEpisode { born, log_id, date, operation, art, owner, target, status, preparation, start_hour, duration_days, outcome, phases, phase, completions_complete, went_blind, last_cells: Vec::new(), named };
    ep.last_cells = ep.cells();
    Ok(ep)
}

fn put_unit(_: &(), _: &mut Writer) {}

impl OperationsLog {
    pub fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&OPERATIONS_LOG),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            lexicon: Lexicon::default(),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            op_cols: OP_FIELDS.map(|name| fold::column(TableId::Operations, name)),
            comp_cols: COMP_FIELDS.map(|name| fold::column(TableId::OperationCompletions, name)),
            links: HashMap::new(),
            links_complete: false,
            live_ops: BTreeMap::new(),
            ops_complete: false,
            comps_complete: false,
            open: Kept::new(),
            seen_completions: Kept::new(),
            next_id: 0,
            joined: None,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u64(self.next_id);
            w.bool(self.comps_complete);
            w.opt(&self.joined, |w, seam| {
                w.i64(i64::from(seam.last));
                w.i64(i64::from(seam.first));
                w.i64(i64::from(seam.handed));
            });
        })
    }

    fn forget_world(&mut self) {
        self.lexicon.forget();
        self.links.clear();
        self.links_complete = false;
        self.live_ops.clear();
        self.ops_complete = false;
        self.comps_complete = false;
    }

    fn reset(&mut self) {
        self.forget_world();
        self.joined = None;
        for (_, ep) in self.open.iter() {
            self.out.close(ep.born, ep.log_id);
        }
        self.open.clear();
        self.seen_completions.clear();
        self.next_id = 0;
    }

    fn keep(&mut self, op_id: u64, ep: OpEpisode) {
        if self.open.get(&op_id) != Some(&ep) {
            self.open.insert(op_id, ep);
        }
    }

    fn update_links(&mut self, links_in: &In<'_>) {
        if !links_in.complete() {
            self.links.clear();
            self.links_complete = false;
            return;
        }
        if links_in.whole || !self.links_complete {
            self.links.clear();
            for (slot, key) in links_in.rows() {
                if let Some(canonical) = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.links.insert(key as u32, canonical);
                }
            }
            self.links_complete = true;
            return;
        }
        for &(_, key) in links_in.deleted() {
            self.links.remove(&(key as u32));
        }
        for (slot, key) in links_in.touched() {
            let id = key as u32;
            match links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(v) => {
                    self.links.insert(id, v);
                }
                None => {
                    self.links.remove(&id);
                }
            }
        }
    }

    fn resolve_party(&self, holding: &Holding, raw: Option<u32>) -> (Cell, Option<u64>) {
        let Some(raw) = raw else {
            return (Cell::Text(TextValue::NotRecorded(reason(NO_PARTY))), None);
        };
        if holding.refused().is_some() {
            return (Cell::Text(TextValue::NotRecorded(reason(holding.refused().map_or(NO_PARTY, |why| why.as_str())))), None);
        }
        let slot = self
            .links_complete
            .then(|| self.links.get(&raw).copied().filter(|&s| holding.held(s)))
            .flatten()
            .or_else(|| holding.slots_of_id(raw).find(|&s| holding.held(s)));
        match slot {
            Some(slot) => (Cell::Int(i64::from(slot)), Some(u64::from(slot))),
            None => (Cell::Text(TextValue::NotRecorded(reason(NO_PARTY))), None),
        }
    }

    fn resolve_operation(&self, def_token: Option<u32>, tokens: &In<'_>) -> (Cell, Cell, NameKey) {
        let key = match def_token {
            None => NameKey::Code(NONE),
            Some(token) => {
                let found = self.lexicon.spelling(tokens, token);
                Spelled::of(&found, token).key()
            }
        };
        let (operation, art) = op_cells(&self.names, &self.definitions, &key).unwrap_or_else(|| (Cell::Text(TextValue::NotRecorded(reason(NO_DEF_TOKEN))), Cell::Empty));
        (operation, art, key)
    }

    fn read_op(&self, ops: &In<'_>, slot: u32) -> Option<RawOp> {
        let [owner, target, def_token, prep_cur, prep_req, terminal, start_hour, duration_days, phase_count, _] = self.op_cols;
        let owner = ops.number(owner, slot).and_then(|v| u32::try_from(v).ok())?;
        let target = ops.number(target, slot).and_then(|v| u32::try_from(v).ok())?;
        Some(RawOp {
            owner,
            target,
            def_token: ops.number(def_token, slot).and_then(|v| u32::try_from(v).ok()),
            prep_cur: ops.number(prep_cur, slot),
            prep_req: ops.number(prep_req, slot),
            terminal: ops.number(terminal, slot).is_some_and(|v| v != 0),
            start_hour: ops.number(start_hour, slot).and_then(|v| i32::try_from(v).ok()),
            duration_days: ops.number(duration_days, slot).and_then(|v| i32::try_from(v).ok()),
            phase_count: ops.number(phase_count, slot).and_then(|v| u32::try_from(v).ok()),
        })
    }

    fn update_ops(&mut self, ops: &In<'_>) {
        if !ops.complete() {
            self.live_ops.clear();
            self.ops_complete = false;
            return;
        }
        if ops.whole || ops.moved || !self.ops_complete {
            self.live_ops.clear();
            for (slot, key) in ops.rows() {
                if let Some(raw) = self.read_op(ops, slot) {
                    self.live_ops.insert(key as u64, raw);
                }
            }
            self.ops_complete = true;
            return;
        }
        for &(_, key) in ops.deleted() {
            self.live_ops.remove(&(key as u64));
        }
        for (slot, key) in ops.touched() {
            let id = key as u64;
            match self.read_op(ops, slot) {
                Some(raw) => {
                    self.live_ops.insert(id, raw);
                }
                None => {
                    self.live_ops.remove(&id);
                }
            }
        }
    }

    fn emit_if_changed(out: &mut LogOut, keyed: &mut Keyed, ep: &mut OpEpisode, renamed: bool) {
        let cells = ep.cells();
        if cells != ep.last_cells || renamed {
            ep.last_cells.clone_from(&cells);
            keyed.set(&RowKey::new(ep.log_id.to_string()), ep.named.clone());
            out.amend(Amendment { index: Vec::new(), born: ep.born, id: ep.log_id, cells, children: Vec::new() });
        }
    }
}

impl Stream for OperationsLog {
    fn next_wake(&self) -> Option<i32> {
        let counts_phases = |raw: &RawOp| !raw.terminal && raw.duration_days.is_some_and(|days| days != 0) && raw.phase_count.is_some_and(|count| count > 0);
        (self.joined.is_some() || self.live_ops.values().any(counts_phases)).then_some(i32::MIN)
    }

    fn joined(&mut self, seam: Seam) {
        self.out.joined(seam);
        self.joined = Some(seam);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.out.begin(at.hour);
        if at.fresh {
            self.forget_world();
        }
        let holding = at.holders().holding();
        let links_in = at.input(2);
        let tokens = at.input(3);
        let ops = at.input(4);
        let comps = at.input(5);

        self.lexicon.hour(&tokens);
        self.update_links(&links_in);
        self.update_ops(&ops);

        if !self.ops_complete {
            self.comps_complete = false;
            let why = ops.refused("Operations are");
            self.out.dark(Dark::Blind(Arc::from(why.as_str())));
            let ids: Vec<u64> = self.open.keys().copied().collect();
            for op_id in ids {
                if let Some(held) = self.open.get(&op_id) {
                    let mut ep = held.clone();
                    ep.went_blind = true;
                    ep.completions_complete = false;
                    ep.status = Cell::Text(TextValue::NotRecorded(reason(&why)));
                    Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut ep, false);
                    self.keep(op_id, ep);
                }
            }
            return;
        }
        self.out.lit();
        let joined = self.joined.take();
        let rereads = joined.is_some_and(|seam| seam.rereads(at.hour));

        let comps_complete = comps.complete();
        if !comps_complete && !rereads {
            self.comps_complete = false;
            let ids: Vec<u64> = self.open.iter().filter(|(_, ep)| ep.completions_complete).map(|(&op_id, _)| op_id).collect();
            for op_id in ids {
                if let Some(ep) = self.open.get_mut(&op_id) {
                    ep.completions_complete = false;
                }
            }
        }

        let mut completed_ops: BTreeSet<u64> = BTreeSet::new();
        if comps_complete && !rereads {
            let mut comp_rows = if !self.comps_complete || comps.whole || comps.moved { comps.rows() } else { comps.touched() };
            self.comps_complete = true;
            comp_rows.sort_unstable_by_key(|&(_, key)| key);
            let [c_id, c_target, c_def, c_hour, c_bonus, c_detected, c_desc, c_desc_err] = self.comp_cols;
            for (slot, key) in comp_rows {
                if self.seen_completions.contains_key(&key) {
                    continue;
                }
                self.seen_completions.insert(key, ());
                let owner_raw = Some((key >> 64) as u32);
                let target_raw = comps.number(c_target, slot).and_then(|v| u32::try_from(v).ok());
                let def_token = comps.number(c_def, slot).and_then(|v| u32::try_from(v).ok());
                let comp_hour = comps.number(c_hour, slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
                let bonus = flag_byte("bonus", comps.number(c_bonus, slot));
                let detected = flag_byte("detection", comps.number(c_detected, slot));
                let desc = completion_description(comps.number(c_desc_err, slot), comps.text(c_desc, slot));
                let outcome_named = outcome_key(&desc, &bonus, &detected);
                let outcome = Cell::Text(format_outcome(desc, bonus, detected));
                let op_id = comps.number(c_id, slot).and_then(|v| u64::try_from(v).ok());

                if let Some(op_id) = op_id
                    && let Some(mut ep) = self.open.remove(&op_id)
                {
                    completed_ops.insert(op_id);
                    ep.date = comp_hour;
                    ep.status = Cell::Text(known_text(STATUS_COMPLETED));
                    ep.preparation = Cell::Value(Value::NotApplicable(label(NOT_PREPARING)));
                    ep.outcome = outcome;
                    ep.phase = Cell::Empty;
                    let changed = renamed(&mut ep, None, Some(outcome_named));
                    Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut ep, changed);
                    self.out.close(ep.born, ep.log_id);
                    continue;
                }

                if let Some(op_id) = op_id {
                    completed_ops.insert(op_id);
                }
                let (owner_cell, owner_slot) = self.resolve_party(holding, owner_raw);
                let (target_cell, target_slot) = self.resolve_party(holding, target_raw);
                let (op_cell, art_cell, op_named) = self.resolve_operation(def_token, &tokens);
                let log_id = self.next_id;
                self.next_id += 1;
                let index = parties(owner_slot, target_slot);
                let cells = vec![
                    Cell::Int(i64::from(comp_hour)),
                    op_cell,
                    art_cell,
                    owner_cell,
                    target_cell,
                    Cell::Text(known_text(STATUS_COMPLETED)),
                    Cell::Value(Value::NotApplicable(label(NOT_PREPARING))),
                    Cell::Empty,
                    Cell::Empty,
                    outcome,
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Empty,
                ];
                self.keyed.set(&RowKey::new(log_id.to_string()), NameKey::List(vec![op_named, outcome_named]));
                self.out.born_closed(Birth { id: log_id, index, cells, children: Vec::new() });
            }
        }

        let live_ids: Vec<u64> = self.live_ops.keys().copied().collect();
        for op_id in live_ids {
            if completed_ops.contains(&op_id) {
                continue;
            }
            let raw = self.live_ops[&op_id];
            if raw.terminal && !self.open.contains_key(&op_id) {
                continue;
            }
            let running = raw.duration_days.is_some_and(|d| d != 0);
            let status = if raw.terminal {
                known_text(STATUS_ENDED)
            } else if running {
                known_text(STATUS_RUNNING)
            } else {
                known_text(STATUS_PREPARING)
            };
            let preparation = if running || raw.terminal {
                Cell::Value(Value::NotApplicable(label(NOT_PREPARING)))
            } else {
                match raw.prep_cur.zip(raw.prep_req).and_then(|(c, r)| preparation_percent(c, r)) {
                    Some(pct) => Cell::Value(Value::known(Fixed::integer(i128::from(pct)))),
                    None => Cell::Value(Value::NotRecorded(reason(NO_PREP))),
                }
            };
            let start_cell = if running {
                raw.start_hour.map_or(Cell::Empty, |h| Cell::Int(i64::from(h)))
            } else {
                Cell::Empty
            };
            let duration_cell = if running {
                raw.duration_days.filter(|&d| d > 0).map_or(Cell::Empty, |d| Cell::Int(i64::from(d)))
            } else {
                Cell::Empty
            };
            let (op_cell, art_cell, op_named) = self.resolve_operation(raw.def_token, &tokens);
            let phases = raw.phase_count.filter(|&count| running && count > 0);
            let phases_cell = phases.map_or(Cell::Empty, |count| Cell::Int(i64::from(count)));
            let phase_cell = match (phases, raw.start_hour, raw.duration_days) {
                (Some(count), Some(start), Some(days)) if !raw.terminal => current_phase(at.hour, start, days, count).map_or(Cell::Empty, |phase| Cell::Int(i64::from(phase) + 1)),
                _ => Cell::Empty,
            };

            if let Some(held) = self.open.get(&op_id) {
                let mut ep = held.clone();
                if running && let Some(start) = raw.start_hour {
                    ep.date = start;
                } else if raw.terminal {
                    ep.date = at.hour;
                }
                ep.operation = op_cell;
                ep.art = art_cell;
                let changed = renamed(&mut ep, Some(op_named), None);
                ep.status = Cell::Text(status);
                ep.preparation = preparation;
                ep.start_hour = start_cell;
                ep.duration_days = duration_cell;
                if phases.is_some() {
                    ep.phases = phases_cell;
                }
                ep.phase = phase_cell;
                ep.went_blind = false;
                Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut ep, changed);
                if raw.terminal {
                    self.open.remove(&op_id);
                    self.out.close(ep.born, ep.log_id);
                } else {
                    self.keep(op_id, ep);
                }
            } else {
                let (owner_cell, owner_slot) = self.resolve_party(holding, Some(raw.owner));
                let (target_cell, target_slot) = self.resolve_party(holding, Some(raw.target));
                let date = if running { raw.start_hour.unwrap_or(at.hour) } else { at.hour };
                let log_id = self.next_id;
                self.next_id += 1;
                let index = parties(owner_slot, target_slot);
                let mut ep = OpEpisode {
                    born: at.hour,
                    log_id,
                    date,
                    operation: op_cell,
                    art: art_cell,
                    owner: owner_cell,
                    target: target_cell,
                    status: Cell::Text(status),
                    preparation,
                    start_hour: start_cell,
                    duration_days: duration_cell,
                    outcome: Cell::Text(TextValue::NotApplicable(reason(NOT_COMPLETED))),
                    phases: phases_cell,
                    phase: phase_cell,
                    completions_complete: comps_complete,
                    went_blind: false,
                    last_cells: Vec::new(),
                    named: NameKey::List(vec![op_named, NameKey::List(vec![NameKey::Code(NOT_YET)])]),
                };
                let cells = ep.cells();
                ep.last_cells.clone_from(&cells);
                self.keyed.set(&RowKey::new(log_id.to_string()), ep.named.clone());
                self.out.born(Birth { id: log_id, index, cells, children: Vec::new() });
                self.open.insert(op_id, ep);
            }
        }

        let mut gone: Vec<u64> = self.open.keys().copied().filter(|id| !self.live_ops.contains_key(id)).collect();
        gone.sort_unstable();
        for op_id in gone {
            let Some(mut ep) = self.open.remove(&op_id) else { continue };
            self.out.close(ep.born, ep.log_id);
            ep.date = at.hour;
            ep.preparation = Cell::Value(Value::NotApplicable(label(NOT_PREPARING)));
            ep.phase = Cell::Empty;
            let unseen = joined.filter(|_| !ep.went_blind).map(|seam| seam.unseen(ENDED_UNSEEN));
            let changed = if let Some(why) = unseen.as_deref().or(ep.went_blind.then_some(BLIND_DISAPPEARED)) {
                ep.status = Cell::Text(TextValue::NotRecorded(reason(why)));
                ep.outcome = Cell::Text(TextValue::NotRecorded(reason(why)));
                renamed(&mut ep, None, Some(refused_outcome(why)))
            } else if ep.completions_complete {
                ep.status = Cell::Text(known_text(STATUS_ENDED));
                false
            } else {
                let why = reason(NO_COMP_OUTCOME);
                ep.status = Cell::Text(TextValue::NotRecorded(why.clone()));
                ep.outcome = Cell::Text(TextValue::NotRecorded(why));
                renamed(&mut ep, None, Some(refused_outcome(NO_COMP_OUTCOME)))
            };
            Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut ep, changed);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.open.settle();
        self.seen_completions.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out)
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out)
            && self.open.export(OPEN, out, put_episode)
            && self.seen_completions.export(SEEN, out, put_unit)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, OPEN, SEEN])?;
        let bytes = handover::scalars(records, SCALARS, "the operations log's loose fields are not one record")?;
        let hour = |r: &mut Reader<'_>| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber);
        (self.next_id, self.comps_complete, self.joined) =
            handover::read("operations log's fields", bytes, |r| Ok((r.u64()?, r.bool()?, r.opt(|r| Ok(Seam { last: hour(r)?, first: hour(r)?, handed: hour(r)? }))?)))?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.open.import(OPEN, records, episode_of)?;
        self.seen_completions.import(SEEN, records, unit_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let open = self.open.changed(OPEN, out, put_episode);
        let seen = self.seen_completions.changed(SEEN, out, put_unit);
        scalars && log && open && seen
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out)
    }
}
