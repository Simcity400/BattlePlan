use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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
use widget_data::model::{CodecError, Reader, Writer};

use crate::spending::{DEFINITIONS_INPUT, Kinds, NOT_RECORDED, unknown};

pub const NEW: u32 = 0;
pub const REFIT: u32 = 1;
pub const REPAIR: u32 = 2;
pub const UNRECORDED: u32 = 3;
pub(crate) const CONVERTED: u32 = 4;

const fn ic(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).decimals(5).unit("IC")
}

pub static MONTHS: Descriptor = Descriptor {
    name: "production.spending-months",
    version: 6,
    title: "Production spending by month",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the part (0 new, 1 refits, 2 repairs, 3 purpose not recorded, 4 converted)",
    columns: &[
        ic("new", "New", "IC spent this game month on new equipment of the scope's kind: each design's recorded ProductionTotals.spent at the hour less its value at the last hour of the month before, five decimals"),
        ic("refit", "Refits", "IC spent this game month on refits, counted as the new part is"),
        ic("repair", "Repairs", "Dockyard IC spent on repairs this game month: each hour's recorded DockyardRepairRates total rate summed from the month's first hour (or the stretch's first hour), a twenty-fourth of the daily rate per hour, rounded to the nearest hundred-thousandth of an IC; dockyards only"),
        ic("unrecorded", widget_data::missing::BLANK_VALUE, "IC spent this game month whose purpose the recording does not hold, counted as the new part is"),
        ic("converted", "Converted", "IC spent this game month on converting equipment, counted as the new part is"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[SCOPE],
    missing: "Each value is the spending from the game month's first hour to the hour, so it starts again at every month. A month a carried load crosses with no hour missed goes on from the month so far, since the recorder counts its totals again from zero after a load. The hour is dark while who holds each tag, ProductionTotals, ProductionCountryTotals or ProductionCoverage is not complete. A part is not recorded with its reason for the rest of the month when the month began before the stretch and the recording was already counting, when the totals at the month's last hour before were not recorded, when the recording restarted counting during the month, while the recording marks spending unknown, when a design's spending is not recorded, or when a design whose equipment kind the recording does not hold spent IC with that purpose. A country without a ProductionCountryTotals row is not recorded. Repairs are counted from the first hour a country's total repair rate is recorded in the month or stretch, and are not recorded for the rest of the month after an hour whose rate, row or DockyardRepairRates is not recorded. Every part but repairs, which are read again each hour, is at least what was counted for the rest of a month holding the first hour of a run after a load that was not handed the parent's reading of that hour (the save-counter fallback, or a run that starts the hour after its parent's last), naming those hours. A part with no spending row is absent, never zero",
};

pub const SCOPE: ParamSpec = ParamSpec {
    name: "scope",
    choices: &["dockyards", "air", "land"],
    default: "dockyards",
    meaning: "Whose spending to split by month: dockyards (naval designs, with repairs) or military factories on air or on land equipment",
};

pub const ABSENT: &str = "Nothing of this kind was spent this month";
const STRETCH_START: &str = "The month began before this history while the recording was already counting spending, so the spending earlier in the month is not known";
const RESTARTED: &str = "The recording restarted counting spending during the month, so this month's spending is not known";
const BASE_MISSING: &str = "Spending at the end of the month before was not recorded, so this month's spending is not known";
const UNRESOLVED: &str = "Some designs\u{2019} equipment kinds are not recorded, so this month's spending is not known exactly";
const REPAIRS_LOST: &str = "Repair spending was not recorded at some hours this month";
const TOO_LARGE: &str = "The month's spending is too large to hold";
pub(crate) const COUNTED_LATE: &str = "The recording began counting spending after the month began, so the month's total is not known";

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
    dataset::campaign::INPUT,
];

pub(crate) const CAMPAIGN_AT: usize = INPUTS.len() - 1;

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &MONTHS,
    inputs: INPUTS,
    kind: Kind::Series,
    seed: Seed::BranchStart,
    open: |instance, _| Box::new(Months { counting: Counting::new(Scope::of(instance)), out: SeriesOut::new(ABSENT), was_dark: true }),
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::None, dataset::form::Served::Hours)),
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum Contrib {
    Ignored,
    Sum(i128),
    Err(bool, Arc<str>),
    Unresolved,
}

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
    last_hour: Option<i32>,
    next_unknown_wake: Option<i32>,
    last: HashMap<u128, Amount>,
    last_ctx: HashMap<u32, Arc<str>>,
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
    repairs_counted: Option<i32>,
    uncounted: dataset::uncounted::Uncounted,
    rebuilding: bool,
    told: Scalars,
    told_last: Option<Option<Vec<u8>>>,
    told_last_ctx: Option<Option<Vec<u8>>>,
    tally_ready: bool,
    tally_dirty: bool,
    moved: BTreeSet<(u32, u32)>,
    touched: Option<Vec<(u32, u32)>>,
    cached_tally: Tally,
    holding_ver: u64,
    repair_rates_ready: bool,
    repair_rows: HashMap<u32, BTreeMap<u128, Option<i64>>>,
    repair_totals: Vec<(u32, Option<i64>)>,
    repair_total_ids: HashSet<u32>,
    prev_all: Option<Arc<str>>,
    contribs: HashMap<u128, (u32, u32, Contrib)>,
    id_counts: BTreeMap<(u32, u32), usize>,
    id_sums: BTreeMap<(u32, u32), i128>,
    id_errs: BTreeMap<(u32, u32), BTreeMap<(bool, u128), Arc<str>>>,
    id_unres: BTreeMap<(u32, u32), HashSet<u128>>,
}

const SCALARS: u8 = handover::OWN;
const LAST: u8 = handover::OWN + 1;
const LAST_CTX: u8 = handover::OWN + 2;
const BASE: u8 = handover::OWN + 3;
const BASE_CTX: u8 = handover::OWN + 4;
const REPAIRS: u8 = handover::OWN + 5;
const CARRIED: u8 = handover::OWN + 6;
const UNCOUNTED: u8 = handover::OWN + 7;
pub const CLAIMED: [u8; 9] = [SCALARS, LAST, LAST_CTX, BASE, BASE_CTX, REPAIRS, CARRIED, UNCOUNTED, UNCOUNTED + 1];
pub(crate) const KEPT_CLAIMED: [u8; 7] = [SCALARS, BASE, BASE_CTX, REPAIRS, CARRIED, UNCOUNTED, UNCOUNTED + 1];
pub const FIRST_FREE: u8 = UNCOUNTED + dataset::uncounted::Uncounted::PARTS;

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
            last_hour: None,
            next_unknown_wake: None,
            last: HashMap::new(),
            last_ctx: HashMap::new(),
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
            uncounted: dataset::uncounted::Uncounted::new(),
            repairs_counted: None,
            rebuilding: false,
            told: Scalars::default(),
            told_last: None,
            told_last_ctx: None,
            tally_ready: false,
            tally_dirty: true,
            moved: BTreeSet::new(),
            touched: None,
            cached_tally: BTreeMap::new(),
            holding_ver: u64::MAX,
            repair_rates_ready: false,
            repair_rows: HashMap::new(),
            repair_totals: Vec::new(),
            repair_total_ids: HashSet::new(),
            prev_all: None,
            contribs: HashMap::new(),
            id_counts: BTreeMap::new(),
            id_sums: BTreeMap::new(),
            id_errs: BTreeMap::new(),
            id_unres: BTreeMap::new(),
        }
    }

    fn invalidate_tally(&mut self) {
        self.tally_ready = false;
        self.tally_dirty = true;
        self.contribs.clear();
        self.id_counts.clear();
        self.id_sums.clear();
        self.id_errs.clear();
        self.id_unres.clear();
    }

    fn clear_repair_cache(&mut self) {
        self.repair_rates_ready = false;
        self.repair_rows.clear();
        self.repair_totals.clear();
        self.repair_total_ids.clear();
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
        self.holding_ver = u64::MAX;
        self.clear_repair_cache();
        self.invalidate_tally();
    }

    fn forget_carried(&mut self) {
        self.carried.clear();
        self.carried_all = None;
        self.continued = None;
        self.invalidate_tally();
    }

    pub fn joining(&self) -> bool {
        self.joining
    }

    pub fn short(&self) -> Option<Arc<str>> {
        self.month?;
        self.uncounted.since(i32::try_from(self.month_first).ok()?).map(Arc::from)
    }

    pub fn joined(&mut self, seam: dataset::fold::Seam) {
        self.repairs_counted = seam.load_hour_taken_up().then_some(seam.first);
        self.uncounted.restarted(seam, false);
        if seam.missed() || self.month.is_none() {
            return;
        }
        if self.carried_all.is_none() {
            self.carried_all = self.last_all.clone().or_else(|| self.base_all.clone());
        }
        let mut carried: HashMap<u128, Amount> = self.carried.iter().map(|(&key, amount)| (key, amount.clone())).collect();
        for (&key, now) in &self.last {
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
        self.invalidate_tally();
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
        self.invalidate_tally();
    }

    fn roll(&mut self) {
        self.base.clear();
        for (&key, amount) in &self.last {
            self.base.insert(key, amount.clone());
        }
        self.last.clear();
        self.base_ctx.clear();
        for (&id, why) in &self.last_ctx {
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

    fn darken(&mut self, why: widget_data::missing::Missing) -> widget_data::missing::Missing {
        self.last.clear();
        self.last_ctx.clear();
        self.last_all = Some(Arc::from(why.as_str()));
        self.invalidate_tally();
        why
    }

    fn observe(&mut self, coverage: &In<'_>, hour: i32) -> Option<Arc<str>> {
        self.next_unknown_wake = None;
        let run = u128::from(ProductionCoverageRow::RUN) << 8 | u128::from(ProductionCoverageRow::LINES);
        let row = coverage.find(run);
        let observed = row.and_then(|r| coverage.number(self.observed_col, r));
        if observed.is_some() && observed != self.observed {
            let since = observed.unwrap_or(i64::MIN);
            if since >= self.month_first {
                self.zero();
            } else if self.observed.is_some() {
                self.base_all = Some(Arc::from(RESTARTED));
                self.invalidate_tally();
            }
            self.observed = observed;
        }
        let from = row.and_then(|r| coverage.number(self.unknown_from, r))?;
        if from > i64::from(hour) {
            self.next_unknown_wake = i32::try_from(from).ok();
            return None;
        }
        Some(Arc::from(unknown(row.and_then(|r| coverage.number(self.unknown_reason, r)).and_then(|c| u8::try_from(c).ok()).unwrap_or(0))))
    }

    fn read_spent(&self, totals: &In<'_>, countries: &In<'_>, row: u32, id: u32, all: &Option<Arc<str>>) -> Amount {
        match (all, countries.find(u128::from(id))) {
            (Some(why), _) => Err(Arc::clone(why)),
            (None, None) => Err(Arc::from(NOT_RECORDED)),
            (None, Some(_)) => totals.number(self.spent, row).ok_or_else(|| Arc::from(unknown(totals.number(self.reason, row).and_then(|c| u8::try_from(c).ok()).unwrap_or(0)))),
        }
    }

    fn contrib_of(&self, key: u128, definitions: &In<'_>) -> (u32, u32, Contrib) {
        let id = (key >> 72) as u32;
        let variant = (key >> 8) as u64;
        let part = part_of(OutputPurpose::from_raw(key as u8).unwrap_or_default());
        let (carried_only, change) = match self.last.get(&key) {
            Some(spent) => {
                let carried = self.carried.get(&key).cloned().unwrap_or(Ok(0));
                let delta = match (spent, self.base_of(key, id), carried) {
                    (Ok(now), Ok(base), Ok(carried)) => Ok(i128::from(*now) - i128::from(base) + i128::from(carried)),
                    (Err(why), _, _) => Err(Arc::clone(why)),
                    (_, Err(why), _) | (_, _, Err(why)) => Err(why),
                };
                (false, delta)
            }
            None => match self.carried.get(&key) {
                Some(amount) => (true, amount.clone().map(i128::from)),
                None => return (id, part, Contrib::Ignored),
            },
        };
        let domain = self.scope.domain();
        let kind = self.kinds.domain(definitions, variant);
        let contrib = match kind {
            Some(kind) if kind != domain => Contrib::Ignored,
            Some(_) => match change {
                Ok(sum) => Contrib::Sum(sum),
                Err(why) => Contrib::Err(carried_only, why),
            },
            None if change != Ok(0) => Contrib::Unresolved,
            None => Contrib::Ignored,
        };
        (id, part, contrib)
    }

    fn remove_contrib(&mut self, key: u128, id: u32, part: u32, contrib: Contrib) {
        let pair = (id, part);
        match contrib {
            Contrib::Ignored => {}
            Contrib::Sum(v) => {
                if let Some(count) = self.id_counts.get_mut(&pair) {
                    *count -= 1;
                    if *count == 0 {
                        self.id_counts.remove(&pair);
                        self.id_sums.remove(&pair);
                    } else if let Some(sum) = self.id_sums.get_mut(&pair) {
                        *sum -= v;
                    }
                }
            }
            Contrib::Err(carried_only, _) => {
                if let Some(count) = self.id_counts.get_mut(&pair) {
                    *count -= 1;
                    if *count == 0 {
                        self.id_counts.remove(&pair);
                        self.id_sums.remove(&pair);
                    }
                }
                if let Some(errs) = self.id_errs.get_mut(&pair) {
                    errs.remove(&(carried_only, key));
                    if errs.is_empty() {
                        self.id_errs.remove(&pair);
                    }
                }
            }
            Contrib::Unresolved => {
                if let Some(unres) = self.id_unres.get_mut(&pair) {
                    unres.remove(&key);
                    if unres.is_empty() {
                        self.id_unres.remove(&pair);
                    }
                }
            }
        }
    }

    fn add_contrib(&mut self, key: u128, id: u32, part: u32, contrib: Contrib) {
        let pair = (id, part);
        match contrib {
            Contrib::Ignored => {}
            Contrib::Sum(v) => {
                *self.id_counts.entry(pair).or_default() += 1;
                *self.id_sums.entry(pair).or_default() += v;
            }
            Contrib::Err(carried_only, why) => {
                *self.id_counts.entry(pair).or_default() += 1;
                self.id_errs.entry(pair).or_default().insert((carried_only, key), why);
            }
            Contrib::Unresolved => {
                self.id_unres.entry(pair).or_default().insert(key);
            }
        }
    }

    fn update_key(&mut self, key: u128, definitions: &In<'_>) {
        if let Some((id, part, old)) = self.contribs.remove(&key) {
            self.remove_contrib(key, id, part, old);
        }
        let (id, part, next) = self.contrib_of(key, definitions);
        self.moved.insert((id, part));
        if next != Contrib::Ignored {
            self.add_contrib(key, id, part, next.clone());
            self.contribs.insert(key, (id, part, next));
        }
    }

    fn rebuild_all(&mut self, totals: &In<'_>, countries: &In<'_>, definitions: &In<'_>, all: &Option<Arc<str>>) {
        self.last.clear();
        self.last_ctx.clear();
        self.invalidate_tally();
        for (row, key) in totals.rows() {
            let id = (key >> 72) as u32;
            let spent = self.read_spent(totals, countries, row, id, all);
            if all.is_none() && countries.find(u128::from(id)).is_none() {
                self.last_ctx.insert(id, Arc::from(NOT_RECORDED));
            }
            self.last.insert(key, spent);
        }
        if let Some(why) = all {
            for (_, key) in countries.rows() {
                self.last_ctx.insert(key as u32, Arc::clone(why));
            }
        }
        let keys: Vec<u128> = self.last.keys().copied().chain(self.carried.keys().copied().filter(|k| !self.last.contains_key(k))).collect();
        for key in keys {
            self.update_key(key, definitions);
        }
        self.prev_all.clone_from(all);
        self.tally_ready = true;
    }

    fn tally(&self, counted: impl Iterator<Item = (u32, u32)>, unresolved: impl Iterator<Item = (u32, u32)>, repaired: impl Iterator<Item = u32>) -> Tally {
        let places = |id| self.holding.slots_of_id(id).filter(|&slot| self.holding.held(slot));
        let mut accs: BTreeMap<(u32, u32), Acc> = BTreeMap::new();
        for (id, part) in counted {
            let sum = self.id_sums.get(&(id, part)).copied().unwrap_or(0);
            let err = self.id_errs.get(&(id, part)).and_then(|errs| errs.values().next());
            for slot in places(id) {
                let acc = accs.entry((slot, part)).or_default();
                acc.sum += sum;
                if let Some(why) = err {
                    acc.why.get_or_insert_with(|| Arc::clone(why));
                }
            }
        }
        for (id, part) in unresolved {
            for slot in places(id) {
                accs.entry((slot, part)).or_default().add(Err(Arc::from(UNRESOLVED)));
            }
        }
        if self.scope == Scope::Dockyards {
            for id in repaired {
                let Some(sum) = self.repairs.get(&id) else { continue };
                for slot in places(id) {
                    accs.entry((slot, REPAIR)).or_default().add(self.repairs_all.as_ref().map_or_else(|| sum.clone(), |why| Err(Arc::clone(why))));
                }
            }
            for acc in accs.iter_mut().filter(|((_, part), _)| *part == REPAIR).map(|(_, acc)| acc) {
                acc.sum = rounded(acc.sum);
            }
        }
        accs.into_iter().map(|(key, acc)| (key, acc.amount())).collect()
    }

    fn retally(&mut self) -> bool {
        let moved = std::mem::take(&mut self.moved);
        if std::mem::take(&mut self.tally_dirty) {
            self.cached_tally = self.tally(self.id_counts.keys().copied(), self.id_unres.keys().copied(), self.repairs.keys().copied());
            self.touched = None;
            return true;
        }
        let places: BTreeSet<(u32, u32)> = moved.iter().flat_map(|&(id, part)| self.holding.slots_of_id(id).map(move |slot| (slot, part))).filter(|&(slot, _)| self.holding.held(slot)).collect();
        let sharing: BTreeSet<(u32, u32)> = places.iter().flat_map(|&(slot, part)| self.holding.ids_of_slot(slot).map(move |id| (id, part))).collect();
        let counted = sharing.iter().copied().filter(|pair| self.id_counts.contains_key(pair));
        let unresolved = sharing.iter().copied().filter(|pair| self.id_unres.contains_key(pair));
        let repaired = sharing.iter().filter(|&&(_, part)| part == REPAIR).map(|&(id, _)| id);
        let mut now = self.tally(counted, unresolved, repaired);
        for place in &places {
            match now.remove(place) {
                Some(amount) => self.cached_tally.insert(*place, amount),
                None => self.cached_tally.remove(place),
            };
        }
        self.touched = Some(places.into_iter().collect());
        !moved.is_empty()
    }

    pub fn touched(&self) -> Option<&[(u32, u32)]> {
        self.touched.as_deref()
    }

    fn count_repairs(&mut self, rates: &In<'_>) {
        if !rates.complete() {
            self.tally_dirty |= self.repairs_all.is_none();
            self.repairs_all.get_or_insert_with(|| Arc::from(REPAIRS_LOST));
            return;
        }
        let mut cache_changed = false;
        if !self.repair_rates_ready || rates.whole || rates.moved {
            self.repair_rows.clear();
            for (row, key) in rates.rows() {
                if (key >> 64) as u8 == DockyardRepairRateRow::TOTAL {
                    self.repair_rows.entry((key >> 72) as u32).or_default().insert(key, rates.number(self.rate, row));
                }
            }
            self.repair_rates_ready = true;
            cache_changed = true;
        } else if !rates.quiet() {
            for &(_, key) in rates.deleted() {
                if (key >> 64) as u8 == DockyardRepairRateRow::TOTAL {
                    let id = (key >> 72) as u32;
                    if let Some(map) = self.repair_rows.get_mut(&id)
                        && map.remove(&key).is_some()
                    {
                        if map.is_empty() {
                            self.repair_rows.remove(&id);
                        }
                        cache_changed = true;
                    }
                }
            }
            for (row, key) in rates.touched() {
                if (key >> 64) as u8 == DockyardRepairRateRow::TOTAL {
                    let id = (key >> 72) as u32;
                    let val = rates.number(self.rate, row);
                    let map = self.repair_rows.entry(id).or_default();
                    if map.insert(key, val) != Some(val) {
                        cache_changed = true;
                    }
                }
            }
        }
        if cache_changed {
            self.repair_totals.clear();
            self.repair_total_ids.clear();
            for (&id, map) in &self.repair_rows {
                if let Some(&rate) = map.values().next() {
                    self.repair_totals.push((id, rate));
                    self.repair_total_ids.insert(id);
                }
            }
        }
        if cache_changed {
            let lost: Vec<u32> = self.repairs.iter().filter(|(id, sum)| !self.repair_total_ids.contains(*id) && sum.is_ok()).map(|(&id, _)| id).collect();
            for id in lost {
                self.repairs.insert(id, Err(Arc::from(REPAIRS_LOST)));
                self.moved.insert((id, REPAIR));
            }
        }
        self.add_repairs(1);
    }

    fn add_repairs(&mut self, hours: u32) {
        for &(id, rate) in &self.repair_totals {
            let first = match (self.repairs.get(&id), rate) {
                (Some(Err(_)), _) | (Some(Ok(_)), Some(0)) => continue,
                (held, _) => held.is_none(),
            };
            let sum = self.repairs.get_or_insert_with(id, || Ok(0));
            let moved = match (sum.as_mut(), rate) {
                (Ok(total), Some(rate)) => {
                    let before = rounded(*total);
                    *total += i128::from(rate) * i128::from(hours);
                    first || rounded(*total) != before
                }
                (Ok(_), None) => {
                    *sum = Err(Arc::from(REPAIRS_LOST));
                    true
                }
                (Err(_), _) => false,
            };
            if moved {
                self.moved.insert((id, REPAIR));
            }
        }
    }

    pub(crate) fn repeat_repairs(&mut self, hours: u32) {
        if hours == 0 || self.scope != Scope::Dockyards || self.repairs_all.is_some() || !self.repair_rates_ready {
            return;
        }
        self.add_repairs(hours);
    }

    pub fn hour(&mut self, at: &Hour<'_>) -> Result<(&Tally, bool), widget_data::missing::Missing> {
        self.last_hour = Some(at.hour);
        let rebuilding = std::mem::take(&mut self.rebuilding);
        if at.fresh {
            if self.joining { self.restart() } else { self.reset() }
        }
        let definitions = at.input(DEFINITIONS);
        let defs_all = definitions.whole || definitions.moved;
        let defs_variants = self.kinds.touched_definitions(&definitions);
        let (month, first) = month_of(at.hour);
        if self.month.is_some_and(|m| m != month) {
            self.roll();
        }
        self.month = Some(month);
        self.month_first = first;
        self.holding.update(&at.input(0), &at.input(1));
        let holding_ver = self.holding.version();
        if holding_ver != self.holding_ver {
            self.holding_ver = holding_ver;
            self.tally_dirty = true;
        }
        let counted = self.repairs_counted.take() == Some(at.hour);
        if self.scope == Scope::Dockyards && !rebuilding && !counted {
            self.count_repairs(&at.input(RATES));
        }
        if let Some(why) = self.holding.refused() {
            let why = why.clone();
            return Err(self.darken(why));
        }
        for input in [TOTALS, COUNTRIES, COVERAGE] {
            let read = at.input(input);
            if !read.complete() {
                return Err(self.darken(read.refusal()));
            }
        }
        let all = self.observe(&at.input(COVERAGE), at.hour);
        self.last_all.clone_from(&all);
        let (totals, countries) = (at.input(TOTALS), at.input(COUNTRIES));
        let full = !self.tally_ready || defs_all || totals.whole || totals.moved || countries.whole || countries.moved || !countries.quiet() || all != self.prev_all;
        if full {
            self.rebuild_all(&totals, &countries, &definitions, &all);
            self.tally_dirty = true;
        } else {
            let mut dirty_keys: HashSet<u128> = HashSet::new();
            if !totals.quiet() {
                for &(_, key) in totals.deleted() {
                    if self.last.remove(&key).is_some() {
                        dirty_keys.insert(key);
                    }
                }
                for (row, key) in totals.touched() {
                    let id = (key >> 72) as u32;
                    let spent = self.read_spent(&totals, &countries, row, id, &all);
                    if all.is_none() && countries.find(u128::from(id)).is_none() {
                        self.last_ctx.insert(id, Arc::from(NOT_RECORDED));
                    }
                    if self.last.insert(key, spent.clone()) != Some(spent) {
                        dirty_keys.insert(key);
                    }
                }
            }
            if !defs_variants.is_empty() {
                let vset: HashSet<u64> = defs_variants.into_iter().collect();
                for &key in self.last.keys().chain(self.carried.keys()) {
                    if vset.contains(&((key >> 8) as u64)) {
                        dirty_keys.insert(key);
                    }
                }
            }
            for key in dirty_keys {
                self.update_key(key, &definitions);
            }
        }
        let changed = self.retally();
        Ok((&self.cached_tally, changed))
    }

    pub fn gap(&mut self) {
        self.rebuilding = false;
        self.reset();
    }

    pub fn holding(&self) -> &Holding {
        &self.holding
    }

    pub(crate) fn cached_tally(&self) -> &Tally {
        &self.cached_tally
    }

    pub(crate) fn month_unknown(&self) -> Option<Arc<str>> {
        self.base_all.as_ref().or(self.carried_all.as_ref()).or(self.last_all.as_ref()).cloned()
    }

    pub(crate) fn counted_late(&self) -> Option<i64> {
        self.continued.or(self.observed).filter(|&since| since > self.month_first)
    }

    pub fn settle(&mut self) {
        self.base.settle();
        self.base_ctx.settle();
        self.repairs.settle();
        self.carried.settle();
        self.uncounted.settle();
    }

    fn hash_blob<K: StateKey + Ord + Copy, V>(map: &HashMap<K, V>, put: impl Fn(&V, &mut Writer)) -> Option<Vec<u8>> {
        if map.is_empty() {
            return None;
        }
        let mut entries: Vec<(K, &V)> = map.iter().map(|(&k, v)| (k, v)).collect();
        entries.sort_unstable_by_key(|&(k, _)| k);
        Some(handover::bytes(|w| {
            w.usize(entries.len());
            for (k, v) in entries {
                k.put(w);
                put(v, w);
            }
        }))
    }

    fn export_hash<K: StateKey + Ord + Copy, V>(part: u8, map: &HashMap<K, V>, out: &mut dyn FnMut(u128, &[u8]), put: impl Fn(&V, &mut Writer)) {
        if let Some(blob) = Self::hash_blob(map, put) {
            out(handover::key(part, 0), blob.as_slice());
        }
    }

    fn changed_hash<K: StateKey + Ord + Copy, V>(
        part: u8,
        map: &HashMap<K, V>,
        told: &mut Option<Option<Vec<u8>>>,
        out: &mut dyn FnMut(u128, Option<&[u8]>),
        put: impl Fn(&V, &mut Writer),
    ) -> bool {
        let now = Self::hash_blob(map, put);
        let Some(was) = told.as_mut() else {
            *told = Some(now);
            return false;
        };
        if was.as_ref() != now.as_ref() {
            out(handover::key(part, 0), now.as_deref());
            *was = now;
        }
        true
    }

    fn import_hash<K: StateKey + Eq + Hash, V>(part: u8, records: &[(u128, Vec<u8>)], take: impl Fn(&mut Reader<'_>) -> Result<V, CodecError>) -> Result<HashMap<K, V>, String> {
        let mut map = HashMap::new();
        for (_, bytes) in handover::of(records, part) {
            let entries = handover::read("spending months map", bytes, |r| {
                let count = r.usize()?;
                let mut entries = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    entries.push((K::take(r)?, take(r)?));
                }
                Ok(entries)
            })?;
            for (k, v) in entries {
                map.insert(k, v);
            }
        }
        Ok(map)
    }

    fn import_scalars(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let bytes = handover::scalars(records, SCALARS, "the spending months' loose fields are not one record")?;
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
        self.told_last = None;
        self.told_last_ctx = None;
        self.holding_ver = u64::MAX;
        self.clear_repair_cache();
        self.invalidate_tally();
        Ok(())
    }

    pub fn next_wake(&self) -> Option<i32> {
        if self.scope == Scope::Dockyards || self.rebuilding || !self.tally_ready {
            return Some(i32::MIN);
        }
        let Some(hour) = self.last_hour else {
            return Some(i32::MIN);
        };
        let month = game_model::calendar::month_index(hour);
        let last = game_model::calendar::month_last_hour(month);
        let next_cal = if hour < last { last } else { game_model::calendar::month_first_hour(month + 1) };
        Some(self.next_unknown_wake.map_or(next_cal, |w| next_cal.min(w)))
    }

    pub fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        Self::export_hash(LAST, &self.last, out, put_amount);
        Self::export_hash(LAST_CTX, &self.last_ctx, out, put_why);
        self.base.export(BASE, out, put_amount)
            && self.base_ctx.export(BASE_CTX, out, put_why)
            && self.repairs.export(REPAIRS, out, put_repair)
            && self.carried.export(CARRIED, out, put_amount)
            && self.uncounted.export(UNCOUNTED, out)
    }

    pub fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.import_scalars(records)?;
        self.last = Self::import_hash(LAST, records, amount_of)?;
        self.last_ctx = Self::import_hash(LAST_CTX, records, why_of)?;
        self.base.import(BASE, records, amount_of)?;
        self.base_ctx.import(BASE_CTX, records, why_of)?;
        self.repairs.import(REPAIRS, records, repair_of)?;
        self.carried.import(CARRIED, records, amount_of)?;
        self.uncounted.import(UNCOUNTED, records)
    }

    pub fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let last = Self::changed_hash(LAST, &self.last, &mut self.told_last, out, put_amount);
        let last_ctx = Self::changed_hash(LAST_CTX, &self.last_ctx, &mut self.told_last_ctx, out, put_why);
        let base = self.base.changed(BASE, out, put_amount);
        let base_ctx = self.base_ctx.changed(BASE_CTX, out, put_why);
        let repairs = self.repairs.changed(REPAIRS, out, put_repair);
        let carried = self.carried.changed(CARRIED, out, put_amount);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        scalars && last && last_ctx && base && base_ctx && repairs && carried && uncounted
    }

    pub fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.base.export_packed(BASE, out, put_amount)
            && self.base_ctx.export_packed(BASE_CTX, out, put_why)
            && self.repairs.export_by_key(REPAIRS, out, put_repair)
            && self.carried.export_packed(CARRIED, out, put_amount)
            && self.uncounted.export_packed(UNCOUNTED, out)
    }

    pub fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.import_scalars(records)?;
        self.base.import_packed(BASE, records, amount_of)?;
        self.base_ctx.import_packed(BASE_CTX, records, why_of)?;
        self.repairs.import_by_key(REPAIRS, records, repair_of)?;
        self.carried.import_packed(CARRIED, records, amount_of)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.rebuilding = true;
        Ok(())
    }

    pub fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let base = self.base.changed_packed(BASE, out, put_amount);
        let base_ctx = self.base_ctx.changed_packed(BASE_CTX, out, put_why);
        let repairs = self.repairs.changed_by_key(REPAIRS, out, put_repair);
        let carried = self.carried.changed_packed(CARRIED, out, put_amount);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        scalars && base && base_ctx && repairs && carried && uncounted
    }
}

fn rounded(sum: i128) -> i128 {
    let per = i128::from(HOURS_PER_DAY);
    (2 * sum + per * sum.signum()) / (2 * per)
}

pub struct Months {
    counting: Counting,
    out: SeriesOut,
    was_dark: bool,
}

impl Stream for Months {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        match self.counting.hour(at).map(|(_, changed)| changed) {
            Err(why) => {
                self.was_dark = true;
                self.out.dark(Dark::Blind(Arc::from(why.as_str())));
            }
            Ok(changed) => {
                self.out.lit();
                let whole = std::mem::take(&mut self.was_dark) || at.fresh;
                if changed || whole {
                    let tally = self.counting.cached_tally();
                    let short = self.counting.short();
                    let places = match self.counting.touched().filter(|_| !whole) {
                        Some(places) => places.to_vec(),
                        None => {
                            let live: BTreeSet<u64> = tally.keys().map(|&(slot, part)| part_key(u64::from(slot), part)).collect();
                            let gone: Vec<u64> = self.out.keys().filter(|key| !live.contains(key)).collect();
                            for key in gone {
                                self.out.gone(key);
                            }
                            tally.keys().copied().collect()
                        }
                    };
                    for (slot, part) in places {
                        let Some(amount) = tally.get(&(slot, part)) else {
                            self.out.gone(part_key(u64::from(slot), part));
                            continue;
                        };
                        let reading = match (amount, short.as_ref().filter(|_| part != REPAIR)) {
                            (Ok(value), Some(why)) => Reading::AtLeast(*value, Arc::clone(why)),
                            (Ok(value), None) => Reading::Value(*value),
                            (Err(why), _) => Reading::Missing(Arc::clone(why)),
                        };
                        self.out.set(part_key(u64::from(slot), part), reading);
                    }
                }
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.counting.gap();
        self.was_dark = true;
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
        self.was_dark = true;
        self.counting.import(records)?;
        self.out.import(handover::SERIES, records)
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.counting.joined(seam);
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let counting = self.counting.changed(out);
        let series = self.out.changed(handover::SERIES, out);
        counting && series
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.counting.export_kept(out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &KEPT_CLAIMED)?;
        self.was_dark = true;
        self.counting.import_kept(records)
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.counting.changed_kept(out)
    }

    fn next_wake(&self) -> Option<i32> {
        if self.was_dark {
            Some(i32::MIN)
        } else {
            self.counting.next_wake()
        }
    }
}
