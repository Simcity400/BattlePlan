use std::cmp::Ordering;

use widget_data::format::{RationalOptions, format_rational_nearest};
use widget_data::value::{Direction, Reason};
use widget_data::{Fixed, Value};

pub const RATIO: &str = "Ratio";
pub const UNDIVIDED: &str = "The left figure is zero, so there is nothing to divide by.";
pub const INEXACT: &str = "The ratio needs both figures recorded exactly.";
pub const TOO_LARGE: &str = "The figures are too large to divide.";

#[derive(Clone, Debug, PartialEq)]
pub enum Ratio {
    Of(widget_data::Ratio),
    Undivided,
    Unknown(Reason),
}

fn exact(value: &Value) -> Option<Fixed> {
    match value {
        Value::Zero => Some(Fixed::ZERO),
        Value::Known(n) => Some(n.get()),
        Value::Partial { .. } | Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_) => None,
    }
}

fn fixed(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

impl Ratio {
    pub fn of(left: &Value, right: &Value) -> Ratio {
        let (Some(l), Some(r)) = (exact(left), exact(right)) else { return Ratio::Unknown(fixed(INEXACT)) };
        if l.is_negative() || l.is_zero() {
            return Ratio::Undivided;
        }
        match widget_data::Ratio::of(r, l) {
            Ok(Some(ratio)) => Ratio::Of(ratio),
            Ok(None) => Ratio::Undivided,
            Err(_) => Ratio::Unknown(fixed(TOO_LARGE)),
        }
    }

    pub fn text(&self, decimals: u8) -> String {
        let options = RationalOptions { max_decimals: decimals, fixed: true, ..RationalOptions::default() };
        match self {
            Ratio::Of(ratio) => format_rational_nearest(ratio.numerator(), ratio.denominator(), options).unwrap_or_else(|_| widget_data::missing::DASH.to_owned()),
            Ratio::Undivided | Ratio::Unknown(_) => widget_data::missing::DASH.to_owned(),
        }
    }

    pub fn at_least_one(&self) -> Option<bool> {
        match self {
            Ratio::Of(ratio) => Some(ratio.numerator() >= ratio.denominator()),
            Ratio::Undivided | Ratio::Unknown(_) => None,
        }
    }

    pub fn order(&self, other: &Ratio, direction: Direction) -> Ordering {
        match (self, other) {
            (Ratio::Of(a), Ratio::Of(b)) => match direction {
                Direction::Ascending => a.cmp(b),
                Direction::Descending => b.cmp(a),
            },
            (Ratio::Of(_), _) => Ordering::Less,
            (_, Ratio::Of(_)) => Ordering::Greater,
            _ => Ordering::Equal,
        }
    }
}
