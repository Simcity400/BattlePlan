use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW, TOP, contenders, countries};
use views::series::{self, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_bars::{BarsModel, Bind, Parts, Population as BarsPopulation};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Direction, Fixed, Format, TextValue, Value};
use widget_table::{Col, TableBuilder, TableModel, Who, kind};
use widget_time_chart::TimeChartModel;

use crate::score::{ABSENT, PART_AIR, PART_ARMY, PART_INDUSTRY, PART_LAND, PART_NAVY, PART_TOTAL, SCORE, TOTAL};
use crate::score_multipliers::{SCORE_MULTIPLIERS, all_zero};

const MULTIPLIERS: Read = Read { dataset: &SCORE_MULTIPLIERS, params: &[] };
const ZEROED: &str = "The game score is zero for every country: this recording's game ran all six score multipliers at 0, as its mod sets them.";

fn zeroed(beside: &Beside<'_>) -> bool {
    matches!(beside.of(&SCORE_MULTIPLIERS), Some(views::Side::Read(state)) if all_zero(state))
}

pub const RANK_BY: OptionSpec = OptionSpec {
    name: "rankBy",
    label: "Rank by",
    kind: OptionKind::Choice {
        choices: &[("total", "Total score"), ("army", "Army"), ("navy", "Navy"), ("air", "Air"), ("industry", "Industry"), ("land", "Land")],
        default: "total",
    },
};

const SPLIT: OptionSpec = OptionSpec { name: "split", label: "Show score parts", kind: OptionKind::Toggle { default: true } };

const LINE_OPTIONS: &[OptionSpec] = &[RANK_BY, TOP, FOLLOW, COUNTRIES];
const RACE_OPTIONS: &[OptionSpec] = &[RANK_BY, SPLIT, TOP, FOLLOW, COUNTRIES];
const TABLE_OPTIONS: &[OptionSpec] = &[RANK_BY, TOP, FOLLOW, COUNTRIES];

pub const LOOK: Look = Look { measure: "Total score", format: Format::Decimal1, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const ARMY_LOOK: Look = Look { measure: "Army score", format: Format::Decimal1, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const NAVY_LOOK: Look = Look { measure: "Navy score", format: Format::Decimal1, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const AIR_LOOK: Look = Look { measure: "Air score", format: Format::Decimal1, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const INDUSTRY_LOOK: Look = Look { measure: "Industry score", format: Format::Decimal1, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const LAND_LOOK: Look = Look { measure: "Land score", format: Format::Decimal1, decimals: TOTAL.decimals, step: true, absent: ABSENT };

const TABLE_ABSENT: &str = "The recording holds no score for this country at this hour.";
const TABLE_MISSING: &str = "The dataset holds no game scores";
const NO_NAME: &str = "The recording holds no name for this country.";

const COLUMNS: [(&str, &str, &str); 6] = [
    ("total", "Total score", "Army, navy and air scores times the total multiplier; industry and land are not in it."),
    ("army", "Army", "The game's army count times the army multiplier."),
    ("navy", "Navy", "The game's navy count times the navy multiplier."),
    ("air", "Air", "Planes counted over the air bases the country can use, weighted by each wing's missions, times the air multiplier."),
    ("industry", "Industry", "Factories counted as the game counts them, times the industry multiplier."),
    ("land", "Land", "The game's land count times the land multiplier."),
];

fn line_measure(options: &Options) -> (&'static Look, u32) {
    match options.choice(RANK_BY.name) {
        "army" => (&ARMY_LOOK, PART_ARMY),
        "navy" => (&NAVY_LOOK, PART_NAVY),
        "air" => (&AIR_LOOK, PART_AIR),
        "industry" => (&INDUSTRY_LOOK, PART_INDUSTRY),
        "land" => (&LAND_LOOK, PART_LAND),
        _ => (&LOOK, PART_TOTAL),
    }
}

fn score_key(options: &Options) -> (&'static str, &'static str) {
    match options.choice(RANK_BY.name) {
        "army" => ("army", "Army"),
        "navy" => ("navy", "Navy"),
        "air" => ("air", "Air"),
        "industry" => ("industry", "Industry"),
        "land" => ("land", "Land"),
        _ => ("total", "Total score"),
    }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, part) = line_measure(options);
    let chart = series::chart(look, &Lines::part(options, beside, part), slice, hour)?;
    if !zeroed(beside) {
        return Ok(chart);
    }
    let mut model = chart.into_model();
    model.spec.0.empty = Some(Arc::from(ZEROED));
    Valid::new(model).map_err(|e| e.to_string())
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, part) = line_measure(options);
    series::step(look, &Lines::part(options, beside, part), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "game-score",
    view: "lines",
    title: "Game score",
    group: "World",
    label: "Lines over time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &SCORE, params: &[] }, views::series::HOLDERS, MULTIPLIERS],
    options: LINE_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

fn matches_country(row_key: &str, wanted: &str) -> bool {
    row_key == wanted || row_key.split_once('#').is_some_and(|(tag, _)| tag == wanted)
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let (by, label) = score_key(options);
    let t = &state.table;
    let value_col = t.column(by).ok_or_else(|| TABLE_MISSING.to_owned())?;
    let chosen = options.countries(COUNTRIES.name);
    let follow = options.country(FOLLOW.name);
    let filtered = if chosen.is_empty() {
        let mut kept = Table::new(t.columns().to_vec());
        for row in t.rows() {
            let followed = follow.is_some_and(|tag| matches_country(row.key.as_str(), tag));
            let is_zero = row.cells[value_col].value().and_then(Value::exact).is_some_and(Fixed::is_zero);
            if is_zero && !followed {
                continue;
            }
            kept.push(row.key.clone(), row.cells.clone()).map_err(|e| format!("The game score race could not filter zero rows: {e:?}"))?;
        }
        kept
    } else {
        t.clone()
    };
    let split = by == "total" && options.toggle(SPLIT.name);
    let base = if split {
        Bind::race_with_parts(by, Parts::Columns(vec![Arc::from("army"), Arc::from("navy"), Arc::from("air")]))
    } else {
        Bind::race(by)
    };
    let bind = Bind {
        ranks: true,
        label: Some(Arc::from(label)),
        unit: Some(Arc::from("points")),
        format: Some(Format::Integer),
        ..countries(base, options)
    };
    let pop = BarsPopulation { refused: population.refused.clone(), unplaced: population.unplaced, breakdown: population.breakdown.clone() };
    let bars = widget_bars::project_population(&bind, &filtered, &pop, hour).map_err(|e| e.to_string())?;
    if !zeroed(beside) {
        return Ok(bars);
    }
    let mut model = bars.into_model();
    model.spec.0.empty = Some(Arc::from(ZEROED));
    Valid::new(model).map_err(|e| e.to_string())
}

pub static RACE: View = View {
    kind: "game-score",
    view: "race",
    title: "Game score",
    group: "World",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &crate::game_scores::GAME_SCORES, params: &[] }, MULTIPLIERS],
    options: RACE_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race)),
};

fn withheld(population: &Population) -> Option<String> {
    match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, 1) => Some("The ranking is incomplete: 1 contender is not placed.".to_owned()),
        (None, n) => Some(format!("The ranking is incomplete: {n} contenders are not placed.")),
    }
}

fn row_who(t: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>) -> Who {
    let text = match name.map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => text.clone(),
        _ => TextValue::NotRecorded(reason(NO_NAME)),
    };
    let mut who = Who::new(text);
    if let Some(Cell::Paint(p)) = paint.map(|c| t.cell(row, c)) {
        who = who.paint(*p);
    }
    if let Some(Cell::Art(a)) = art.map(|c| t.cell(row, c)) {
        who = who.art(a.clone());
    }
    who
}

fn scores(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let absent = reason(TABLE_ABSENT);
    let mut b = TableBuilder::new(hour);
    let first = b.who("country", "Country").pinned().id();
    let mut cols: Vec<(usize, &str, Col<kind::Figure>)> = Vec::with_capacity(COLUMNS.len());
    for &(key, label, hint) in &COLUMNS {
        let at = t.column(key).ok_or_else(|| TABLE_MISSING.to_owned())?;
        let format = t.columns()[at].format.clone();
        let id = b.figure(key, label, format).hint(hint).bars().absent(absent.clone()).id();
        cols.push((at, key, id));
    }
    let (sort_key, _) = score_key(options);
    let sort_col = cols.iter().find(|(_, k, _)| *k == sort_key).map(|(_, _, id)| *id).ok_or_else(|| TABLE_MISSING.to_owned())?;
    b.sort(sort_col, Direction::Descending);
    match withheld(population) {
        Some(why) => {
            b.warn(&why);
        }
        None => {
            b.ranked();
        }
    }
    if options.countries(COUNTRIES.name).is_empty()
        && let Some(top) = options.count(TOP.name)
    {
        b.top(top);
    }
    if let Some(follow) = options.country(FOLLOW.name) {
        b.follow(follow);
    }
    let found = contenders(options, t);
    let (name, paint, art) = (t.column(dataset::NAME.key), t.column(dataset::PAINT.key), t.column(dataset::ART.key));
    for &i in &found.rows {
        let key = t.rows()[i].key.as_str();
        let mut r = b.row(key).who(first, row_who(t, i, name, paint, art));
        for &(at, _, id) in &cols {
            r = r.value(id, t.cell(i, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())));
        }
        r.country(key.split_once('#').map_or(key, |(tag, _)| tag));
    }
    for tag in &found.missing {
        let none = reason(&format!("The recording holds no single row for {tag} at this hour."));
        let mut r = b.row(tag).who(first, Who::new(TextValue::from_option(Some(&**tag), none.clone())));
        for &(_, _, id) in &cols {
            r = r.value(id, Value::NotRecorded(none.clone()));
        }
        r.country(tag);
    }
    if zeroed(beside) {
        b.empty(ZEROED, None);
    } else if found.rows.is_empty() && found.missing.is_empty() {
        b.empty("No countries scored at this date.", None);
    }
    b.build().map_err(|e| e.to_string())
}

pub static TABLE: View = View {
    kind: "game-score",
    view: "table",
    title: "Game score",
    group: "World",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &crate::game_scores::GAME_SCORES, params: &[] }, MULTIPLIERS],
    options: TABLE_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(scores)),
};
