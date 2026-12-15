use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::construction_log::{self as log, LOG};

const READS: &[Read] = &[Read { dataset: &LOG, params: &[] }, LABELS];
pub const ARTWORK: OptionSpec = OptionSpec { name: "art", label: "Game Artwork", kind: OptionKind::Toggle { default: true } };
const FACTORIES: &str = "Factories";
const STARTED: &str = "Started";
const FINISHED: &str = "Finished";
const REMOVED: &str = "Removed";
const LEFT: &str = "Left The Queue";
const COST_PER_LEVEL: &str = "Cost Per Level";
const ROUTE_COST: &str = "Route Cost";

pub const EMPTY: &str = "No Matching Construction Projects";
pub const EMPTY_UNFILTERED: &str = "No Construction Projects";
const NOT_A_FIGURE: &str = "The log holds no figure here";

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&LOG, "country", options, CHOSEN.name)
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(NOT_A_FIGURE)),
    }
}

fn owner(labels: &Labels, cell: &Cell) -> Vec<Who> {
    match cell {
        Cell::Int(slot) => {
            let Ok(slot) = u64::try_from(*slot) else { return Vec::new() };
            let (name, paint, art) = labels.who(slot);
            let who = Who::new(name);
            let who = match paint {
                Some(paint) => who.paint(paint),
                None => who,
            };
            vec![match art {
                Some(art) => who.art(art),
                None => who,
            }]
        }
        Cell::Text(text) => vec![Who::new(text.clone())],
        _ => Vec::new(),
    }
}

fn factories(cells: &[Cell]) -> TextValue {
    match (&cells[log::FACTORIES], &cells[log::MOST_FACTORIES]) {
        (Cell::Int(count), Cell::Int(most)) => TextValue::from_option(Some(&format!("{count} / {most}")), reason(NOT_A_FIGURE)),
        (Cell::Int(count), _) => TextValue::from_option(Some(&count.to_string()), reason(NOT_A_FIGURE)),
        (Cell::Value(Value::NotApplicable(why)), _) => TextValue::NotApplicable(why.clone()),
        (Cell::Value(Value::NotRecorded(why)), _) => TextValue::NotRecorded(why.clone()),
        _ => TextValue::NotRecorded(reason(NOT_A_FIGURE)),
    }
}

fn hour_value(cell: &Cell) -> Option<Value> {
    match cell {
        Cell::Int(hour) => widget_data::Fixed::from_i64(*hour, 0).ok().map(Value::known),
        _ => None,
    }
}

fn tips(cells: &[Cell]) -> Vec<TipLine> {
    let mut tips = Vec::new();
    if let Cell::Int(_) = cells[log::FACTORIES] {
        tips.push(TipLine::text(FACTORIES, factories(cells)));
    }
    if let Some(started) = hour_value(&cells[log::DATE]) {
        tips.push(TipLine::value(STARTED, started, Format::Date));
    }
    if let Some(ended) = hour_value(&cells[log::ENDED]) {
        let label = match text(&cells[log::STATUS]).text().map(|t| t.as_str()) {
            Some(log::REMOVED) => REMOVED,
            Some(log::LEFT) => LEFT,
            _ => FINISHED,
        };
        tips.push(TipLine::value(label, ended, Format::Date));
    }
    let railway = matches!(cells[log::RAILWAY], Cell::Int(1));
    let amounts = [(if railway { ROUTE_COST } else { COST_PER_LEVEL }, log::COST), (log::LOG.columns[log::CONSTRUCTION_OUTPUT].label, log::CONSTRUCTION_OUTPUT), (log::LOG.columns[log::REPAIR_OUTPUT].label, log::REPAIR_OUTPUT)];
    for (label, at) in amounts {
        if let Cell::Value(amount @ (Value::Known(_) | Value::Zero | Value::Partial { .. })) = &cells[at] {
            tips.push(TipLine::value(label, amount.clone(), Format::Integer));
        }
    }
    if let Cell::Text(levels @ TextValue::Known(_)) = &cells[log::RAILWAY_LEVELS] {
        tips.push(TipLine::text(log::LOG.columns[log::RAILWAY_LEVELS].label, levels.clone()));
    }
    if let Some(provinces) = hour_value(&cells[log::ROUTE_PROVINCES]) {
        tips.push(TipLine::value(log::LOG.columns[log::ROUTE_PROVINCES].label, provinces, Format::Integer));
    }
    tips
}

fn status(cell: &Cell) -> (Status, bool) {
    let word = text(cell);
    let (mark, tone, muted) = match word.text().map(|t| t.as_str()) {
        Some(log::BUILDING_NOW | log::REPAIRING) => (StatusMark::Half, Tone::Positive, false),
        Some(log::WAITING | log::OBSERVED) => (StatusMark::Outline, Tone::Accent, false),
        Some(log::BUILT | log::REPAIRED | log::REPAIRED_AND_BUILT | log::COMPLETED) => (StatusMark::Fill, Tone::Plain, false),
        Some(log::REMOVED | log::LEFT) => (StatusMark::Dash, Tone::Grey, true),
        _ => (StatusMark::Outline, Tone::Grey, true),
    };
    (Status { word, mark, tone }, muted)
}

pub fn construction_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let artwork = options.toggle(ARTWORK.name);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").keep().id();
    let building = t.who("building", "Building").keep().id();
    let country = t.flags("country", "Country");
    let country = if options.country(CHOSEN.name).is_some() { country.optional() } else { country }.id();
    let state = t.status("status", "Status").keep().id();
    let place = t.text("place", "Place").id();
    let levels = t.text("levels", "Levels").id();
    let factory_col = t.text("factories", FACTORIES).inapplicable("").id();
    t.title(LOG.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let cells = &o.cells;
        let when = match cells[log::DATE] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
            _ => o.born,
        };
        let item = match &cells[log::ART] {
            Cell::Art(art) if artwork => Who::new(text(&cells[log::BUILDING])).art(art.clone()),
            _ => Who::new(text(&cells[log::BUILDING])),
        };
        let (word, muted) = status(&cells[log::STATUS]);
        let r = t
            .row(&format!("{}-{}", o.born, o.id))
            .hour(when)
            .at(date, when)
            .who(building, item)
            .flags(country, owner(&labels, &cells[log::COUNTRY]))
            .text(place, text(&cells[log::PLACE]))
            .text(levels, text(&cells[log::LEVELS]))
            .text(factory_col, factories(cells))
            .status(state, word)
            .tips(tips(cells));
        if muted {
            r.muted();
        }
    }
    t.counted(page.total, "Construction Project", "Construction Projects");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("{name} has queued no construction"), "No construction has been queued");
        t.empty_matching(EMPTY, EMPTY_UNFILTERED, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static CONSTRUCTION_LOG: View = View {
    kind: "construction-log",
    view: "default",
    title: "Construction Log",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, CHOSEN, ARTWORK],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: construction_table, filter, sift: views::log::searched })),
};
