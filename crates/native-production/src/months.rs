use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, ParamSpec, Shape};
use game_model::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};
use replay_data::rows::{DockyardRepairRateRow, EquipmentDomain, OutputPurpose, ProductionCoverageRow, TableId};
use views::series::part_key;

use crate::spending::{DEFINITIONS_INPUT, Kinds, NOT_RECORDED, unknown};

pub const NEW: u32 = 0;
pub const REFIT: u32 = 1;
pub const REPAIR: u32 = 2;
pub const UNRECORDED: u32 = 3;
pub const CONVERTED: u32 = 4;

const fn ic(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).decimals(5).unit("IC")
}

pub static MONTHS: Descriptor = Descriptor {
    name: "production.spending-months",
    version: 1,
    title: "Production spending by month",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the part (0 new, 1 refits, 2 repairs, 3 purpose not recorded, 4 converted)",
    columns: &[
        ic("new", "New", "IC spent this game month on new equipment of the scope's kind: each design's recorded ProductionTotals.spent at the hour less its value at the last hour of the month before, five decimals"),
        ic("refit", "Refits", "IC spent this game month on refits, counted as the new part is"),
        ic("repair", "Repairs", "Dockyard IC spent on repairs this game month: each hour's recorded DockyardRepairRates total rate summed from the month's first hour (or the stretch's first hour), a twenty-fourth of the daily rate per hour, rounded to the nearest hundred-thousandth of an IC; dockyards only"),
        ic("unrecorded", "Purpose not recorded", "IC spent this game month whose purpose the recording does not hold, counted as the new part is"),
        ic("converted", "Converted", "IC spent this game month on converting equipment, counted as the new part is"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[SCOPE],
    missing: "Each value is the spending from the game month's first hour to the hour, so it starts again at every month. The hour is dark while who holds each tag, ProductionTotals, ProductionCountryTotals or ProductionCoverage is not complete. A part is not recorded with its reason for the rest of the month when the month began before the stretch and the recording was already counting, when the totals at the month's last hour before were not recorded, when the recording restarted counting during the month, while the recording marks spending unknown, when a design's spending is not recorded, or when a design whose equipment kind the recording does not hold spent IC with that purpose. A country without a ProductionCountryTotals row is not recorded. Repairs are counted from the first hour a country's total repair rate is recorded in the month or stretch, and are not recorded for the rest of the month after an hour whose rate, row or DockyardRepairRates is not recorded. A part with no spending row is absent, never zero",
};

pub const SCOPE: ParamSpec = ParamSpec {
    name: "scope",
    choices: &["dockyards", "air", "land"],
    default: "dockyards",
    meaning: "Whose spending to split by month: dockyards (naval designs, with repairs) or military factories on air or on land equipment",
};

pub const ABSENT: &str = "Nothing of this kind was spent this month";
const STRETCH_START: &str = "The month began before this stretch of the recording while the recording was already counting spending, so the spending earlier in the month is not known";
const RESTARTED: &str = "The recording restarted counting spending during the month, so this month's spending is not known";
const BASE_MISSING: &str = "Spending at the end of the month before was not recorded, so this month's spending is not known";
const UNRESOLVED: &str = "Some designs\u{2019} equipment kinds are not recorded, so this month's spending is not known exactly";
const REPAIRS_LOST: &str = "Repair spending was not recorded at some hours this month";

const DEFINITIONS: usize = HOLDER_TABLES.len();
const TOTALS: usize = DEFINITIONS + 1;
const COUNTRIES: usize = DEFINITIONS + 2;
const COVERAGE: usize = DEFINITIONS + 3;
const RATES: usize = DEFINITIONS + 4;

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &MONTHS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        DEFINITIONS_INPUT,
        Input { table: TableId::ProductionTotals, columns: &["spent", "spent_reason"], keyed: false },
        Input { table: TableId::ProductionCountryTotals, columns: &["spent"], keyed: true },
        Input { table: TableId::ProductionCoverage, columns: &["observation_since", "spending_unknown_from", "spending_reason"], keyed: true },
        Input { table: TableId::DockyardRepairRates, columns: &["rate"], keyed: false },
    ],
    kind: Kind::Series,
    seed: Seed::RunStart,
    open: |instance, _| {
        let scope = match instance.params.get(SCOPE.name).unwrap_or(SCOPE.default) {
            "air" => Scope::Air,
            "land" => Scope::Land,
            _ => Scope::Dockyards,
        };
        Box::new(Months::new(scope))
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Dockyards,
    Air,
    Land,
}

impl Scope {
    fn domain(self) -> EquipmentDomain {
        match self {
            Scope::Dockyards => EquipmentDomain::Naval,
            Scope::Air => EquipmentDomain::Air,
            Scope::Land => EquipmentDomain::Land,
        }
    }
}

pub fn month_of(hour: i32) -> (i64, i64) {
    let elapsed = i64::from(hour) - i64::from(HOUR_EPOCH);
    let day = i64::from(HOURS_PER_DAY);
    let year_days = i64::from(DAYS_PER_YEAR);
    let days = elapsed.div_euclid(day);
    let year = days.div_euclid(year_days);
    let mut left = days - year * year_days;
    let mut start = 0;
    let mut month = 0;
    for length in MONTH_LENGTHS.map(i64::from) {
        if left < length {
            break;
        }
        left -= length;
        start += length;
        month += 1;
    }
    (year * 12 + month, i64::from(HOUR_EPOCH) + (year * year_days + start) * day)
}

fn part_of(purpose: OutputPurpose) -> u32 {
    match purpose {
        OutputPurpose::New => NEW,
        OutputPurpose::Refit => REFIT,
        OutputPurpose::Converted => CONVERTED,
        OutputPurpose::Unknown => UNRECORDED,
    }
}

type Amount = Result<i64, Arc<str>>;

struct Line {
    key: u128,
    id: u32,
    variant: u64,
    part: u32,
    spent: Amount,
}

#[derive(Default)]
struct Acc {
    sum: i128,
    why: Option<Arc<str>>,
}

impl Acc {
    fn add(&mut self, amount: Result<i128, Arc<str>>) {
        match amount {
            Ok(v) => self.sum += v,
            Err(why) => {
                self.why.get_or_insert(why);
            }
        }
    }

    fn reading(&self) -> Reading {
        match (&self.why, i64::try_from(self.sum)) {
            (Some(why), _) => Reading::Missing(Arc::clone(why)),
            (None, Ok(v)) => Reading::Value(v),
            (None, Err(_)) => Reading::Missing(Arc::from("The month's spending is too large to hold")),
        }
    }
}

pub struct Months {
    scope: Scope,
    out: SeriesOut,
    holding: Holding,
    kinds: Kinds,
    spent: usize,
    reason: usize,
    observed_col: usize,
    unknown_from: usize,
    unknown_reason: usize,
    rate: usize,
    month: Option<i64>,
    month_first: i64,
    observed: Option<i64>,
    last: HashMap<u128, Amount>,
    last_ctx: HashMap<u32, Arc<str>>,
    last_all: Option<Arc<str>>,
    base: HashMap<u128, Amount>,
    base_ctx: HashMap<u32, Arc<str>>,
    base_all: Option<Arc<str>>,
    repairs: HashMap<u32, Result<i128, Arc<str>>>,
    repairs_all: Option<Arc<str>>,
}

impl Months {
    fn new(scope: Scope) -> Self {
        let c = fold::column;
        Months {
            scope,
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            kinds: Kinds::new(),
            spent: c(TableId::ProductionTotals, "spent"),
            reason: c(TableId::ProductionTotals, "spent_reason"),
            observed_col: c(TableId::ProductionCoverage, "observation_since"),
            unknown_from: c(TableId::ProductionCoverage, "spending_unknown_from"),
            unknown_reason: c(TableId::ProductionCoverage, "spending_reason"),
            rate: c(TableId::DockyardRepairRates, "rate"),
            month: None,
            month_first: 0,
            observed: None,
            last: HashMap::new(),
            last_ctx: HashMap::new(),
            last_all: Some(Arc::from(STRETCH_START)),
            base: HashMap::new(),
            base_ctx: HashMap::new(),
            base_all: Some(Arc::from(STRETCH_START)),
            repairs: HashMap::new(),
            repairs_all: None,
        }
    }

    fn reset(&mut self) {
        let scope = self.scope;
        let out = std::mem::replace(&mut self.out, SeriesOut::new(ABSENT));
        *self = Months::new(scope);
        self.out = out;
    }

    fn zero(&mut self) {
        self.base.clear();
        self.base_ctx.clear();
        self.base_all = None;
    }

    fn roll(&mut self) {
        self.base = std::mem::take(&mut self.last);
        self.base_ctx = std::mem::take(&mut self.last_ctx);
        self.base_all = self.last_all.clone().map(|why| if why.as_ref() == STRETCH_START { why } else { Arc::from(BASE_MISSING) });
        self.repairs.clear();
        self.repairs_all = None;
    }

    fn base_of(&self, key: u128, id: u32) -> Amount {
        if let Some(why) = &self.base_all {
            return Err(Arc::clone(why));
        }
        if let Some(amount) = self.base.get(&key) {
            return amount.clone().map_err(|_| Arc::from(BASE_MISSING));
        }
        match self.base_ctx.get(&id) {
            Some(_) => Err(Arc::from(BASE_MISSING)),
            None => Ok(0),
        }
    }

    fn darken(&mut self, why: String) {
        let why: Arc<str> = Arc::from(why);
        self.last.clear();
        self.last_ctx.clear();
        self.last_all = Some(Arc::clone(&why));
        self.out.dark(Dark::Blind(why));
    }

    fn observe(&mut self, coverage: &In<'_>, hour: i32) -> Option<Arc<str>> {
        let run = u128::from(ProductionCoverageRow::RUN) << 8 | u128::from(ProductionCoverageRow::LINES);
        let row = coverage.find(run);
        let observed = row.and_then(|r| coverage.number(self.observed_col, r));
        if observed.is_some() && observed != self.observed {
            let since = observed.unwrap_or(i64::MIN);
            if since >= self.month_first {
                self.zero();
            } else if self.observed.is_some() {
                self.base_all = Some(Arc::from(RESTARTED));
            }
            self.observed = observed;
        }
        let from = row.and_then(|r| coverage.number(self.unknown_from, r))?;
        (from <= i64::from(hour)).then(|| Arc::from(unknown(row.and_then(|r| coverage.number(self.unknown_reason, r)).and_then(|c| u8::try_from(c).ok()).unwrap_or(0))))
    }

    fn lines(&mut self, totals: &In<'_>, countries: &In<'_>, all: Option<Arc<str>>) -> Vec<Line> {
        let mut lines = Vec::new();
        for (row, key) in totals.rows() {
            let id = (key >> 72) as u32;
            let purpose = OutputPurpose::from_raw(key as u8).unwrap_or_default();
            let spent = match (&all, countries.find(u128::from(id))) {
                (Some(why), _) => Err(Arc::clone(why)),
                (None, None) => Err(Arc::from(NOT_RECORDED)),
                (None, Some(_)) => totals.number(self.spent, row).ok_or_else(|| Arc::from(unknown(totals.number(self.reason, row).and_then(|c| u8::try_from(c).ok()).unwrap_or(0)))),
            };
            self.last.insert(key, spent.clone());
            lines.push(Line { key, id, variant: (key >> 8) as u64, part: part_of(purpose), spent });
        }
        for (_, key) in countries.rows() {
            if let Some(why) = &all {
                self.last_ctx.insert(key as u32, Arc::clone(why));
            }
        }
        for line in &lines {
            if all.is_none() && countries.find(u128::from(line.id)).is_none() {
                self.last_ctx.insert(line.id, Arc::from(NOT_RECORDED));
            }
        }
        lines
    }

    fn count_repairs(&mut self, rates: &In<'_>) {
        if !rates.complete() {
            self.repairs_all.get_or_insert_with(|| Arc::from(REPAIRS_LOST));
            return;
        }
        let mut totals: BTreeMap<u32, Option<i64>> = BTreeMap::new();
        for (row, key) in rates.rows() {
            if (key >> 64) as u8 == DockyardRepairRateRow::TOTAL {
                totals.insert((key >> 72) as u32, rates.number(self.rate, row));
            }
        }
        for (id, sum) in &mut self.repairs {
            if !totals.contains_key(id) && sum.is_ok() {
                *sum = Err(Arc::from(REPAIRS_LOST));
            }
        }
        for (id, rate) in totals {
            let sum = self.repairs.entry(id).or_insert(Ok(0));
            match (sum.as_mut(), rate) {
                (Ok(total), Some(rate)) => *total += i128::from(rate),
                (Ok(_), None) => *sum = Err(Arc::from(REPAIRS_LOST)),
                (Err(_), _) => {}
            }
        }
    }

    fn emit(&mut self, lines: &[Line], definitions: &In<'_>) {
        let domain = self.scope.domain();
        let mut accs: BTreeMap<(u32, u32), Acc> = BTreeMap::new();
        let mut unresolved: BTreeSet<(u32, u32)> = BTreeSet::new();
        for line in lines {
            let change = match (&line.spent, self.base_of(line.key, line.id)) {
                (Ok(now), Ok(base)) => Ok(i128::from(*now) - i128::from(base)),
                (Err(why), _) => Err(Arc::clone(why)),
                (_, Err(why)) => Err(why),
            };
            let kind = self.kinds.domain(definitions, line.variant);
            let slots: Vec<u32> = self.holding.slots_of_id(line.id).filter(|&slot| self.holding.held(slot)).collect();
            match kind {
                Some(kind) if kind != domain => {}
                Some(_) => {
                    for &slot in &slots {
                        accs.entry((slot, line.part)).or_default().add(change.clone());
                    }
                }
                None if change != Ok(0) => unresolved.extend(slots.iter().map(|&slot| (slot, line.part))),
                None => {}
            }
        }
        for key in unresolved {
            accs.entry(key).or_default().add(Err(Arc::from(UNRESOLVED)));
        }
        if self.scope == Scope::Dockyards {
            for (&id, sum) in &self.repairs {
                for slot in self.holding.slots_of_id(id).filter(|&slot| self.holding.held(slot)) {
                    let amount = match (&self.repairs_all, sum) {
                        (Some(why), _) => Err(Arc::clone(why)),
                        (None, sum) => sum.clone(),
                    };
                    accs.entry((slot, REPAIR)).or_default().add(amount);
                }
            }
            for acc in accs.iter_mut().filter(|((_, part), _)| *part == REPAIR).map(|(_, acc)| acc) {
                acc.sum = rounded(acc.sum);
            }
        }
        let live: BTreeSet<u64> = accs.keys().map(|&(slot, part)| part_key(u64::from(slot), part)).collect();
        let gone: Vec<u64> = self.out.keys().filter(|key| !live.contains(key)).collect();
        for key in gone {
            self.out.gone(key);
        }
        for ((slot, part), acc) in accs {
            self.out.set(part_key(u64::from(slot), part), acc.reading());
        }
    }
}

fn rounded(sum: i128) -> i128 {
    let per = i128::from(HOURS_PER_DAY);
    (2 * sum + per * sum.signum()) / (2 * per)
}

impl Stream for Months {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        let (month, first) = month_of(at.hour);
        if self.month.is_some_and(|m| m != month) {
            self.roll();
        }
        self.month = Some(month);
        self.month_first = first;
        self.holding.update(&at.input(0), &at.input(1));
        if self.scope == Scope::Dockyards {
            self.count_repairs(&at.input(RATES));
        }
        if let Some(why) = self.holding.refused() {
            let why = why.to_owned();
            return self.darken(why);
        }
        for (input, table) in [(TOTALS, TableId::ProductionTotals), (COUNTRIES, TableId::ProductionCountryTotals), (COVERAGE, TableId::ProductionCoverage)] {
            let read = at.input(input);
            if !read.complete() {
                return self.darken(read.refusal(table));
            }
        }
        let all = self.observe(&at.input(COVERAGE), at.hour);
        self.last.clear();
        self.last_ctx.clear();
        self.last_all.clone_from(&all);
        let lines = self.lines(&at.input(TOTALS), &at.input(COUNTRIES), all);
        self.out.lit();
        self.emit(&lines, &at.input(DEFINITIONS));
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.reset();
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
