use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named, SharedKey};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{TableId, TagHolderRow, field_of_key};
use widget_data::model::{Cell, CodecError, Reader, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

use crate::spending::{MISSED_AT_LOAD, put_spent, spent_of, stirred, sum_spent, top};
use crate::tree::{self, Id, Part, Tree, ic, not_recorded};

const SPENT: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "Construction IC spent on the country's projects since the branch began, across loads: ConstructionSpend.total of this run added to what earlier runs of the branch handed over at each carried join, five decimals")
    .label("Used")
    .decimals(5)
    .unit("IC");

const COLUMNS: [ColumnSpec; 8] = parts::columns(SPENT);

pub static CONSTRUCTION: Descriptor = Descriptor {
    name: "production.construction",
    version: 3,
    title: "Construction spending",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), new buildings or repairs (TAG#slot/new, TAG#slot/repair) and the building type under each (TAG#slot/new/type)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag or ConstructionSpend is not complete. A building type whose total is not recorded is not recorded at this hour; one with projects whose output is not known is a lower bound with that reason. A building type the recording does not name is partial or not recorded with the reason. Output the recording could not give to a country is counted as unplaced. The recorder's totals restart at each run; a carried join hands this fold the branch's totals so far and they are added to the new run's, at least when the join missed hours",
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
    stored: Stored::Chain,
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
const JOINED: u8 = 0;
const STALE: u8 = 1;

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

fn missed_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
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
            Err(why) => partial(&why),
        },
        Ok(None) => partial("Building rail_way is absent from recorded content"),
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
    refused: bool,
    reread: bool,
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
            refused: true,
            reread: false,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.keyed.clear();
        self.missed.insert(STALE, ());
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn building(&self, lexical: &In<'_>, railway: bool, token: u32) -> Part {
        if railway {
            return Part { code: MID_RAILWAY, key: "railway".to_owned(), name: railway_text(&self.names, &self.definitions), paint: None, art: None, named: Some(SharedKey::new(NameKey::List(vec![NameKey::Code(RAILWAY_NAME)]))), category: None };
        }
        if token == TagHolderRow::NONE {
            return Part::named(MID_NONE, "~building", "Building type not recorded", None);
        }
        let (code, key) = (MID_BUILDING | u64::from(token), format!("b{token}"));
        if !lexical.complete() {
            return Part::missing(code, key, &lexical.refusal(TableId::LexicalTokens));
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
            },
            Some(Err(_)) => Part::missing(code, key, "The building type token is not UTF-8"),
            None => Part::missing(code, key, &format!("Lexical tokens lack building type token {token}")),
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (spend, lexical) = (at.input(SPEND), at.input(LEXICAL));
        let mut by_slot: BTreeMap<u32, BTreeMap<(bool, bool, u32), Acc>> = BTreeMap::new();
        let mut unplaced = 0_u32;
        let now: BTreeMap<u128, Spent> = spend.rows().into_iter().map(|(row, key)| (key, Spent { total: spend.number(self.total, row), unknown: spend.number(self.unknown, row).unwrap_or(0) > 0 })).collect();
        self.held.retain(|key, _| now.contains_key(key));
        for (&key, &spent) in &now {
            self.held.insert(key, spent);
        }
        self.missed.remove(&STALE);
        let mut keys: BTreeSet<u128> = now.keys().copied().collect();
        keys.extend(self.banked.keys().copied());
        for key in keys {
            let spent = match (self.banked.get(&key), now.get(&key)) {
                (Some(before), Some(now)) => Spent { total: sum_spent(before.total, now.total), unknown: before.unknown || now.unknown },
                (Some(&only), None) | (None, Some(&only)) => only,
                (None, None) => continue,
            };
            let slot = field_of_key(key, 90);
            let (total, unknown) = (spent.total, spent.unknown);
            if total == Some(0) && !unknown {
                continue;
            }
            if slot == TagHolderRow::NONE || holders.country(slot).is_none() {
                unplaced += 1;
                continue;
            }
            let (repair, railway) = ((key >> 65) & 1 == 1, (key >> 64) & 1 == 1);
            let acc = by_slot.entry(slot).or_default().entry((repair, railway, if railway { TagHolderRow::NONE } else { key as u32 })).or_default();
            match total {
                Some(total) => {
                    acc.sum += i128::from(total);
                    acc.measured = true;
                }
                None => acc.missing = true,
            }
            acc.unknown |= unknown;
        }
        let before: Vec<Id> = self.shown.ids().collect();
        let mut ids = Vec::new();
        for (slot, parts) in by_slot {
            let Some(country) = holders.country(slot) else { continue };
            let mut tree = Tree::default();
            for (&(repair, railway, token), acc) in &parts {
                let Some(value) = acc.value() else { continue };
                let purpose = if repair { top(2, "repair", "Repairs", true) } else { top(1, "new", "New buildings", true) };
                tree.add(&[purpose, self.building(&lexical, railway, token)], &value);
            }
            if self.missed.contains_key(&JOINED) {
                tree.at_least(MISSED_AT_LOAD);
            }
            tree::emit(&mut self.shown, slot, country, tree::whole_of(&tree, NOTHING), &tree, &mut ids, Some(&mut self.keyed));
        }
        let shown: BTreeSet<Id> = ids.iter().copied().collect();
        for id in before.into_iter().filter(|id| !shown.contains(id)) {
            self.shown.remove(id);
        }
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Construction {
    fn settle_kept(&mut self) {
        tree::kept_to_shown(&mut self.keyed, &self.shown);
        self.keyed.settle();
        self.held.settle();
        self.banked.settle();
        self.missed.settle();
    }
}

impl Fold for Construction {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        let spend = at.input(SPEND);
        if !spend.complete() {
            let why = spend.refusal(TableId::ConstructionSpend);
            return self.refuse(&why);
        }
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        if !(self.refused || std::mem::take(&mut self.reread) || at.fresh || held || stirred(&spend) || stirred(&at.input(LEXICAL))) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(at);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.shown.take(out);
        self.settle_kept();
        taken
    }

    fn settle(&mut self) -> bool {
        let settled = self.shown.settle();
        self.settle_kept();
        settled
    }

    fn joined(&mut self, missed: bool) {
        for (key, now) in self.held.iter().map(|(key, now)| (*key, *now)).collect::<Vec<_>>() {
            let banked = self.banked.get(&key).map_or(now, |before| Spent { total: sum_spent(before.total, now.total), unknown: before.unknown || now.unknown });
            self.banked.insert(key, banked);
        }
        if missed || self.missed.remove(&STALE).is_some() {
            self.missed.insert(JOINED, ());
        }
        self.held.clear();
        self.reread = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_held) && self.banked.export(BANKED, out, put_held) && self.missed.export(MISSED, out, put_missed) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, HELD, BANKED, MISSED, handover::KEYS])?;
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, held_of)?;
        self.banked.import(BANKED, records, held_of)?;
        self.missed.import(MISSED, records, missed_of)?;
        self.keyed.import(records)?;
        self.refused = self.shown.shown().missing.is_some();
        self.reread = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_held);
        let banked = self.banked.changed(BANKED, out, put_held);
        let missed = self.missed.changed(MISSED, out, put_missed);
        let keyed = self.keyed.changed(out);
        shown && held && banked && missed && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
