use widget_data::value::{Bound, Reason};
use widget_data::{Fixed, Value};

use super::scale::{Ramp, Range, Scale};

pub const NO_RANGE: &str = "No cell holds a recorded figure, so the colour range is unknown.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub low: Value,
    pub high: Value,
    pub midpoint: Fixed,
    pub ramp: Ramp,
    pub reversed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub missing: bool,
    pub gap: bool,
    pub read_in_part: bool,
    pub unaccounted: bool,
    pub partial: bool,
    pub not_applicable: bool,
}

impl Seen {
    pub fn note(&mut self, v: &Value) {
        match v {
            Value::NotRecorded(_) | Value::Pending(_) => self.missing = true,
            Value::NotApplicable(_) => self.not_applicable = true,
            Value::Partial { .. } => self.partial = true,
            Value::Known(_) | Value::Zero => {}
        }
    }
}

fn negated(v: &Value) -> Value {
    let flip = |x: Fixed| Fixed::ZERO.checked_sub(x).unwrap_or(x);
    match v {
        Value::Known(x) => Value::known(flip(x.get())),
        Value::Partial { value, reason, bound } => Value::partial(flip(*value), reason.clone(), *bound),
        other => other.clone(),
    }
}

enum Reach {
    Bounds(Value),
    Unbounded(Reason),
}

fn magnitude(v: &Value, midpoint: Fixed) -> Option<Reach> {
    let d = v.difference(&Value::known(midpoint)).ok()?;
    if !d.measured()?.is_negative() {
        return Some(Reach::Bounds(d));
    }
    Some(match d {
        Value::Partial { reason, .. } => Reach::Unbounded(reason),
        exact => Reach::Bounds(negated(&exact)),
    })
}

fn lower_bound(v: Value) -> Value {
    match v {
        Value::Partial { value, reason, .. } => Value::partial(value, reason, Bound::AtLeast),
        other => other,
    }
}

impl Span {
    pub fn of<'a>(scale: &Scale, values: impl IntoIterator<Item = &'a Value>) -> Span {
        let at = |low: Value, high: Value| Span { low, high, midpoint: scale.midpoint, ramp: scale.ramp, reversed: scale.reversed };
        if let Range::Fixed { low, high } = scale.range {
            return at(Value::known(low), Value::known(high));
        }
        let measured = values.into_iter().filter(|v| v.measured().is_some());
        let unknown = || Value::NotRecorded(Reason::new(NO_RANGE).expect("a fixed reason"));
        match scale.ramp {
            Ramp::Sequential | Ramp::Status => {
                let list: Vec<&Value> = measured.collect();
                match Value::max_of(list) {
                    Some(high) => at(Value::Zero, lower_bound(high)),
                    None => at(Value::Zero, unknown()),
                }
            }
            Ramp::Diverging => {
                let mut unbounded = None;
                let list: Vec<Value> = measured
                    .filter_map(|v| match magnitude(v, scale.midpoint)? {
                        Reach::Bounds(m) => Some(m),
                        Reach::Unbounded(r) => {
                            unbounded.get_or_insert(r);
                            None
                        }
                    })
                    .collect();
                match Value::max_of(&list) {
                    Some(m) => {
                        let m = match (unbounded, m.measured()) {
                            (Some(r), Some(x)) => Value::partial(x, r, Bound::Partial),
                            _ => lower_bound(m),
                        };
                        let mid = Value::known(scale.midpoint);
                        let low = mid.difference(&m).unwrap_or_else(|_| unknown());
                        let high = Value::sum([&mid, &m]).unwrap_or_else(|_| unknown());
                        at(low, high)
                    }
                    None => at(unknown(), unknown()),
                }
            }
        }
    }

    pub fn known(&self) -> bool {
        self.low.measured().is_some() && self.high.measured().is_some()
    }

    pub fn position(&self, v: Fixed) -> Option<f32> {
        let (low, high) = (self.low.measured()?, self.high.measured()?);
        let f = |x: Fixed| x.approx_f64();
        let half = f64::midpoint(0.0, 1.0);
        let t = match self.ramp {
            Ramp::Sequential | Ramp::Status if high > low => (f(v) - f(low)) / (f(high) - f(low)),
            Ramp::Sequential | Ramp::Status => 0.0,
            Ramp::Diverging if v == self.midpoint => half,
            Ramp::Diverging if v > self.midpoint && high > self.midpoint => half + half * (f(v) - f(self.midpoint)) / (f(high) - f(self.midpoint)),
            Ramp::Diverging if v < self.midpoint && low < self.midpoint => half - half * (f(self.midpoint) - f(v)) / (f(self.midpoint) - f(low)),
            Ramp::Diverging => half,
        };
        let t = t.clamp(0.0, 1.0);
        Some((if self.reversed { 1.0 - t } else { t }) as f32)
    }
}
