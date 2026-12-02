use super::{
    WarName,
    inputs::{Goal, Held, Hour, RunWars},
    native::Pair,
};
use dashboard_base::catalogue::{self, Catalogue};
use content_reader_country_names::country_names::CountryNames;
use content_reader_localisation::localisation::Argument;
use game_model::war_overview;

pub(super) fn unknown(reason: impl Into<String>) -> WarName {
    WarName {
        text: "Not recorded".into(),
        known: false,
        reason: Some(reason.into()),
        key: None,
    }
}

pub(super) struct Facts<'a> {
    pub cat: &'a Catalogue,
    pub inputs: &'a RunWars,
    pub prefix: Option<&'a [u8]>,
    pub at: i32,
}

fn sides(hour: &Hour, p: Pair) -> (u32, u32, u32) {
    war_overview::naming_sides(&hour.world.relations[&p])
}

pub(super) fn first_goal(inputs: &RunWars, hour: &Hour, p: Pair, at: i32) -> Result<Option<Goal>, String> {
    let (_, _, side) = sides(hour, p);
    let owned = hour
        .goal_owned
        .get(&p)
        .ok_or("Not recorded: representative's owned goal list")?;
    if war_overview::goal_count(owned.first_goal_count, owned.second_goal_count, side) == 0 {
        return Ok(None);
    }
    let key = war_overview::goal_key(owned.owner, owned.ordinal, side);
    match inputs.goals.at(key, at) {
        Some(Held::Value(goal)) => Ok(Some(*goal)),
        Some(Held::Unknown) => Err("Not recorded: a cell of the instigator's first war goal".into()),
        Some(Held::Gone) | None => Err("Not recorded: instigator's first war goal".into()),
    }
}

pub(super) fn goal_country(hour: &Hour, goal: &Goal) -> Result<Option<u32>, String> {
    if goal.resolved == 0 || goal.country_count == 0 {
        return Ok(None);
    }
    if goal.first_country == 0 {
        return Ok(Some(0));
    }
    hour.raw_to_slot
        .get(&goal.first_country)
        .copied()
        .map(Some)
        .ok_or_else(|| "Not recorded: first goal's country naming link".into())
}

pub(super) fn country(names: &CountryNames<'_>, slot: u32) -> Option<String> {
    names
        .name(slot)
        .and_then(|name| catalogue::plain_text(&name))
        .ok()
}

struct Shared {
    instigator: u32,
    defender: u32,
    keys: war_overview::NameKeys,
    extra_exists: bool,
    pair_exists: bool,
    arguments: Result<Arguments, String>,
}

struct Arguments {
    first: String,
    second: String,
    first_country: String,
    second_country: String,
    state: Option<String>,
    country: Option<(String, String)>,
}

pub(super) fn name(facts: &Facts<'_>, names: &CountryNames<'_>, hour: &Hour, p: Pair) -> WarName {
    let shared = match shared_part(facts, names, hour, p) {
        Ok(shared) => shared,
        Err(reason) => return unknown(reason),
    };
    let allied = |target: u32| hour.world.allied(hour.view, hour.recorded_view, target);
    let extra = match war_overview::extra_name(shared.extra_exists, allied, shared.instigator, shared.defender) {
        Ok(extra) => extra,
        Err(reason) => return unknown(reason),
    };
    let key = shared.keys.chosen(extra, shared.pair_exists).to_owned();
    let arguments = match &shared.arguments {
        Ok(arguments) => arguments,
        Err(reason) => return unknown(reason.clone()),
    };
    match text(facts.cat, &key, arguments) {
        Ok(text) => WarName {
            text,
            known: true,
            reason: None,
            key: Some(key),
        },
        Err(reason) => unknown(reason),
    }
}

fn text(cat: &Catalogue, key: &str, arguments: &Arguments) -> Result<String, String> {
    let [first, second, first_country, second_country, order] = war_overview::NAME_ARGUMENTS;
    let mut held = vec![
        (first, Argument::Text(&arguments.first)),
        (second, Argument::Text(&arguments.second)),
        (first_country, Argument::Text(&arguments.first_country)),
        (second_country, Argument::Text(&arguments.second_country)),
        (order, Argument::Text("")),
    ];
    if let Some(state) = &arguments.state {
        held.push((war_overview::NAME_STATE, Argument::Text(state)));
    }
    if let Some((name, adj)) = &arguments.country {
        let [country, adjective] = war_overview::NAME_COUNTRY;
        held.push((country, Argument::Text(name)));
        held.push((adjective, Argument::Text(adj)));
    }
    catalogue::localised_with(&cat.localisation, key, &held, catalogue::View::Plain)
}

fn state_name(facts: &Facts<'_>, id: u32) -> Result<String, String> {
    let (custom, owner) = match facts.inputs.states.at(u128::from(id), facts.at) {
        Some(Held::Value(names)) => names,
        Some(Held::Unknown) => return Err(format!("state {id}: states: a name cell is not recorded")),
        Some(Held::Gone) | None => return Err(format!("state {id}: states: no row at this hour")),
    };
    dashboard_text::scripted_text::plain_state_name_of(&facts.cat.localisation, facts.cat.scripted_content()?, id, custom, owner)
}

fn shared_part(facts: &Facts<'_>, names: &CountryNames<'_>, hour: &Hour, p: Pair) -> Result<Shared, String> {
    let cat = facts.cat;
    let localisation = &cat.localisation;
    let (instigator, defender, _) = sides(hour, p);
    let goal = first_goal(facts.inputs, hour, p, facts.at)?.filter(|goal| goal.resolved != 0);
    let prefix = facts.prefix.ok_or("native war naming prefix is missing")?;
    let prefix = std::str::from_utf8(prefix).map_err(|_| "native war naming prefix is not UTF-8")?;
    let mut override_key = None;
    if let Some(goal) = goal {
        let token = match facts.inputs.tokens.at(u128::from(goal.type_token), facts.at) {
            Some(Held::Value(literal)) => literal,
            _ => return Err("Not recorded: war goal type token".into()),
        };
        let token = std::str::from_utf8(token).map_err(|_| "war goal type is not UTF-8")?;
        override_key = Some(cat.war_names()?.prefix(token)?);
    }
    let keys = war_overview::NameKeys::new(prefix, override_key, &hour.tags[&instigator], &hour.tags[&defender]);
    let arguments = (|| -> Result<Arguments, String> {
        let first = names.name_with(instigator, war_overview::ADJECTIVE)?;
        let second = names.name_with(defender, war_overview::ADJECTIVE)?;
        let first_country = names.name(instigator)?;
        let second_country = names.name(defender)?;
        let mut state = String::new();
        let mut country = None;
        if let Some(goal) = goal {
            if goal.state_count != 0 {
                state = state_name(facts, goal.first_state)?;
            }
            if let Some(slot) = goal_country(hour, &goal)? {
                country = Some((names.name(slot)?, names.name_with(slot, war_overview::ADJECTIVE)?));
            }
        }
        Ok(Arguments {
            first,
            second,
            first_country,
            second_country,
            state: goal.map(|_| state),
            country,
        })
    })();
    Ok(Shared {
        instigator,
        defender,
        extra_exists: localisation.get(&keys.extra).is_some(),
        pair_exists: localisation.get(&keys.pair).is_some(),
        keys,
        arguments,
    })
}
