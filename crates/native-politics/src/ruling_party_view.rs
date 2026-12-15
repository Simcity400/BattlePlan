use dataset::rows::reason;
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Labels, Lines, LogWindow, Look, MarkerEntry, MarkerSet, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View, WindowSide};
use widget_data::Format;
use widget_data::model::{Cell, Paint, Table, Valid};
use widget_data::{Bound, Text, TextValue};
use widget_models::time_chart::{Form, TimeChartModel};

use crate::country_leaders::{COUNTRY_LEADERS, IDEOLOGY, LEADER, PARTY};
use crate::government_changes::{self, COL_COUNTRY, COL_DATE, COL_IDEOLOGY, GOVERNMENT_CHANGES};
use crate::parties::{ABSENT, PARTIES, TOKEN};
use crate::ruling_parties::{RULING_PARTIES, run_part, run_slot};

const POPULARITY_GAME_DECIMALS: u8 = 2;

const LOOK: Look = Look { measure: "Party Popularity", format: Format::RecordedPercent(POPULARITY_GAME_DECIMALS), decimals: 5, step: true, absent: ABSENT };

const PARTS: Parts = Parts { names: Names::Labels(&PARTIES), form: Form::Stacked, area: true, drawn: &[] };
const WHOLE: i128 = 100;

pub const UNIT: &str = "Popularity";
pub const NOT_LISTED: &str = "This ideology was not recorded at this hour, so its game name is shown";
pub const RULING: &str = "Ruling Party";
const RESTEPPED: &str = "A government change enters the chosen country's chart, so the chart is projected again";

const OPTIONS: &[OptionSpec] = &[COUNTRY, views::chart::AREA_CHART[0], views::chart::AREA_CHART[1], views::chart::LINES_LEGEND, views::chart::HIDDEN];

const READS: &[Read] = &[
    Read { dataset: &PARTIES, params: &[] },
    HOLDERS,
    Read { dataset: &PARTIES, params: &[] },
    Read { dataset: &GOVERNMENT_CHANGES, params: &[] },
    Read { dataset: &RULING_PARTIES, params: &[] },
    Read { dataset: &COUNTRY_LEADERS, params: &[] },
];

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::parts(options, beside, &PARTS).unit(UNIT)
}

fn party(parties: Option<&Table>, token: &str) -> (TextValue, Option<Paint>) {
    let found = parties.and_then(|t| {
        let (by, name, paint) = (t.column(TOKEN.key)?, t.column(dataset::NAME.key)?, t.column(dataset::PAINT.key)?);
        let row = (0..t.len()).find(|&row| t.cell(row, by).text().and_then(TextValue::text).is_some_and(|text| text.as_str() == token))?;
        Some((t.cell(row, name).text().cloned()?, t.cell(row, paint).paint()))
    });
    found.unwrap_or_else(|| (Text::new(token).map_or_else(|_| TextValue::NotRecorded(reason(NOT_LISTED)), |text| TextValue::Partial { text, reason: reason(NOT_LISTED), bound: Bound::Partial }), None))
}

fn party_of_part(parties: Option<&Table>, part: u32) -> Option<(TextValue, Option<Paint>)> {
    let t = parties?;
    let row = t.position(&widget_data::model::RowKey::new(format!("#{part}")))?;
    Some((t.cell(row, t.column(dataset::NAME.key)?).text().cloned()?, t.cell(row, t.column(dataset::PAINT.key)?).paint()))
}

fn ruling_markers(beside: &Beside<'_>, parties: Option<&Table>, stints: &[(u64, i32, i32)], first: i32, hour: i32, named: &[MarkerEntry]) -> Vec<MarkerEntry> {
    let Some(WindowSide::Read(slice)) = beside.window(&RULING_PARTIES) else { return Vec::new() };
    let (runs, _) = crate::idea_timelines::replay(slice, hour);
    let mut out = Vec::new();
    for run in runs {
        let slot = u64::from(run_slot(run.key));
        let Some(at) = stints.iter().filter(|&&(held, a, z)| held == slot && a <= hour && z >= first).map(|&(_, a, _)| run.start.max(a).max(first)).filter(|&at| at <= hour && run.end.is_none_or(|end| end >= at)).min() else { continue };
        let Some((title, paint)) = party_of_part(parties, run_part(run.key)) else { continue };
        if named.iter().any(|marker| marker.hour == at && marker.title == title) {
            continue;
        }
        out.push(MarkerEntry { key: format!("ruling:{slot}:{}:{at}", run_part(run.key)), hour: at, title, detail: Text::new(RULING).ok().map(TextValue::Known), art: None, paint });
    }
    out
}

pub fn markers(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> MarkerSet {
    let first = slice.window.first;
    let Some(tag) = series::single_country_tag(options) else { return MarkerSet::default() };
    let LogWindow::Page(page) = series::log_window(beside, &GOVERNMENT_CHANGES, hour) else { return MarkerSet::default() };
    let labels = Labels::of(beside);
    let Some(tenancy) = labels.tenancy() else { return MarkerSet::default() };
    let stints: Vec<(u64, i32, i32)> = tenancy.countries(tag).iter().flat_map(|&country| tenancy.stints(country, first, hour.max(first))).collect();
    let parties = match beside.of(&PARTIES) {
        Some(Side::Read(state)) if state.missing.is_none() => Some(&state.table),
        _ => None,
    };
    let mut out = Vec::new();
    for row in &page.rows {
        let cells = &row.occurrence.cells;
        let (Some(at), Some(slot)) = (cells.get(COL_DATE).and_then(series::int_cell), cells.get(COL_COUNTRY).and_then(series::int_cell)) else { continue };
        let (Ok(at), Ok(slot)) = (i32::try_from(at), u64::try_from(slot)) else { continue };
        if at < first || at > hour || !stints.iter().any(|&(held, a, z)| held == slot && a <= at && at <= z) {
            continue;
        }
        let (title, paint) = match cells.get(COL_IDEOLOGY).and_then(government_changes::token) {
            Some(token) => party(parties, token),
            None => (cells.get(COL_IDEOLOGY).and_then(Cell::text).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(government_changes::NO_IDEOLOGY))), None),
        };
        out.push(MarkerEntry { key: format!("government:{}", row.occurrence.id), hour: at, title, detail: None, art: None, paint });
    }
    let ruling = ruling_markers(beside, parties, &stints, first, hour, &out);
    out.extend(ruling);
    let covered = page.gaps.iter().any(|run| run.first <= first && run.last >= hour) || page.light.is_some() && page.gaps.is_empty() && out.is_empty();
    let gaps = if covered { Vec::new() } else { series::log_marker_gaps(&page) };
    MarkerSet { markers: out, gaps }
}

pub fn summary(options: &Options, beside: &Beside<'_>) -> Option<std::sync::Arc<str>> {
    let tag = series::single_country_tag(options)?;
    let Some(Side::Read(state)) = beside.of(&COUNTRY_LEADERS) else { return None };
    if state.missing.is_some() {
        return None;
    }
    let table = &state.table;
    let row = dataset::rows::holders(table, tag).find_map(|key| table.position(key))?;
    let parts: Vec<&str> = [LEADER, IDEOLOGY, PARTY]
        .into_iter()
        .filter_map(|column| table.column(column))
        .filter_map(|column| table.cell(row, column).text().and_then(TextValue::text).map(|text| text.as_str()))
        .collect();
    (!parts.is_empty()).then(|| std::sync::Arc::from(parts.join(" \u{b7} ")))
}

fn charted(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let mut model = series::chart_marked(&LOOK, &lines(options, beside), slice, hour, &markers(options, slice, beside, hour))?.into_model();
    model.spec.0.summary = summary(options, beside);
    model.spec.0.ruled = true;
    model.spec.0.soft = true;
    model.spec.0.axis.full = Some(widget_data::Fixed::integer(WHOLE));
    Valid::new(model).map_err(views::not_built)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let base = model.hour();
    let marker_moved = if hour < base {
        true
    } else if series::single_country_tag(options).is_none() {
        false
    } else {
        let gov_moved = match series::log_window(beside, &GOVERNMENT_CHANGES, hour) {
            LogWindow::Page(page) => page.rows.iter().any(|row| {
                row.occurrence
                    .cells
                    .get(COL_DATE)
                    .and_then(series::int_cell)
                    .and_then(|at| i32::try_from(at).ok())
                    .is_some_and(|at| at > base && at <= hour)
            }),
            _ => false,
        };
        let ruling_moved = match beside.window(&RULING_PARTIES) {
            Some(WindowSide::Read(ruling)) => ruling.window.gains(Some(base), hour, |g| !g.is_empty()),
            _ => false,
        };
        gov_moved || ruling_moved
    };
    if model.spec().summary != summary(options, beside) {
        *model = charted(options, slice, beside, hour)?;
        return Ok(());
    }
    if marker_moved {
        let held = model.markers.len();
        let now = markers(options, slice, beside, hour);
        if now.markers.len() != held {
            return Err(views::not_recorded(RESTEPPED));
        }
    }
    series::step(&LOOK, &lines(options, beside), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "ruling-party",
    view: "default",
    title: "Ruling Party",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its ruling party and popularity." }),
    program: Program::TimeChart(Stepping { project: charted, step, trailing: views::chart::trailing }),
};
