use std::collections::{BTreeMap, BTreeSet};

use crate::calendar::{HOUR_EPOCH, MONTH_LENGTHS};

pub const PURPOSE_UNKNOWN: u8 = 0;
pub const PURPOSE_NEW: u8 = 1;
pub const PURPOSE_CONVERTED: u8 = 2;
pub const PURPOSE_REFIT: u8 = 3;

pub const REASON_KNOWN: u8 = 0;
pub const REASON_NOT_RECORDED: u8 = 1;
pub const REASON_SPENDING_UNAVAILABLE: u8 = 2;
pub const REASON_LOST_OUTPUT: u8 = 3;
pub const REASON_MISSED_PUBLICATION: u8 = 4;
pub const REASON_ROCKET_INPUT_INEXACT: u8 = 5;
pub const REASON_ROCKET_OWNER_UNREADABLE: u8 = 6;

pub mod modifier_keys {
    pub const LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR: u32 = 0xa5;
    pub const OUT_OF_POWER_IMPACT_FACTOR: u32 = 0xa8;
    pub const PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR: u32 = 0xa9;
    pub const PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR: u32 = 0xaa;
    pub const PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR: u32 = 0xab;
    pub const INDUSTRIAL_CAPACITY_FACTORY: u32 = 0xd4;
    pub const INDUSTRIAL_CAPACITY_FACTORY_POWERED: u32 = 0xd5;
    pub const INDUSTRIAL_CAPACITY_DOCKYARD: u32 = 0xd6;
    pub const INDUSTRIAL_CAPACITY_DOCKYARD_POWERED: u32 = 0xd7;
    pub const EQUIPMENT_CONVERSION_SPEED: u32 = 0xdc;
    pub const REFIT_SPEED: u32 = 0x1d5;
}

pub const EFFICIENCY_NOTE: &str = "The native average of the admitted factory caches. Current source parameters below do not identify the causes of all past growth or switches.";
pub const OUTPUT_NOTE: &str = "Parts include factory output, conversion and refit bonuses where applicable. Other / not identified reconciles licence, rounding or earlier retained state with the recorded IC rate.";

pub const FACTORS: &[(&str, &str, &str)] = &[
    ("efficiency", "Stored factory efficiency", "Efficiency"),
    ("start", "Starting efficiency", "Start"),
    ("cap", "Efficiency cap", "Cap"),
    ("gain", "Efficiency growth coefficient", "Gain"),
    ("daily", "Native daily efficiency increase", "Daily"),
    ("retention-0", "Variant switch retention", "Variant"),
    ("retention-1", "Parent switch retention", "Parent"),
    ("retention-2", "Family switch retention", "Family"),
    ("retention-3", "Archetype switch retention", "Archetype"),
    ("output", "Recorded daily production IC", "Output"),
    ("power", "Effective powered-factory fraction", "Power"),
    ("resources", "Resource output factor", "Resources"),
    ("conversion", "Conversion speed parameter", "Conversion"),
    ("refit", "Refit speed parameter", "Refit"),
];

pub const MEASURES: &[(ProducedMeasure, &str, &str)] = &[
    (ProducedMeasure::Total, "Since recording start", "Total"),
    (ProducedMeasure::Day, "Per day", "Day"),
    (ProducedMeasure::Week, "Per week", "Week"),
    (ProducedMeasure::Month, "Per month", "Month"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProducedCount {
    Units,
    #[default]
    Ic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProducedMeasure {
    #[default]
    Total,
    Day,
    Week,
    Month,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProducedUnknown {
    NotRecorded,
    UnitsInexact,
    SpendingUnavailable,
    LostOutput,
    MissedPublication,
    TypeNotRecorded,
    WindowIncomplete,
    ObservationRestarted,
    RocketTableUnavailable,
    RocketInputInexact,
    RocketOwnerUnreadable,
    OutOfRange,
    MissedAtLoad,
}

impl ProducedUnknown {
    pub fn from_total_reason(code: u8) -> Self {
        match code {
            REASON_NOT_RECORDED => Self::NotRecorded,
            REASON_LOST_OUTPUT => Self::LostOutput,
            REASON_MISSED_PUBLICATION => Self::MissedPublication,
            REASON_ROCKET_INPUT_INEXACT => Self::RocketInputInexact,
            REASON_ROCKET_OWNER_UNREADABLE => Self::RocketOwnerUnreadable,
            _ => Self::SpendingUnavailable,
        }
    }

    pub fn reason_text(self) -> &'static str {
        match self {
            Self::NotRecorded => "Production was not recorded for this country then.",
            Self::UnitsInexact => "A production line left a delivery out of its count.",
            Self::SpendingUnavailable => "The factory IC a line applied was not recorded.",
            Self::LostOutput => "A production line went without its final count.",
            Self::MissedPublication => "Production was not read at some hours.",
            Self::TypeNotRecorded => "Designs whose type was not recorded hold output that could be of this type.",
            Self::WindowIncomplete => "The window reaches before this country's recorded production.",
            Self::ObservationRestarted => "Production counting began again inside the window.",
            Self::RocketTableUnavailable => "Rocket site output was not recorded then.",
            Self::RocketInputInexact => "Rocket site output was not counted exactly.",
            Self::RocketOwnerUnreadable => "Rocket site output of an unknown country was recorded.",
            Self::OutOfRange => "The amount is too large to show exactly.",
            Self::MissedAtLoad => "Production in hours the recording missed at a load is not counted, so this is at least the amount.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    Known(i128),
    Unknown(ProducedUnknown),
}

impl Amount {
    pub fn plus(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => a.checked_add(b).map_or(Self::Unknown(ProducedUnknown::OutOfRange), Self::Known),
            (Self::Unknown(reason), _) | (_, Self::Unknown(reason)) => Self::Unknown(reason),
        }
    }

    pub fn minus(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => a.checked_sub(b).map_or(Self::Unknown(ProducedUnknown::OutOfRange), Self::Known),
            (Self::Unknown(reason), _) | (_, Self::Unknown(reason)) => Self::Unknown(reason),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProducedAmount {
    pub value: Option<i64>,
    pub reason: Option<ProducedUnknown>,
}

impl ProducedAmount {
    pub fn at_least(self) -> bool {
        self.value.is_some() && self.reason == Some(ProducedUnknown::MissedAtLoad)
    }

    fn bounded(self, missed: bool) -> Self {
        match (missed, self.value, self.reason) {
            (true, Some(_), None) => Self { reason: Some(ProducedUnknown::MissedAtLoad), ..self },
            _ => self,
        }
    }

    pub fn from_amount(amount: Amount) -> Self {
        match amount {
            Amount::Known(value) => match i64::try_from(value) {
                Ok(v) => Self { value: Some(v), reason: None },
                Err(_) => Self { value: None, reason: Some(ProducedUnknown::OutOfRange) },
            },
            Amount::Unknown(reason) => Self { value: None, reason: Some(reason) },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProducedChoice {
    pub count: ProducedCount,
    pub refits: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesignRow {
    pub purpose: u8,
    pub units: i64,
    pub inexact_rows: i64,
    pub spent: Option<i64>,
    pub spent_reason: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RocketRow {
    pub units: i64,
    pub units_exact: bool,
    pub spent: i64,
}

impl RocketRow {
    pub fn amount(&self, count: ProducedCount) -> Amount {
        match count {
            ProducedCount::Units if !self.units_exact => Amount::Unknown(ProducedUnknown::RocketInputInexact),
            ProducedCount::Units => Amount::Known(i128::from(self.units)),
            ProducedCount::Ic => Amount::Known(i128::from(self.spent)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProductionCoverage {
    pub observation: Option<i32>,
    pub units_unknown_from: Option<i32>,
    pub spending_unknown_from: Option<i32>,
    pub reason: u8,
}

impl ProductionCoverage {
    pub fn unknown(&self, count: ProducedCount, hour: i32) -> Option<ProducedUnknown> {
        let from = match count {
            ProducedCount::Units => self.units_unknown_from,
            ProducedCount::Ic => self.spending_unknown_from,
        }?;
        (from <= hour).then(|| ProducedUnknown::from_total_reason(self.reason))
    }
}

fn covered(rows: &[Option<ProductionCoverage>], count: ProducedCount, hour: i32) -> Option<ProducedUnknown> {
    rows.iter().flatten().find_map(|row| row.unknown(count, hour))
}

pub fn design_amount(country_recorded: bool, lines: Option<ProductionCoverage>, rows: &[DesignRow], hour: i32, choice: ProducedChoice) -> Amount {
    if !country_recorded {
        return Amount::Unknown(ProducedUnknown::NotRecorded);
    }
    if let Some(why) = covered(&[lines], choice.count, hour) {
        return Amount::Unknown(why);
    }
    let mut sum = Amount::Known(0);
    for row in rows.iter().filter(|row| choice.refits || row.purpose != PURPOSE_REFIT) {
        let part = match choice.count {
            ProducedCount::Units => {
                if row.inexact_rows > 0 {
                    Amount::Unknown(ProducedUnknown::UnitsInexact)
                } else {
                    Amount::Known(i128::from(row.units))
                }
            }
            ProducedCount::Ic => match row.spent {
                Some(v) => Amount::Known(i128::from(v)),
                None => Amount::Unknown(ProducedUnknown::from_total_reason(row.spent_reason)),
            },
        };
        sum = sum.plus(part);
    }
    sum
}

pub fn rocket_amount(world_recorded: bool, coverage: [Option<ProductionCoverage>; 2], row: Option<RocketRow>, hour: i32, count: ProducedCount) -> Amount {
    if !world_recorded {
        return Amount::Unknown(ProducedUnknown::RocketTableUnavailable);
    }
    if let Some(why) = covered(&coverage, count, hour) {
        return Amount::Unknown(why);
    }
    row.map_or(Amount::Known(0), |row| row.amount(count))
}

pub fn month_before(hour: i32) -> Option<i32> {
    let elapsed = i64::from(hour) - i64::from(HOUR_EPOCH);
    if elapsed < 0 {
        return None;
    }
    let (days, hour_of_day) = (elapsed / 24, elapsed % 24);
    let (year, mut day) = (days / 365, days % 365);
    let mut month = 0;
    while day >= i64::from(MONTH_LENGTHS[month]) {
        day -= i64::from(MONTH_LENGTHS[month]);
        month += 1;
    }
    let (year, month) = if month == 0 { (year - 1, 11) } else { (year, month - 1) };
    if year < 0 {
        return None;
    }
    let day = day.min(i64::from(MONTH_LENGTHS[month]) - 1);
    let before: i64 = MONTH_LENGTHS[..month].iter().map(|days| i64::from(*days)).sum();
    i32::try_from(i64::from(HOUR_EPOCH) + (year * 365 + before + day) * 24 + hour_of_day).ok()
}

pub fn window_back(measure: ProducedMeasure, hour: i32) -> Option<i32> {
    match measure {
        ProducedMeasure::Total => None,
        ProducedMeasure::Day => hour.checked_sub(24),
        ProducedMeasure::Week => hour.checked_sub(7 * 24),
        ProducedMeasure::Month => month_before(hour),
    }
}

pub type ObservationPair = (Option<i32>, Option<i32>);
pub type Counted = (Amount, ObservationPair);

pub fn difference(at: Counted, before: Option<Counted>) -> Amount {
    match before {
        None => Amount::Unknown(ProducedUnknown::WindowIncomplete),
        Some((_, observation)) if observation != at.1 => Amount::Unknown(ProducedUnknown::ObservationRestarted),
        Some((before, _)) => at.0.minus(before),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProducedDesignSnapshot {
    pub variant: u64,
    pub rocket: bool,
    pub name: Option<String>,
    pub name_reason: Option<String>,
    pub type_name: Option<String>,
    pub type_reason: Option<String>,
    pub type_recorded: bool,
    pub design_rows: Vec<DesignRow>,
    pub rocket_row: Option<RocketRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CountryProducedSnapshot {
    pub hour: i32,
    pub country_name: Option<String>,
    pub country_recorded: bool,
    pub world_rockets: bool,
    pub lines_coverage: Option<ProductionCoverage>,
    pub rocket_coverage: [Option<ProductionCoverage>; 2],
    pub models: BTreeMap<(bool, u64), ProducedDesignSnapshot>,
    pub missed_at_load: bool,
}

impl CountryProducedSnapshot {
    pub fn observation(&self) -> ObservationPair {
        (self.lines_coverage.and_then(|row| row.observation), self.rocket_coverage[1].and_then(|row| row.observation))
    }

    fn coverage(&self, choice: ProducedChoice) -> Counted {
        let lines = design_amount(self.country_recorded, self.lines_coverage, &[], self.hour, choice);
        let rockets = rocket_amount(self.world_rockets, self.rocket_coverage, None, self.hour, choice.count);
        (lines.plus(rockets), self.observation())
    }

    pub fn amount(&self, key: (bool, u64), choice: ProducedChoice) -> Counted {
        let amount = if key.0 {
            let row = self.models.get(&key).and_then(|m| m.rocket_row);
            rocket_amount(self.world_rockets, self.rocket_coverage, row, self.hour, choice.count)
        } else {
            let rows = self.models.get(&key).map_or(&[][..], |m| m.design_rows.as_slice());
            design_amount(self.country_recorded, self.lines_coverage, rows, self.hour, choice)
        };
        (amount, self.observation())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProducedModelEntry {
    pub variant: u64,
    pub rocket: bool,
    pub name: Option<String>,
    pub name_reason: Option<String>,
    pub type_name: Option<String>,
    pub type_reason: Option<String>,
    pub type_recorded: bool,
    pub units: ProducedAmount,
    pub ic: ProducedAmount,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProducedDetailView {
    pub hour: i32,
    pub country_name: Option<String>,
    pub measure: ProducedMeasure,
    pub refits: bool,
    pub from_hour: Option<i32>,
    pub recorded: bool,
    pub observation: Option<i32>,
    pub partial_interval: bool,
    pub ic_total: ProducedAmount,
    pub units_total: ProducedAmount,
    pub models: Vec<ProducedModelEntry>,
}

pub fn evaluate_produced(
    now: &CountryProducedSnapshot,
    before: Option<&CountryProducedSnapshot>,
    measure: ProducedMeasure,
    refits: bool,
    from_hour: Option<i32>,
) -> ProducedDetailView {
    let whole_total = measure == ProducedMeasure::Total && from_hour.is_none();
    let bounded = whole_total && now.missed_at_load;
    let lines_obs = now.observation().0;
    let partial_interval = match (measure, from_hour, lines_obs) {
        (ProducedMeasure::Total, Some(start), Some(obs)) => obs > start,
        (ProducedMeasure::Day | ProducedMeasure::Week | ProducedMeasure::Month, _, Some(obs)) => {
            window_back(measure, now.hour).is_some_and(|back| obs > back)
        }
        _ => false,
    };
    let windowed = |key: (bool, u64), choice: ProducedChoice| -> Amount {
        if whole_total {
            now.amount(key, choice).0
        } else {
            difference(now.amount(key, choice), before.map(|prev| prev.amount(key, choice)))
        }
    };
    let units_choice = ProducedChoice { count: ProducedCount::Units, refits };
    let ic_choice = ProducedChoice { count: ProducedCount::Ic, refits };
    let keys: BTreeSet<(bool, u64)> = now.models.keys().copied().chain(before.into_iter().flat_map(|b| b.models.keys().copied())).collect();
    let mut models = Vec::new();
    let mut ic_sum = Amount::Known(0);
    let mut units_sum = Amount::Known(0);
    for key in keys {
        let units = windowed(key, units_choice);
        let ic = windowed(key, ic_choice);
        ic_sum = ic_sum.plus(ic);
        units_sum = units_sum.plus(units);
        if units == Amount::Known(0) && ic == Amount::Known(0) {
            continue;
        }
        let meta = now.models.get(&key).or_else(|| before.and_then(|b| b.models.get(&key)));
        models.push(ProducedModelEntry {
            variant: key.1,
            rocket: key.0,
            name: meta.and_then(|m| m.name.clone()),
            name_reason: meta.and_then(|m| m.name_reason.clone()),
            type_name: meta.and_then(|m| m.type_name.clone()),
            type_reason: meta.and_then(|m| m.type_reason.clone()),
            type_recorded: meta.is_some_and(|m| m.type_recorded),
            units: ProducedAmount::from_amount(units).bounded(bounded),
            ic: ProducedAmount::from_amount(ic).bounded(bounded),
        });
    }
    let total = |sum: Amount, choice| {
        let coverage = now.coverage(choice);
        let base = if whole_total {
            coverage.0
        } else {
            difference(coverage, before.map(|prev| prev.coverage(choice)))
        };
        ProducedAmount::from_amount(sum.plus(base)).bounded(bounded)
    };
    ProducedDetailView {
        hour: now.hour,
        country_name: now.country_name.clone(),
        measure,
        refits,
        from_hour,
        recorded: now.country_recorded,
        observation: from_hour.or(lines_obs),
        partial_interval,
        ic_total: total(ic_sum, ic_choice),
        units_total: total(units_sum, units_choice),
        models,
    }
}

pub fn sort_produced_models(models: &mut [ProducedModelEntry], count: ProducedCount) {
    models.sort_by(|a, b| {
        let amt = |entry: &ProducedModelEntry| match count {
            ProducedCount::Ic => entry.ic.value,
            ProducedCount::Units => entry.units.value,
        };
        match (amt(a), amt(b)) {
            (Some(av), Some(bv)) => bv.cmp(&av),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.rocket.cmp(&b.rocket))
        .then_with(|| a.variant.cmp(&b.variant))
    });
}

pub fn encode_design_rows(rows: &[DesignRow]) -> String {
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        let spent = row.spent.map_or_else(String::new, |v| v.to_string());
        out.push_str(&format!("{}:{}:{}:{}:{}", row.purpose, row.units, row.inexact_rows, spent, row.spent_reason));
    }
    out
}

pub fn decode_design_rows(text: &str) -> Result<Vec<DesignRow>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in text.split(';') {
        let parts: Vec<&str> = entry.split(':').collect();
        if parts.len() != 5 {
            return Err("Malformed produced design row payload".to_owned());
        }
        let purpose = parts[0].parse::<u8>().map_err(|_| "Malformed design row purpose".to_owned())?;
        let units = parts[1].parse::<i64>().map_err(|_| "Malformed design row units".to_owned())?;
        let inexact_rows = parts[2].parse::<i64>().map_err(|_| "Malformed design row inexact count".to_owned())?;
        let spent = if parts[3].is_empty() {
            None
        } else {
            Some(parts[3].parse::<i64>().map_err(|_| "Malformed design row spent".to_owned())?)
        };
        let spent_reason = parts[4].parse::<u8>().map_err(|_| "Malformed design row spent reason".to_owned())?;
        out.push(DesignRow { purpose, units, inexact_rows, spent, spent_reason });
    }
    Ok(out)
}

pub fn encode_rocket_row(row: RocketRow) -> String {
    format!("{}:{}:{}", row.units, u8::from(row.units_exact), row.spent)
}

pub fn decode_rocket_row(text: &str) -> Result<RocketRow, String> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 3 {
        return Err("Malformed rocket output payload".to_owned());
    }
    let units = parts[0].parse::<i64>().map_err(|_| "Malformed rocket units".to_owned())?;
    let units_exact = parts[1].parse::<u8>().map_err(|_| "Malformed rocket exact flag".to_owned())? != 0;
    let spent = parts[2].parse::<i64>().map_err(|_| "Malformed rocket spent".to_owned())?;
    Ok(RocketRow { units, units_exact, spent })
}

fn grouped_int(abs: u128) -> String {
    let raw = abs.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (idx, ch) in raw.chars().enumerate() {
        let left = raw.len() - idx;
        if idx > 0 && left.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn format_units(value: i64) -> String {
    let sign = if value < 0 { "-" } else { "" };
    format!("{sign}{}", grouped_int(value.unsigned_abs() as u128))
}

pub fn format_ic_fixed5(raw: i64) -> String {
    let sign = if raw < 0 { "-" } else { "" };
    let abs = raw.unsigned_abs() as u128;
    let whole = abs / 100_000;
    let frac = abs % 100_000;
    if frac == 0 {
        return format!("{sign}{}", grouped_int(whole));
    }
    let frac_str = format!("{frac:05}");
    let trimmed = frac_str.trim_end_matches('0');
    format!("{sign}{}.{trimmed}", grouped_int(whole))
}

pub fn format_fixed5_exact(raw: i128, decimals: u8, unit: &str) -> String {
    let sign = if raw < 0 { "-" } else { "" };
    let abs = raw.unsigned_abs();
    let scale = 10_u128.pow(u32::from(decimals));
    let whole = abs / scale;
    let body = if decimals == 0 {
        format!("{sign}{}", grouped_int(whole))
    } else {
        let frac = abs % scale;
        let width = usize::from(decimals);
        format!("{sign}{}.{frac:0width$}", grouped_int(whole))
    };
    if unit.is_empty() { body } else { format!("{body} {unit}") }
}

pub fn q15_to_fixed5(value: i64) -> i64 {
    let whole = i64::from((value >> 15) as i32);
    if whole > 0x36f9_bfb1 {
        return 0x53e2_d61f_d320;
    }
    if whole < -0x36f9_bfb1 {
        return -0x53e2_d61f_d321;
    }
    let fraction = value.wrapping_sub(whole << 15);
    let rounded = ((fraction.wrapping_mul(0xc350_0000) >> 15) + 0x4000) >> 15;
    i64::from(rounded as i32).wrapping_add(whole.wrapping_mul(100_000))
}

pub fn fixed5_to_q15(value: i64) -> i64 {
    let whole = value / 100_000;
    let rest = value - whole * 100_000;
    ((rest << 30) / 3_276_800_000).wrapping_add(whole << 15)
}

pub fn percent_scale(value: i64) -> i64 {
    value.wrapping_mul(100)
}

pub fn scale_multiply(a: i64, b: i64, denominator: i64) -> Option<i64> {
    a.wrapping_mul(b).checked_div(denominator)
}

pub fn factory_gain(current: i64, cap: i64, gain: i64, balance: i64) -> Option<i64> {
    if balance <= 0 || current == 0 {
        return Some(0);
    }
    let numerator = ((cap.wrapping_mul(cap) >> 15).wrapping_mul(gain)) >> 15;
    let denominator = ((current.wrapping_mul(0x1388_0000) >> 15).wrapping_mul(balance)) >> 15;
    numerator.wrapping_shl(15).checked_div(denominator)
}

pub fn daily_gain(
    factory_efficiencies: &[i64],
    active_factories: i32,
    max_factories: i32,
    start: i64,
    cap: i64,
    gain: i64,
    balance: i64,
) -> Option<i64> {
    let count = active_factories.min(max_factories).max(0) as usize;
    if factory_efficiencies.len() < count || (count > 0 && start > cap) {
        return None;
    }
    let mut sum = 0_i64;
    for &current in &factory_efficiencies[..count] {
        let next = current.wrapping_add(factory_gain(current, cap, gain, balance)?);
        let next = next.clamp(start, cap);
        sum = sum.wrapping_add(next.wrapping_sub(current));
    }
    if active_factories == 0 {
        Some(0)
    } else {
        sum.wrapping_shl(15).checked_div(i64::from(active_factories).wrapping_shl(15))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModifierNode {
    pub children: u32,
    pub value: i64,
    pub name: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModifierTree {
    pub key: u32,
    pub nodes: Vec<ModifierNode>,
    pub failure: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CountryModifiersInput {
    pub power_raw: i64,
    pub base_start: i32,
    pub base_cap: i32,
    pub gain_raw: i64,
    pub balance_raw: i64,
    pub factory_speed: [i64; 4],
    pub retention: [i64; 4],
    pub conversion_raw: i64,
    pub trees: Vec<ModifierTree>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineModifiersInput {
    pub organisation: u64,
    pub resource_penalty_raw: i64,
    pub organisation_dirty: bool,
    pub licensed: bool,
    pub conversion_output: bool,
    pub refit_output: bool,
    pub naval_efficiency: bool,
    pub naval_output: bool,
    pub bonuses: [i64; 7],
    pub factory_efficiencies: Vec<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineRunInput {
    pub active_factories: i32,
    pub max_factories: i32,
    pub efficiency_raw: i64,
    pub speed_raw: i64,
    pub mio: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineBreakdownInputs {
    pub line_name: Option<String>,
    pub line_name_reason: Option<String>,
    pub country_tag: String,
    pub handle: u64,
    pub hour: i32,
    pub run: LineRunInput,
    pub organisation: Option<String>,
    pub line_modifiers: Result<LineModifiersInput, String>,
    pub country_modifiers: Result<CountryModifiersInput, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionModifierPart {
    pub id: String,
    pub label: Option<String>,
    pub raw: i128,
    pub unknown: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionModifierGroup {
    pub id: String,
    pub label: String,
    pub total_raw: Option<i64>,
    pub decimals: u8,
    pub unit: String,
    pub parts: Vec<ProductionModifierPart>,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionLineBreakdown {
    pub line_name: Option<String>,
    pub line_name_reason: Option<String>,
    pub country_tag: String,
    pub handle: u64,
    pub hour: i32,
    pub selected: String,
    pub group: Option<ProductionModifierGroup>,
    pub missing: Option<String>,
    pub warnings: Vec<String>,
}

fn find_tree(country: &CountryModifiersInput, key: u32) -> Option<&ModifierTree> {
    country
        .trees
        .binary_search_by_key(&key, |tree| tree.key)
        .ok()
        .map(|idx| &country.trees[idx])
        .or_else(|| country.trees.iter().find(|tree| tree.key == key))
}

fn tree_value(country: &CountryModifiersInput, key: u32) -> Option<i64> {
    let tree = find_tree(country, key)?;
    tree.failure.is_empty().then(|| tree.nodes.first().map(|node| node.value)).flatten()
}

pub fn blended_factory_speed(country: &CountryModifiersInput, power_modifier: i64, naval: bool) -> Option<i64> {
    let power = scale_multiply(power_modifier.wrapping_add(100_000), country.power_raw, 100_000)?.max(0);
    let [unpowered, powered] = if naval {
        [country.factory_speed[2], country.factory_speed[3]]
    } else {
        [country.factory_speed[0], country.factory_speed[1]]
    };
    Some(unpowered.wrapping_add(scale_multiply(power, powered.wrapping_sub(unpowered), 100_000)?))
}

pub fn factory_output(country: &CountryModifiersInput, naval: bool) -> Option<i64> {
    use modifier_keys as keys;
    let power_modifier = tree_value(country, keys::OUT_OF_POWER_IMPACT_FACTOR)?;
    let base = blended_factory_speed(country, power_modifier, naval)?;
    let (output, powered) = if naval {
        (keys::INDUSTRIAL_CAPACITY_DOCKYARD, keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED)
    } else {
        (keys::INDUSTRIAL_CAPACITY_FACTORY, keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED)
    };
    let modifier = tree_value(country, output)?;
    let mut total = base.wrapping_add(scale_multiply(base, modifier, 100_000)?);
    if country.power_raw > 99_999 {
        total = total.wrapping_add(scale_multiply(base, tree_value(country, powered)?, 100_000)?);
    } else if modifier > 0 {
        let power = scale_multiply(power_modifier.wrapping_add(100_000), country.power_raw, 100_000)?.max(0);
        let adjustment = scale_multiply(100_000_i64.wrapping_sub(power), modifier.wrapping_neg(), 100_000)?;
        total = total.wrapping_add(scale_multiply(base, adjustment, 100_000)?);
    }
    Some(total)
}

pub fn output_base(country: &CountryModifiersInput, line: &LineModifiersInput, run: &LineRunInput) -> Option<i64> {
    let base = blended_factory_speed(country, tree_value(country, modifier_keys::OUT_OF_POWER_IMPACT_FACTOR)?, line.naval_output)?;
    let speed = scale_multiply(i64::from(run.active_factories).wrapping_mul(100_000), base, 100_000)?;
    let speed = scale_multiply(speed, line.resource_penalty_raw.wrapping_add(100_000), 100_000)?;
    let efficiency = scale_multiply(q15_to_fixed5(run.efficiency_raw), 1_000, 100_000)?;
    scale_multiply(speed, efficiency, 100_000)
}

pub fn source_display_text(bytes: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "production modifier source is not UTF-8".to_owned())?;
    let mut clean = String::with_capacity(text.len());
    let mut at = 0;
    let after = |from: usize, count: usize| {
        text[from..]
            .char_indices()
            .nth(count)
            .map_or(text.len(), |(offset, _)| from + offset)
    };
    while let Some(ch) = text[at..].chars().next() {
        let body = at + ch.len_utf8();
        match ch {
            '\u{11}' => {
                at = text[body..].chars().next().map_or(body, |code| body + code.len_utf8());
            }
            '\u{12}' => {
                at = after(body, 3);
            }
            '\u{13}' => {
                let mut next = text.len();
                let mut count = 0;
                for (offset, name) in text[body..].char_indices() {
                    if !(name.is_ascii_alphanumeric() || name == '_' || name == '|') {
                        next = body + offset + name.len_utf8();
                        break;
                    }
                    count += 1;
                    if count == 128 {
                        next = body + offset + 1;
                        break;
                    }
                }
                at = next;
            }
            '\u{14}' => return Err("holds control 0x14, which plain text cannot show".to_owned()),
            '\u{1a}' => return Err("holds control 0x1A, which plain text cannot show".to_owned()),
            '§' => {
                at = text[body..].chars().next().map_or(body, |code| body + code.len_utf8());
            }
            _ => {
                clean.push(ch);
                at = body;
            }
        }
    }
    let trimmed = clean.trim().to_owned();
    if trimmed.is_empty() || trimmed.contains('$') || trimmed.contains('[') {
        Err("Native source label is empty or needs scripted expansion".to_owned())
    } else {
        Ok(trimmed)
    }
}

fn part(id: impl Into<String>, label: impl Into<String>, raw: i64) -> ProductionModifierPart {
    ProductionModifierPart { id: id.into(), label: Some(label.into()), raw: i128::from(raw), unknown: None }
}

pub fn reconcile_residual(parts: &mut Vec<ProductionModifierPart>, total: i64, reason: &str) {
    let sum: i128 = parts.iter().map(|part| part.raw).sum();
    let value = i128::from(total) - sum;
    if value != 0 {
        parts.push(ProductionModifierPart { id: "other".to_owned(), label: None, raw: value, unknown: Some(reason.to_owned()) });
    }
}

fn factor_label(id: &str) -> &'static str {
    FACTORS.iter().find(|(factor, _, _)| *factor == id).map_or("Production factor", |(_, label, _)| *label)
}

fn build_group(id: &str, total: Option<i64>, mut parts: Vec<ProductionModifierPart>, unit: &str, note: &str) -> ProductionModifierGroup {
    if let Some(total) = total {
        reconcile_residual(&mut parts, total, "Native clamp, rounding, retained state or an unidentified contribution");
    }
    ProductionModifierGroup {
        id: id.to_owned(),
        label: factor_label(id).to_owned(),
        total_raw: total,
        decimals: 5,
        unit: unit.to_owned(),
        parts,
        note: note.to_owned(),
    }
}

fn subtree_end(nodes: &[ModifierNode], start: usize) -> usize {
    let mut pending = 1_usize;
    let mut end = start;
    while pending != 0 && end < nodes.len() {
        pending = pending - 1 + nodes[end].children as usize;
        end += 1;
    }
    end
}

fn tree_sources(
    country: &CountryModifiersInput,
    key: u32,
    depth: i32,
    scale: impl Fn(i64) -> i64,
    warnings: &mut BTreeSet<String>,
) -> Vec<ProductionModifierPart> {
    let Some(tree) = find_tree(country, key) else {
        warnings.insert(format!("Modifier key {key:#x} was not recorded"));
        return Vec::new();
    };
    if !tree.failure.is_empty() {
        warnings.insert(format!("Modifier key {key:#x}: {}", String::from_utf8_lossy(&tree.failure)));
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut occurrences = BTreeMap::<Vec<u8>, usize>::new();
    let mut pending = vec![(0_usize, depth)];
    while let Some((index, depth)) = pending.pop() {
        let Some(node) = tree.nodes.get(index) else { continue };
        if depth == 0 || node.children == 0 {
            let occurrence = occurrences.entry(node.name.clone()).or_default();
            *occurrence += 1;
            let occurrence = *occurrence;
            if node.value == 0 {
                continue;
            }
            let (label, unknown) = match source_display_text(&node.name) {
                Ok(label) => (Some(label), None),
                Err(reason) => (None, Some(reason)),
            };
            if let Some(reason) = &unknown {
                warnings.insert(format!("Modifier key {key:#x}, source {index}: {reason}"));
            }
            let identity = std::str::from_utf8(&node.name)
                .map(|name| format!("text:{name}"))
                .unwrap_or_else(|_| format!("bytes:{:?}", node.name));
            result.push(ProductionModifierPart {
                id: format!("{key:x}/{identity}#{occurrence}"),
                label,
                raw: i128::from(scale(node.value)),
                unknown,
            });
        } else {
            let mut children = Vec::with_capacity(node.children as usize);
            let mut child = index + 1;
            for _ in 0..node.children {
                children.push((child, depth.wrapping_sub(1)));
                child = subtree_end(&tree.nodes, child);
            }
            pending.extend(children.into_iter().rev());
        }
    }
    result
}

pub fn witnessed_group(run: &LineRunInput, id: &str, reason: &str) -> Option<ProductionModifierGroup> {
    let (total, unit, note) = match id {
        "efficiency" => (q15_to_fixed5(run.efficiency_raw), "%", EFFICIENCY_NOTE),
        "output" => (run.speed_raw, "IC", OUTPUT_NOTE),
        _ => return None,
    };
    let mut parts = Vec::new();
    reconcile_residual(&mut parts, total, reason);
    Some(build_group(id, Some(total), parts, unit, note))
}

pub fn project_factor_group(
    country: &CountryModifiersInput,
    line: &LineModifiersInput,
    run: &LineRunInput,
    organisation: Option<&str>,
    selected: &str,
) -> (Option<ProductionModifierGroup>, Vec<String>) {
    use modifier_keys as keys;
    let mut warnings = BTreeSet::new();
    let mio_part = |raw: i64| ProductionModifierPart {
        id: format!("mio/{}", line.organisation),
        label: if line.organisation == 0 {
            Some("No organisation".to_owned())
        } else {
            organisation.map(str::to_owned)
        },
        raw: i128::from(raw),
        unknown: (line.organisation != 0 && organisation.is_none()).then(|| "Recorded content does not name this organisation".to_owned()),
    };
    if line.organisation != 0 && organisation.is_none() {
        warnings.insert(format!("Organisation {} has no recorded content name", line.organisation));
    }
    if line.organisation_dirty {
        warnings.insert("Organisation bonuses were pending refresh at this read; retained values are shown".to_owned());
    }
    if line.licensed && selected == "output" {
        warnings.insert("Licence output source attribution lacks exporter-specific accumulator, year and faction operands; its exact difference is Other / not identified".to_owned());
    }
    if run.max_factories < 0 {
        warnings.insert("Native maximum factory count is negative".to_owned());
    }

    let start = if line.naval_efficiency {
        Some(10_000_000)
    } else {
        tree_value(country, keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR)
            .map(|v| percent_scale(v).wrapping_add(i64::from(country.base_start).wrapping_mul(100_000)))
    };
    let cap = if line.naval_efficiency {
        Some(10_000_000)
    } else {
        tree_value(country, keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR)
            .map(|v| percent_scale(v).wrapping_add(i64::from(country.base_cap).wrapping_mul(100_000)).wrapping_add(percent_scale(line.bonuses[2])).max(0))
    };
    let gain = tree_value(country, keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR).map(|country_gain| {
        fixed5_to_q15(country.gain_raw)
            .wrapping_add(fixed5_to_q15(country_gain))
            .wrapping_add(fixed5_to_q15(line.resource_penalty_raw))
            .wrapping_add(fixed5_to_q15(line.bonuses[3]))
    });

    let group = match selected {
        "efficiency" => {
            let mut current_parts = Vec::new();
            if let Some(start) = start {
                current_parts.push(part("start", "Current starting-efficiency parameter", start));
            }
            let current = q15_to_fixed5(run.efficiency_raw);
            reconcile_residual(&mut current_parts, current, "Historical growth, switching retention and factory assignments are not individually recorded");
            if current_parts.iter().all(|part| part.id != "other") {
                current_parts.push(ProductionModifierPart {
                    id: "other".to_owned(),
                    label: None,
                    raw: 0,
                    unknown: Some("Historical growth and switching may cancel; individual causes are not recorded".to_owned()),
                });
            }
            Some(build_group("efficiency", Some(current), current_parts, "%", EFFICIENCY_NOTE))
        }
        "start" => {
            let parts = if line.naval_efficiency {
                vec![part("naval", "Native naval efficiency", 10_000_000)]
            } else {
                let mut parts = vec![part("base", "Base starting efficiency", i64::from(country.base_start).wrapping_mul(100_000))];
                parts.extend(tree_sources(country, keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR, -1, percent_scale, &mut warnings));
                parts
            };
            Some(build_group("start", start, parts, "%", "Applied to new factory caches; a current parameter, not the line's original value."))
        }
        "cap" => {
            let parts = if line.naval_efficiency {
                vec![part("naval", "Native naval efficiency", 10_000_000)]
            } else {
                let mut parts = vec![part("base", "Base efficiency cap", i64::from(country.base_cap).wrapping_mul(100_000))];
                parts.extend(tree_sources(country, keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR, -1, percent_scale, &mut warnings));
                parts.push(mio_part(percent_scale(line.bonuses[2])));
                parts
            };
            Some(build_group("cap", cap, parts, "%", "The native cap clamps the sum at zero; naval types use the native fixed cap."))
        }
        "gain" => {
            let mut parts = vec![part("base", "Base efficiency gain", percent_scale(q15_to_fixed5(fixed5_to_q15(country.gain_raw))))];
            parts.extend(tree_sources(
                country,
                keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR,
                -1,
                |v| percent_scale(q15_to_fixed5(fixed5_to_q15(v))),
                &mut warnings,
            ));
            parts.push(part("resources", "Resource penalty", percent_scale(q15_to_fixed5(fixed5_to_q15(line.resource_penalty_raw)))));
            parts.push(mio_part(percent_scale(q15_to_fixed5(fixed5_to_q15(line.bonuses[3])))));
            Some(build_group(
                "gain",
                gain.map(|v| percent_scale(q15_to_fixed5(v))),
                parts,
                "%",
                "Growth also depends on each admitted factory's current efficiency, cap and the recorded balance factor; it is not an additive increase in the displayed efficiency.",
            ))
        }
        "daily" => {
            let bounds = start.zip(cap).map(|(start, cap)| (fixed5_to_q15(start), fixed5_to_q15(cap)));
            let daily = bounds
                .zip(gain)
                .and_then(|((start, cap), gain)| {
                    daily_gain(
                        &line.factory_efficiencies,
                        run.active_factories,
                        run.max_factories,
                        start,
                        cap,
                        gain,
                        fixed5_to_q15(country.balance_raw),
                    )
                })
                .map(q15_to_fixed5);
            let parts = daily.map(|v| vec![part("native", "Per-factory growth and clamp", v)]).unwrap_or_default();
            let note = if daily.is_none() && bounds.is_some_and(|(start, cap)| start > cap) {
                let reason = "Daily gain is unavailable because starting efficiency exceeds the cap.";
                warnings.insert(reason.to_owned());
                reason
            } else {
                "Per-factory tooltip calculation; summed admitted gains are divided by the active factory count."
            };
            Some(build_group("daily", daily, parts, "%", note))
        }
        "retention-0" | "retention-1" | "retention-2" | "retention-3" => {
            let index = match selected {
                "retention-0" => 0,
                "retention-1" => 1,
                "retention-2" => 2,
                _ => 3,
            };
            let base = country.retention[index];
            let retained = tree_value(country, keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR)
                .and_then(|m| scale_multiply(100_000_i64.wrapping_sub(m).max(0), 100_000_i64.wrapping_sub(base), 100_000))
                .map(|loss| percent_scale(100_000_i64.wrapping_sub(loss)));
            let mut parts = vec![part("base", "Base switch retention", percent_scale(base))];
            parts.extend(tree_sources(
                country,
                keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR,
                -1,
                |m| scale_multiply(m, 100_000_i64.wrapping_sub(base), 1_000).unwrap_or(0),
                &mut warnings,
            ));
            Some(build_group(
                selected,
                retained,
                parts,
                "%",
                "Current native switch parameter. Actual switch family, module compatibility and intermediate switches are not inferred from daily reads.",
            ))
        }
        "output" => {
            let base = output_base(country, line, run);
            let mut parts = base
                .map(|v| vec![part("base", "Factories × powered IC × resources × stored efficiency", v)])
                .unwrap_or_default();
            if let Some(base) = base {
                let (key, powered_key) = if line.naval_output {
                    (keys::INDUSTRIAL_CAPACITY_DOCKYARD, keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED)
                } else {
                    (keys::INDUSTRIAL_CAPACITY_FACTORY, keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED)
                };
                parts.extend(tree_sources(country, key, 1, |m| scale_multiply(base, m, 100_000).unwrap_or(0), &mut warnings));
                if country.power_raw > 99_999 {
                    parts.extend(tree_sources(country, powered_key, 1, |m| scale_multiply(base, m, 100_000).unwrap_or(0), &mut warnings));
                } else if let Some(modifier) = tree_value(country, key).filter(|v| *v > 0)
                    && let Some(power) = tree_value(country, keys::OUT_OF_POWER_IMPACT_FACTOR)
                        .and_then(|m| scale_multiply(m.wrapping_add(100_000), country.power_raw, 100_000))
                        .map(|v| v.max(0))
                {
                    let adjustment = scale_multiply(100_000_i64.wrapping_sub(power), modifier.wrapping_neg(), 100_000)
                        .and_then(|v| scale_multiply(base, v, 100_000));
                    if let Some(value) = adjustment {
                        parts.push(part("power-adjustment", "Native partial-power output adjustment", value));
                    }
                }
                parts.push(mio_part(scale_multiply(base, line.bonuses[1], 100_000).unwrap_or(0)));
                if line.refit_output {
                    parts.extend(tree_sources(country, keys::REFIT_SPEED, 1, |m| scale_multiply(base, m, 100_000).unwrap_or(0), &mut warnings));
                }
                if line.conversion_output {
                    parts.push(part("conversion-base", "Base conversion bonus", scale_multiply(base, country.conversion_raw, 100_000).unwrap_or(0)));
                    parts.extend(tree_sources(country, keys::EQUIPMENT_CONVERSION_SPEED, 1, |m| scale_multiply(base, m, 100_000).unwrap_or(0), &mut warnings));
                    let mut conv_mio = mio_part(scale_multiply(base, line.bonuses[6], 100_000).unwrap_or(0));
                    conv_mio.id.push_str("/conversion");
                    parts.push(conv_mio);
                }
            }
            reconcile_residual(&mut parts, run.speed_raw, "Licence, native clamp/rounding or retained speed not identified by the supplying operands");
            if line.licensed && parts.iter().all(|part| part.id != "other") {
                parts.push(ProductionModifierPart {
                    id: "other".to_owned(),
                    label: None,
                    raw: 0,
                    unknown: Some("Licence contributor operands were not recorded, even though the net residual is zero".to_owned()),
                });
            }
            Some(build_group("output", Some(run.speed_raw), parts, "IC", OUTPUT_NOTE))
        }
        "power" => {
            let mut parts = vec![part("base", "Stored powered-factory fraction", percent_scale(country.power_raw))];
            parts.extend(tree_sources(
                country,
                keys::OUT_OF_POWER_IMPACT_FACTOR,
                -1,
                |m| scale_multiply(country.power_raw, m, 1_000).unwrap_or(0),
                &mut warnings,
            ));
            let power = tree_value(country, keys::OUT_OF_POWER_IMPACT_FACTOR)
                .and_then(|m| scale_multiply(m.wrapping_add(100_000), country.power_raw, 1_000))
                .map(|v| v.max(0));
            Some(build_group("power", power, parts, "%", "Native powered-factory bonus and zero clamp; this factor changes the military or naval base IC rate."))
        }
        "resources" => Some(build_group(
            "resources",
            Some(percent_scale(100_000_i64.wrapping_add(line.resource_penalty_raw))),
            vec![part("base", "Base output factor", 10_000_000), part("resources", "Stored resource penalty", percent_scale(line.resource_penalty_raw))],
            "%",
            "Line-local retained resource factor; also participates in the native efficiency growth coefficient.",
        )),
        "conversion" => {
            let conversion = tree_value(country, keys::EQUIPMENT_CONVERSION_SPEED)
                .map(|v| percent_scale(country.conversion_raw.wrapping_add(v).wrapping_add(line.bonuses[6])));
            let mut parts = vec![part("base", "Base conversion bonus", percent_scale(country.conversion_raw))];
            parts.extend(tree_sources(country, keys::EQUIPMENT_CONVERSION_SPEED, 1, percent_scale, &mut warnings));
            parts.push(mio_part(percent_scale(line.bonuses[6])));
            Some(build_group(
                "conversion",
                conversion,
                parts,
                "%",
                "Current conversion speed bonus. The output breakdown applies it only to equipment eligible for conversion under the recorded DLC settings.",
            ))
        }
        "refit" => {
            let refit = tree_value(country, keys::REFIT_SPEED).map(percent_scale);
            let parts = tree_sources(country, keys::REFIT_SPEED, 1, percent_scale, &mut warnings);
            Some(build_group("refit", refit, parts, "%", "Current refit speed bonus. The output breakdown applies it only to eligible refit lines."))
        }
        _ => None,
    };
    (group, warnings.into_iter().collect())
}

pub fn evaluate_line_breakdown(inputs: &LineBreakdownInputs, selected: &str) -> ProductionLineBreakdown {
    let valid = FACTORS.iter().any(|(id, _, _)| *id == selected);
    if !valid {
        return ProductionLineBreakdown {
            line_name: inputs.line_name.clone(),
            line_name_reason: inputs.line_name_reason.clone(),
            country_tag: inputs.country_tag.clone(),
            handle: inputs.handle,
            hour: inputs.hour,
            selected: selected.to_owned(),
            group: None,
            missing: Some(format!("Unknown production factor “{selected}”.")),
            warnings: Vec::new(),
        };
    }
    let mut warnings = BTreeSet::new();
    let (group, missing) = match (&inputs.line_modifiers, &inputs.country_modifiers) {
        (Ok(line), Ok(country)) => {
            let (group, warns) = project_factor_group(country, line, &inputs.run, inputs.organisation.as_deref(), selected);
            warnings.extend(warns);
            (group, None)
        }
        (Err(reason), _) | (Ok(_), Err(reason)) => {
            let kept = witnessed_group(&inputs.run, selected, reason);
            if kept.is_some() {
                warnings.insert(reason.clone());
                (kept, None)
            } else {
                (None, Some(reason.clone()))
            }
        }
    };
    ProductionLineBreakdown {
        line_name: inputs.line_name.clone(),
        line_name_reason: inputs.line_name_reason.clone(),
        country_tag: inputs.country_tag.clone(),
        handle: inputs.handle,
        hour: inputs.hour,
        selected: selected.to_owned(),
        group,
        missing,
        warnings: warnings.into_iter().collect(),
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[usize::from(b >> 4)] as char);
        out.push(HEX[usize::from(b & 0x0f)] as char);
    }
    out
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err("Odd hex length in modifier payload".to_owned());
    }
    let nib = |b: u8| -> Result<u8, String> {
        match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            b'A'..=b'F' => Ok(b - b'A' + 10),
            _ => Err("Invalid hex byte in modifier payload".to_owned()),
        }
    };
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        out.push((nib(pair[0])? << 4) | nib(pair[1])?);
    }
    Ok(out)
}

pub fn encode_country_modifiers(input: &CountryModifiersInput) -> String {
    let mut out = format!(
        "{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
        input.power_raw,
        input.base_start,
        input.base_cap,
        input.gain_raw,
        input.balance_raw,
        input.factory_speed[0],
        input.factory_speed[1],
        input.factory_speed[2],
        input.factory_speed[3],
        input.retention[0],
        input.retention[1],
        input.retention[2],
        input.retention[3],
        input.conversion_raw,
    );
    out.push('|');
    for (ti, tree) in input.trees.iter().enumerate() {
        if ti > 0 {
            out.push(';');
        }
        out.push_str(&format!("{}:{}:", tree.key, hex_encode(&tree.failure)));
        for (ni, node) in tree.nodes.iter().enumerate() {
            if ni > 0 {
                out.push('/');
            }
            out.push_str(&format!("{},{},{}", node.children, node.value, hex_encode(&node.name)));
        }
    }
    out
}

pub fn decode_country_modifiers(text: &str) -> Result<CountryModifiersInput, String> {
    let (head, trees_str) = text.split_once('|').ok_or_else(|| "Malformed country modifiers payload".to_owned())?;
    let fields: Vec<&str> = head.split(',').collect();
    if fields.len() != 14 {
        return Err("Malformed country modifiers header".to_owned());
    }
    let i64_at = |i: usize| fields[i].parse::<i64>().map_err(|_| "Malformed country modifier i64".to_owned());
    let i32_at = |i: usize| fields[i].parse::<i32>().map_err(|_| "Malformed country modifier i32".to_owned());
    let mut trees = Vec::new();
    if !trees_str.is_empty() {
        for raw_tree in trees_str.split(';') {
            let parts: Vec<&str> = raw_tree.split(':').collect();
            if parts.len() != 3 {
                return Err("Malformed modifier tree entry".to_owned());
            }
            let key = parts[0].parse::<u32>().map_err(|_| "Malformed modifier tree key".to_owned())?;
            let failure = hex_decode(parts[1])?;
            let mut nodes = Vec::new();
            if !parts[2].is_empty() {
                for raw_node in parts[2].split('/') {
                    let nf: Vec<&str> = raw_node.split(',').collect();
                    if nf.len() != 3 {
                        return Err("Malformed modifier node entry".to_owned());
                    }
                    let children = nf[0].parse::<u32>().map_err(|_| "Malformed modifier node children".to_owned())?;
                    let value = nf[1].parse::<i64>().map_err(|_| "Malformed modifier node value".to_owned())?;
                    let name = hex_decode(nf[2])?;
                    nodes.push(ModifierNode { children, value, name });
                }
            }
            trees.push(ModifierTree { key, nodes, failure });
        }
    }
    Ok(CountryModifiersInput {
        power_raw: i64_at(0)?,
        base_start: i32_at(1)?,
        base_cap: i32_at(2)?,
        gain_raw: i64_at(3)?,
        balance_raw: i64_at(4)?,
        factory_speed: [i64_at(5)?, i64_at(6)?, i64_at(7)?, i64_at(8)?],
        retention: [i64_at(9)?, i64_at(10)?, i64_at(11)?, i64_at(12)?],
        conversion_raw: i64_at(13)?,
        trees,
    })
}

pub fn encode_line_modifiers(run: &LineRunInput, mods: Option<&LineModifiersInput>) -> String {
    let mut out = format!("{},{},{},{},{}", run.active_factories, run.max_factories, run.efficiency_raw, run.speed_raw, run.mio);
    let Some(m) = mods else {
        out.push('|');
        return out;
    };
    let flags = u8::from(m.organisation_dirty)
        | (u8::from(m.licensed) << 1)
        | (u8::from(m.conversion_output) << 2)
        | (u8::from(m.refit_output) << 3)
        | (u8::from(m.naval_efficiency) << 4)
        | (u8::from(m.naval_output) << 5);
    out.push_str(&format!(
        "|{},{},{},{},{},{},{},{},{},{}|",
        m.organisation,
        m.resource_penalty_raw,
        flags,
        m.bonuses[0],
        m.bonuses[1],
        m.bonuses[2],
        m.bonuses[3],
        m.bonuses[4],
        m.bonuses[5],
        m.bonuses[6],
    ));
    for (i, eff) in m.factory_efficiencies.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&eff.to_string());
    }
    out
}

pub fn decode_line_modifiers(text: &str) -> Result<(LineRunInput, Option<LineModifiersInput>), String> {
    let mut sections = text.split('|');
    let run_str = sections.next().ok_or_else(|| "Malformed line breakdown payload".to_owned())?;
    let rf: Vec<&str> = run_str.split(',').collect();
    if rf.len() != 5 {
        return Err("Malformed line run header".to_owned());
    }
    let run = LineRunInput {
        active_factories: rf[0].parse::<i32>().map_err(|_| "Malformed active factories".to_owned())?,
        max_factories: rf[1].parse::<i32>().map_err(|_| "Malformed max factories".to_owned())?,
        efficiency_raw: rf[2].parse::<i64>().map_err(|_| "Malformed efficiency raw".to_owned())?,
        speed_raw: rf[3].parse::<i64>().map_err(|_| "Malformed speed raw".to_owned())?,
        mio: rf[4].parse::<u64>().map_err(|_| "Malformed mio id".to_owned())?,
    };
    let Some(mod_str) = sections.next() else {
        return Err("Missing line modifiers section".to_owned());
    };
    if mod_str.is_empty() {
        return Ok((run, None));
    }
    let mf: Vec<&str> = mod_str.split(',').collect();
    if mf.len() != 10 {
        return Err("Malformed line modifiers header".to_owned());
    }
    let flags = mf[2].parse::<u8>().map_err(|_| "Malformed line flags".to_owned())?;
    let mut bonuses = [0_i64; 7];
    for (slot, raw) in bonuses.iter_mut().zip(&mf[3..10]) {
        *slot = raw.parse::<i64>().map_err(|_| "Malformed line bonus".to_owned())?;
    }
    let eff_str = sections.next().unwrap_or("");
    let mut factory_efficiencies = Vec::new();
    if !eff_str.is_empty() {
        for item in eff_str.split(',') {
            factory_efficiencies.push(item.parse::<i64>().map_err(|_| "Malformed factory efficiency".to_owned())?);
        }
    }
    Ok((
        run,
        Some(LineModifiersInput {
            organisation: mf[0].parse::<u64>().map_err(|_| "Malformed organisation id".to_owned())?,
            resource_penalty_raw: mf[1].parse::<i64>().map_err(|_| "Malformed resource penalty".to_owned())?,
            organisation_dirty: flags & 1 != 0,
            licensed: flags & 2 != 0,
            conversion_output: flags & 4 != 0,
            refit_output: flags & 8 != 0,
            naval_efficiency: flags & 16 != 0,
            naval_output: flags & 32 != 0,
            bonuses,
            factory_efficiencies,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot_with(hour: i32, obs: Option<i32>, designs: Vec<(u64, Vec<DesignRow>)>) -> CountryProducedSnapshot {
        let mut models = BTreeMap::new();
        for (variant, rows) in designs {
            models.insert(
                (false, variant),
                ProducedDesignSnapshot {
                    variant,
                    rocket: false,
                    name: Some(format!("Design {variant}")),
                    name_reason: None,
                    type_name: Some("Cruiser".to_owned()),
                    type_reason: None,
                    type_recorded: true,
                    design_rows: rows,
                    rocket_row: None,
                },
            );
        }
        CountryProducedSnapshot {
            hour,
            country_name: Some("Keqqa".to_owned()),
            country_recorded: true,
            world_rockets: true,
            lines_coverage: Some(ProductionCoverage { observation: obs, ..Default::default() }),
            rocket_coverage: [None, Some(ProductionCoverage { observation: obs, ..Default::default() })],
            models,
            missed_at_load: false,
        }
    }

    #[test]
    fn refit_periods_filter_refits_subtract_baselines_and_flag_restarts_and_partial_windows() {
        let day = |days: i32| HOUR_EPOCH + days * 24;
        let start = day(10);
        let h_before = day(17);
        let h_now = day(24);
        let before = snapshot_with(
            h_before,
            Some(start),
            vec![(
                101,
                vec![
                    DesignRow { purpose: PURPOSE_NEW, units: 10, inexact_rows: 0, spent: Some(1_000_000), spent_reason: REASON_KNOWN },
                    DesignRow { purpose: PURPOSE_REFIT, units: 2, inexact_rows: 0, spent: Some(250_000), spent_reason: REASON_KNOWN },
                ],
            )],
        );
        let now = snapshot_with(
            h_now,
            Some(start),
            vec![(
                101,
                vec![
                    DesignRow { purpose: PURPOSE_NEW, units: 14, inexact_rows: 0, spent: Some(1_500_000), spent_reason: REASON_KNOWN },
                    DesignRow { purpose: PURPOSE_REFIT, units: 5, inexact_rows: 0, spent: Some(700_000), spent_reason: REASON_KNOWN },
                ],
            )],
        );

        let week_no_refits = evaluate_produced(&now, Some(&before), ProducedMeasure::Week, false, None);
        assert_eq!(week_no_refits.models.len(), 1);
        assert_eq!(week_no_refits.models[0].units.value, Some(4));
        assert_eq!(week_no_refits.models[0].ic.value, Some(500_000));
        assert_eq!(week_no_refits.ic_total.value, Some(500_000));
        assert!(!week_no_refits.partial_interval);

        let week_with_refits = evaluate_produced(&now, Some(&before), ProducedMeasure::Week, true, None);
        assert_eq!(week_with_refits.models[0].units.value, Some(7));
        assert_eq!(week_with_refits.models[0].ic.value, Some(950_000));
        assert_eq!(week_with_refits.ic_total.value, Some(950_000));

        let total_with_refits = evaluate_produced(&now, None, ProducedMeasure::Total, true, None);
        assert_eq!(total_with_refits.models[0].units.value, Some(19));
        assert_eq!(total_with_refits.models[0].ic.value, Some(2_200_000));

        let range_with_refits = evaluate_produced(&now, Some(&before), ProducedMeasure::Total, true, Some(h_before));
        assert_eq!(range_with_refits.models[0].units.value, Some(7));
        assert_eq!(range_with_refits.models[0].ic.value, Some(950_000));
        assert!(!range_with_refits.partial_interval);

        let partial_range = evaluate_produced(&now, Some(&before), ProducedMeasure::Total, true, Some(day(5)));
        assert!(partial_range.partial_interval, "range starting before observation is flagged partial");

        let incomplete = evaluate_produced(&now, None, ProducedMeasure::Week, false, None);
        assert_eq!(incomplete.ic_total.reason, Some(ProducedUnknown::WindowIncomplete));

        let restarted_before = snapshot_with(h_before, Some(day(12)), before.models.values().map(|m| (m.variant, m.design_rows.clone())).collect());
        let restarted = evaluate_produced(&now, Some(&restarted_before), ProducedMeasure::Week, true, None);
        assert_eq!(restarted.models[0].ic.reason, Some(ProducedUnknown::ObservationRestarted));
        assert_eq!(restarted.models[0].units.reason, Some(ProducedUnknown::ObservationRestarted));

        let empty_now = snapshot_with(h_now, Some(start), vec![]);
        let zero = evaluate_produced(&empty_now, None, ProducedMeasure::Total, false, None);
        assert!(zero.recorded);
        assert!(zero.models.is_empty());
        assert_eq!(zero.ic_total.value, Some(0));
        assert_eq!(zero.ic_total.reason, None);

        let mut unread = empty_now.clone();
        unread.lines_coverage = Some(ProductionCoverage { observation: Some(start), spending_unknown_from: Some(h_now), reason: REASON_LOST_OUTPUT, ..Default::default() });
        let incomplete = evaluate_produced(&unread, None, ProducedMeasure::Total, false, None);
        assert_eq!(incomplete.ic_total.reason, Some(ProducedUnknown::LostOutput));
        assert_eq!(incomplete.units_total.value, Some(0), "units were fully recorded");

        let mut before = snapshot_with(h_before, Some(start), vec![]);
        before.rocket_coverage[0] = Some(ProductionCoverage { units_unknown_from: Some(h_before), reason: REASON_ROCKET_INPUT_INEXACT, ..Default::default() });
        let week = evaluate_produced(&empty_now, Some(&before), ProducedMeasure::Week, false, None);
        assert_eq!(week.units_total.reason, Some(ProducedUnknown::RocketInputInexact));
        assert_eq!(week.ic_total.value, Some(0));
    }

    #[test]
    fn month_before_clamps_shorter_months_and_handles_year_rollover() {
        let day = |days: i32, hour: i32| HOUR_EPOCH + days * 24 + hour;
        assert_eq!(month_before(day(365 + 31 + 14, 6)), Some(day(365 + 14, 6)));
        assert_eq!(month_before(day(365 + 31 + 28 + 30, 0)), Some(day(365 + 31 + 27, 0)));
        assert_eq!(month_before(day(365 + 3, 1)), Some(day(334 + 3, 1)));
        assert_eq!(month_before(day(3, 1)), None);
        assert_eq!(month_before(HOUR_EPOCH - 1), None);
    }

    #[test]
    fn exact_factor_scaling_matches_partial_power_daily_gain_retention_and_wide_residuals() {
        use modifier_keys as keys;
        let make_tree = |key: u32, value: i64| ModifierTree {
            key,
            failure: Vec::new(),
            nodes: vec![ModifierNode { children: 0, value, name: b"Synthetic source".to_vec() }],
        };
        for (naval, base_expected, adj_expected, speed) in [(false, 300_000, -30_000, 330_000), (true, 800_000, -80_000, 880_000)] {
            let country = CountryModifiersInput {
                power_raw: 50_000,
                base_cap: 100,
                factory_speed: [200_000, 400_000, 600_000, 1_000_000],
                retention: [20_000, 30_000, 40_000, 50_000],
                trees: vec![
                    make_tree(keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR, 25_000),
                    make_tree(keys::OUT_OF_POWER_IMPACT_FACTOR, 0),
                    make_tree(keys::INDUSTRIAL_CAPACITY_FACTORY, if !naval { 20_000 } else { 0 }),
                    make_tree(keys::INDUSTRIAL_CAPACITY_DOCKYARD, if naval { 20_000 } else { 0 }),
                ],
                ..Default::default()
            };
            assert_eq!(factory_output(&country, naval), Some(speed));
            let line = LineModifiersInput { naval_output: naval, factory_efficiencies: vec![3_276_800], ..Default::default() };
            let run = LineRunInput { active_factories: 1, max_factories: 1, efficiency_raw: 3_276_800, speed_raw: speed, mio: 0 };
            let (group, warnings) = project_factor_group(&country, &line, &run, None, "output");
            assert!(warnings.is_empty());
            let group = group.unwrap();
            assert_eq!(group.total_raw, Some(speed));
            assert_eq!(group.parts.iter().find(|p| p.id == "base").unwrap().raw, i128::from(base_expected));
            assert_eq!(group.parts.iter().find(|p| p.id == "power-adjustment").unwrap().raw, i128::from(adj_expected));
            assert!(group.parts.iter().all(|p| p.id != "other"));

            let (ret, _) = project_factor_group(&country, &line, &run, None, "retention-0");
            let ret = ret.unwrap();
            assert_eq!(ret.total_raw, Some(4_000_000));
            assert_eq!(ret.parts.iter().map(|p| p.raw).sum::<i128>(), 4_000_000);
        }

        let first = factory_gain(3_276_800, 3_276_800, 32_768, 32_768).unwrap();
        let second = factory_gain(1_638_400, 3_276_800, 32_768, 32_768).unwrap();
        assert!(first > 0);
        assert_eq!(daily_gain(&[3_276_800, 1_638_400], 4, 2, 0, 3_276_800, 32_768, 32_768), Some(second / 4));

        let country = CountryModifiersInput {
            base_start: 10,
            base_cap: 50,
            trees: vec![
                make_tree(keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR, 0),
                make_tree(keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR, -50_000),
                make_tree(keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR, 0),
            ],
            ..Default::default()
        };
        let line = LineModifiersInput { factory_efficiencies: vec![327_680], ..Default::default() };
        let run = LineRunInput { active_factories: 1, max_factories: 1, ..Default::default() };
        let (daily, warnings) = project_factor_group(&country, &line, &run, None, "daily");
        assert_eq!(daily.unwrap().total_raw, None);
        assert!(warnings.iter().any(|why| why.contains("starting efficiency exceeds the cap")));

        let mut wide = vec![part("first", "First", i64::MAX), part("second", "Second", 1)];
        reconcile_residual(&mut wide, i64::MIN, "wide");
        assert_eq!(wide.last().unwrap().raw, -18_446_744_073_709_551_616_i128);
        assert_eq!(wide.iter().map(|p| p.raw).sum::<i128>(), i128::from(i64::MIN));
    }

    #[test]
    fn witnessed_fallback_preserves_efficiency_and_output_and_refuses_other_factors() {
        let inputs = LineBreakdownInputs {
            line_name: Some("Keqqa Rifle".to_owned()),
            line_name_reason: None,
            country_tag: "KQA".to_owned(),
            handle: 42,
            hour: 10,
            run: LineRunInput { active_factories: 5, max_factories: 10, efficiency_raw: 1_638_400, speed_raw: 440_000, mio: 0 },
            organisation: None,
            line_modifiers: Err("Line modifiers not recorded".to_owned()),
            country_modifiers: Ok(CountryModifiersInput::default()),
        };
        let eff = evaluate_line_breakdown(&inputs, "efficiency");
        assert_eq!(eff.group.as_ref().unwrap().total_raw, Some(5_000_000));
        assert!(eff.missing.is_none());
        assert_eq!(eff.warnings, vec!["Line modifiers not recorded".to_owned()]);

        let out = evaluate_line_breakdown(&inputs, "output");
        assert_eq!(out.group.as_ref().unwrap().total_raw, Some(440_000));
        assert!(out.missing.is_none());

        let cap = evaluate_line_breakdown(&inputs, "cap");
        assert!(cap.group.is_none());
        assert_eq!(cap.missing.as_deref(), Some("Line modifiers not recorded"));
    }

    #[test]
    fn wire_codecs_and_source_text_round_trip_losslessly() {
        let rows = vec![
            DesignRow { purpose: PURPOSE_NEW, units: 12, inexact_rows: 0, spent: Some(340_000), spent_reason: REASON_KNOWN },
            DesignRow { purpose: PURPOSE_REFIT, units: 1, inexact_rows: 2, spent: None, spent_reason: REASON_LOST_OUTPUT },
        ];
        assert_eq!(decode_design_rows(&encode_design_rows(&rows)), Ok(rows));
        let rocket = RocketRow { units: 5, units_exact: false, spent: 250_000 };
        assert_eq!(decode_rocket_row(&encode_rocket_row(rocket)), Ok(rocket));

        let country = CountryModifiersInput {
            power_raw: 75_000,
            base_start: 10,
            base_cap: 50,
            gain_raw: 100_000,
            balance_raw: 100_000,
            factory_speed: [100_000, 200_000, 300_000, 400_000],
            retention: [10_000, 20_000, 30_000, 40_000],
            conversion_raw: 5_000,
            trees: vec![ModifierTree {
                key: modifier_keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR,
                nodes: vec![
                    ModifierNode { children: 1, value: 15_000, name: Vec::new() },
                    ModifierNode { children: 0, value: 15_000, name: vec![0xff, 0x00, b'A'] },
                ],
                failure: Vec::new(),
            }],
        };
        assert_eq!(decode_country_modifiers(&encode_country_modifiers(&country)), Ok(country));

        let run = LineRunInput { active_factories: 6, max_factories: 15, efficiency_raw: 1_638_400, speed_raw: 500_000, mio: 77 };
        let mods = LineModifiersInput {
            organisation: 77,
            resource_penalty_raw: -10_000,
            organisation_dirty: true,
            licensed: false,
            conversion_output: true,
            refit_output: true,
            naval_efficiency: false,
            naval_output: false,
            bonuses: [1, 2, 3, 4, 5, 6, 7],
            factory_efficiencies: vec![1_000_000, 2_000_000],
        };
        assert_eq!(decode_line_modifiers(&encode_line_modifiers(&run, Some(&mods))), Ok((run, Some(mods))));
        assert_eq!(decode_line_modifiers(&encode_line_modifiers(&run, None)), Ok((run, None)));

        assert_eq!(source_display_text(b"\x11YIndustrial Tech\x11!"), Ok("Industrial Tech".to_owned()));
        assert!(source_display_text(&[0xff]).unwrap_err().contains("not UTF-8"));
        assert!(source_display_text(b"$UNEXPANDED$").is_err());
        assert_eq!(format_ic_fixed5(123_450_000), "1,234.5");
        assert_eq!(format_ic_fixed5(100_000), "1");
        assert_eq!(format_units(12_345), "12,345");
        assert_eq!(format_fixed5_exact(-500_000, 5, "%"), "-5.00000 %");
    }
}
