pub use dataset::totals::{BANKED, DECIMALS, SINCE, banked};

use dataset::State;
use dataset::rows::reason;
use dataset::totals::{TOO_LARGE, raw5};
use widget_data::{Bound, Fixed, Value};

pub const HOURS_PER_DAY: i128 = 24;

pub fn total_ic(raw24: i128) -> Value {
    let per = HOURS_PER_DAY * 10_i128.pow(u32::from(DECIMALS));
    if raw24 == 0 {
        return Value::Zero;
    }
    if let Some(fixed) = Fixed::from_ratio(raw24, per) {
        return Value::known(fixed);
    }
    let millionths = (raw24 * 1_000_000 * 2 + per * raw24.signum()) / (per * 2);
    Fixed::new(millionths, 6).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
}

pub const RANGE_START: &str = "The total at the range's start is not known, so the range's total is not known";
pub const NO_END: &str = "The period's last hour is not known, so its total is not known";

pub fn ic_at(state: &State, row: usize, key: &str, hour: i32) -> Value {
    let table = &state.table;
    let cell = |k: &str| table.column(k).and_then(|c| table.cell(row, c).value().cloned());
    let rate = cell(key).unwrap_or(Value::Zero);
    let since = cell(SINCE).and_then(|v| v.measured()).and_then(|v| i32::try_from(v.trunc()).ok()).unwrap_or(hour);
    let banked_value = cell(&banked(key)).unwrap_or(Value::Zero);
    let Some(banked_raw) = banked_value.measured().map(Fixed::trunc) else { return banked_value };
    let hours = i128::from(hour.saturating_sub(since).max(0));
    let (raw, lower) = match &rate {
        Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => (banked_raw, Some(why.clone())),
        r => (banked_raw + raw5(r).unwrap_or(0) * hours, None),
    };
    let lower = lower.or_else(|| match &banked_value {
        Value::Partial { reason, .. } => Some(reason.clone()),
        _ => None,
    });
    match (total_ic(raw), lower) {
        (Value::Known(v), Some(why)) => Value::partial(v.get(), why, Bound::AtLeast),
        (Value::Zero, Some(why)) => Value::partial(Fixed::ZERO, why, Bound::AtLeast),
        (value, _) => value,
    }
}

pub(crate) fn ic_between(end: &Value, start: Option<&Value>) -> Value {
    let Some(start) = start else { return end.clone() };
    match (end.measured(), start.measured()) {
        (Some(e), Some(s)) => {
            let lower = [end, start].into_iter().find_map(|v| match v {
                Value::Partial { reason, .. } => Some(reason.clone()),
                _ => None,
            });
            match (e.checked_sub(s), lower) {
                (Err(_), _) => Value::NotRecorded(reason(TOO_LARGE)),
                (Ok(d), None) if d.is_zero() => Value::Zero,
                (Ok(d), Some(why)) => Value::partial(d, why, Bound::Partial),
                (Ok(d), None) => Value::known(d),
            }
        }
        _ => match end {
            Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_) => end.clone(),
            _ => Value::NotRecorded(reason(RANGE_START)),
        },
    }
}

pub(crate) fn side_state<'a>(side: Option<&'a crate::Side>, what: &str) -> Result<&'a State, widget_data::missing::Missing> {
    match side {
        Some(crate::Side::Read(state)) => match &state.missing {
            Some(why) => Err(why.clone()),
            None => Ok(state),
        },
        Some(crate::Side::Without(why)) => Err(why.clone()),
        None => Err(format!("This view reads no {what} at this hour").into()),
    }
}

pub struct Period<'a> {
    pub end: &'a State,
    pub start: Option<(&'a State, i32)>,
    pub hour: i32,
}

impl Period<'_> {
    pub fn of<'a>(beside: &crate::Beside<'a>, dataset: &'static dataset::Descriptor, since: Option<i32>, until: Option<i32>) -> Result<Period<'a>, widget_data::missing::Missing> {
        let hour = until.ok_or_else(|| widget_data::missing::Missing::whole(NO_END))?;
        let sides = beside.every(dataset);
        let end = side_state(sides.first().copied(), dataset.name)?;
        let start = match since {
            Some(from) => Some((side_state(sides.get(1).copied(), dataset.name)?, from)),
            None => None,
        };
        Ok(Period { end, start, hour })
    }

    pub fn value(&self, key: &widget_data::model::RowKey, column: &str) -> Value {
        let Some(row) = self.end.table.position(key) else { return Value::Zero };
        let end = ic_at(self.end, row, column, self.hour);
        let start = self.start.map(|(state, from)| state.table.position(key).map_or(Value::Zero, |row| ic_at(state, row, column, from)));
        ic_between(&end, start.as_ref())
    }
}
