use widget_core::date::HOURS_PER_DAY;
use widget_core::Fixed;
use widget_time_chart::{Span, TimeChartBuilder};

use crate::options::{OptionKind, OptionSpec, OptionValue, Options};

pub const GROW: &str = "Grow to now";
pub const RECENT: &str = "Recent window";
const MODES: &[(&str, &str)] = &[(GROW, GROW), (RECENT, RECENT)];
const BOUND: i64 = 1_000_000_000;

pub const fn follow(recent: bool) -> OptionSpec {
    OptionSpec { name: "playback", label: "While following playback", kind: OptionKind::Choice { choices: MODES, default: if recent { RECENT } else { GROW } } }
}

pub const fn days(default: u32) -> OptionSpec {
    OptionSpec { name: "days", label: "Window length in days", kind: OptionKind::Count { min: 7, max: 3650, default: Some(default) } }
}

pub const END_LABELS: OptionSpec = OptionSpec { name: "endLabels", label: "Names at line ends", kind: OptionKind::Toggle { default: true } };
pub const FROM: OptionSpec = OptionSpec { name: "from", label: "Value axis from", kind: OptionKind::Number { min: -BOUND, max: BOUND } };
pub const TO: OptionSpec = OptionSpec { name: "to", label: "Value axis to", kind: OptionKind::Number { min: -BOUND, max: BOUND } };
pub const LOG: OptionSpec = OptionSpec { name: "log", label: "Log scale", kind: OptionKind::Toggle { default: false } };

pub const PLAYBACK: &str = follow(true).name;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub trailing: Option<u32>,
    pub end_labels: Option<bool>,
    pub log: bool,
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl Asked {
    pub fn of(options: &Options) -> Asked {
        let toggle = |spec: &OptionSpec| match options.get(spec.name) {
            Some(OptionValue::Toggle(on)) => Some(*on),
            _ => None,
        };
        Asked { trailing: trailing(options), end_labels: toggle(&END_LABELS), log: toggle(&LOG).unwrap_or(false), from: options.number(FROM.name), to: options.number(TO.name) }
    }

    pub fn apply(&self, b: &mut TimeChartBuilder) {
        if let Some(hours) = self.trailing {
            b.window(Span::Trailing { hours });
        }
        if let Some(on) = self.end_labels {
            b.end_labels(on);
        }
        b.log(self.log);
        if let Some(from) = self.from {
            b.min(Fixed::integer(i128::from(from)));
        }
        if let Some(to) = self.to {
            b.max(Fixed::integer(i128::from(to)));
        }
    }
}

pub fn trailing(options: &Options) -> Option<u32> {
    if options.choice(PLAYBACK) != RECENT {
        return None;
    }
    options.count(days(0).name).map(|days| days.saturating_mul(HOURS_PER_DAY.unsigned_abs()))
}
