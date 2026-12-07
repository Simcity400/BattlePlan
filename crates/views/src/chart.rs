use std::sync::Arc;

use widget_data::date::HOURS_PER_DAY;
use widget_data::Fixed;
use widget_models::time_chart::{Months, Span, TimeChartBuilder};

use crate::options::{OptionKind, OptionSpec, OptionValue, Options, When};

pub const GROW: &str = "Grow to now";
pub const RECENT: &str = "Recent window";
const MODES: &[(&str, &str)] = &[(GROW, "Grow To Now"), (RECENT, "Recent Window")];
const BOUND: i64 = 1_000_000_000;

pub const fn follow(recent: bool) -> OptionSpec {
    OptionSpec { name: "playback", label: "While Following Playback", kind: OptionKind::Choice { choices: MODES, default: if recent { RECENT } else { GROW } } }
}

pub const fn days(default: u32) -> OptionSpec {
    OptionSpec { name: "days", label: "Window Length In Days", kind: OptionKind::Count { min: 7, max: 3650, default: Some(default) } }
}

pub const END_LABELS: OptionSpec = OptionSpec { name: "endLabels", label: "End Labels", kind: OptionKind::Toggle { default: true } };
pub const FROM: OptionSpec = OptionSpec { name: "from", label: "Value Axis From", kind: OptionKind::Number { min: -BOUND, max: BOUND } };
pub const TO: OptionSpec = OptionSpec { name: "to", label: "Value Axis To", kind: OptionKind::Number { min: -BOUND, max: BOUND } };
pub const LOG: OptionSpec = OptionSpec { name: "log", label: "Log Scale", kind: OptionKind::Toggle { default: false } };

pub const PLAYBACK: &str = follow(true).name;

pub const START: &str = "start";
pub const YEAR: &str = "year";
pub const QUARTER: &str = "quarter";
pub const MONTH: &str = "month";
pub const WINDOWS: &[(&str, &str)] = &[(START, "From Campaign Start"), (YEAR, "Last Year"), (QUARTER, "Last 3 Months"), (MONTH, "Last Month")];
pub const WINDOW_DAYS: &[(&str, u32)] = &[(MONTH, 31), (QUARTER, 92), (YEAR, 365)];
pub const WINDOW: OptionSpec = OptionSpec { name: "window", label: "Live Window", kind: OptionKind::Choice { choices: WINDOWS, default: START } };

pub const AUTO: &str = "auto";
pub const CUSTOM: &str = "custom";
pub const AXIS: OptionSpec = OptionSpec { name: "axis", label: "Value Axis", kind: OptionKind::Choice { choices: &[(AUTO, "Auto"), (CUSTOM, "Custom")], default: AUTO } };
pub const AXIS_FROM: OptionSpec = OptionSpec { name: FROM.name, label: "From", kind: FROM.kind.shown_when(When::equal(AXIS.name, CUSTOM)) };
pub const AXIS_TO: OptionSpec = OptionSpec { name: TO.name, label: "To", kind: TO.kind.shown_when(When::equal(AXIS.name, CUSTOM)) };
pub const LINES_CHART: [OptionSpec; 6] = [WINDOW, END_LABELS, LOG, AXIS, AXIS_FROM, AXIS_TO];

pub const COUNT: &str = "count";
pub const SHARE: &str = "share";
pub const SHOW_AS_CHOICES: &[(&str, &str)] = &[(COUNT, "Count"), (SHARE, "Share")];

pub const fn show_as(default: &'static str) -> OptionSpec {
    OptionSpec { name: "showAs", label: "Show As", kind: OptionKind::Choice { choices: SHOW_AS_CHOICES, default } }
}

pub const SHOW_AS: &str = show_as(COUNT).name;
pub const BAR_LABELS: OptionSpec = OptionSpec { name: "barLabels", label: "Labels On Bars", kind: OptionKind::Toggle { default: true } };
pub const MIX_CHART: [OptionSpec; 2] = [show_as(SHARE), BAR_LABELS];
pub const COUNT_AXIS: OptionSpec = OptionSpec { kind: AXIS.kind.shown_when(When::equal(SHOW_AS, COUNT)), ..AXIS };
pub const AREA_CHART: [OptionSpec; 2] = [WINDOW, END_LABELS];
pub const fn area_counts(default: &'static str) -> [OptionSpec; 6] {
    [WINDOW, show_as(default), END_LABELS, COUNT_AXIS, AXIS_FROM, AXIS_TO]
}
pub const RATIO: OptionSpec = OptionSpec { name: "ratio", label: "Ratio", kind: OptionKind::Toggle { default: true } };
pub const RATIO_DECIMALS: u8 = 2;
pub const ORDER: &str = "order";
pub const MEMBERS: &str = "members";
pub const COLOUR: &str = "colour";
pub const ICONS_ON_BARS: &str = "iconsOnBars";
pub const BY_CATEGORY: &str = "byCategory";
pub const BY_YEAR: &str = "year";
pub const BY_MONTH: &str = "month";
pub const COLUMNS: OptionSpec = OptionSpec { name: "columns", label: "Columns", kind: OptionKind::Choice { choices: &[(BY_YEAR, "By Year"), (BY_MONTH, "By Month")], default: BY_YEAR } };
pub const FOLD: &str = "fold";
pub const TRUE_TIME: &str = "true";
pub const MONTH_AXIS: OptionSpec = OptionSpec { name: "time", label: "Time Axis", kind: OptionKind::Choice { choices: &[(FOLD, "Fold Unrecorded Months"), (TRUE_TIME, "True Time")], default: FOLD } };
pub const MONTH_CHART: [OptionSpec; 3] = [WINDOW, COLUMNS, MONTH_AXIS];

pub fn months(options: &Options) -> Option<Months> {
    options.get(COLUMNS.name)?;
    Some(Months { fold: options.choice(MONTH_AXIS.name) != TRUE_TIME, yearly: options.choice(COLUMNS.name) != BY_MONTH })
}

pub const LEGEND: OptionSpec = OptionSpec {
    name: widget_data::legend_at::OPTION,
    label: "Legend",
    kind: OptionKind::Choice { choices: &[(widget_data::legend_at::TOP, "Top"), (widget_data::legend_at::BOTTOM, "Bottom"), (widget_data::legend_at::SIDE, "Side")], default: widget_data::legend_at::TOP },
};

pub const fn legend_when(when: When) -> OptionSpec {
    OptionSpec { kind: LEGEND.kind.shown_when(when), ..LEGEND }
}

pub const fn legend_with(split: &'static str) -> OptionSpec {
    legend_when(When::on(split))
}

pub const LINES_LEGEND: OptionSpec = legend_when(When::off_or_hidden(END_LABELS.name));

pub fn legend_at(options: &Options) -> widget_data::legend_at::LegendAt {
    match options.get(LEGEND.name) {
        Some(OptionValue::Choice(at)) => widget_data::legend_at::LegendAt::of(at),
        _ => widget_data::legend_at::LegendAt::Top,
    }
}

pub const HIDDEN: OptionSpec = OptionSpec { name: widget_data::legend_toggle::OPTION, label: "Hidden", kind: OptionKind::Keys };

pub fn hidden(options: &Options) -> Vec<Arc<str>> {
    options.rows(HIDDEN.name).to_vec()
}

pub const CHART: &[&str] = &[LEGEND.name, SHOW_AS, BAR_LABELS.name, END_LABELS.name, LOG.name, AXIS.name, FROM.name, TO.name, RATIO.name, ORDER, MEMBERS, COLOUR, ICONS_ON_BARS, BY_CATEGORY, COLUMNS.name, MONTH_AXIS.name];

pub const fn split(label: &'static str) -> OptionSpec {
    OptionSpec { name: "split", label, kind: OptionKind::Toggle { default: false } }
}

pub const SPLIT: &str = split("").name;
pub const SPLIT_END_LABELS: OptionSpec = OptionSpec { kind: END_LABELS.kind.shown_when(When::off(SPLIT)), ..END_LABELS };
pub const SPLIT_LOG: OptionSpec = OptionSpec { kind: LOG.kind.shown_when(When::off(SPLIT)), ..LOG };

pub const fn split_when(label: &'static str, when: When) -> OptionSpec {
    OptionSpec { kind: split(label).kind.shown_when(when), ..split(label) }
}

pub fn window_days(window: &str) -> Option<u32> {
    WINDOW_DAYS.iter().find(|(key, _)| *key == window).map(|(_, days)| *days)
}

pub fn window_label(window: &str) -> Option<&'static str> {
    WINDOWS.iter().find(|(key, _)| *key == window).map(|(_, label)| *label)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub trailing: Option<u32>,
    pub end_labels: Option<bool>,
    pub log: bool,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub split: bool,
    pub unit: Option<Arc<str>>,
    pub share: Option<bool>,
    pub months: Option<Months>,
    pub placed: widget_data::legend_at::LegendAt,
    pub hidden: Vec<Arc<str>>,
}

impl Asked {
    pub fn of(options: &Options) -> Asked {
        let toggle = |spec: &OptionSpec| match options.get(spec.name) {
            Some(OptionValue::Toggle(on)) => Some(*on),
            _ => None,
        };
        let split = options.toggle(SPLIT);
        let share = match options.get(SHOW_AS) {
            Some(OptionValue::Choice(shown)) => Some(&**shown == SHARE),
            _ => None,
        };
        let custom = share != Some(true);
        Asked {
            trailing: trailing(options),
            end_labels: toggle(&END_LABELS).map(|on| on && !split),
            log: toggle(&LOG).unwrap_or(false) && !split,
            from: options.number(FROM.name).filter(|_| custom),
            to: options.number(TO.name).filter(|_| custom),
            split,
            unit: None,
            share,
            months: months(options),
            placed: legend_at(options),
            hidden: hidden(options),
        }
    }

    pub fn apply(&self, b: &mut TimeChartBuilder) {
        if let Some(hours) = self.trailing {
            b.window(Span::Trailing { hours });
        }
        if let Some(on) = self.end_labels {
            b.end_labels(on);
        }
        b.log(self.log);
        b.split(self.split);
        b.placed(self.placed);
        b.hidden(&self.hidden);
        if let Some(unit) = &self.unit {
            b.unit(unit);
        }
        if let Some(from) = self.from {
            b.min(Fixed::integer(i128::from(from)));
        }
        if let Some(to) = self.to {
            b.max(Fixed::integer(i128::from(to)));
        }
        if let Some(m) = self.months {
            b.months(m.fold);
            b.by_year(m.yearly);
        }
    }
}

pub fn trailing(options: &Options) -> Option<u32> {
    let hours = |days: u32| days.saturating_mul(HOURS_PER_DAY.unsigned_abs());
    if let Some(OptionValue::Choice(window)) = options.get(WINDOW.name) {
        return window_days(window).map(hours);
    }
    if options.choice(PLAYBACK) != RECENT {
        return None;
    }
    options.count(days(0).name).map(hours)
}
