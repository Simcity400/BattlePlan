use std::collections::BTreeSet;

use dataset::banked::Banked;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Holding, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::rows::{Population, reason};
use dataset::uncounted::Uncounted;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, TAG};
use replay_data::rows::{ProducedValueRow, TableId, TerritoryTotalRow};
use widget_data::model::{Cell, CodecError, Column, Reader, Writer};
use widget_data::{Bound, Fixed, Format, Value};

pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower in the field, attributed to each division's owner").label("Fielded Manpower").unit("Manpower");
pub const STATES: ColumnSpec = ColumnSpec::new("states", CellKind::Value, "States the country owns").label("States").unit("States");
pub const PLANES: ColumnSpec = ColumnSpec::new("planes", CellKind::Value, "Aircraft on the country's roster").label("Aircraft").unit("Planes");
pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "Ships on the country's roster").label("Ships").unit("Ships");
pub const PRODUCED: ColumnSpec = ColumnSpec::new(
    "produced",
    CellKind::Value,
    "Equipment units produced since the branch began, across loads, refits excluded (ProducedValues.units_without_refits on the country's WHOLE row, summed over the ids its slot holds and over the runs of the branch)",
)
.label("Equipment Produced")
.unit("Units");
pub const POLITICAL_POWER: ColumnSpec = ColumnSpec::new("political-power", CellKind::Value, "The country's political power in points; the recording holds hundred-thousandths of a point").label("Political Power").unit("Points").decimals(5);
pub const COMMAND_POWER: ColumnSpec = ColumnSpec::new("command-power", CellKind::Value, "The country's command power in points; the recording holds hundred-thousandths of a point").label("Command Power").unit("Points").decimals(5);
pub const STABILITY: ColumnSpec = ColumnSpec::new("stability", CellKind::Value, "The country's stability in percent; the recording holds thousandths of a percent").label("Stability").unit("%").decimals(3);
pub const WAR_SUPPORT: ColumnSpec = ColumnSpec::new("war-support", CellKind::Value, "The country's war support in percent; the recording holds thousandths of a percent").label("War Support").unit("%").decimals(3);
pub const NUKES: ColumnSpec = ColumnSpec::new("nukes", CellKind::Value, "Nuclear weapons the country holds").label("Nukes").unit("Nukes");

pub const MEASURES: [ColumnSpec; 10] = [MANPOWER, STATES, PLANES, SHIPS, PRODUCED, POLITICAL_POWER, COMMAND_POWER, STABILITY, WAR_SUPPORT, NUKES];

pub(crate) static SCOREBOARD: Descriptor = Descriptor {
    name: "wars.scoreboard",
    version: 8,
    title: "Scoreboard measures by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot a country holds that ArmyTotals, TerritoryTotals, AirForceTotals or NavyTotals has a row for at the hour, each keyed by the holder slot",
    columns: &[NAME, PAINT, ART, TAG, MANPOWER, STATES, PLANES, SHIPS, PRODUCED, POLITICAL_POWER, COMMAND_POWER, STABILITY, WAR_SUPPORT, NUKES],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag is not known, or while none of ArmyTotals, TerritoryTotals, AirForceTotals and NavyTotals is complete; a table not complete at the hour makes its columns not recorded with that table's reason in every row; a count the recording does not hold is not recorded; a country with no row in a table has that cell empty (absent), never zero; ProducedValues, Countries, CountryStability and CountryNukeTotals are keyed by country id and read through the ids the row's slot holds; the recording's whole-world territory row is not a country and is never shown. The recorder counts ProducedValues from zero at each run; a carried join hands this fold the branch's produced totals so far and they are added to the new run's, at least, naming the hours, when the join missed hours or the run's first hour, and not recorded when the total before the load was not",
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Slot,
    Id,
    Whole,
}

struct Source {
    input: usize,
    table: TableId,
    field: &'static str,
    missing: &'static str,
    by: By,
    decimals: u8,
}

const fn source(input: usize, table: TableId, field: &'static str, missing: &'static str, by: By, decimals: u8) -> Source {
    Source { input, table, field, missing, by, decimals }
}

const LISTING: usize = 4;

static SOURCES: [Source; 10] = [
    source(2, TableId::ArmyTotals, "owner_manpower", "The fielded manpower was not recorded at this hour", By::Slot, 0),
    source(3, TableId::TerritoryTotals, "owned_states", "The count of states owned was not recorded at this hour", By::Slot, 0),
    source(4, TableId::AirForceTotals, "roster_planes", "The count of aircraft was not recorded at this hour", By::Slot, 0),
    source(5, TableId::NavyTotals, "roster_ships", "The count of ships was not recorded at this hour", By::Slot, 0),
    source(6, TableId::ProducedValues, "units_without_refits", "The count of equipment produced was not recorded at this hour", By::Whole, 0),
    source(7, TableId::Countries, "political_power_raw", "Political power was not recorded at this hour", By::Id, 5),
    source(7, TableId::Countries, "command_power_raw", "Command power was not recorded at this hour", By::Id, 5),
    source(8, TableId::CountryStability, "stability", "Stability was not recorded at this hour", By::Id, 3),
    source(8, TableId::CountryStability, "war_support", "War support was not recorded at this hour", By::Id, 3),
    source(9, TableId::CountryNukeTotals, "total", "The nuclear weapon count was not recorded at this hour", By::Id, 0),
];

const UNSCALED: &str = "This figure is too large to show";
pub const MISSED_AT_LOAD: &str = "Production in hours the recording missed at a load is not counted";
const BANKED_UNKNOWN: &str = "Production before a load was not recorded";
const PRODUCED_AT: usize = 4;

pub static DATASET: Dataset = Dataset {
    descriptor: &SCOREBOARD,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ArmyTotals, columns: &["owner_manpower"], keyed: false },
        Input { table: TableId::TerritoryTotals, columns: &["owned_states"], keyed: false },
        Input { table: TableId::AirForceTotals, columns: &["roster_planes"], keyed: false },
        Input { table: TableId::NavyTotals, columns: &["roster_ships"], keyed: false },
        Input { table: TableId::ProducedValues, columns: &["units_without_refits"], keyed: false },
        Input { table: TableId::Countries, columns: &["political_power_raw", "command_power_raw"], keyed: false },
        Input { table: TableId::CountryStability, columns: &["stability", "war_support"], keyed: false },
        Input { table: TableId::CountryNukeTotals, columns: &["total"], keyed: false },
        fold::LINKS,
    ],
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Points, dataset::form::Carry::None, dataset::form::Served::Hours)),
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(Scoreboard::default(), facts, DATASET.inputs),
};

pub fn format(column: &ColumnSpec) -> Format {
    match (column.decimals, column.unit) {
        (0, _) => Format::Integer,
        (_, Some("%")) => Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS),
        _ => Format::Decimal1,
    }
}

const STABILITY_GAME_DECIMALS: u8 = 0;

pub fn shown(column: &ColumnSpec) -> Format {
    match format(column) {
        Format::RecordedPercent(_) => Format::RecordedPercent(STABILITY_GAME_DECIMALS),
        format => format,
    }
}

pub fn table_columns() -> Vec<Column> {
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.extend(MEASURES.iter().map(|c| Column::new(c.key, c.label).format(format(c))));
    columns
}

struct Measure {
    source: &'static Source,
    column: usize,
    values: Kept<u32, Option<i64>>,
    refusal: Option<String>,
}

impl Measure {
    fn new(source: &'static Source) -> Self {
        Self { source, column: fold::column(source.table, source.field), values: Kept::new(), refusal: None }
    }

    fn owner(&self, key: u128) -> Option<u32> {
        match self.source.by {
            By::Slot => {
                let slot = u32::try_from(key).ok()?;
                (!(self.source.table == TableId::TerritoryTotals && slot == TerritoryTotalRow::WORLD)).then_some(slot)
            }
            By::Id => Some(key as u32),
            By::Whole => {
                let (country, archetype) = ((key >> 32) as u32, key as u32);
                (country != ProducedValueRow::CLOCK && archetype == ProducedValueRow::WHOLE).then_some(country)
            }
        }
    }

    fn mark(&self, owner: u32, holding: &Holding, aliases: &fold::CountryAliases, dirty: &mut BTreeSet<u32>) {
        match self.source.by {
            By::Slot => {
                dirty.insert(owner);
            }
            By::Id => dirty.extend(holding.slots_of_id(owner)),
            By::Whole => dirty.extend(aliases.slots_of_id(holding, owner)),
        }
    }

    fn mark_all(&self, holding: &Holding, aliases: &fold::CountryAliases, dirty: &mut BTreeSet<u32>) {
        for &owner in self.values.keys() {
            self.mark(owner, holding, aliases, dirty);
        }
    }

    fn update(&mut self, input: &In<'_>, recovering: bool, holding: &Holding, aliases: &fold::CountryAliases, dirty: &mut BTreeSet<u32>) -> bool {
        if !input.complete() {
            let why = input.refusal();
            let flipped = self.refusal.as_deref() != Some(why.as_str());
            if flipped {
                self.mark_all(holding, aliases, dirty);
                self.values.clear();
                self.refusal = Some(why.to_string());
            }
            return flipped;
        }
        if input.whole || input.moved || recovering || self.refusal.is_some() {
            self.mark_all(holding, aliases, dirty);
            self.values.clear();
            self.refusal = None;
            for (slot, key) in input.rows() {
                if let Some(owner) = self.owner(key) {
                    self.values.insert(owner, input.number(self.column, slot));
                    self.mark(owner, holding, aliases, dirty);
                }
            }
            return true;
        }
        if input.quiet() {
            return false;
        }
        for &(_, key) in input.deleted() {
            if let Some(owner) = self.owner(key) {
                self.values.remove(&owner);
                self.mark(owner, holding, aliases, dirty);
            }
        }
        for (slot, key) in input.touched() {
            if let Some(owner) = self.owner(key) {
                let value = input.number(self.column, slot);
                if self.values.insert(owner, value) != Some(value) {
                    self.mark(owner, holding, aliases, dirty);
                }
            }
        }
        false
    }

    fn held(&self, slot: u32, holding: &Holding) -> Option<Option<i64>> {
        match self.source.by {
            By::Slot => self.values.get(&slot).copied(),
            By::Id => holding.ids_of_slot(slot).find_map(|id| self.values.get(&id).copied()),
            By::Whole => {
                let mut sum: Option<i128> = None;
                for id in holding.ids_of_slot(slot) {
                    match self.values.get(&id) {
                        Some(Some(v)) => sum = Some(sum.unwrap_or(0) + i128::from(*v)),
                        Some(None) => return Some(None),
                        None => {}
                    }
                }
                sum.map(|total| i64::try_from(total).ok())
            }
        }
    }

    fn produced(&self, ids: impl Iterator<Item = u32>, bank: &Banked<u32, 2>, uncounted: &Uncounted) -> Cell {
        if let Some(why) = &self.refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        let mut sum: Option<i128> = None;
        for id in ids {
            if let Some(&[before, unknown]) = bank.banked(&id) {
                if unknown > 0 {
                    return Cell::Value(Value::NotRecorded(reason(BANKED_UNKNOWN)));
                }
                sum = Some(sum.unwrap_or(0) + i128::from(before));
            }
            match self.values.get(&id) {
                Some(Some(v)) => sum = Some(sum.unwrap_or(0) + i128::from(*v)),
                Some(None) => return Cell::Value(Value::NotRecorded(reason(self.source.missing))),
                None => {}
            }
        }
        let Some(total) = sum else { return Cell::Empty };
        Cell::Value(match Fixed::new(total, self.source.decimals) {
            Err(_) => Value::NotRecorded(reason(UNSCALED)),
            Ok(fixed) if bank.missed() => Value::partial(fixed, reason(&uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned())), Bound::AtLeast),
            Ok(fixed) => Value::known(fixed),
        })
    }

    fn lists(&self, slot: u32) -> bool {
        self.source.by == By::Slot && self.values.contains_key(&slot)
    }

    fn cell(&self, slot: u32, holding: &Holding) -> Cell {
        if let Some(why) = &self.refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        Cell::Value(match self.held(slot, holding) {
            None => return Cell::Empty,
            Some(None) => Value::NotRecorded(reason(self.source.missing)),
            Some(Some(raw)) => Fixed::new(i128::from(raw), self.source.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        })
    }
}

fn measures() -> [Measure; 10] {
    let mut sources = SOURCES.iter();
    std::array::from_fn(|_| Measure::new(sources.next().expect("one source a measure")))
}

pub struct Scoreboard {
    shown: Shown<u32>,
    measures: [Measure; 10],
    refused: Option<widget_data::missing::Missing>,
    seen: u64,
    aliases: fold::CountryAliases,
    bank: Banked<u32, 2>,
    uncounted: Uncounted,
    told: handover::Scalars,
}

impl Default for Scoreboard {
    fn default() -> Self {
        Self { shown: Shown::full(table_columns()), measures: measures(), refused: None, seen: u64::MAX, aliases: fold::CountryAliases::default(), bank: Banked::default(), uncounted: Uncounted::new(), told: handover::Scalars::default() }
    }
}

const SCALARS: u8 = handover::OWN;
const VALUES: u8 = handover::OWN + 1;
const BANK: u8 = VALUES + MEASURES.len() as u8;
const UNCOUNTED: u8 = BANK + Banked::<u32, 2>::PARTS;

fn put_value(value: &Option<i64>, w: &mut Writer) {
    w.opt(value, |w, v| w.i64(*v));
}

fn value_of(r: &mut Reader<'_>) -> Result<Option<i64>, CodecError> {
    r.opt(|r| r.i64())
}

impl Scoreboard {
    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_ref() == Some(why) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.clone());
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            dataset::put_missing(w, self.refused.as_ref());
            for measure in &self.measures {
                w.opt(&measure.refusal, |w, why| w.str(why));
            }
        })
    }

    fn bank_produced(&mut self, input: &In<'_>, rebuilt: bool) {
        if !input.complete() {
            self.bank.stale();
            return;
        }
        self.bank.fresh();
        if rebuilt || !input.quiet() {
            let held = self.measures[PRODUCED_AT].values.iter().map(|(&id, &value)| (id, [value.unwrap_or(0), i64::from(value.is_none())]));
            self.bank.hold_all(held);
        }
    }

    fn settle_all(&mut self) {
        for measure in &mut self.measures {
            measure.values.settle();
        }
        self.bank.settle();
        self.uncounted.settle();
    }

    fn row(&mut self, slot: u32, holders: &Holders) {
        let listed = self.measures.iter().any(|m| m.lists(slot));
        let (true, Some(country)) = (listed, holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let holding = holders.holding();
        let mut cells = Vec::with_capacity(4 + MEASURES.len());
        cells.extend(country.cells.iter().cloned());
        cells.extend(self.measures.iter().enumerate().map(|(at, m)| if at == PRODUCED_AT { m.produced(self.aliases.ids_of_slot(holding, slot), &self.bank, &self.uncounted) } else { m.cell(slot, holding) }));
        let key = country.key.clone();
        self.shown.set(slot, key, cells);
    }
}

impl Fold for Scoreboard {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let recovering = self.refused.is_some();
        let mut dirty: BTreeSet<u32> = BTreeSet::new();
        let mut all = self.aliases.update(holding, &at.input(10));
        for measure in &mut self.measures {
            all |= measure.update(&at.input(measure.source.input), recovering, holding, &self.aliases, &mut dirty);
        }
        let produced = at.input(self.measures[PRODUCED_AT].source.input);
        self.bank_produced(&produced, recovering || produced.whole || produced.moved);
        let listing = &self.measures[..LISTING];
        let why = holding.refused().cloned().or_else(|| {
            (listing.iter().all(|m| m.refusal.is_some()).then(|| "No scoreboard measure is known at this hour".to_owned())).map(widget_data::missing::Missing::from)
        });
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        all |= recovering || held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if all {
            dirty.extend(self.shown.ids());
            for measure in &self.measures {
                measure.mark_all(holding, &self.aliases, &mut dirty);
            }
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
        dirty.extend(held.changed().iter().copied());
        for slot in dirty {
            self.row(slot, held);
        }
    }

    fn gap(&mut self, why: &str) {
        self.measures = measures();
        self.seen = u64::MAX;
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_all();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_all();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.settle_all();
        self.shown.settle()
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        let lost = self.uncounted.restarted(seam, self.bank.is_stale());
        self.bank.joined(lost);
        self.measures[PRODUCED_AT].values.clear();
        self.seen = u64::MAX;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && (VALUES..).zip(&self.measures).all(|(part, measure)| measure.values.export(part, out, put_value)) && self.bank.export(BANK, out) && self.uncounted.export(UNCOUNTED, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let parts: Vec<u8> = [SCALARS, handover::SHOWN].into_iter().chain(VALUES..UNCOUNTED + Uncounted::PARTS).collect();
        handover::claimed(records, &parts)?;
        let bytes = handover::scalars(records, SCALARS, "the scoreboard's loose fields are not one record")?;
        let (refused, refusals) = handover::read("scoreboard's fields", bytes, |r| {
            let refused = dataset::take_missing(r)?;
            let mut refusals: [Option<String>; MEASURES.len()] = Default::default();
            for refusal in &mut refusals {
                *refusal = r.opt(|r| Ok(r.str()?.to_string()))?;
            }
            Ok((refused, refusals))
        })?;
        self.refused = refused;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        for ((part, measure), refusal) in (VALUES..).zip(&mut self.measures).zip(refusals) {
            measure.values.import(part, records, value_of)?;
            measure.refusal = refusal;
        }
        self.bank.import(BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let mut values = true;
        for (part, measure) in (VALUES..).zip(&mut self.measures) {
            values &= measure.values.changed(part, out, put_value);
        }
        let bank = self.bank.changed(BANK, out);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        scalars && shown && values && bank && uncounted
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.bank.export_kept(BANK, out) && self.uncounted.export_packed(UNCOUNTED, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1])?;
        self.bank.import_kept(BANK, records)?;
        self.uncounted.import_packed(UNCOUNTED, records)
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let bank = self.bank.changed_kept(BANK, out);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        bank && uncounted
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }
}
