use std::collections::HashMap;

use dataset::State;
use views::common::COUNTRIES;
use views::{Beside, Family, Options, Population, Program, Read, Side, View};
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_data::{Direction, Format, Reason, Text, TextValue, Value};
use widget_models::table::{Icon, TableBuilder, TableModel, TipLine, Who};

use crate::decorated::{CASUALTIES, DECORATED, LEVEL_NAME, PARENT, TEMPLATE};
use crate::division_choices::{DIVISION_CHOICES_DESC, KILLED};

const ABSENT: &str = "Not recorded for this division at this hour";
const MISSING: &str = "Decorated divisions were not recorded";
const NO_AWARD_ART: &str = "Medal artwork was not recorded for this division";
const UNNAMED_MEDAL: &str = "Unnamed medal";
const AWARDED: &str = "Awarded";
const NO_CHOICES: &str = "Division kills were not read";
const NOT_IN_CHOICES: &str = "This division's kills were not recorded at this hour";

type Kills<'a> = Result<(&'a Table, usize), Reason>;

fn kills<'a>(beside: &'a Beside<'_>) -> Kills<'a> {
    match beside.of(&DIVISION_CHOICES_DESC) {
        Some(Side::Read(state)) => match &state.missing {
            Some(why) => Err(reason(why)),
            None => state.table.column(KILLED.key).map(|at| (&state.table, at)).ok_or_else(|| reason(NO_CHOICES)),
        },
        Some(Side::Without(why)) => Err(reason(why)),
        None => Err(reason(NO_CHOICES)),
    }
}

fn killed(kills: &Kills<'_>, key: &str) -> Value {
    match kills {
        Ok((t, at)) => t.position(&RowKey::from(key)).and_then(|row| t.cell(row, *at).value().cloned()).unwrap_or_else(|| Value::NotRecorded(reason(NOT_IN_CHOICES))),
        Err(why) => Value::NotRecorded(why.clone()),
    }
}

pub const COUNTRY_UNNAMED: &str = "The recording names no country by this division's owner tag at this hour";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn withheld(population: &Population) -> Option<String> {
    let why = population.refused.as_ref().map(|r| r.as_str().to_owned());
    match (why, population.unplaced) {
        (_, 0) => None,
        (Some(why), 1) => Some(format!("{why} (1 division).")),
        (Some(why), n) => Some(format!("{why} ({n} divisions).")),
        (None, n) => Some(format!("{n} divisions are not ranked.")),
    }
}

pub fn decorated(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let t = &state.table;
    let kills = kills(beside);
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (parent, name, template_col, counter, country, flag, level_col) = (
        at(PARENT.key).map_err(views::not_recorded)?,
        at("name").map_err(views::not_recorded)?,
        at(TEMPLATE.key).map_err(views::not_recorded)?,
        at("counter").map_err(views::not_recorded)?,
        at("country").map_err(views::not_recorded)?,
        at("flag").map_err(views::not_recorded)?,
        at(LEVEL_NAME.key).map_err(views::not_recorded)?,
    );
    let medals_col = at("medals").map_err(views::not_recorded)?;
    let absent = reason(ABSENT);
    let text = |row: usize, column: usize| match t.cell(row, column) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(absent.clone()),
    };

    let mut award_icons: HashMap<String, Vec<Icon>> = HashMap::new();
    for row in 0..t.len() {
        let Cell::Text(TextValue::Known(of)) = t.cell(row, parent) else { continue };
        let Cell::Art(art) = t.cell(row, counter) else { continue };
        let named = match t.cell(row, name) {
            Cell::Text(tv) => tv.text().cloned().or_else(|| Text::new(&*art.short).ok()),
            _ => None,
        };
        let label = named.unwrap_or_else(|| Text::new(UNNAMED_MEDAL).expect("fixed text"));
        let count = t
            .cell(row, medals_col)
            .value()
            .and_then(Value::measured)
            .and_then(|v| u32::try_from(v.trunc()).ok())
            .filter(|&n| n > 1);
        award_icons.entry(of.as_str().to_owned()).or_default().push(Icon { art: art.clone(), name: label, count });
    }

    let mut b = TableBuilder::new(hour);
    b.noun("Division", "Divisions");
    let who = b.who("division", "Division").pinned().id();
    let flags = b.flags("country", "Country");
    let flags = if options.countries(COUNTRIES.name).len() == 1 { flags.optional() } else { flags }.id();
    let medals_spec = &t.columns()[medals_col];
    let medals_id = b.figure(&medals_spec.key, &medals_spec.label, Format::Integer).absent(absent.clone()).id();
    let awards_id = b.icons("awards", "Awards").unsortable().id();
    let level_id = b.text("experience", "Experience").id();
    let killed_id = b.figure(KILLED.key, KILLED.label, Format::Integer).absent(absent.clone()).id();
    let casualties_col = at(CASUALTIES.key).map_err(views::not_recorded)?;
    let casualties_spec = &t.columns()[casualties_col];
    let casualties_id = b.figure(&casualties_spec.key, &casualties_spec.label, Format::Integer).absent(absent.clone()).id();
    b.sort(medals_id, Direction::Descending);
    if let Some(why) = withheld(population) {
        b.warn(&why);
    }
    let chosen = options.countries(COUNTRIES.name);
    let countries = views::series::Labels::of(beside);
    for row in 0..t.len() {
        if !matches!(t.cell(row, parent), Cell::Empty) {
            continue;
        }
        let tag = text(row, country);
        let owner = tag.text().map(|t| t.as_str().split_once('#').map_or(t.as_str(), |(tag, _)| tag).to_owned());
        if !chosen.is_empty() && !owner.as_deref().is_some_and(|owner| chosen.iter().any(|c| &**c == owner)) {
            continue;
        }
        let div_name = text(row, name);
        let tpl_name = text(row, template_col);
        let mut division = Who::new(div_name.clone());
        if let Cell::Art(a) = t.cell(row, counter) {
            division = division.art(a.clone());
        }
        if let Some(tpl) = tpl_name.text()
            && div_name.text().map(Text::as_str) != Some(tpl.as_str())
        {
            division = division.note(tpl.as_str());
        }
        let country_name = owner.as_deref().and_then(|owner| countries.tag_name(owner)).and_then(|name| Text::new(name.as_str()).ok());
        let mut flagged = Who::new(country_name.map_or_else(|| TextValue::NotRecorded(reason(COUNTRY_UNNAMED)), TextValue::Known));
        if let Cell::Art(a) = t.cell(row, flag) {
            flagged = flagged.art(a.clone());
        }
        let key = t.rows()[row].key.as_str();
        let mut r = b
            .row(key)
            .who(who, division)
            .flags(flags, vec![flagged])
            .value(medals_id, t.cell(row, medals_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())))
            .text(level_id, text(row, level_col));
        match award_icons.remove(key) {
            Some(icons) if !icons.is_empty() => {
                let rundown = icons
                    .iter()
                    .enumerate()
                    .map(|(at, icon)| {
                        let times = icon.count.map_or_else(|| AWARDED.to_owned(), |n| format!("\u{d7}{n}"));
                        let line = TipLine::text(icon.name.as_str(), Text::new(times).map_or_else(|_| TextValue::NotRecorded(absent.clone()), TextValue::Known));
                        if at == 0 { line.divider() } else { line }
                    })
                    .collect();
                r = r.icons(awards_id, icons).tips(rundown);
            }
            _ => r = r.icons_missing(awards_id, reason(NO_AWARD_ART)),
        }
        r = r.value(killed_id, killed(&kills, key)).value(casualties_id, t.cell(row, casualties_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())));
        if let Some(owner) = owner {
            r.country(&owner);
        }
    }
    let why = match chosen {
        [] => Some("No division has earned a decoration".to_owned()),
        tags => views::series::Labels::of(beside).names_of(tags).map(|names| format!("No division of {names} has earned a decoration")),
    }
    .filter(|_| withheld(population).is_none());
    b.empty("No Decorated Divisions", why.as_deref());
    b.build().map_err(views::not_built)
}

fn program(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    decorated(options, state, population, beside, hour)
}

pub static TABLE: View = View {
    kind: "most-decorated-divisions",
    view: "default",
    title: "Most Decorated Divisions",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &DECORATED, params: &[] }, Read { dataset: &DIVISION_CHOICES_DESC, params: &[] }, views::series::HOLDERS],
    options: &[COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(program)),
};
