use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::layout::{Catalogue, Countries, Group, OptionKind, OptionValue, Placement, TimeMode};
use playback_clock::Extent;
use recording_facts::memberships::{Counted, Memberships, Of, UNAVAILABLE};

pub const OLD_FORMAT: &str = "This widget was saved showing only a group of countries, which the native app can’t apply to a recording in the older format, so it shows nothing rather than every country. Its saved settings are retained.";
pub const HUMANS: &str = "Human players";
pub const WAR: &str = "At war with a country";
pub const AT_HOUR: &str = "At each hour";
pub const EVER: &str = "Anyone ever";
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use app_state::layout::{Catalogue, Cell, Countries, Group, OptionEntry, OptionKind, OptionValue, PlacementId, Size, TimeKind, TimeMode, ViewEntry, ViewRef};
    use dataset::tenures::{Tenure, Tenures};
    use recording_facts::memberships::{Memberships, NO_MEMBERS_HOUR, RunSpans};
    use replay_data::rows::GroupSpanRow as Span;

    use super::{Resolved, resolve, shown_hour};

    fn catalogue() -> Catalogue {
        let options = vec![
            OptionEntry { name: "countries".into(), label: "Countries".into(), kind: OptionKind::Countries, single_country: false, when: None },
            OptionEntry { name: "top".into(), label: "Countries shown".into(), kind: OptionKind::Count { min: 1, max: 1_500, default: Some(10) }, single_country: false, when: None },
        ];
        let view = ViewEntry {
            view: ViewRef { kind: "army-size".into(), view: "race".into() },
            title: "Army size".into(),
            category: "Army".into(),
            min: Size { w: 2, h: 2 },
            size: Size { w: 4, h: 4 },
            options,
            times: vec![TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin, TimeKind::Range],
            map: false,
        };
        Catalogue { views: vec![view], ..Catalogue::default() }
    }

    fn memberships() -> Memberships {
        let key = |kind: u8, group: u32, value: u32| u128::from(kind) << 96 | u128::from(group) << 64 | u128::from(value) << 32;
        let holders = Tenures::new(vec![
            Tenure { slot: 1, tag: Arc::from("GER"), first: 0, last: 99 },
            Tenure { slot: 2, tag: Arc::from("ITA"), first: 0, last: 99 },
        ]);
        let run = RunSpans {
            first: 0,
            last: 99,
            spans: vec![(key(Span::PRESENT, 4, 0), 0, 99), (key(Span::MEMBER, 4, 1), 0, 99), (key(Span::MEMBER, 4, 2), 30, 99)],
            factions: HashMap::from([(4, 77)]),
            names: HashMap::new(),
        };
        Memberships::assemble(&[run], &holders)
    }

    #[test]
    fn a_widget_with_a_group_reads_the_same_options_as_the_widget_given_the_group_s_members_at_its_hour() {
        let catalogue = catalogue();
        let view = catalogue.views[0].view.clone();
        let mut grouped = catalogue.placement(&view, PlacementId(1), Some(Cell { x: 0, y: 0, w: 4, h: 4 })).unwrap();
        grouped.countries = Countries::Group(Group::Faction("77".into()));
        let mut listed = grouped.clone();
        listed.countries = Countries::Follow;
        let held = Ok(Arc::new(memberships()));
        let extent = playback_clock::Extent { first: 0, last: 99 };
        for (time, sampled, members) in [(TimeMode::Follow, 10, vec!["GER"]), (TimeMode::Follow, 40, vec!["GER", "ITA"]), (TimeMode::Pin(20), 90, vec!["GER"]), (TimeMode::Range { from: 0, to: 60 }, 5, vec!["GER", "ITA"]), (TimeMode::Campaign, 5, vec!["GER", "ITA"])] {
            grouped.time = time;
            listed.options.insert("countries".into(), OptionValue::Countries(members.iter().map(|tag| (*tag).to_owned()).collect()));
            let hour = shown_hour(time, sampled, extent);
            let resolved = resolve(&catalogue, &grouped, grouped.options.clone(), Some(&held), hour);
            assert_eq!(resolved, Resolved::Options(listed.options.clone()), "{time:?} at playback hour {sampled}");
        }
    }

    #[test]
    fn a_group_never_reads_as_every_country() {
        let catalogue = catalogue();
        let view = catalogue.views[0].view.clone();
        let mut placement = catalogue.placement(&view, PlacementId(1), None).unwrap();
        placement.countries = Countries::Ever(Group::Humans);
        assert_eq!(resolve(&catalogue, &placement, placement.options.clone(), None, 5), Resolved::Waiting, "while the groups are read");
        let held = Ok(Arc::new(memberships()));
        assert!(matches!(resolve(&catalogue, &placement, placement.options.clone(), Some(&held), 5), Resolved::Without(_)), "a group with no members is named, not drawn as every country");
        placement.countries = Countries::Group(Group::Faction("77".into()));
        assert_eq!(resolve(&catalogue, &placement, placement.options.clone(), Some(&held), 150), Resolved::Without(NO_MEMBERS_HOUR.to_owned()));
        assert_eq!(resolve(&catalogue, &placement, placement.options.clone(), Some(&Err("unread".into())), 5), Resolved::Without("unread".into()));
        placement.countries = Countries::Group(Group::Top(3));
        let mut top = placement.options.clone();
        top.insert("top".into(), OptionValue::Count(Some(3)));
        top.insert("countries".into(), OptionValue::Countries(Vec::new()));
        assert_eq!(resolve(&catalogue, &placement, placement.options.clone(), None, 5), Resolved::Options(top), "Top is the view's own ranked count");
    }
}
