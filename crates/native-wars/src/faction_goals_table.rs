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

pub fn no_faction() -> Why {
    Why::sentence(NO_FACTION)
}

pub fn named_absence(why: &Why, options: &views::Options, beside: &views::Beside<'_>) -> Why {
    let name = || options.country(views::common::COUNTRY.name).and_then(|tag| views::series::Labels::of(beside).tag_name(tag));
    match name().filter(|_| *why == no_faction()) {
        Some(name) => Why::sentence(&format!("{name} is in no faction at this date")),
        None => why.clone(),
    }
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

pub static FACTION_CHOICES: Choices = Choices {
    dataset: &FACTIONS,
    key: FACTION.key,
    label: FACTION_NAME.key,
    art: None,
    group: None,
    choose: "Choose A Faction",
    find: "Find A Faction",
    every: None,
    unset: Unset::Follow(faction_of),
};

pub const FACTION_OPTION: OptionSpec = OptionSpec { name: "faction", label: "Faction", kind: OptionKind::Row(&FACTION_CHOICES) };

pub const NO_MATCHING_GOALS: &str = "No Matching Faction Goals";

pub const GOALS_FILTER: OptionSpec = OptionSpec {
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
        Some("In progress" | "Completing" | "Cancelling") => StatusMark::Half,
        Some("Completed") => StatusMark::Fill,
        Some("Cancelled") => StatusMark::Cross,
        _ => StatusMark::Outline,
    }
}

fn state_tone(state: Option<&str>) -> Tone {
    match state {
        Some("In progress" | "Completing") => Tone::Accent,
        Some("Completed") => Tone::Positive,
        Some("Cancelling") => Tone::Warning,
        Some("Cancelled") => Tone::Grey,
        _ => Tone::Plain,
    }
}

const STATE_RANK: &str = "state-rank";

fn state_rank(state: Option<&str>) -> i64 {
    match state {
        Some("In progress" | "Completing") => 0,
        Some("Cancelling") => 1,
        Some("Completed") => 2,
        Some("Cancelled") => 3,
        _ => 4,
    }
}

fn matches_filter(filter: &str, state: Option<&str>, key: &str) -> bool {
    match filter {
        "in-progress" => matches!(state, Some("In progress" | "Completing" | "Cancelling")) || (state.is_none() && key.contains("/held#")),
        "completed" => state == Some("Completed") || (state.is_none() && key.contains("/completed#")),
        _ => true,
    }
}

pub const HELD_IN: &str = "Held in";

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
    let faction = match views::choices::one_followed(options, beside, &FACTION_OPTION)? {
        Followed::Row(faction) => faction,
        Followed::Absent(_) => return Err(views::choices::not_here(&FACTION_OPTION)),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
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
    group: "Diplomacy",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &FACTION_GOALS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }, views::series::HOLDERS],
    options: &[COUNTRY, FACTION_OPTION, GOALS_FILTER],
    program: Program::Stamped(views::Stamped::Table(goals)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use views::{OptionValue, Program};

    use crate::faction_tests::{EMBER, GREY, country, members_side, states, tag};
    use crate::factions::key;

    #[test]
    fn a_chosen_faction_shows_its_own_goals_an_unset_one_follows_the_country_and_one_gone_by_the_hour_is_named() {
        let view = &super::TABLE;
        let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("faction goals is a table") };
        assert_eq!(view.hosted(), Ok(()), "the faction's choices are read beside the goals");
        let state = states(&crate::faction_goals::DATASET).remove(&10).unwrap();
        let sides = [members_side(10)];
        let beside = views::Beside::new(view.beside(), &sides);
        let population = dataset::rows::population(&state);
        let faction = |faction: &str| ("faction".to_owned(), OptionValue::Row(Some(Arc::from(faction))));
        let drawn = |given: Vec<(String, OptionValue)>| program(&view.options(given).unwrap(), &state, &population, &beside, 10).map(|model| model.len());
        assert_eq!(drawn(country(&tag(2))), Ok(5), "unset, it follows the country's faction");
        let mut chosen = country(&tag(2));
        chosen.push(faction(&key(GREY)));
        assert_eq!(drawn(chosen), Ok(1), "set, the chosen faction is shown whatever the country's own");
        let alone = view.options(vec![faction(&key(EMBER))]).unwrap();
        assert!(view.unbound(&alone).is_none(), "a chosen faction needs no country");
        assert_eq!(drawn(vec![faction(&key(EMBER))]), Ok(5));
        assert_eq!(drawn(vec![faction("faction#999")]), Err(views::choices::chosen_gone(&super::FACTION_OPTION, false)), "a faction not among the hour's rows is gone, with the faction chooser, never swapped for another");
        assert!(view.unbound(&view.options(Vec::new()).unwrap()).is_some(), "with neither a country nor a faction the view asks for a country");

        let full = program(&view.options(country(&tag(2))).unwrap(), &state, &population, &beside, 10).unwrap();
        let held0 = full.rows().position(&widget_data::model::RowKey::from(crate::faction_tests::pool_row(EMBER, "held#0").as_str())).unwrap();
        let done0 = full.rows().position(&widget_data::model::RowKey::from(crate::faction_tests::pool_row(EMBER, "completed#0").as_str())).unwrap();
        assert!(!full.rows().info(held0).muted, "active goal is not muted");
        assert!(full.rows().info(done0).muted, "completed goal is muted");
        let state_col = full.column(crate::faction_goals::STATE.key).unwrap();
        assert_eq!(full.spec().sort.map(|(c, d)| (usize::from(c), d)), Some((state_col, widget_data::Direction::Ascending)), "goals sort by state, those in progress first, so a completed goal never sits among them");
        assert!(held0 < done0, "a held goal comes before a completed one");
        assert_eq!(full.rows().info(held0).tip_note.as_deref(), Some("Unite every member under one banner."));
        assert!(full.rows().info(held0).tips.iter().any(|l| &*l.label == "Term"));
        assert!(!full.rows().info(held0).tips.iter().any(|l| &*l.label == super::HELD_IN), "a held goal sits in its faction's slots, so it says no collection");
        let held_in = full.rows().info(done0).tips.iter().find(|l| &*l.label == super::HELD_IN).map(|l| format!("{:?}", l.figure));
        assert!(held_in.as_deref().is_some_and(|v| v.contains("The faction’s completed goals")), "a completed goal is held in the faction's completed goals: {held_in:?}");
        let held1 = full.rows().position(&widget_data::model::RowKey::from(crate::faction_tests::pool_row(EMBER, "held#1").as_str())).unwrap();
        assert_eq!(full.rows().info(held1).tip_note, None, "a goal with no recorded description has no note, never a sentence about what is missing");

        let mut in_prog = country(&tag(2));
        in_prog.push(("status".to_owned(), OptionValue::Choice(Arc::from("in-progress"))));
        assert_eq!(drawn(in_prog), Ok(3), "in-progress filter shows only held goals");
        let mut completed = country(&tag(2));
        completed.push(("status".to_owned(), OptionValue::Choice(Arc::from("completed"))));
        assert_eq!(drawn(completed), Ok(1), "completed filter shows only completed goals");
    }
}
