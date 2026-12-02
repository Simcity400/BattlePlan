use dataset::State;
use views::common::COUNTRY;
use views::table::{Shown, TableLook, table};
use views::{Beside, Choices, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Unset, View};
use widget_core::Direction;
use widget_core::model::{Table, Valid};
use widget_table::TableModel;

use crate::faction_goals::{FACTION_GOALS, PROGRESS, STATE};
use crate::factions::{FACTION, FACTION_NAME, FACTIONS, of_country};

pub const NO_COUNTRY: &str = "Choose a country to see its faction's goals";

fn faction_of(country: &str, members: &State) -> Result<String, String> {
    of_country(members, country)?.map(|member| member.faction).ok_or_else(|| format!("{country} is in no faction at this hour"))
}

pub static FACTION_CHOICES: Choices = Choices {
    dataset: &FACTIONS,
    key: FACTION.key,
    label: FACTION_NAME.key,
    art: None,
    group: None,
    choose: "Choose a faction",
    find: "Find a faction",
    unset: Unset::Follow(faction_of),
};

pub const FACTION_OPTION: OptionSpec = OptionSpec { name: "faction", label: "Faction", kind: OptionKind::Row(&FACTION_CHOICES) };

const LOOK: TableLook = TableLook {
    who: "Goal",
    countries: false,
    shown: &[Shown::Figure(PROGRESS.key), Shown::Text(STATE.key)],
    sort: Some((PROGRESS.key, Direction::Descending)),
    ranked: false,
    absent: "The recording holds no figure for this goal at this hour.",
    missing: "The dataset holds no faction goals",
};

fn goals(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let faction = views::choices::one(options, beside, &FACTION_OPTION)?;
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let owner = t.column(FACTION.key).ok_or(LOOK.missing)?;
    let mut held = Table::new(t.columns().to_vec());
    for (at, row) in t.rows().iter().enumerate() {
        if matches!(t.cell(at, owner), widget_core::model::Cell::Text(widget_core::TextValue::Known(k)) if k.as_str() == faction.key) {
            held.push(row.key.clone(), row.cells.clone()).map_err(|e| format!("{e:?}"))?;
        }
    }
    if held.is_empty() {
        return Err("This faction holds no goals at this hour".to_owned());
    }
    table(&LOOK, options, &State::new(held), population, hour)
}

pub static TABLE: View = View {
    kind: "faction-goals",
    view: "default",
    title: "Faction goals",
    group: "Diplomacy",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &FACTION_GOALS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }],
    options: &[COUNTRY, FACTION_OPTION],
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
        assert_eq!(drawn(vec![faction("faction#999")]), Err("Faction faction#999 is not in this recording at this hour, so this view draws nothing".to_owned()), "a faction not among the hour's rows is named with its key, never swapped for another");
        assert!(view.unbound(&view.options(Vec::new()).unwrap()).is_some(), "with neither a country nor a faction the view asks for a country");
    }
}
