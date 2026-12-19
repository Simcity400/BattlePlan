use std::sync::Arc;

use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::log_sift::{Keep, Sift, Word};
use dataset::rows::reason;
use views::common::COUNTRY as CHOSEN;
use views::log::{LogProgram, REVERSED, Sort};
use views::series::{LABELS, Labels};
use views::{Beside, Choices, Family, OptionKind, OptionSpec, Options, Program, Read, Unset, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::building_types::BUILDING_TYPES;
use crate::construction_log::{self as log, LOG};

const READS: &[Read] = &[Read { dataset: &LOG, params: &[] }, LABELS, Read { dataset: &BUILDING_TYPES, params: &[] }];
pub const ARTWORK: OptionSpec = OptionSpec { name: "art", label: "Game Artwork", kind: OptionKind::Toggle { default: true } };
pub static TYPE_CHOICES: Choices = Choices {
    dataset: &BUILDING_TYPES,
    key: "",
    label: dataset::NAME.key,
    art: Some(dataset::ART.key),
    group: None,
    choose: "Choose Building Types",
    find: "Find A Building Type",
    every: None,
    unset: Unset::Every,
};
pub const TYPES: OptionSpec = OptionSpec { name: "types", label: "Building Types", kind: OptionKind::Rows(&TYPE_CHOICES) };
pub const ALL_PROJECTS: &str = "all";
pub const NEW_PROJECTS: &str = "new";
pub const REPAIR_PROJECTS: &str = "repair";
pub const PROJECTS: OptionSpec = OptionSpec {
    name: "projects",
    label: "Projects",
    kind: OptionKind::Choice { choices: &[(ALL_PROJECTS, "New And Repairs"), (NEW_PROJECTS, "New Buildings"), (REPAIR_PROJECTS, "Repairs")], default: ALL_PROJECTS },
};
pub const QUEUED: OptionSpec = OptionSpec { name: "queue", label: "In The Queue Only", kind: OptionKind::Toggle { default: false } };
pub const START: &str = "start";
pub const ORDER: OptionSpec = OptionSpec {
    name: views::log::ORDER,
    label: "Sort By",
    kind: OptionKind::Choice {
        choices: &[(views::log::DATE, "First Seen"), (START, "Date"), ("building", "Building"), ("country", "Country"), ("place", "Place"), ("factories", "Factories"), ("status", "Status")],
        default: views::log::DATE,
    },
};

const SORTS: &[Sort] = &[
    Sort { choice: views::log::DATE, shown: "", stored: log::FIRST_SEEN, descending: true, countries: false },
    Sort { choice: START, shown: "date", stored: log::DATE, descending: true, countries: false },
    Sort { choice: "building", shown: "building", stored: log::BUILDING, descending: false, countries: false },
    Sort { choice: "country", shown: "country", stored: log::COUNTRY, descending: false, countries: true },
    Sort { choice: "place", shown: "place", stored: log::PLACE, descending: false, countries: false },
    Sort { choice: "factories", shown: "factories", stored: log::FACTORIES, descending: true, countries: false },
    Sort { choice: "status", shown: "status", stored: log::STATUS, descending: false, countries: false },
];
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

fn column(at: usize) -> u8 {
    u8::try_from(at).expect("a construction log column fits a byte")
}

fn keys<'a>(words: impl IntoIterator<Item = &'a str>) -> Vec<Word> {
    words.into_iter().map(|word| Word::Key(Arc::from(word))).collect()
}

fn sift(options: &Options, beside: &Beside<'_>) -> Sift {
    let mut sift = Sift::default();
    let types = options.rows(TYPES.name);
    if !types.is_empty() {
        sift.keep.push(Keep::new(column(log::BUILDING_KEY), keys(types.iter().map(|key| &**key))));
    }
    match options.choice(PROJECTS.name) {
        NEW_PROJECTS => sift.keep.push(Keep::new(column(log::WORK), keys([log::NEW_WORK, log::BOTH_WORK]))),
        REPAIR_PROJECTS => sift.keep.push(Keep::new(column(log::WORK), keys([log::REPAIR_WORK, log::BOTH_WORK]))),
        _ => {}
    }
    if options.toggle(QUEUED.name) {
        let open = [log::BUILDING_NOW, log::REPAIRING, log::WAITING, log::OBSERVED].map(|word| Word::Text(Arc::from(word)));
        sift.keep.push(Keep::new(column(log::STATUS), open));
    }
    sift.order = views::log::ordered(SORTS, options, beside);
    sift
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
    views::log::stored(&mut t, &SORTS[1..], options);
    t.by_date(matches!(options.choice(ORDER.name), views::log::DATE | START));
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
        let item = match text(&cells[log::PLACE]).text() {
            Some(place) => item.note(place.as_str()),
            None => item,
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
        t.empty_matching(EMPTY, EMPTY_UNFILTERED);
    }
    t.build().map_err(views::not_built)
}

pub static CONSTRUCTION_LOG: View = View {
    kind: "construction-log",
    view: "default",
    title: "Construction Log",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[CHOSEN, TYPES, PROJECTS, QUEUED, ORDER, REVERSED, ARTWORK],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: construction_table, filter, sift })),
};
