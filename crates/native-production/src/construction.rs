use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named, SharedKey};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, parts};
use dataset::rows::{Population, reason};
use replay_data::rows::{TableId, TagHolderRow, field_of_key};
use widget_data::model::{Cell, CodecError, Reader, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

use crate::spending::{MISSED_AT_LOAD, put_spent, spent_of, stirred, sum_spent, top};
use crate::tree::{self, Id, Part, Path, Tree, ic, not_recorded};

const SPENT: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "Construction IC spent on the country's projects since the branch began, across loads: ConstructionSpend.total of this run added to what earlier runs of the branch handed over at each carried join, five decimals")
    .label("Used")
    .decimals(5)
    .unit("IC");

const COLUMNS: [ColumnSpec; 8] = parts::columns(SPENT);

pub static CONSTRUCTION: Descriptor = Descriptor {
    name: "production.construction",
    version: 10,
    title: "Construction spending",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), new buildings or repairs (TAG#slot/new, TAG#slot/repair) and the building type under each (TAG#slot/new/type)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag or ConstructionSpend is not complete. A building type whose total is not recorded is not recorded at this hour; one with projects whose output is not known is a lower bound with that reason. A building type the recording does not name is partial or not recorded with the reason. Output the recording could not give to a country is counted as unplaced. The recorder's totals restart at each run; a carried join hands this fold the branch's totals so far and they are added to the new run's, at least, naming the hours, when the join missed hours or the run's first hour",
};

const SPEND_FIELDS: [&str; 2] = ["total", "unknown"];
const LITERAL: [&str; 1] = ["literal"];
const SPEND: usize = HOLDER_TABLES.len();
const LEXICAL: usize = SPEND + 1;

pub static DATASET: Dataset = Dataset {
    descriptor: &CONSTRUCTION,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ConstructionSpend, columns: &SPEND_FIELDS, keyed: false },
        Input { table: TableId::LexicalTokens, columns: &LITERAL, keyed: true },
    ],
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Points, dataset::form::Carry::None, dataset::form::Served::Hours)),
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(Construction::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const NOT_RECORDED: &str = "Spending was not recorded at this hour";
const SOME_UNKNOWN: &str = "Some output was not recorded";
const NOTHING: &str = "Nothing built yet";
const UNPLACED: &str = "Some construction output could not be placed on a country because no tag holds its country at this hour";
const MID_RAILWAY: u64 = 1 << 40;
const MID_BUILDING: u64 = 2 << 40;
const MID_NONE: u64 = 3 << 40;
const RAILWAY_NAME: u8 = 0;
const BUILDING_NAME: u8 = 1;
const HELD: u8 = handover::OWN;
const BANKED: u8 = handover::OWN + 1;
const MISSED: u8 = handover::OWN + 2;
const UNCOUNTED: u8 = handover::OWN + 3;
const JOINED: u8 = 0;
const STALE: u8 = 1;
const UNREAD: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spent {
    total: Option<i64>,
    unknown: bool,
}

fn put_held(spent: &Spent, w: &mut Writer) {
    put_spent(&spent.total, w);
    w.bool(spent.unknown);
}

fn held_of(r: &mut Reader<'_>) -> Result<Spent, CodecError> {
    Ok(Spent { total: spent_of(r)?, unknown: r.bool()? })
}

fn put_missed(_: &(), _: &mut Writer) {}

pub(crate) fn missed_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

fn railway_text(names: &Names, definitions: &Definitions) -> TextValue {
    let partial = |why: &str| TextValue::Partial { text: Text::new("Railways").expect("non-empty fallback"), reason: reason(why), bound: Bound::Partial };
    match definitions.building("rail_way") {
        Ok(Some(building)) => match names.get(&building.name_key) {
            Ok(Some(name)) => match Text::new(name.as_str()) {
                Ok(text) => TextValue::Known(text),
                Err(_) => partial(&format!("The recording holds an empty localised name for {}", building.name_key)),
            },
            Ok(None) => names.text(&building.name_key),
            Err(_) if names.is_withheld(&building.name_key) => names.text(&building.name_key),
            Err(why) => partial(&why),
        },
        Ok(None) => partial("Railways are not in the recording's game content"),
        Err(why) => partial(&why),
    }
}

fn building_text(names: &Names, definitions: &Definitions, spelling: &str) -> TextValue {
    match definitions.building(spelling) {
        Ok(Some(building)) => names.text(&building.name_key),
        Ok(None) | Err(_) => names.text(spelling),
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let key = key?;
    let text = match key.list() {
        [NameKey::Code(RAILWAY_NAME)] => railway_text(&facts.names, &facts.definitions),
        [NameKey::Code(BUILDING_NAME), NameKey::Spelling(spelling)] => building_text(&facts.names, &facts.definitions, spelling),
        _ => return tree::part_cells(facts, key).map(Named::Cells),
    };
    Some(Named::Cells(vec![Cell::Text(text), Cell::Empty, Cell::Empty]))
}

#[derive(Default)]
struct Acc {
    sum: i128,
    measured: bool,
    missing: bool,
    unknown: bool,
}

impl Acc {
    fn value(&self) -> Option<Value> {
        let fixed = || Fixed::new(self.sum, tree::SCALE).ok();
        match (self.measured, self.missing, self.unknown) {
            (false, true, _) => Some(not_recorded(NOT_RECORDED)),
            (true, true, _) => fixed().map(|f| Value::partial(f, reason(NOT_RECORDED), Bound::AtLeast)),
            (_, false, true) => fixed().map(|f| Value::partial(f, reason(SOME_UNKNOWN), Bound::AtLeast)),
            (_, false, false) if self.sum == 0 => None,
            _ => Some(ic(self.sum)),
        }
    }
}

struct Laid {
    tree: Tree,
    figures: BTreeMap<Path, Value>,
}

impl Laid {
    fn raise(&mut self, shown: &mut Shown<Id>, slot: u32, figures: &BTreeMap<Path, Value>) -> bool {
        if !self.figures.keys().eq(figures.keys()) {
            return false;
        }
        let mut raised = BTreeSet::new();
        for ((&path, was), now) in self.figures.iter_mut().zip(figures.values()).filter(|((_, was), now)| was != now) {
            if !self.tree.shift(path, was, now) {
                return false;
            }
            was.clone_from(now);
            raised.insert(path);
        }
        self.tree.show_figures(shown, slot, &raised);
        true
    }
}

fn building_code(railway: bool, token: u32) -> u64 {
    match (railway, token) {
        (true, _) => MID_RAILWAY,
        (false, TagHolderRow::NONE) => MID_NONE,
        (false, token) => MID_BUILDING | u64::from(token),
    }
}

const NEW: u64 = 1;
const REPAIR: u64 = 2;

pub struct Construction {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    total: usize,
    unknown: usize,
    literal: usize,
    shown: Shown<Id>,
    keyed: Keyed,
    held: Kept<u128, Spent>,
    banked: Kept<u128, Spent>,
    missed: Kept<u8, ()>,
    uncounted: dataset::uncounted::Uncounted,
    emitted: HashMap<u32, Vec<Id>>,
    laid: HashMap<u32, Laid>,
    buildings: HashMap<u64, Part>,
    unplaced: BTreeSet<u128>,
    refused: bool,
    reread: bool,
    kept_held: bool,
}

impl Construction {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Construction {
            names,
            definitions,
            total: fold::column(TableId::ConstructionSpend, "total"),
            unknown: fold::column(TableId::ConstructionSpend, "unknown"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            shown: Shown::new(tree::columns(&COLUMNS)),
            keyed: Keyed::default(),
            held: Kept::new(),
            banked: Kept::new(),
            missed: Kept::new(),
            uncounted: dataset::uncounted::Uncounted::new(),
            emitted: HashMap::new(),
            laid: HashMap::new(),
            buildings: HashMap::new(),
            unplaced: BTreeSet::new(),
            refused: true,
            reread: false,
            kept_held: false,
        }
    }

    fn refuse_read(&mut self, why: widget_data::missing::Missing) {
        self.missed.insert(STALE, ());
        self.refuse(why);
    }

    fn holds_unread(&self) -> bool {
        self.missed.contains_key(&STALE) || self.missed.contains_key(&UNREAD)
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.keyed.clear();
        self.emitted.clear();
        self.laid.clear();
        self.unplaced.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }

    fn building(&self, lexical: &In<'_>, railway: bool, token: u32) -> Part {
        if railway {
            return Part { code: MID_RAILWAY, key: "railway".to_owned(), name: railway_text(&self.names, &self.definitions), paint: None, art: None, named: Some(SharedKey::new(NameKey::List(vec![NameKey::Code(RAILWAY_NAME)]))), category: None, reworks: None };
        }
        if token == TagHolderRow::NONE {
            return Part::named(MID_NONE, "~building", "Building Type Not Recorded", None);
        }
        let (code, key) = (MID_BUILDING | u64::from(token), format!("b{token}"));
        if !lexical.complete() {
            return Part::missing(code, key, &lexical.refusal());
        }
        match lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|t| !t.is_empty()).map(std::str::from_utf8) {
            Some(Ok(spelling)) => Part {
                code,
                key,
                name: building_text(&self.names, &self.definitions, spelling),
                paint: None,
                art: None,
                named: Some(SharedKey::new(NameKey::List(vec![NameKey::Code(BUILDING_NAME), NameKey::Spelling(Arc::from(spelling))]))),
                category: None,
                reworks: None,
            },
            Some(Err(_)) => Part::missing(code, key, "This building's name could not be read from the recording"),
            None => Part::missing(code, key, "This building's name was not recorded"),
        }
    }

    fn slot_bounds(slot: u32) -> (u128, u128) {
        let encoded = if slot == TagHolderRow::NONE { replay_data::rows::KEY_FIELD_NONE } else { slot & replay_data::rows::KEY_FIELD_NONE };
        let lo = u128::from(encoded) << 90;
        (lo, lo | ((1u128 << 90) - 1))
    }

    fn combined(&self, key: u128) -> Option<Spent> {
        match (self.banked.get(&key), self.held.get(&key)) {
            (Some(before), Some(now)) => Some(Spent { total: sum_spent(before.total, now.total), unknown: before.unknown || now.unknown }),
            (Some(&only), None) | (None, Some(&only)) => Some(only),
            (None, None) => None,
        }
    }

    fn emit_slot(&mut self, at: &Hour<'_>, slot: u32) {
        let holders = at.holders();
        let lexical = at.input(LEXICAL);
        let (lo, hi) = Self::slot_bounds(slot);
        let mut keys: BTreeSet<u128> = self.held.range(lo..=hi).map(|(&k, _)| k).collect();
        keys.extend(self.banked.range(lo..=hi).map(|(&k, _)| k));
        keys.extend(self.unplaced.range(lo..=hi));
        let country = (slot != TagHolderRow::NONE).then(|| holders.country(slot)).flatten();
        let mut parts: BTreeMap<(bool, bool, u32), Acc> = BTreeMap::new();
        for key in keys {
            let Some(spent) = self.combined(key) else {
                self.unplaced.remove(&key);
                continue;
            };
            if spent.total == Some(0) && !spent.unknown {
                self.unplaced.remove(&key);
                continue;
            }
            if country.is_none() {
                self.unplaced.insert(key);
                continue;
            }
            self.unplaced.remove(&key);
            let (repair, railway) = ((key >> 65) & 1 == 1, (key >> 64) & 1 == 1);
            let acc = parts.entry((repair, railway, if railway { TagHolderRow::NONE } else { key as u32 })).or_default();
            match spent.total {
                Some(total) => {
                    acc.sum += i128::from(total);
                    acc.measured = true;
                }
                None => acc.missing = true,
            }
            acc.unknown |= spent.unknown;
        }
        let figures: BTreeMap<Path, Value> = parts.iter().filter_map(|(&(repair, railway, token), acc)| Some(([if repair { REPAIR } else { NEW }, building_code(railway, token)], acc.value()?))).collect();
        let missed = self.missed.contains_key(&JOINED).then(|| self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned()));
        if country.is_some()
            && !holders.changed().contains(&slot)
            && let Some(laid) = self.laid.get_mut(&slot)
            && laid.tree.bound().map(widget_data::Reason::as_str) == missed.as_deref()
            && laid.raise(&mut self.shown, slot, &figures)
        {
            return;
        }
        self.laid.remove(&slot);
        let old = self.emitted.remove(&slot);
        let Some(country) = country.filter(|_| !parts.is_empty()) else {
            if let Some(old) = old {
                for id in old {
                    self.shown.remove(id);
                }
            }
            return;
        };
        let mut tree = Tree::default();
        for (&(repair, railway, token), acc) in &parts {
            let Some(value) = acc.value() else { continue };
            let purpose = if repair { top(REPAIR, "repair", "Repairs", true) } else { top(NEW, "new", "New Buildings", true) };
            let building = match self.buildings.get(&building_code(railway, token)) {
                Some(building) => building.clone(),
                None => {
                    let building = self.building(&lexical, railway, token);
                    self.buildings.insert(building.code, building.clone());
                    building
                }
            };
            tree.add(&[purpose, building], &value);
        }
        if let Some(why) = &missed {
            tree.at_least(why);
        }
        let mut ids = Vec::new();
        tree::emit(&mut self.shown, slot, country, tree::whole_of(&tree, NOTHING), &tree, &mut ids, Some(&mut self.keyed));
        if let Some(old) = old {
            let keep: HashSet<Id> = ids.iter().copied().collect();
            for id in old {
                if !keep.contains(&id) {
                    self.shown.remove(id);
                }
            }
        }
        self.emitted.insert(slot, ids);
        self.laid.insert(slot, Laid { tree, figures });
    }

    fn populate_unplaced(&mut self, at: &Hour<'_>) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&at.holders().holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        self.buildings.clear();
        let spend = at.input(SPEND);
        let now: BTreeMap<u128, Spent> = spend.rows().into_iter().map(|(row, key)| (key, Spent { total: spend.number(self.total, row), unknown: spend.number(self.unknown, row).unwrap_or(0) > 0 })).collect();
        self.held.retain(|key, _| now.contains_key(key));
        for (&key, &spent) in &now {
            if self.held.get(&key) != Some(&spent) {
                self.held.insert(key, spent);
            }
        }
        self.missed.remove(&STALE);
        self.missed.remove(&UNREAD);
        self.emitted.clear();
        self.laid.clear();
        self.unplaced.clear();
        let before: Vec<Id> = self.shown.ids().collect();
        let mut slots: BTreeSet<u32> = self.held.keys().chain(self.banked.keys()).map(|&key| field_of_key(key, 90)).collect();
        slots.remove(&TagHolderRow::NONE);
        let (none_lo, none_hi) = Self::slot_bounds(TagHolderRow::NONE);
        for key in self.held.range(none_lo..=none_hi).map(|(&k, _)| k).chain(self.banked.range(none_lo..=none_hi).map(|(&k, _)| k)).collect::<BTreeSet<u128>>() {
            if let Some(spent) = self.combined(key)
                && !(spent.total == Some(0) && !spent.unknown)
            {
                self.unplaced.insert(key);
            }
        }
        for slot in slots {
            self.emit_slot(at, slot);
        }
        let shown: HashSet<Id> = self.emitted.values().flatten().copied().collect();
        for id in before.into_iter().filter(|id| !shown.contains(id)) {
            self.shown.remove(id);
        }
        self.populate_unplaced(at);
    }
}

impl Construction {
    fn settle_kept(&mut self) {
        self.keyed.settle();
        self.held.settle();
        self.banked.settle();
        self.missed.settle();
        self.uncounted.settle();
    }
}

impl Fold for Construction {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse_read(why);
        }
        let spend = at.input(SPEND);
        if !spend.complete() {
            let why = spend.refusal();
            return self.refuse_read(why);
        }
        let rebuild_all = self.refused
            || std::mem::take(&mut self.reread)
            || at.fresh
            || holders.whole()
            || holders.renamed()
            || spend.whole
            || spend.moved
            || stirred(&at.input(LEXICAL));
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if rebuild_all {
            self.rebuild(at);
            return;
        }
        let mut dirty_slots: BTreeSet<u32> = holders.changed().iter().copied().collect();
        if !spend.quiet() {
            for &(_, key) in spend.deleted() {
                if self.held.remove(&key).is_some() {
                    let slot = field_of_key(key, 90);
                    if slot == TagHolderRow::NONE {
                        if let Some(spent) = self.combined(key)
                            && !(spent.total == Some(0) && !spent.unknown)
                        {
                            self.unplaced.insert(key);
                        } else {
                            self.unplaced.remove(&key);
                        }
                    } else {
                        dirty_slots.insert(slot);
                    }
                }
            }
            for (row, key) in spend.touched() {
                let next = Spent { total: spend.number(self.total, row), unknown: spend.number(self.unknown, row).unwrap_or(0) > 0 };
                if self.held.get(&key) != Some(&next) {
                    self.held.insert(key, next);
                    let slot = field_of_key(key, 90);
                    if slot == TagHolderRow::NONE {
                        if let Some(spent) = self.combined(key)
                            && !(spent.total == Some(0) && !spent.unknown)
                        {
                            self.unplaced.insert(key);
                        } else {
                            self.unplaced.remove(&key);
                        }
                    } else {
                        dirty_slots.insert(slot);
                    }
                }
            }
        }
        if !holders.changed().is_empty() {
            for &key in &self.unplaced {
                let slot = field_of_key(key, 90);
                if slot != TagHolderRow::NONE {
                    dirty_slots.insert(slot);
                }
            }
        }
        self.missed.remove(&STALE);
        self.missed.remove(&UNREAD);
        for slot in dirty_slots {
            self.emit_slot(at, slot);
        }
        self.populate_unplaced(at);
    }

    fn gap(&mut self, why: &str) {
        self.missed.insert(UNREAD, ());
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.shown.take(out);
        tree::kept_to_shown(&mut self.keyed, &self.shown);
        self.settle_kept();
        taken
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        let taken = self.shown.take_changed(out);
        tree::drop_removed(&mut self.keyed, &self.shown, out);
        self.settle_kept();
        taken
    }

    fn settle(&mut self) -> bool {
        let settled = self.shown.settle();
        tree::kept_to_shown(&mut self.keyed, &self.shown);
        self.settle_kept();
        settled
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        for (key, now) in self.held.iter().map(|(key, now)| (*key, *now)).collect::<Vec<_>>() {
            let banked = self.banked.get(&key).map_or(now, |before| Spent { total: sum_spent(before.total, now.total), unknown: before.unknown || now.unknown });
            self.banked.insert(key, banked);
        }
        let stale = self.missed.remove(&STALE).is_some();
        self.missed.remove(&UNREAD);
        if self.uncounted.restarted(seam, stale) {
            self.missed.insert(JOINED, ());
        }
        self.held.clear();
        self.reread = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_held) && self.banked.export(BANKED, out, put_held) && self.missed.export(MISSED, out, put_missed) && self.uncounted.export(UNCOUNTED, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, HELD, BANKED, MISSED, UNCOUNTED, UNCOUNTED + 1, handover::KEYS])?;
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, held_of)?;
        self.banked.import(BANKED, records, held_of)?;
        self.missed.import(MISSED, records, missed_of)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.keyed.import(records)?;
        self.refused = self.shown.is_missing();
        self.kept_held = self.missed.contains_key(&STALE);
        self.reread = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_held);
        let banked = self.banked.changed(BANKED, out, put_held);
        let missed = self.missed.changed(MISSED, out, put_missed) & self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        shown && held && banked && missed && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let held = !self.holds_unread() || self.held.export_packed(HELD, out, put_held);
        held && self.banked.export_packed(BANKED, out, put_held) && self.missed.export_packed(MISSED, out, put_missed) && self.uncounted.export_packed(UNCOUNTED, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[HELD, BANKED, MISSED, UNCOUNTED, UNCOUNTED + 1])?;
        self.held.import_packed(HELD, records, held_of)?;
        self.banked.import_packed(BANKED, records, held_of)?;
        self.missed.import_packed(MISSED, records, missed_of)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.kept_held = self.holds_unread();
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let banked = self.banked.changed_packed(BANKED, out, put_held);
        let missed = self.missed.changed_packed(MISSED, out, put_missed) & self.uncounted.changed_packed(UNCOUNTED, out);
        let held = self.holds_unread();
        let was = std::mem::replace(&mut self.kept_held, held);
        if !(banked && missed) {
            return false;
        }
        if held {
            let mut blob = None;
            if !self.held.export_packed(HELD, &mut |_, b| blob = Some(b.to_vec()), put_held) {
                return false;
            }
            out(handover::key(HELD, 0), blob.as_deref());
        } else if was {
            out(handover::key(HELD, 0), None);
        }
        true
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn next_wake(&self) -> Option<i32> {
        if self.refused { Some(i32::MIN) } else { None }
    }
}
