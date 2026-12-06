use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{TableId, TagHolderRow, field_of_key};
use widget_core::{Bound, Fixed, Text, TextValue, Value};

use crate::spending::{stirred, top};
use crate::tree::{self, Id, Part, Tree, ic, not_recorded};

const SPENT: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "Construction IC the recording counted for the country's projects since it began counting them in this session (ConstructionSpend.total), five decimals")
    .label("Used")
    .decimals(5)
    .unit("IC");

const COLUMNS: [ColumnSpec; 8] = parts::columns(SPENT);

pub static CONSTRUCTION: Descriptor = Descriptor {
    name: "production.construction",
    version: 2,
    title: "Construction spending",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), new buildings or repairs (TAG#slot/new, TAG#slot/repair) and the building type under each (TAG#slot/new/type)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag or ConstructionSpend is not complete. A building type whose total is not recorded is not recorded at this hour; one with projects whose output is not known is a lower bound with that reason. A building type the recording does not name is partial or not recorded with the reason. Output the recording could not give to a country is counted as unplaced",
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
    seed: Seed::HourBefore,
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
    refused: bool,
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
            refused: true,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn railway_name(&self) -> TextValue {
        let partial = |why: &str| TextValue::Partial { text: Text::new("Railways").expect("non-empty fallback"), reason: reason(why), bound: Bound::Partial };
        match self.definitions.building("rail_way") {
            Ok(Some(building)) => match self.names.get(&building.name_key) {
                Ok(Some(name)) => match Text::new(name.as_str()) {
                    Ok(text) => TextValue::Known(text),
                    Err(_) => partial(&format!("The recording holds an empty localised name for {}", building.name_key)),
                },
                Ok(None) => self.names.text(&building.name_key),
                Err(why) => partial(&why),
            },
            Ok(None) => partial("Building rail_way is absent from recorded content"),
            Err(why) => partial(&why),
        }
    }

    fn building(&self, lexical: &In<'_>, railway: bool, token: u32) -> Part {
        if railway {
            return Part { code: MID_RAILWAY, key: "railway".to_owned(), name: self.railway_name(), paint: None, art: None, named: None };
        }
        if token == TagHolderRow::NONE {
            return Part::named(MID_NONE, "~building", "Building type not recorded", None);
        }
        let name = if !lexical.complete() {
            TextValue::NotRecorded(reason(&lexical.refusal(TableId::LexicalTokens)))
        } else {
            match lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|t| !t.is_empty()).map(std::str::from_utf8) {
                Some(Ok(spelling)) => match self.definitions.building(spelling) {
                    Ok(Some(building)) => self.names.text(&building.name_key),
                    Ok(None) | Err(_) => self.names.text(spelling),
                },
                Some(Err(_)) => TextValue::NotRecorded(reason("The building type token is not UTF-8")),
                None => TextValue::NotRecorded(reason(&format!("Lexical tokens lack building type token {token}"))),
            }
        };
        Part { code: MID_BUILDING | u64::from(token), key: format!("b{token}"), name, paint: None, art: None, named: None }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (spend, lexical) = (at.input(SPEND), at.input(LEXICAL));
        let mut by_slot: BTreeMap<u32, BTreeMap<(bool, bool, u32), Acc>> = BTreeMap::new();
        let mut unplaced = 0_u32;
        for (row, key) in spend.rows() {
            let slot = field_of_key(key, 90);
            let total = spend.number(self.total, row);
            let unknown = spend.number(self.unknown, row).unwrap_or(0);
            if total == Some(0) && unknown <= 0 {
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
            acc.unknown |= unknown > 0;
        }
        self.shown.clear();
        let mut ids = Vec::new();
        for (slot, parts) in by_slot {
            let Some(country) = holders.country(slot) else { continue };
            let mut tree = Tree::default();
            for (&(repair, railway, token), acc) in &parts {
                let Some(value) = acc.value() else { continue };
                let purpose = if repair { top(2, "repair", "Repairs", true) } else { top(1, "new", "New buildings", true) };
                tree.add(&[purpose, self.building(&lexical, railway, token)], &value);
            }
            tree::emit(&mut self.shown, slot, country, tree::whole_of(&tree, NOTHING), &tree, &mut ids, None);
        }
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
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
        if !(self.refused || at.fresh || held || stirred(&spend) || stirred(&at.input(LEXICAL))) {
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
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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
