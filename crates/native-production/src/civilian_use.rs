use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::factories::output::{CivilianSpeed, Output, civilian_output};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::parts::{NAME, PAINT, PARENT, PART};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use views::totals::{self, SINCE, Spec, Totals};
use replay_data::rows::{
    CONSTRUCTION_BUILDING, CONSTRUCTION_RAILWAY, CONSTRUCTION_RAILWAY_GUN_REPAIR, CivilianFactorySinks, ModifierBreakdownNode, TableId,
};
use views::pairs::{FROM, TO};
use widget_data::model::{Cell, Column, Paint, RowKey};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::spending::stirred;

pub const FACTORIES: &str = "factories";
pub const IC: &str = "ic";
const NAMED: [&str; 4] = [PART.key, PARENT.key, NAME.key, PAINT.key];
const SCALE: u8 = 5;
const ONE: i64 = 100_000;

pub static CIVILIAN_USE: Descriptor = Descriptor {
    name: "production.civilian-use",
    version: 4,
    title: "Civilian factory use",
    shape: Shape::Table,
    key: "?>slot>part: the holder slot of the country whose civilian factories are in use, and the part, 0 for the country's whole",
    columns: &[
        ColumnSpec::new(FROM, CellKind::Value, "Always empty: a civilian factory use belongs to one country").label("From"),
        ColumnSpec::new(TO, CellKind::Value, "The holder slot of the country whose civilian factories are in use").label("Country"),
        PART,
        PARENT,
        NAME,
        PAINT,
        ColumnSpec::new(SINCE, CellKind::Value, "The hour the factory count or output rate last changed. Both totals count up to this hour").label("Since"),
        ColumnSpec::new(FACTORIES, CellKind::Value, "Civilian factories in the part since that hour, as the game's own In Use breakdown of the civilian factory tooltip gives them: construction, consumer goods, market contracts, national projects, licence imports, trade imports and factories given to the overlord or to other countries; construction split by the factories the game assigns to each construction line, national projects by the game's own civilian_factory_use sources").label("Factories").unit("Factories").decimals(SCALE),
        ColumnSpec::new(IC, CellKind::Value, "Civilian factory capacity assigned to this use per day at this hour's power and output, before project-specific modifiers").label("IC Per Day").unit("IC").decimals(SCALE),
        ColumnSpec::new("banked:factories", CellKind::Value, "Civilian factory hours from the branch's first hour up to the since hour, across loads, in hundred-thousandths of a factory (each hour adds the part's factories); at least, naming why, after a gap, a load that missed hours or an hour whose factories were not recorded").label("Used").unit("Factory-Days"),
        ColumnSpec::new("banked:ic", CellKind::Value, "Allocated civilian IC up to the since hour, in 24ths of a hundred-thousandth of IC, before project-specific modifiers").label("Allocated IC").unit("IC"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The sums run from the branch's first hour, across loads; an hour CountryFactories or the tag holders refuse, a gap or hours missed at a load count nothing and leave every later total at least what was counted, naming why. Hours without power or output data leave the allocated IC at least what was counted. A recording made before the civilian factory sinks were read holds no construction or national project split: those parts are absent there. A construction or national project split the game does not give, or the recording could not read, is one part named with the reason",
};

const FIELDS: [&str; 9] = ["civilian_used", "consumer_goods", "contract_payments", "special_projects", "license_imports", "trade_imports", "civilian_to_overlord", "civilian_to_others", "civilian_unavailable"];
const UNAVAILABLE: usize = 8;
const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryFactories, columns: &["civilian_used", "consumer_goods", "contract_payments", "special_projects", "license_imports", "trade_imports", "civilian_to_overlord", "civilian_to_others", "civilian_unavailable", "sinks"], keyed: false },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    Input { table: TableId::CountryProductionModifiers, columns: &["power_raw", "trees"], keyed: true },
];
const FACTORY_INPUT: usize = 2;
const LEXICAL: usize = 3;
const MODIFIERS: usize = 4;

pub static DATASET: Dataset = Dataset {
    descriptor: &CIVILIAN_USE,
    inputs: &INPUTS,
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Points, dataset::form::Carry::None, dataset::form::Served::Hours)),
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(Totals::new(Box::new(CivilianUse::new(facts)), Spec { measured: |key| matches!(key, FACTORIES | IC), named: &NAMED, descriptor: &CIVILIAN_USE, gap: recording_line::GAP }).independent_rates(), facts, DATASET.inputs),
};

pub const CONSTRUCTION: &str = "construction";
pub const NATIONAL_PROJECTS: &str = "national-projects";
pub const NEW: &str = "new";
pub const REPAIR: &str = "repair";
pub const UNSPLIT: &str = "~unsplit";

const TOPS: [(&str, &str); 8] = [
    (CONSTRUCTION, "Construction"),
    ("consumer-goods", "Consumer Goods"),
    ("market-contracts", "Market Contracts"),
    (NATIONAL_PROJECTS, "National Projects"),
    ("license-imports", "Licence Imports"),
    ("trade-imports", "Trade Imports"),
    ("overlord", "Given to Overlord"),
    ("others", "Given to Other Countries"),
];
const TOP_SHIFT: u32 = 60;
const MID_SHIFT: u32 = 56;
const UNSPLIT_MID: u64 = 15;
const MID_MASK: u64 = (1 << MID_SHIFT) - 1;

pub const STARVED: &str = "The game gave National Projects fewer factories than its sources ask for, and does not say which source went short";
pub const OTHER: &str = "other";
pub const UNNAMED_USE: &str = "The game counts these civilian factories in use but names no consumer, construction line or transfer for them at this hour";
pub const CONSTRUCTION_UNMATCHED: &str = "The factories the recording read on the construction lines do not add up to the game's construction total at this hour";

const fn top_code(top: usize) -> u64 {
    (top as u64 + 1) << TOP_SHIFT
}

fn source_code(name: &[u8]) -> u64 {
    let fnv = name.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    top_code(3) | (1 << MID_SHIFT) | (fnv & MID_MASK)
}

#[derive(Clone, Debug, PartialEq)]
enum Sinks {
    Unrecorded,
    Read(CivilianFactorySinks),
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Reading {
    figures: [Option<i64>; 9],
    sinks: Sinks,
}

struct Row {
    code: u64,
    part: Option<String>,
    parent: Option<String>,
    name: Option<NameKey>,
    rate: Value,
}

const FIXED: u8 = 0;
const BUILDING: u8 = 1;
const RAILWAY: u8 = 2;
const SOURCE: u8 = 3;
const MISSING: u8 = 4;
const OTHER_PART: u8 = 5;
const NO_PAINT: u8 = 255;

fn fixed(name: &str, paint: Option<u8>) -> Option<NameKey> {
    Some(NameKey::List(vec![NameKey::Code(FIXED), NameKey::Recorded(Arc::from(name)), NameKey::Code(paint.unwrap_or(NO_PAINT))]))
}

fn missing(why: &str) -> Option<NameKey> {
    Some(NameKey::List(vec![NameKey::Code(MISSING), NameKey::Recorded(Arc::from(why))]))
}

fn name_cells(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<[Cell; 2]> {
    let named = |name: TextValue| Some([Cell::Text(name), Cell::Empty]);
    match key.list() {
        [NameKey::Code(FIXED), NameKey::Recorded(name), NameKey::Code(paint)] => Some([Cell::Text(text(name)), if *paint == NO_PAINT { Cell::Empty } else { Cell::Paint(Paint::Series(*paint)) }]),
        [NameKey::Code(BUILDING), NameKey::Spelling(spelling)] => named(match definitions.building(spelling) {
            Ok(Some(building)) => names.text(&building.name_key),
            Ok(None) | Err(_) => names.text(spelling),
        }),
        [NameKey::Code(RAILWAY)] => named(match definitions.building("rail_way") {
            Ok(Some(building)) => names.text(&building.name_key),
            _ => text("Railways"),
        }),
        [NameKey::Code(SOURCE), NameKey::Recorded(source)] => named(names.text(source)),
        [NameKey::Code(MISSING), NameKey::Recorded(why)] => named(TextValue::NotRecorded(reason(why))),
        [NameKey::Code(OTHER_PART), NameKey::Recorded(why)] => named(TextValue::Partial { text: Text::new("Other").expect("a fixed name"), reason: reason(why), bound: widget_data::Bound::Partial }),
        _ => None,
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    name_cells(&facts.names, &facts.definitions, key?).map(|cells| Named::Cells(cells.to_vec()))
}

type Id = (u32, u64);

pub struct CivilianUse {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: [usize; 9],
    sinks: usize,
    literal: usize,
    speed: Result<CivilianSpeed, Arc<str>>,
    output_fields: (usize, usize),
    modifiers_complete: bool,
    readings: HashMap<u32, Reading>,
    emitted: HashMap<u32, Vec<Id>>,
    shown: Shown<Id>,
    keyed: Keyed,
    pruned: bool,
    refused: Option<String>,
}

fn columns() -> Vec<Column> {
    let mut columns = vec![Column::new(FROM, "From").format(Format::Integer), Column::new(TO, "Country").format(Format::Integer)];
    columns.extend(NAMED.iter().map(|key| Column::new(*key, *key)));
    columns.push(Column::new(FACTORIES, "Factories").format(Format::Number(NumberFormat::new(SCALE))));
    columns.push(Column::new(IC, "IC Per Day").format(Format::Number(NumberFormat::new(SCALE))));
    columns
}

fn factories(raw: i64) -> Value {
    if raw == 0 {
        return Value::Zero;
    }
    Fixed::new(i128::from(raw), SCALE).map_or_else(|_| Value::NotRecorded(reason("The factory count is out of range")), Value::known)
}

fn allocated_ic(factories: &Value, output: &Output) -> Value {
    let Some(count) = factories.measured().filter(|v| !v.is_zero()) else { return factories.clone() };
    match output {
        Ok(rate) => crate::tree::ic(count.units() * i128::from(*rate) / 10_i128.pow(u32::from(count.scale()))),
        Err(why) => Value::NotRecorded(reason(why)),
    }
}

fn text(name: &str) -> TextValue {
    Text::new(name).map_or_else(|_| TextValue::NotRecorded(reason("This text is blank in the recording")), TextValue::Known)
}

fn leaves(nodes: &[ModifierBreakdownNode]) -> Vec<&ModifierBreakdownNode> {
    nodes.iter().skip(1).filter(|node| node.children == 0 && node.value != 0).collect()
}

fn fixed5_round(raw: i64) -> i64 {
    (raw + ONE / 2 * raw.signum()) / ONE
}

impl CivilianUse {
    pub fn new(facts: &Facts) -> Self {
        Self {
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            fields: FIELDS.map(|field| fold::column(TableId::CountryFactories, field)),
            sinks: fold::column(TableId::CountryFactories, "sinks"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            speed: CivilianSpeed::read(&facts.definitions).map_err(Arc::from),
            output_fields: (fold::column(TableId::CountryProductionModifiers, "power_raw"), fold::column(TableId::CountryProductionModifiers, "trees")),
            modifiers_complete: false,
            readings: HashMap::new(),
            emitted: HashMap::new(),
            shown: Shown::new(columns()),
            keyed: Keyed::default(),
            pruned: false,
            refused: None,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.emitted.clear();
        self.keyed.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_string());
    }

    fn read(&self, table: &In<'_>, slot: u32) -> Reading {
        let sinks = if !table.recorded(self.sinks, slot) {
            Sinks::Unrecorded
        } else {
            match table.opaque::<CivilianFactorySinks>(self.sinks, slot) {
                Some(Ok(sinks)) => Sinks::Read(sinks),
                Some(Err(_)) => Sinks::Unreadable("Civilian factory use could not be read from the recording".to_owned()),
                None => Sinks::Unrecorded,
            }
        };
        Reading { figures: self.fields.map(|field| table.number(field, slot)), sinks }
    }

    fn building(&self, lexical: &In<'_>, token: u32) -> Option<NameKey> {
        if !lexical.complete() {
            return missing(&lexical.refusal());
        }
        match lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|t| !t.is_empty()).map(std::str::from_utf8) {
            Some(Ok(spelling)) => Some(NameKey::List(vec![NameKey::Code(BUILDING), NameKey::Spelling(Arc::from(spelling))])),
            Some(Err(_)) => missing("This building's name could not be read from the recording"),
            None => missing("This building's name was not recorded"),
        }
    }

    fn rows(&self, reading: &Reading, lexical: &In<'_>) -> Vec<Row> {
        let mut rows = Vec::new();
        let whole = reading.figures[0].zip(reading.figures[UNAVAILABLE]).and_then(|(used, held)| used.checked_add(held));
        rows.push(Row { code: 0, part: None, parent: None, name: fixed("Civilian Factory Use", None), rate: whole.map_or_else(|| Value::NotRecorded(reason("The civilian factories in use were not recorded at this hour")), |n| factories(n * ONE)) });
        let named = reading.figures[..TOPS.len()].iter().try_fold(0_i64, |sum, figure| figure.and_then(|n| sum.checked_add(n)));
        if let Some(rest) = whole.zip(named).map(|(whole, named)| whole - named).filter(|&rest| rest != 0) {
            let name = Some(NameKey::List(vec![NameKey::Code(OTHER_PART), NameKey::Recorded(Arc::from(UNNAMED_USE))]));
            rows.push(Row { code: top_code(TOPS.len()), part: Some(OTHER.to_owned()), parent: None, name, rate: factories(rest * ONE) });
        }
        for (top, (&(key, name), figure)) in TOPS.iter().zip(reading.figures).enumerate() {
            let rate = match figure {
                Some(0) => continue,
                Some(n) => factories(n * ONE),
                None => Value::NotRecorded(reason("Not recorded at this hour")),
            };
            rows.push(Row { code: top_code(top), part: Some(key.to_owned()), parent: None, name: fixed(name, Some(top as u8)), rate });
        }
        let Sinks::Read(sinks) = &reading.sinks else {
            if let Sinks::Unreadable(why) = &reading.sinks {
                for (top, figure) in [(0, reading.figures[0]), (3, reading.figures[3])] {
                    if let Some(n @ 1..) = figure {
                        rows.push(unsplit(top, why, n * ONE));
                    }
                }
            }
            return rows;
        };
        if let Some(used @ 1..) = reading.figures[0] {
            self.construction_rows(sinks, used, lexical, &mut rows);
        }
        if let Some(allocated @ 1..) = reading.figures[3] {
            self.project_rows(sinks, allocated, &mut rows);
        }
        rows
    }

    fn construction_rows(&self, sinks: &CivilianFactorySinks, used: i64, lexical: &In<'_>, rows: &mut Vec<Row>) {
        if !sinks.construction_failure.is_empty() {
            rows.push(unsplit(0, "Construction could not be read from the recording", used * ONE));
            return;
        }
        let read: i64 = sinks.construction.iter().map(|entry| i64::from(entry.factories)).sum();
        if read != used {
            rows.push(unsplit(0, CONSTRUCTION_UNMATCHED, used * ONE));
            return;
        }
        let mut mids: BTreeMap<bool, i64> = BTreeMap::new();
        for entry in &sinks.construction {
            *mids.entry(entry.repairing).or_default() += i64::from(entry.factories);
            let mid = if entry.repairing { REPAIR } else { NEW };
            let (key, name) = match entry.kind {
                CONSTRUCTION_BUILDING => (format!("b{}", entry.building_type), self.building(lexical, entry.building_type)),
                CONSTRUCTION_RAILWAY => ("railway".to_owned(), Some(NameKey::List(vec![NameKey::Code(RAILWAY)]))),
                CONSTRUCTION_RAILWAY_GUN_REPAIR => ("railway-gun".to_owned(), fixed("Railway Gun Repairs", None)),
                _ => continue,
            };
            let leaf = (u64::from(entry.kind) + 1) << 32 | u64::from(entry.building_type);
            rows.push(Row { code: top_code(0) | mid_code(entry.repairing) | leaf, part: Some(key), parent: Some(format!("{CONSTRUCTION}/{mid}")), name, rate: factories(i64::from(entry.factories) * ONE) });
        }
        for (repairing, sum) in mids {
            let (key, name, paint) = if repairing { (REPAIR, "Repairs", 1) } else { (NEW, "New Buildings", 0) };
            rows.push(Row { code: top_code(0) | mid_code(repairing), part: Some(key.to_owned()), parent: Some(CONSTRUCTION.to_owned()), name: fixed(name, Some(paint)), rate: factories(sum * ONE) });
        }
    }

    fn project_rows(&self, sinks: &CivilianFactorySinks, allocated: i64, rows: &mut Vec<Row>) {
        if !sinks.projects_failure.is_empty() {
            rows.push(unsplit(3, "National projects could not be read from the recording", allocated * ONE));
            return;
        }
        let sources = leaves(&sinks.projects);
        let demand = sinks.projects.first().map_or(0, |root| root.value);
        if sources.is_empty() || fixed5_round(demand) != allocated {
            rows.push(unsplit(3, STARVED, allocated * ONE));
            return;
        }
        let mut merged: BTreeMap<u64, (&[u8], i64)> = BTreeMap::new();
        for node in sources {
            merged.entry(source_code(&node.name)).or_insert((&node.name, 0)).1 += node.value;
        }
        for (code, (name, raw)) in merged {
            let name = match std::str::from_utf8(name) {
                Ok(key) if !key.is_empty() => Some(NameKey::List(vec![NameKey::Code(SOURCE), NameKey::Recorded(Arc::from(key))])),
                _ => missing("The game names this source with no readable text"),
            };
            rows.push(Row { code, part: Some(format!("s{:x}", code & MID_MASK)), parent: Some(NATIONAL_PROJECTS.to_owned()), name, rate: factories(raw) });
        }
    }

    fn output(&self, mods: &In<'_>, id: u32) -> Output {
        if !mods.complete() {
            return Err(Arc::from(mods.refusal()));
        }
        let row = mods.find(u128::from(id)).ok_or_else(|| Arc::<str>::from("The country's production modifiers were not recorded at this hour"))?;
        civilian_output(&self.speed, mods, row, self.output_fields, "country")
    }

    fn emit_slot(&mut self, slot: u32, holders: &fold::Holders, lexical: &In<'_>, mods: &In<'_>) {
        let old = self.emitted.remove(&slot).unwrap_or_default();
        let reading = holders.holding().ids_of_slot(slot).find_map(|id| self.readings.get(&id).map(|reading| (id, reading)));
        let (Some((id, reading)), Some(_)) = (reading, holders.country(slot)) else {
            self.pruned |= !old.is_empty();
            for id in old {
                self.shown.remove(id);
            }
            return;
        };
        let output = self.output(mods, id);
        let rows = self.rows(reading, lexical);
        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            let id = (slot, row.code);
            let [name, paint] = row.name.as_ref().and_then(|key| name_cells(&self.names, &self.definitions, key)).unwrap_or([Cell::Empty, Cell::Empty]);
            let row_key = RowKey::new(format!("?>{slot}>{}", row.code));
            if let Some(key) = &row.name {
                self.keyed.set(&row_key, key.clone());
            }
            let opt = |text: Option<String>| text.map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(Text::new(t.as_str()).expect("a part key is never blank"))));
            let ic = allocated_ic(&row.rate, &output);
            let cells = vec![
                Cell::Empty,
                Cell::Value(Value::known(Fixed::from(i64::from(slot)))),
                opt(row.part),
                opt(row.parent),
                name,
                paint,
                Cell::Value(row.rate),
                Cell::Value(ic),
            ];
            self.shown.set(id, row_key, cells);
            ids.push(id);
        }
        for id in old {
            if !ids.contains(&id) {
                self.shown.remove(id);
                self.pruned = true;
            }
        }
        self.emitted.insert(slot, ids);
    }
}

impl CivilianUse {
    fn settle_keys(&mut self) {
        if std::mem::take(&mut self.pruned) {
            let table = &self.shown.shown().table;
            self.keyed.retain(|row| table.position(&RowKey::from(row)).is_some());
        }
        self.keyed.settle();
    }
}

const fn mid_code(repairing: bool) -> u64 {
    (if repairing { 2 } else { 1 }) << MID_SHIFT
}

fn unsplit(top: usize, why: &str, rate: i64) -> Row {
    Row { code: top_code(top) | UNSPLIT_MID << MID_SHIFT, part: Some(UNSPLIT.to_owned()), parent: Some(TOPS[top].0.to_owned()), name: missing(why), rate: factories(rate) }
}

impl Fold for CivilianUse {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        if let Some(why) = holding.refused() {
            return self.refuse(why.to_owned());
        }
        let table = at.input(FACTORY_INPUT);
        if !table.complete() {
            return self.refuse(table.refused("Civilian factory use is"));
        }
        let lexical = at.input(LEXICAL);
        let mut all = self.refused.take().is_some() || at.fresh || table.whole || table.moved || held.whole() || held.renamed() || stirred(&lexical);
        if all {
            self.shown.refuse(None);
        }
        let mut touched: BTreeSet<u32> = held.changed().iter().copied().collect();
        if all || table.moved {
            self.readings = table.rows().into_iter().map(|(slot, key)| (key as u32, self.read(&table, slot))).collect();
            all = true;
        } else {
            for &(_, key) in table.deleted() {
                let id = key as u32;
                if self.readings.remove(&id).is_some() {
                    touched.extend(holding.slots_of_id(id));
                }
            }
            for (slot, key) in table.touched() {
                let id = key as u32;
                let reading = self.read(&table, slot);
                if self.readings.get(&id) != Some(&reading) {
                    self.readings.insert(id, reading);
                    touched.extend(holding.slots_of_id(id));
                }
            }
        }
        // Output can change without a single factory being reassigned.
        let mods = at.input(MODIFIERS);
        all |= mods.whole || mods.moved || self.modifiers_complete != mods.complete();
        self.modifiers_complete = mods.complete();
        if !all && !mods.quiet() {
            for (_, key) in mods.touched().into_iter().chain(mods.deleted().iter().copied()) {
                touched.extend(holding.slots_of_id(key as u32));
            }
        }
        if all {
            touched.extend(self.emitted.keys().copied());
            touched.extend(self.readings.keys().flat_map(|&id| holding.slots_of_id(id)));
        }
        for slot in touched {
            self.emit_slot(slot, held, &lexical, &mods);
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.shown.take(out);
        self.settle_keys();
        taken
    }

    fn settle(&mut self) -> bool {
        let settled = self.shown.settle();
        self.settle_keys();
        settled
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

    fn shown_view(&self) -> dataset::ShownView<'_> {
        dataset::ShownView::full(Fold::shown(self))
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        let mut bytes = Vec::new();
        if !Fold::take(self, &mut bytes) {
            return false;
        }
        match dataset::changed(&bytes, Fold::shown_view(self).columns().len()) {
            Ok(changed) => {
                *out = changed;
                true
            }
            Err(_) => {
                *out = dataset::Changed { reset: true, ..dataset::Changed::default() };
                true
            }
        }
    }
}

pub fn used_at(state: &State, row: usize, hour: i32) -> Value {
    totals::ic_at(state, row, FACTORIES, hour)
}
