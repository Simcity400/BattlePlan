use std::cmp::Ordering;

use widget_data::format::format_ratio_padded;
use widget_data::value::{Direction, Reason};
use widget_data::Value;

pub const RATIO: &str = "Ratio";
pub const UNDIVIDED: &str = "The left figure is zero, so there is nothing to divide by.";
pub const TOO_LARGE: &str = "The figures are too large to divide.";
const DIVIDED_BY: &str = "\u{f7}";

#[derive(Clone, Debug, PartialEq)]
pub enum Ratio {
    Of(widget_data::Ratio),
    Bounded(widget_data::Ratio, Reason),
    Undivided,
    Unknown(Reason),
}

fn fixed(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

pub fn apart(a: &str, b: &str) -> (String, String) {
    let (wa, wb): (Vec<&str>, Vec<&str>) = (a.split_whitespace().collect(), b.split_whitespace().collect());
    let lead = wa.iter().zip(&wb).take_while(|(x, y)| x == y).count();
    let trail = wa.iter().rev().zip(wb.iter().rev()).take_while(|(x, y)| x == y).count();
    let keep = |w: &[&str]| w.get(lead..w.len().saturating_sub(trail)).map_or_else(String::new, |w| w.join(" "));
    match (keep(&wa), keep(&wb)) {
        (x, y) if x.is_empty() || y.is_empty() => (a.to_owned(), b.to_owned()),
        pair => pair,
    }
}

pub fn heads(left: &str, right: &str) -> Vec<(String, String)> {
    let (wa, wb): (Vec<&str>, Vec<&str>) = (left.split_whitespace().collect(), right.split_whitespace().collect());
    let lead = wa.iter().zip(&wb).take_while(|(x, y)| x == y).count();
    let trail = wa.iter().rev().zip(wb.iter().rev()).take_while(|(x, y)| x == y).count();
    let (short_left, short_right) = apart(left, right);
    let mut tiers = vec![(left.to_owned(), right.to_owned())];
    if lead == 0 && trail > 1
        && let Some(last) = wa.last()
    {
        tiers.push((format!("{short_left} {last}"), format!("{short_right} {last}")));
    }
    tiers.push((short_left, short_right));
    tiers.dedup();
    tiers
}

pub fn named(left: &str, right: &str) -> String {
    let (left, right) = apart(left, right);
    format!("{right} {DIVIDED_BY} {left}")
}

impl Ratio {
    pub fn of(left: &Value, right: &Value) -> Ratio {
        if left.is_below_zero() {
            return Ratio::Undivided;
        }
        match right.ratio(left) {
            Ok(Value::Known(ratio)) => Ratio::Of(ratio.get()),
            Ok(Value::Zero) => Ratio::Of(widget_data::Ratio::ZERO),
            Ok(Value::Partial { value, reason, .. }) => Ratio::Bounded(value, reason),
            Ok(Value::NotApplicable(_)) => Ratio::Undivided,
            Ok(Value::NotRecorded(reason) | Value::Pending(reason)) => Ratio::Unknown(reason),
            Err(_) => Ratio::Unknown(fixed(TOO_LARGE)),
        }
    }

    fn figure(&self) -> Option<&widget_data::Ratio> {
        match self {
            Ratio::Of(ratio) | Ratio::Bounded(ratio, _) => Some(ratio),
            Ratio::Undivided | Ratio::Unknown(_) => None,
        }
    }

    pub fn text(&self, decimals: u8) -> String {
        match (self, self.figure()) {
            (_, Some(ratio)) => format_ratio_padded(ratio.numerator(), ratio.denominator(), decimals).unwrap_or_else(|_| widget_data::missing::BLANK_VALUE.to_owned()),
            (Ratio::Undivided, None) => widget_data::missing::BLANK_VALUE.to_owned(),
            (_, None) => widget_data::missing::BLANK_VALUE.to_owned(),
        }
    }

    pub fn order(&self, other: &Ratio, direction: Direction) -> Ordering {
        match (self.figure(), other.figure()) {
            (Some(a), Some(b)) => match direction {
                Direction::Ascending => a.cmp(b),
                Direction::Descending => b.cmp(a),
            },
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
}
