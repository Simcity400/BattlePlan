use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::layout::{Catalogue, Countries, Group, OptionKind, OptionValue, Placement, TimeMode};
use playback_clock::Extent;
use recording_facts::memberships::{Counted, Memberships, Of, UNAVAILABLE};

pub const HUMANS: &str = "Human Players";
pub const WAR: &str = "At War With a Country";
pub const AT_HOUR: &str = "At Each Hour";
pub const EVER: &str = "Anyone Ever";
pub const AT_HOUR_HINT: &str = "Members as they were at each moment";
pub const EVER_HINT: &str = "Every country that had joined by the displayed hour";

pub type Held = Result<Arc<Memberships>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Options(BTreeMap<String, OptionValue>),
    Waiting,
    Without(String),
}

pub fn shown_hour(time: TimeMode, sampled: i32, extent: Extent) -> i32 {
    match time {
        TimeMode::Follow => sampled,
        TimeMode::Campaign => extent.last,
        TimeMode::Pin(hour) => hour,
        TimeMode::Range { to, .. } => to.min(extent.last),
    }
}

pub fn counted(countries: &Countries) -> Counted {
    match countries {
        Countries::Ever(_) => Counted::Ever,
        Countries::Follow | Countries::All | Countries::Group(_) => Counted::AtHour,
    }
}

pub fn of(group: &Group) -> Option<Result<Of<'_>, String>> {
    match group {
        Group::Humans => Some(Ok(Of::Humans)),
        Group::Faction(id) => Some(id.parse().map(Of::Faction).map_err(|_| UNAVAILABLE.to_owned())),
        Group::War(tag) => Some(Ok(Of::War(tag))),
        Group::Top(_) => None,
    }
}

pub fn wants(catalogue: &Catalogue, placement: &Placement) -> bool {
    placement.countries.group().and_then(of).is_some() && catalogue.view(&placement.view).and_then(Catalogue::countries_option).is_some()
}

pub fn resolve(catalogue: &Catalogue, placement: &Placement, mut options: BTreeMap<String, OptionValue>, held: Option<&Held>, hour: i32) -> Resolved {
    let Some(group) = placement.countries.group() else { return Resolved::Options(options) };
    let Some(entry) = catalogue.view(&placement.view) else { return Resolved::Options(options) };
    let Some(option) = Catalogue::countries_option(entry) else { return Resolved::Options(options) };
    let members = match of(group) {
        None => {
            if let Group::Top(count) = group
                && let Some(top) = entry.options.iter().find(|top| top.name == views::common::TOP.name && matches!(top.kind, OptionKind::Count { .. }))
            {
                options.insert(top.name.clone(), OptionValue::Count(Some(*count)));
            }
            Vec::new()
        }
        Some(Err(why)) => return Resolved::Without(why),
        Some(Ok(of)) => match held {
            None => return Resolved::Waiting,
            Some(Err(why)) => return Resolved::Without(why.clone()),
            Some(Ok(memberships)) => match memberships.members(of, counted(&placement.countries), hour) {
                Ok(members) => members.iter().map(|tag| tag.to_string()).collect(),
                Err(why) => return Resolved::Without(why),
            },
        },
    };
    options.insert(option.name.clone(), OptionValue::Countries(members));
    Resolved::Options(options)
}

pub fn leader(group: &Group, held: Option<&Held>, hour: i32) -> Option<String> {
    let Group::Faction(id) = group else { return None };
    held?.as_ref().ok()?.faction_leader(id.parse().ok()?, hour)
}

pub fn label(group: &Group, held: Option<&Held>, hour: i32, name_of: &dyn Fn(&str) -> String) -> String {
    match group {
        Group::Humans => HUMANS.to_owned(),
        Group::War(tag) => format!("At war with {}", name_of(tag)),
        Group::Top(count) => format!("Top {count}"),
        Group::Faction(id) => match (id.parse::<u64>(), held) {
            (Ok(id), Some(Ok(memberships))) => memberships.faction_name(id, hour),
            (Err(_), _) | (_, Some(Err(_))) => recording_facts::memberships::UNNAMED_FACTION.to_owned(),
            (_, None) => "Loading faction…".to_owned(),
        },
    }
}
