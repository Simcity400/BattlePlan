use std::cmp::Ordering;

use widget_data::format::{RationalOptions, format_rational_nearest};
use widget_data::value::{Direction, Reason};
use widget_data::Value;

pub const RATIO: &str = "Ratio";
pub const UNDIVIDED: &str = "The left figure is zero, so there is nothing to divide by.";
pub const TOO_LARGE: &str = "The figures are too large to divide.";

/// A butterfly row's right side over its left (ADR 1397): a figure when both sides are known amounts, the reason kept when either is a lower bound or read in part (the widget's foot says so once); not applicable when the left is known to be nothing or below zero; not recorded only when a side is not recorded, or the left is a lower bound of zero.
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
        let options = RationalOptions { max_decimals: decimals, fixed: true, ..RationalOptions::default() };
        match (self, self.figure()) {
            (_, Some(ratio)) => format_rational_nearest(ratio.numerator(), ratio.denominator(), options).unwrap_or_else(|_| widget_data::missing::DASH.to_owned()),
            (Ratio::Undivided, None) => widget_data::format::NOT_APPLICABLE_LABEL.to_owned(),
            (_, None) => widget_data::missing::DASH.to_owned(),
        }
    }

    pub fn at_least_one(&self) -> Option<bool> {
        self.figure().map(|ratio| ratio.numerator() >= ratio.denominator())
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
