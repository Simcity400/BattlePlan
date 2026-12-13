use std::collections::{BTreeMap, BTreeSet};

use crate::calendar::{HOUR_EPOCH, MONTH_LENGTHS};

pub const PURPOSE_NEW: u8 = 1;
pub const PURPOSE_CONVERTED: u8 = 2;
pub const PURPOSE_REFIT: u8 = 3;

pub(crate) const REASON_NOT_RECORDED: u8 = 1;
pub(crate) const REASON_LOST_OUTPUT: u8 = 3;
pub(crate) const REASON_MISSED_PUBLICATION: u8 = 4;
pub(crate) const REASON_ROCKET_INPUT_INEXACT: u8 = 5;
pub(crate) const REASON_ROCKET_OWNER_UNREADABLE: u8 = 6;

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

pub(crate) fn design_amount(country_recorded: bool, lines: Option<ProductionCoverage>, rows: &[DesignRow], hour: i32, choice: ProducedChoice) -> Amount {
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

pub(crate) fn rocket_amount(world_recorded: bool, coverage: [Option<ProductionCoverage>; 2], row: Option<RocketRow>, hour: i32, count: ProducedCount) -> Amount {
    if !world_recorded {
        return Amount::Unknown(ProducedUnknown::RocketTableUnavailable);
    }
    if let Some(why) = covered(&coverage, count, hour) {
        return Amount::Unknown(why);
    }
    row.map_or(Amount::Known(0), |row| row.amount(count))
}

pub(crate) fn month_before(hour: i32) -> Option<i32> {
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

pub(crate) type ObservationPair = (Option<i32>, Option<i32>);
pub(crate) type Counted = (Amount, ObservationPair);

pub(crate) fn difference(at: Counted, before: Option<Counted>) -> Amount {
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

#[cfg(test)]
mod tests {
    use super::*;

    const REASON_KNOWN: u8 = 0;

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
    fn design_and_rocket_rows_round_trip_through_their_wire_form() {
        let rows = vec![
            DesignRow { purpose: PURPOSE_NEW, units: 12, inexact_rows: 0, spent: Some(340_000), spent_reason: REASON_KNOWN },
            DesignRow { purpose: PURPOSE_REFIT, units: 1, inexact_rows: 2, spent: None, spent_reason: REASON_LOST_OUTPUT },
        ];
        assert_eq!(decode_design_rows(&encode_design_rows(&rows)), Ok(rows));
        let rocket = RocketRow { units: 5, units_exact: false, spent: 250_000 };
        assert_eq!(decode_rocket_row(&encode_rocket_row(rocket)), Ok(rocket));
    }
}
