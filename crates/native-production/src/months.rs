use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, ParamSpec, Shape};
use game_model::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};
use replay_data::rows::{DockyardRepairRateRow, EquipmentDomain, OutputPurpose, ProductionCoverageRow, TableId};
use views::series::part_key;
use widget_core::model::{CodecError, Reader, Writer};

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
    version: 2,
    title: "Production spending by month",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the part (0 new, 1 refits, 2 repairs, 3 purpose not recorded, 4 converted)",
    columns: &[
        ic("new", "New", "IC spent this game month on new equipment of the scope's kind: each design's recorded ProductionTotals.spent at the hour less its value at the last hour of the month before, five decimals"),
        ic("refit", "Refits", "IC spent this game month on refits, counted as the new part is"),
        ic("repair", "Repairs", "Dockyard IC spent on repairs this game month: each hour's recorded DockyardRepairRates total rate summed from the month's first hour (or the stretch's first hour), a twenty-fourth of the daily rate per hour, rounded to the nearest hundred-thousandth of an IC; dockyards only"),
        ic("unrecorded", "Purpose Not Recorded", "IC spent this game month whose purpose the recording does not hold, counted as the new part is"),
        ic("converted", "Converted", "IC spent this game month on converting equipment, counted as the new part is"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[SCOPE],
    missing: "Each value is the spending from the game month's first hour to the hour, so it starts again at every month. A month a carried load crosses with no hour missed goes on from the month so far, since the recorder counts its totals again from zero after a load. The hour is dark while who holds each tag, ProductionTotals, ProductionCountryTotals or ProductionCoverage is not complete. A part is not recorded with its reason for the rest of the month when the month began before the stretch and the recording was already counting, when the totals at the month's last hour before were not recorded, when the recording restarted counting during the month, while the recording marks spending unknown, when a design's spending is not recorded, or when a design whose equipment kind the recording does not hold spent IC with that purpose. A country without a ProductionCountryTotals row is not recorded. Repairs are counted from the first hour a country's total repair rate is recorded in the month or stretch, and are not recorded for the rest of the month after an hour whose rate, row or DockyardRepairRates is not recorded. A part with no spending row is absent, never zero",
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
const TOO_LARGE: &str = "The month's spending is too large to hold";
const COUNTED_LATE: &str = "The recording began counting spending after the month began, so the month's total is not known";

const DEFINITIONS: usize = HOLDER_TABLES.len();
const TOTALS: usize = DEFINITIONS + 1;
const COUNTRIES: usize = DEFINITIONS + 2;
const COVERAGE: usize = DEFINITIONS + 3;
const RATES: usize = DEFINITIONS + 4;

pub const INPUTS: &[Input] = &[
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    DEFINITIONS_INPUT,
    Input { table: TableId::ProductionTotals, columns: &["spent", "spent_reason"], keyed: false },
    Input { table: TableId::ProductionCountryTotals, columns: &["spent"], keyed: true },
    Input { table: TableId::ProductionCoverage, columns: &["observation_since", "spending_unknown_from", "spending_reason"], keyed: true },
    Input { table: TableId::DockyardRepairRates, columns: &["rate"], keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &MONTHS,
    inputs: INPUTS,
    kind: Kind::Series,
    seed: Seed::BranchStart,
    open: |instance, _| Box::new(Months { counting: Counting::new(Scope::of(instance)), out: SeriesOut::new(ABSENT) }),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Dockyards,
    Air,
    Land,
}

impl Scope {
    pub fn of(instance: &Instance) -> Scope {
        match instance.params.get(SCOPE.name).unwrap_or(SCOPE.default) {
            "air" => Scope::Air,
            "land" => Scope::Land,
            _ => Scope::Dockyards,
        }
    }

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

    fn amount(&self) -> Amount {
        match (&self.why, i64::try_from(self.sum)) {
            (Some(why), _) => Err(Arc::clone(why)),
            (None, Ok(v)) => Ok(v),
            (None, Err(_)) => Err(Arc::from(TOO_LARGE)),
        }
    }
}

pub type Amount = Result<i64, Arc<str>>;

pub struct Counting {
    scope: Scope,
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
    last: Kept<u128, Amount>,
    last_ctx: Kept<u32, Arc<str>>,
    last_all: Option<Arc<str>>,
    base: Kept<u128, Amount>,
    base_ctx: Kept<u32, Arc<str>>,
    base_all: Option<Arc<str>>,
    repairs: Kept<u32, Result<i128, Arc<str>>>,
    repairs_all: Option<Arc<str>>,
    carried: Kept<u128, Amount>,
    carried_all: Option<Arc<str>>,
    continued: Option<i64>,
    joining: bool,
    told: Scalars,
}

const SCALARS: u8 = handover::OWN;
const LAST: u8 = handover::OWN + 1;
const LAST_CTX: u8 = handover::OWN + 2;
const BASE: u8 = handover::OWN + 3;
const BASE_CTX: u8 = handover::OWN + 4;
const REPAIRS: u8 = handover::OWN + 5;
const CARRIED: u8 = handover::OWN + 6;
pub const CLAIMED: [u8; 7] = [SCALARS, LAST, LAST_CTX, BASE, BASE_CTX, REPAIRS, CARRIED];
pub const FIRST_FREE: u8 = handover::OWN + 7;

pub type Tally = BTreeMap<(u32, u32), Amount>;

fn put_amount(amount: &Amount, w: &mut Writer) {
    match amount {
        Ok(value) => {
            w.u8(0);
            w.i64(*value);
        }
        Err(why) => {
            w.u8(1);
            w.str(why);
        }
    }
}

fn amount_of(r: &mut Reader<'_>) -> Result<Amount, CodecError> {
    Ok(match r.u8()? {
        0 => Ok(r.i64()?),
        1 => Err(r.str()?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_repair(sum: &Result<i128, Arc<str>>, w: &mut Writer) {
    match sum {
        Ok(value) => {
            w.u8(0);
            w.i128(*value);
        }
        Err(why) => {
            w.u8(1);
            w.str(why);
        }
    }
}

fn repair_of(r: &mut Reader<'_>) -> Result<Result<i128, Arc<str>>, CodecError> {
    Ok(match r.u8()? {
        0 => Ok(r.i128()?),
        1 => Err(r.str()?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_why(why: &Arc<str>, w: &mut Writer) {
    w.str(why);
}

fn why_of(r: &mut Reader<'_>) -> Result<Arc<str>, CodecError> {
    r.str()
}

fn merge<K: StateKey + Ord + Debug + Hash, V: Clone + PartialEq>(kept: &mut Kept<K, V>, next: HashMap<K, V>) {
    kept.retain(|key, _| next.contains_key(key));
    for (key, value) in next {
        if kept.get(&key) != Some(&value) {
            kept.insert(key, value);
        }
    }
}

impl Counting {
    pub fn new(scope: Scope) -> Self {
        let c = fold::column;
        Counting {
            scope,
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
            last: Kept::new(),
            last_ctx: Kept::new(),
            last_all: Some(Arc::from(STRETCH_START)),
            base: Kept::new(),
            base_ctx: Kept::new(),
            base_all: Some(Arc::from(STRETCH_START)),
            repairs: Kept::new(),
            repairs_all: None,
            carried: Kept::new(),
            carried_all: None,
            continued: None,
            joining: false,
            told: Scalars::default(),
        }
    }

    fn reset(&mut self) {
        self.restart();
        self.month = None;
        self.month_first = 0;
        self.repairs.clear();
        self.repairs_all = None;
        self.forget_carried();
    }

    fn restart(&mut self) {
        self.holding = Holding::default();
        self.kinds.forget();
        self.observed = None;
        self.last.clear();
        self.last_ctx.clear();
        self.last_all = Some(Arc::from(STRETCH_START));
        self.base.clear();
        self.base_ctx.clear();
        self.base_all = Some(Arc::from(STRETCH_START));
        self.joining = false;
    }

    fn forget_carried(&mut self) {
        self.carried.clear();
        self.carried_all = None;
        self.continued = None;
    }

    pub fn joining(&self) -> bool {
        self.joining
    }

    pub fn joined(&mut self, missed: bool) {
        if missed || self.month.is_none() {
            return;
        }
        if self.carried_all.is_none() {
            self.carried_all = self.last_all.clone().or_else(|| self.base_all.clone());
        }
        let mut carried: HashMap<u128, Amount> = self.carried.iter().map(|(&key, amount)| (key, amount.clone())).collect();
        for (&key, now) in self.last.iter() {
            let so_far = match (now, self.base_of(key, (key >> 72) as u32)) {
                (Ok(now), Ok(base)) => now.checked_sub(base).ok_or_else(|| Arc::from(TOO_LARGE)),
                (Err(why), _) => Err(Arc::clone(why)),
                (_, Err(why)) => Err(why),
            };
            let before = carried.remove(&key).unwrap_or(Ok(0));
            carried.insert(key, before.and_then(|before| so_far.and_then(|so_far| before.checked_add(so_far).ok_or_else(|| Arc::from(TOO_LARGE)))));
        }
        merge(&mut self.carried, carried);
        self.continued = self.continued.or(self.observed);
        self.joining = true;
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.opt(&self.month, |w, month| w.i64(*month));
            w.i64(self.month_first);
            w.opt(&self.observed, |w, observed| w.i64(*observed));
            w.opt(&self.last_all, |w, why| w.str(why));
            w.opt(&self.base_all, |w, why| w.str(why));
            w.opt(&self.repairs_all, |w, why| w.str(why));
            w.opt(&self.carried_all, |w, why| w.str(why));
            w.opt(&self.continued, |w, continued| w.i64(*continued));
        })
    }

    fn zero(&mut self) {
        self.base.clear();
        self.base_ctx.clear();
        self.base_all = None;
    }

    fn roll(&mut self) {
        self.base.clear();
        for (&key, amount) in self.last.iter() {
            self.base.insert(key, amount.clone());
        }
        self.last.clear();
        self.base_ctx.clear();
        for (&id, why) in self.last_ctx.iter() {
            self.base_ctx.insert(id, Arc::clone(why));
        }
        self.last_ctx.clear();
        self.base_all = self.last_all.clone().map(|why| if why.as_ref() == STRETCH_START { why } else { Arc::from(BASE_MISSING) });
        self.repairs.clear();
        self.repairs_all = None;
        self.forget_carried();
    }

    fn base_of(&self, key: u128, id: u32) -> Amount {
        if let Some(why) = self.base_all.as_ref().or(self.carried_all.as_ref()) {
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

    fn darken(&mut self, why: String) -> Arc<str> {
        let why: Arc<str> = Arc::from(why);
        self.last.clear();
        self.last_ctx.clear();
        self.last_all = Some(Arc::clone(&why));
        why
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
        let mut last = HashMap::new();
        let mut last_ctx = HashMap::new();
        let mut rows = totals.rows();
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (row, key) in rows {
            let id = (key >> 72) as u32;
            let purpose = OutputPurpose::from_raw(key as u8).unwrap_or_default();
            let spent = match (&all, countries.find(u128::from(id))) {
                (Some(why), _) => Err(Arc::clone(why)),
                (None, None) => Err(Arc::from(NOT_RECORDED)),
                (None, Some(_)) => totals.number(self.spent, row).ok_or_else(|| Arc::from(unknown(totals.number(self.reason, row).and_then(|c| u8::try_from(c).ok()).unwrap_or(0)))),
            };
            last.insert(key, spent.clone());
            lines.push(Line { key, id, variant: (key >> 8) as u64, part: part_of(purpose), spent });
        }
        for (_, key) in countries.rows() {
            if let Some(why) = &all {
                last_ctx.insert(key as u32, Arc::clone(why));
            }
        }
        for line in &lines {
            if all.is_none() && countries.find(u128::from(line.id)).is_none() {
                last_ctx.insert(line.id, Arc::from(NOT_RECORDED));
            }
        }
        merge(&mut self.last, last);
        merge(&mut self.last_ctx, last_ctx);
        lines
    }

    fn count_repairs(&mut self, rates: &In<'_>) {
        if !rates.complete() {
            self.repairs_all.get_or_insert_with(|| Arc::from(REPAIRS_LOST));
            return;
        }
        let mut totals: BTreeMap<u32, Option<i64>> = BTreeMap::new();
        let mut rows = rates.rows();
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (row, key) in rows {
            if (key >> 64) as u8 == DockyardRepairRateRow::TOTAL {
                totals.entry((key >> 72) as u32).or_insert_with(|| rates.number(self.rate, row));
            }
        }
        let lost: Vec<u32> = self.repairs.iter().filter(|(id, sum)| !totals.contains_key(*id) && sum.is_ok()).map(|(&id, _)| id).collect();
        for id in lost {
            self.repairs.insert(id, Err(Arc::from(REPAIRS_LOST)));
        }
        for (id, rate) in totals {
            if matches!((self.repairs.get(&id), rate), (Some(Err(_)), _) | (Some(Ok(_)), Some(0))) {
                continue;
            }
            let sum = self.repairs.get_or_insert_with(id, || Ok(0));
            match (sum.as_mut(), rate) {
                (Ok(total), Some(rate)) => *total += i128::from(rate),
                (Ok(_), None) => *sum = Err(Arc::from(REPAIRS_LOST)),
                (Err(_), _) => {}
            }
        }
    }

    fn tally(&mut self, lines: &[Line], definitions: &In<'_>) -> Tally {
        let domain = self.scope.domain();
        let mut accs: BTreeMap<(u32, u32), Acc> = BTreeMap::new();
        let mut unresolved: BTreeSet<(u32, u32)> = BTreeSet::new();
        let read: BTreeSet<u128> = lines.iter().map(|line| line.key).collect();
        let only_carried: Vec<Line> = self
            .carried
            .iter()
            .filter(|(key, _)| !read.contains(key))
            .map(|(&key, amount)| Line { key, id: (key >> 72) as u32, variant: (key >> 8) as u64, part: part_of(OutputPurpose::from_raw(key as u8).unwrap_or_default()), spent: amount.clone() })
            .collect();
        for (line, carried_only) in lines.iter().map(|line| (line, false)).chain(only_carried.iter().map(|line| (line, true))) {
            let change = if carried_only {
                line.spent.clone().map(i128::from)
            } else {
                let carried = self.carried.get(&line.key).cloned().unwrap_or(Ok(0));
                match (&line.spent, self.base_of(line.key, line.id), carried) {
                    (Ok(now), Ok(base), Ok(carried)) => Ok(i128::from(*now) - i128::from(base) + i128::from(carried)),
                    (Err(why), _, _) => Err(Arc::clone(why)),
                    (_, Err(why), _) | (_, _, Err(why)) => Err(why),
                }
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
            for (&id, sum) in self.repairs.iter() {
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
        accs.into_iter().map(|(key, acc)| (key, acc.amount())).collect()
    }

    pub fn hour(&mut self, at: &Hour<'_>) -> Result<Tally, Arc<str>> {
        if at.fresh {
            if self.joining { self.restart() } else { self.reset() }
        }
        let _ = self.kinds.touched_definitions(&at.input(DEFINITIONS));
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
            return Err(self.darken(why));
        }
        for (input, table) in [(TOTALS, TableId::ProductionTotals), (COUNTRIES, TableId::ProductionCountryTotals), (COVERAGE, TableId::ProductionCoverage)] {
            let read = at.input(input);
            if !read.complete() {
                return Err(self.darken(read.refusal(table)));
            }
        }
        let all = self.observe(&at.input(COVERAGE), at.hour);
        self.last_all.clone_from(&all);
        let lines = self.lines(&at.input(TOTALS), &at.input(COUNTRIES), all);
        Ok(self.tally(&lines, &at.input(DEFINITIONS)))
    }

    pub fn gap(&mut self) {
        self.reset();
    }

    pub fn holding(&self) -> &Holding {
        &self.holding
    }

    pub fn unknown_month(&self) -> Option<Arc<str>> {
        if let Some(why) = self.base_all.as_ref().or(self.carried_all.as_ref()).or(self.last_all.as_ref()) {
            return Some(Arc::clone(why));
        }
        self.continued.or(self.observed).is_some_and(|since| since > self.month_first).then(|| Arc::from(COUNTED_LATE))
    }

    pub fn settle(&mut self) {
        self.last.settle();
        self.last_ctx.settle();
        self.base.settle();
        self.base_ctx.settle();
        self.repairs.settle();
        self.carried.settle();
    }

    pub fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.last.export(LAST, out, put_amount)
            && self.last_ctx.export(LAST_CTX, out, put_why)
            && self.base.export(BASE, out, put_amount)
            && self.base_ctx.export(BASE_CTX, out, put_why)
            && self.repairs.export(REPAIRS, out, put_repair)
            && self.carried.export(CARRIED, out, put_amount)
    }

    pub fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the spending months' loose fields are not one record".to_owned());
        };
        let (month, month_first, observed, last_all, base_all, repairs_all, carried_all, continued) = handover::read("spending months' fields", bytes, |r| {
            Ok((r.opt(|r| r.i64())?, r.i64()?, r.opt(|r| r.i64())?, r.opt(|r| r.str())?, r.opt(|r| r.str())?, r.opt(|r| r.str())?, r.opt(|r| r.str())?, r.opt(|r| r.i64())?))
        })?;
        self.month = month;
        self.month_first = month_first;
        self.observed = observed;
        self.last_all = last_all;
        self.base_all = base_all;
        self.repairs_all = repairs_all;
        self.carried_all = carried_all;
        self.continued = continued;
        self.told.import();
        self.last.import(LAST, records, amount_of)?;
        self.last_ctx.import(LAST_CTX, records, why_of)?;
        self.base.import(BASE, records, amount_of)?;
        self.base_ctx.import(BASE_CTX, records, why_of)?;
        self.repairs.import(REPAIRS, records, repair_of)?;
        self.carried.import(CARRIED, records, amount_of)
    }

    pub fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let last = self.last.changed(LAST, out, put_amount);
        let last_ctx = self.last_ctx.changed(LAST_CTX, out, put_why);
        let base = self.base.changed(BASE, out, put_amount);
        let base_ctx = self.base_ctx.changed(BASE_CTX, out, put_why);
        let repairs = self.repairs.changed(REPAIRS, out, put_repair);
        let carried = self.carried.changed(CARRIED, out, put_amount);
        scalars && last && last_ctx && base && base_ctx && repairs && carried
    }
}

fn rounded(sum: i128) -> i128 {
    let per = i128::from(HOURS_PER_DAY);
    (2 * sum + per * sum.signum()) / (2 * per)
}

pub struct Months {
    counting: Counting,
    out: SeriesOut,
}

impl Stream for Months {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        match self.counting.hour(at) {
            Err(why) => self.out.dark(Dark::Blind(why)),
            Ok(tally) => {
                self.out.lit();
                let live: BTreeSet<u64> = tally.keys().map(|&(slot, part)| part_key(u64::from(slot), part)).collect();
                let gone: Vec<u64> = self.out.keys().filter(|key| !live.contains(key)).collect();
                for key in gone {
                    self.out.gone(key);
                }
                for ((slot, part), amount) in tally {
                    self.out.set(part_key(u64::from(slot), part), amount.map_or_else(Reading::Missing, Reading::Value));
                }
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.counting.gap();
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.counting.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.counting.export(out) && self.out.export(handover::SERIES, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[CLAIMED.as_slice(), &[handover::SERIES]].concat())?;
        self.counting.import(records)?;
        self.out.import(handover::SERIES, records)
    }

    fn joined(&mut self, missed: bool) {
        self.counting.joined(missed);
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let counting = self.counting.changed(out);
        let series = self.out.changed(handover::SERIES, out);
        counting && series
    }
}
