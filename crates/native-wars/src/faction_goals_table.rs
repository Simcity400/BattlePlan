use dataset::rows::reason;
use dataset::{ART, NAME, State};
use views::common::COUNTRY;
use views::{Beside, Choices, Choose, Family, Followed, OptionKind, OptionSpec, Options, Population, Program, Read, Unset, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Direction, Fixed, Format, NumberFormat, Percent, Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::faction_goals::{DESCRIPTION, FACTION_GOALS, PROGRESS, STATE, TERM};
use widget_data::body::Why;
use crate::factions::{FACTION, FACTION_NAME, FACTIONS, of_country};

pub const NO_COUNTRY: &str = "Choose a country to see its faction's goals";
const NO_GOALS: &str = "No Faction Goals";
pub const NO_FACTION: &str = "Not in a faction at this date";

pub(crate) fn no_faction() -> Why {
    Why::sentence(NO_FACTION)
}

const ABSENT: &str = "The recording holds no figure for this goal at this hour.";
const MISSING: &str = "Faction goals were not recorded";
const NO_NAME: &str = "The recording holds no name for this goal.";

fn faction_of(country: &str, members: &State) -> Result<Followed<String>, String> {
    Ok(match of_country(members, country)? {
        Some(member) => Followed::Row(member.faction),
        None => largest(members).map_or_else(|| Followed::Absent(no_faction()), Followed::Row),
    })
}

fn largest(members: &State) -> Option<String> {
    let t = &members.table;
    let column = t.column(FACTION.key)?;
    let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for at in 0..t.len() {
        if let Cell::Text(TextValue::Known(faction)) = t.cell(at, column) {
            *counts.entry(faction.as_str()).or_default() += 1;
        }
    }
    counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0))).map(|(faction, _)| faction.to_owned())
}

fn no_goals(hour: i32, said: &str, _: Option<&str>) -> Result<Valid<TableModel>, views::Blocked> {
    let mut b = TableBuilder::new(hour);
    b.who("item", "Goal");
    b.empty(said);
    b.build().map_err(views::not_built)
}

pub(crate) static FACTION_CHOICES: Choices = Choices {
    dataset: &FACTIONS,
    key: FACTION.key,
    label: FACTION_NAME.key,
    art: Some(crate::factions::FACTION_FLAG.key),
    group: None,
    choose: "Choose A Faction",
    find: "Find A Faction",
    every: None,
    unset: Unset::Follow(faction_of),
};

pub(crate) const FACTION_OPTION: OptionSpec = OptionSpec { name: "faction", label: "Faction", kind: OptionKind::Row(&FACTION_CHOICES) };

pub(crate) const NO_MATCHING_GOALS: &str = "No Matching Faction Goals";

pub(crate) const GOALS_FILTER: OptionSpec = OptionSpec {
    name: "status",
    label: "Status",
    kind: OptionKind::Choice {
        choices: &[("all", "All"), ("in-progress", "In Progress"), ("completed", "Completed")],
        default: "all",
    },
};

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason(NO_NAME)), TextValue::Known)
}

fn state_mark(state: Option<&str>) -> StatusMark {
    match state {
        Some("In Progress" | "Completing" | "Cancelling") => StatusMark::Half,
        Some("Completed") => StatusMark::Fill,
        Some("Cancelled") => StatusMark::Cross,
        _ => StatusMark::Outline,
    }
}

fn state_tone(state: Option<&str>) -> Tone {
    match state {
        Some("In Progress" | "Completing") => Tone::Accent,
        Some("Completed") => Tone::Positive,
        Some("Cancelling") => Tone::Warning,
        Some("Cancelled") => Tone::Grey,
        _ => Tone::Plain,
    }
}

const STATE_RANK: &str = "state-rank";

fn state_rank(state: Option<&str>) -> i64 {
    match state {
        Some("In Progress" | "Completing") => 0,
        Some("Cancelling") => 1,
        Some("Completed") => 2,
        Some("Cancelled") => 3,
        _ => 4,
    }
}

fn matches_filter(filter: &str, state: Option<&str>, key: &str) -> bool {
    match filter {
        "in-progress" => matches!(state, Some("In Progress" | "Completing" | "Cancelling")) || (state.is_none() && key.contains("/held#")),
        "completed" => state == Some("Completed") || (state.is_none() && key.contains("/completed#")),
        _ => true,
    }
}

pub(crate) const HELD_IN: &str = "Held in";

fn held_in(key: &str) -> Option<&'static str> {
    if key.contains("/completed#") {
        Some("The faction’s completed goals")
    } else if key.contains("/cancelled#") {
        Some("The faction’s cancelled goals")
    } else {
        None
    }
}

fn goals(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let faction = match crate::faction_pooled_strength::pick_faction(options, beside)? {
        Followed::Row(faction) => faction,
        Followed::Absent(_) => return Err(views::choices::not_here(&FACTION_OPTION)),
    };
    views::recorded(state)?;
    let t = &state.table;
    let owner = t.column(FACTION.key).ok_or(MISSING).map_err(views::not_recorded)?;
    let name_col = t.column(NAME.key).ok_or(MISSING).map_err(views::not_recorded)?;
    let progress_col = t.column(PROGRESS.key).ok_or(MISSING).map_err(views::not_recorded)?;
    let state_col = t.column(STATE.key).ok_or(MISSING).map_err(views::not_recorded)?;
    let art_col = t.column(ART.key);
    let term_col = t.column(TERM.key);
    let desc_col = t.column(DESCRIPTION.key);

    let filter = options.choice(GOALS_FILTER.name);
    let mut faction_rows: Vec<usize> = Vec::new();
    for (at, row) in t.rows().iter().enumerate() {
        if !row.key.as_str().ends_with("/manifest") && matches!(t.cell(at, owner), Cell::Text(TextValue::Known(k)) if k.as_str() == faction.key) {
            faction_rows.push(at);
        }
    }
    let text_at = |at: usize, col: usize| match t.cell(at, col) {
        Cell::Text(tv) => tv.text().map(|t| t.as_str().to_owned()),
        _ => None,
    };
    faction_rows.sort_by_cached_key(|&at| (state_rank(text_at(at, state_col).as_deref()), text_at(at, name_col)));
    if faction_rows.is_empty() {
        return no_goals(hour, NO_GOALS, Some("This faction holds no goals at this hour"));
    }

    let mut b = TableBuilder::new(hour);
    b.noun("Goal", "Goals");
    let heading = b.pane(&faction.key, faction.name, faction.flag);
    let who_col = b.who("item", "Goal").pinned().id();
    let prog_col = b
        .figure(PROGRESS.key, PROGRESS.label, Format::Number(NumberFormat::new(1).percent(Percent::Points)))
        .bars()
        .absent(reason(ABSENT))
        .id();
    let rank_col = b.figure(STATE_RANK, STATE.label, Format::Integer).hidden().id();
    let status_col = b.status(STATE.key, STATE.label).keep().sort_by(rank_col).id();
    b.sort(status_col, Direction::Ascending).product_ties();

    let mut shown = 0usize;
    for at in faction_rows {
        let row = &t.rows()[at];
        let state_tv = match t.cell(at, state_col) {
            Cell::Text(tv) => tv.clone(),
            _ => TextValue::NotRecorded(reason("The goal's state was not recorded at this hour")),
        };
        let state_str = state_tv.text().map(Text::as_str);
        if !matches_filter(filter, state_str, row.key.as_str()) {
            continue;
        }
        shown += 1;
        let name_tv = match t.cell(at, name_col) {
            Cell::Text(tv) => tv.clone(),
            _ => TextValue::NotRecorded(reason(NO_NAME)),
        };
        let mut who = Who::new(name_tv);
        if let Some(col) = art_col
            && let Cell::Art(art) = t.cell(at, col)
        {
            who = who.art(art.clone());
        }
        let progress = match t.cell(at, progress_col) {
            Cell::Value(v) => v.clone(),
            _ => Value::NotRecorded(reason(ABSENT)),
        };
        let tone = state_tone(state_str);
        let mark = state_mark(state_str);
        let muted = matches!(state_str, Some("Completed" | "Cancelled"));
        let mut tips = Vec::new();
        if let Some(col) = term_col
            && let Cell::Text(term_tv) = t.cell(at, col)
        {
            tips.push(TipLine::text("Term", term_tv.clone()));
        }
        if let Some(list) = held_in(row.key.as_str()) {
            tips.push(TipLine::text(HELD_IN, known_text(list)));
        }
        let mut out = b
            .row(row.key.as_str())
            .pane(heading)
            .who(who_col, who)
            .value(prog_col, progress)
            .value(rank_col, Value::known(Fixed::from(state_rank(state_str))))
            .status(status_col, Status { word: state_tv, mark, tone });
        if muted {
            out = out.muted();
        }
        if !tips.is_empty() {
            out = out.tips(tips);
        }
        if let Some(col) = desc_col
            && let Cell::Text(TextValue::Known(desc)) = t.cell(at, col)
        {
            out = out.tip_note(desc.as_str());
        }
        let _ = out;
    }
    if shown == 0 {
        let ask = views::Ask::titled(NO_MATCHING_GOALS);
        return Err(views::Blocked::NoMatch(ask.offering(widget_data::body::Action::Pick(widget_data::body::Pick::new(GOALS_FILTER.name, "all", views::log::CLEAR_FILTER)))));
    }
    b.build().map_err(views::not_built)
}

pub static TABLE: View = View {
    kind: "faction-goals",
    view: "default",
    title: "Faction Goals",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &FACTION_GOALS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }, views::series::HOLDERS],
    options: &[COUNTRY, FACTION_OPTION, GOALS_FILTER],
    program: Program::Stamped(views::Stamped::Table(goals)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};
