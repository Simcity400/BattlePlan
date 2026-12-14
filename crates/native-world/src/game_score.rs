use std::sync::Arc;

use dataset::State;
use dataset::rows::{label, reason};
use views::common::{COUNTRIES, FOLLOW, TOP, contenders, countries};
use views::series::{self, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_models::bars::{BarsModel, Bind, Parts, Population as BarsPopulation};
use dataset::factions::{FACTION, FACTION_NAME, FACTIONS};
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_data::body::{Empty, Pick};
use widget_data::{Direction, Fixed, Format, NumberFormat, TextValue, Value};
use widget_models::table::{Col, GroupId, TableBuilder, TableModel, TipLine, kind};
use widget_models::time_chart::TimeChartModel;

use crate::score::{ABSENT, PART_AIR, PART_ARMY, PART_INDUSTRY, PART_LAND, PART_NAVY, PART_TOTAL, SCORE, TOTAL};
use crate::score_multipliers::{self, SCORE_MULTIPLIERS};

const MULTIPLIERS: Read = Read { dataset: &SCORE_MULTIPLIERS, params: &[] };
const EVERY_COUNTRY: &str = "Every Country Scores 0";
const BY_PARTS: [&str; 3] = ["army", "navy", "air"];
const RANKED_BY: &str = "Ranked By";

struct Measure {
    key: &'static str,
    label: &'static str,
    zero: &'static str,
    rank: &'static str,
}

const MEASURES: [Measure; 6] = [
    Measure { key: "total", label: "Total Score", zero: EVERY_COUNTRY, rank: "Rank By Total Score" },
    Measure { key: "army", label: "Army", zero: "Every Army Score Is 0", rank: "Rank By Army" },
    Measure { key: "navy", label: "Navy", zero: "Every Navy Score Is 0", rank: "Rank By Navy" },
    Measure { key: "air", label: "Air", zero: "Every Air Score Is 0", rank: "Rank By Air" },
    Measure { key: "industry", label: "Industry", zero: "Every Industry Score Is 0", rank: "Rank By Industry" },
    Measure { key: "land", label: "Land", zero: "Every Land Score Is 0", rank: "Rank By Land" },
];

fn measure(by: &str) -> &'static Measure {
    MEASURES.iter().find(|m| m.key == by).unwrap_or(&MEASURES[0])
}

struct Zeroed {
    empty: Empty,
    live: Option<&'static str>,
}

fn zero_cause(beside: &Beside<'_>, by: &str) -> Option<String> {
    let Some(views::Side::Read(state)) = beside.of(&SCORE_MULTIPLIERS) else { return None };
    let zero = |key: &str| score_multipliers::zero(state, key);
    let cause = match by {
        "total" if zero("total") => "the total score".to_owned(),
        "total" if BY_PARTS.into_iter().all(zero) => "army, navy and air scores".to_owned(),
        "total" => return None,
        part if zero(part) => format!("{part} scores"),
        _ => return None,
    };
    Some(format!("This campaign multiplies {cause} by 0"))
}

fn zeroed(beside: &Beside<'_>, by: &str) -> Option<Zeroed> {
    let why = zero_cause(beside, by)?;
    let shown = measure(by);
    let live = MEASURES.iter().find(|m| m.key != by && zero_cause(beside, m.key).is_none());
    let pick = live.map(|m| Pick::new(RANK_BY.name, m.key, m.rank));
    Some(Zeroed { empty: Empty::because(shown.zero, &why).offering(pick), live: live.map(|m| m.key) })
}

struct Ranking {
    by: &'static str,
    zero: Option<Zeroed>,
}

impl Ranking {
    fn of(options: &Options, beside: &Beside<'_>) -> Ranking {
        let chosen = measure(options.choice(RANK_BY.name)).key;
        let zero = zeroed(beside, chosen);
        Ranking { by: zero.as_ref().and_then(|z| z.live).unwrap_or(chosen), zero }
    }

    fn nothing(&self) -> Option<&Empty> {
        self.zero.as_ref().filter(|z| z.live.is_none()).map(|z| &z.empty)
    }
}

fn factor(beside: &Beside<'_>, key: &str) -> Option<String> {
    let Some(views::Side::Read(state)) = beside.of(&SCORE_MULTIPLIERS) else { return None };
    if state.missing.is_some() {
        return None;
    }
    let at = state.table.column(key)?;
    let exact = state.table.rows().first()?.cells.get(at)?.value()?.exact()?;
    if exact == Fixed::integer(1) {
        return None;
    }
    let text = exact.to_string();
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    Some(format!("\u{d7}{text}"))
}

pub const RANK_BY: OptionSpec = OptionSpec {
    name: "rankBy",
    label: "Rank By",
    kind: OptionKind::Choice {
        choices: &[("total", "Total Score"), ("army", "Army"), ("navy", "Navy"), ("air", "Air"), ("industry", "Industry"), ("land", "Land")],
        default: "total",
    },
};

const SPLIT: OptionSpec = OptionSpec { name: "split", label: "Show Score Parts", kind: OptionKind::Toggle { default: true } };
const BY_FACTION: OptionSpec = OptionSpec { name: "factions", label: "Sort By Faction", kind: OptionKind::Toggle { default: false } };

const LINE_OPTIONS: &[OptionSpec] = &[RANK_BY, TOP, FOLLOW, COUNTRIES];
const RACE_OPTIONS: &[OptionSpec] = &[RANK_BY, SPLIT, TOP, FOLLOW, COUNTRIES, views::chart::legend_with(SPLIT.name), views::chart::HIDDEN];
const TABLE_OPTIONS: &[OptionSpec] = &[RANK_BY, BY_FACTION, TOP, FOLLOW, COUNTRIES];

pub const LOOK: Look = Look { measure: "Total Score", format: Format::Integer, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const ARMY_LOOK: Look = Look { measure: "Army Score", format: Format::Integer, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const NAVY_LOOK: Look = Look { measure: "Navy Score", format: Format::Integer, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const AIR_LOOK: Look = Look { measure: "Air Score", format: Format::Integer, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const INDUSTRY_LOOK: Look = Look { measure: "Industry Score", format: Format::Integer, decimals: TOTAL.decimals, step: true, absent: ABSENT };
const LAND_LOOK: Look = Look { measure: "Land Score", format: Format::Integer, decimals: TOTAL.decimals, step: true, absent: ABSENT };

const TABLE_ABSENT: &str = "The recording holds no score for this country at this hour.";
const TABLE_MISSING: &str = "Game scores were not recorded";

const COLUMNS: [(&str, &str, &str); 6] = [
    ("total", "Total Score", "Army, navy and air scores times the total multiplier; industry and land are not in it."),
    ("army", "Army", "The game's army count times the army multiplier."),
    ("navy", "Navy", "The game's navy count times the navy multiplier."),
    ("air", "Air", "Planes counted over the air bases the country can use, weighted by each wing's missions, times the air multiplier."),
    ("industry", "Industry", "Factories counted as the game counts them, times the industry multiplier."),
    ("land", "Land", "The game's land count times the land multiplier."),
];

fn line_measure(by: &str) -> (&'static Look, u32) {
    match by {
        "army" => (&ARMY_LOOK, PART_ARMY),
        "navy" => (&NAVY_LOOK, PART_NAVY),
        "air" => (&AIR_LOOK, PART_AIR),
        "industry" => (&INDUSTRY_LOOK, PART_INDUSTRY),
        "land" => (&LAND_LOOK, PART_LAND),
        _ => (&LOOK, PART_TOTAL),
    }
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let ranking = Ranking::of(options, beside);
    let (look, part) = line_measure(ranking.by);
    match ranking.nothing() {
        Some(empty) => series::empty_chart(look, slice, hour, empty),
        None => series::chart(look, &Lines::part(options, beside, part), slice, hour),
    }
}

fn drawn_measure(model: &TimeChartModel) -> Option<&str> {
    model.spec().empty.as_ref().filter(|_| model.keys().len() == 0).map(Empty::label)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let ranking = Ranking::of(options, beside);
    let (look, part) = line_measure(ranking.by);
    if ranking.nothing().is_some() || MEASURES.iter().any(|m| drawn_measure(model) == Some(m.zero)) || *model.spec().measure != *look.measure {
        *model = project(options, slice, beside, hour)?;
        return Ok(());
    }
    series::step(look, &Lines::part(options, beside, part), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "game-score",
    view: "lines",
    title: "Game Score",
    group: "World",
    label: "Lines Over Time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &SCORE, params: &[] }, views::series::HOLDERS, MULTIPLIERS],
    options: LINE_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

fn matches_country(row_key: &str, wanted: &str) -> bool {
    row_key == wanted || row_key.split_once('#').is_some_and(|(tag, _)| tag == wanted)
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let ranking = Ranking::of(options, beside);
    let (by, label) = (ranking.by, measure(ranking.by).label);
    let t = &state.table;
    let value_col = t.column(by).ok_or_else(|| TABLE_MISSING.to_owned()).map_err(views::not_recorded)?;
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
            kept.push(row.key.clone(), row.cells.clone()).map_err(|_| "The game score race could not be drawn at this hour".to_owned()).map_err(views::not_recorded)?;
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
        unit: Some(Arc::from("Points")),
        format: Some(Format::Integer),
        nothing: ranking.nothing().cloned(),
        ..countries(base, options)
    };
    let pop = BarsPopulation { refused: population.refused.clone(), unplaced: population.unplaced, breakdown: population.breakdown.clone() };
    widget_models::bars::project_population(&views::common::followed(bind, options, beside), &filtered, &pop, hour).map_err(views::not_built)
}

pub static RACE: View = View {
    kind: "game-score",
    view: "race",
    title: "Game Score",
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

const MULTIPLIERS_UNREAD: &str = "The score multipliers were not read beside the game scores";
const MULTIPLIER_ABSENT: &str = "The recording holds no score multiplier at this hour";
const FACTIONS_UNREAD: &str = "Faction membership was not read beside the game scores";
const NO_FACTION: &str = "No faction";

enum Faction {
    Member { key: String, order: i64, name: TextValue },
    Independent,
    Unknown(String),
}

struct Members<'s> {
    read: Result<(&'s State, usize, usize), String>,
}

impl<'s> Members<'s> {
    fn of(beside: &Beside<'s>) -> Self {
        let read = match beside.of(&FACTIONS) {
            Some(views::Side::Read(state)) => match (&state.missing, state.table.column(FACTION.key), state.table.column(FACTION_NAME.key)) {
                (Some(why), _, _) => Err(why.to_string()),
                (None, Some(faction), Some(name)) => Ok((state.as_ref(), faction, name)),
                _ => Err(FACTIONS_UNREAD.to_owned()),
            },
            Some(views::Side::Without(why)) => Err(why.to_string()),
            None => Err(FACTIONS_UNREAD.to_owned()),
        };
        Members { read }
    }

    fn faction(&self, key: &str) -> Faction {
        let (state, faction, name) = match &self.read {
            Err(why) => return Faction::Unknown(why.clone()),
            Ok(read) => *read,
        };
        let Some(row) = state.table.position(&RowKey::from(key)) else { return Faction::Independent };
        let Cell::Text(TextValue::Known(id)) = state.table.cell(row, faction) else { return Faction::Independent };
        let order = id.as_str().rsplit_once('#').and_then(|(_, n)| n.parse().ok()).unwrap_or(i64::MAX - 2);
        let name = match state.table.cell(row, name) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::from_option(Some(id.as_str()), reason(FACTIONS_UNREAD)),
        };
        Faction::Member { key: id.as_str().to_owned(), order, name }
    }
}

fn faction_tip(faction: &Faction) -> TipLine {
    let text = match faction {
        Faction::Member { name, .. } => name.clone(),
        Faction::Independent => TextValue::from_option(Some(NO_FACTION), label(NO_FACTION)),
        Faction::Unknown(why) => TextValue::NotRecorded(reason(why)),
    };
    TipLine { divider: true, ..TipLine::text("Faction", text) }
}

fn faction_group(b: &mut TableBuilder, faction: &Faction) -> GroupId {
    match faction {
        Faction::Member { key, order, name } => b.group(key, name.clone(), *order),
        Faction::Independent => b.group("no-faction", TextValue::from_option(Some(NO_FACTION), label(NO_FACTION)), i64::MAX),
        Faction::Unknown(why) => b.group("faction-not-recorded", TextValue::NotRecorded(reason(why)), i64::MAX - 1),
    }
}

fn multiplier_tips(beside: &Beside<'_>) -> Vec<TipLine> {
    let read = match beside.of(&SCORE_MULTIPLIERS) {
        Some(views::Side::Read(state)) => match &state.missing {
            Some(why) => Err(why.to_string()),
            None => Ok(state),
        },
        Some(views::Side::Without(why)) => Err(why.to_string()),
        None => Err(MULTIPLIERS_UNREAD.to_owned()),
    };
    let format = Format::Number(NumberFormat::new(5));
    let state = match read {
        Err(why) => return vec![TipLine { divider: true, ..TipLine::value("Multipliers", Value::NotRecorded(reason(&why)), format) }],
        Ok(state) => state,
    };
    COLUMNS
        .iter()
        .filter_map(|&(key, label, _)| {
            let value = state.table.column(key).filter(|_| !state.table.rows().is_empty()).and_then(|column| state.table.cell(0, column).value().cloned()).unwrap_or_else(|| Value::NotRecorded(reason(MULTIPLIER_ABSENT)));
            value.exact().is_none().then(|| TipLine::value(format!("{label} multiplier"), value, format.clone()))
        })
        .enumerate()
        .map(|(at, line)| TipLine { divider: at == 0, ..line })
        .collect()
}

fn scores(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let tips = multiplier_tips(beside);
    let members = Members::of(beside);
    let grouped = options.toggle(BY_FACTION.name);
    let t = &state.table;
    let absent = reason(TABLE_ABSENT);
    let mut b = TableBuilder::new(hour);
    let first = b.who("country", "Country").pinned().id();
    let ranking = Ranking::of(options, beside);
    let zero = ranking.zero.as_ref();
    let live = zero.and_then(|z| z.live);
    let shown_by = ranking.by;
    let scored = zero_cause(beside, shown_by).is_none();
    let mut cols: Vec<(usize, &str, Col<kind::Figure>)> = Vec::with_capacity(COLUMNS.len());
    for &(key, label, hint) in &COLUMNS {
        let at = t.column(key).ok_or_else(|| TABLE_MISSING.to_owned()).map_err(views::not_recorded)?;
        let format = t.columns()[at].format.clone();
        let times_zero = zero_cause(beside, key);
        let hint = match &times_zero {
            Some(why) => format!("{hint} {why}."),
            None => hint.to_owned(),
        };
        let times = times_zero.as_ref().map(|_| "\u{d7}0".to_owned()).or_else(|| factor(beside, key));
        let marked = |label: &str| times.as_ref().map_or_else(|| label.to_owned(), |times| format!("{label} {times}"));
        let column = b.figure(key, &marked(label), format).hint(&hint).bars().absent(absent.clone());
        let column = match key {
            _ if times_zero.is_some() && key != shown_by && scored => column.hidden(),
            _ if times_zero.is_some() && key != shown_by => column.optional(),
            "total" => column.short(&marked("Score")),
            "army" => column.priority(2),
            "navy" => column.priority(3),
            _ if key == shown_by || live.is_some() => column,
            _ => column.optional(),
        };
        let id = column.id();
        cols.push((at, key, id));
    }
    let sort_col = cols.iter().find(|(_, k, _)| *k == shown_by).map(|(_, _, id)| *id).ok_or_else(|| TABLE_MISSING.to_owned()).map_err(views::not_recorded)?;
    b.sort(sort_col, Direction::Descending);
    if let Some(zero) = zero {
        let ranked = live.map(|key| format!("{RANKED_BY} {}", measure(key).label));
        b.end_note(ranked.as_deref().unwrap_or(zero.empty.label())).empty(zero.empty.label(), zero.empty.why());
        if let Some(why) = zero.empty.why() {
            b.end_why(why);
        }
    } else {
        b.foot_unit("Points");
    }
    match withheld(population) {
        Some(why) => {
            b.warn(&why);
        }
        None if ranking.nothing().is_none() => {
            b.ranked();
        }
        None => {}
    }
    if options.countries(COUNTRIES.name).is_empty()
        && let Some(top) = options.count(TOP.name)
    {
        b.top(top);
    }
    if let Some(follow) = options.country(FOLLOW.name) {
        b.follow(match dataset::rows::holder(t, follow) {
            Ok(Some(at)) => t.rows()[at].key.as_str(),
            _ => follow,
        });
    }
    b.emphasis(options.emphasis());
    let found = contenders(options, t);
    let (name, paint, art) = (t.column(dataset::NAME.key), t.column(dataset::PAINT.key), t.column(dataset::ART.key));
    for &i in &found.rows {
        let key = t.rows()[i].key.as_str();
        let faction = members.faction(key);
        let group = grouped.then(|| faction_group(&mut b, &faction));
        let mut r = b.row(key).who(first, views::table::row_who(t, i, name, paint, art, options.country_colours()));
        for &(at, _, id) in &cols {
            r = r.value(id, t.cell(i, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())));
        }
        if let Some(group) = group {
            r = r.group(group);
        }
        r.tips([faction_tip(&faction)].into_iter().chain(tips.iter().cloned()).collect()).country(key.split_once('#').map_or(key, |(tag, _)| tag));
    }
    for tag in &found.missing {
        let none = format!("More than one country is listed for {tag} at this hour.");
        let faction = Faction::Unknown(none.clone());
        let group = grouped.then(|| faction_group(&mut b, &faction));
        let none = reason(&none);
        let mut r = b.row(tag).who(first, views::common::unheld_who(beside, tag, &none));
        for &(_, _, id) in &cols {
            r = r.value(id, Value::NotRecorded(none.clone()));
        }
        if let Some(group) = group {
            r = r.group(group);
        }
        r.tips([faction_tip(&faction)].into_iter().chain(tips.iter().cloned()).collect()).country(tag);
    }
    if zero.is_none() && found.rows.is_empty() && found.missing.is_empty() {
        b.empty("No Countries Scored", None);
    }
    b.build().map_err(views::not_built)
}

pub static TABLE: View = View {
    kind: "game-score",
    view: "table",
    title: "Game Score",
    group: "World",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &crate::game_scores::GAME_SCORES, params: &[] }, MULTIPLIERS, Read { dataset: &FACTIONS, params: &[] }, views::series::LABELS],
    options: TABLE_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(scores)),
};
