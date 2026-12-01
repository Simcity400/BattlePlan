use std::sync::Arc;

use app_state::layout::{Catalogue, Cell, DefaultPage, OptionEntry, OptionKind, OptionValue, PageId, Size, TimeKind, ViewEntry, ViewRef};

const SIZE: Size = Size { w: 4, h: 10 };
const MIN: Size = Size { w: 3, h: 6 };

fn option(spec: &views::OptionSpec) -> OptionEntry {
    let kind = match spec.kind {
        views::OptionKind::Choice { choices, default } => OptionKind::Choice { choices: choices.iter().map(|(name, _)| (*name).to_owned()).collect(), default: default.to_owned() },
        views::OptionKind::Toggle { default } => OptionKind::Toggle { default },
        views::OptionKind::Count { min, max, default } => OptionKind::Count { min, max, default },
        views::OptionKind::Country => OptionKind::Country,
        views::OptionKind::Countries => OptionKind::Countries,
    };
    OptionEntry { name: spec.name.to_owned(), label: spec.label.to_owned(), single_country: matches!(spec.kind, views::OptionKind::Country), kind }
}

pub fn view_ref(view: &views::View) -> ViewRef {
    ViewRef { kind: view.kind.to_owned(), view: view.view.to_owned() }
}

const CATEGORIES: &[(&str, &[&str])] = &[
    ("Overview", &["map", "event-feed", "scoreboard", "game-score", "apm-graph", "apm-table", "campaign-clock"]),
    (
        "Politics",
        &[
            "national-focus",
            "ruling-party",
            "stability",
            "political-power",
            "political-power-spending-breakdown",
            "political-power-spending",
            "command-power",
            "command-power-spending",
            "national-spirits",
            "spirit-history",
            "idea-timeline",
            "balance-of-power",
            "next-elections",
            "event-choices",
            "decisions",
            "governments-in-exile",
            "civil-wars",
        ],
    ),
    (
        "Diplomacy",
        &[
            "factions",
            "subjects",
            "wars",
            "world-tension",
            "autonomy",
            "peace-deals",
            "territory-transfers",
            "war-goals",
            "war-contribution",
            "faction-goals",
            "faction-upgrades",
            "faction-pooled-strength",
            "diplomatic-relations",
            "volunteers",
            "diplomatic-pacts",
            "territory-breakdown",
            "faction-strength",
        ],
    ),
    (
        "Economy",
        &[
            "factories",
            "equipment-produced",
            "production-lines",
            "production-spending",
            "equipment-stockpile",
            "equipment-designs",
            "resource-balance",
            "trade-flows",
            "fuel",
            "construction-spending",
            "construction-log",
            "fuel-branches",
            "lend-lease-balance",
            "lend-lease-agreements",
            "market-ledger",
            "international-market",
            "production-licences",
            "industrial-organisations",
            "convoy-health",
            "dockyard-spending",
            "military-factory-spending",
        ],
    ),
    ("Research", &["active-research", "research", "special-projects", "nuclear-arsenal", "doctrine-mastery"]),
    (
        "Army",
        &[
            "army-size",
            "casualties",
            "land-battles",
            "casualties-between",
            "supply-health",
            "generals",
            "general-career",
            "casualties-breakdown",
            "equipment-losses",
            "division-log",
            "experience",
            "army-losses-by-month",
            "training-queue",
            "division-equipment",
            "division-template",
            "most-decorated-divisions",
            "division-service-record",
        ],
    ),
    ("Air", &["air-force-size", "air-kills-losses", "air-superiority-region", "air-superiority-timeline", "bombing-damage", "bombing-damage-breakdown", "aces", "air-missions", "air-statistics", "weather-by-region"]),
    ("Navy", &["navy-size", "naval-losses", "naval-battles", "ships-sunk", "naval-supremacy", "minefields", "dockyards-and-repairs", "refits"]),
    ("Occupation", &["territory", "occupied-states", "occupation-trend", "occupation-reserve-manpower"]),
    ("Intelligence", &["agency-comparison", "decryption", "who-spies-on-whom", "operatives-roster", "espionage-log", "raid-tally", "raid-log", "intel-network-coverage"]),
];

fn category<'a>(kind: &str, group: &'a str) -> &'a str {
    CATEGORIES.iter().find(|(_, kinds)| kinds.contains(&kind)).map_or(group, |(name, _)| *name)
}

type Place<'a> = (usize, &'a str, usize, &'a str, &'a str, &'a str, &'a str);

fn place<'a>(kind: &'a str, group: &'a str, title: &'a str, label: &'a str, view: &'a str) -> Place<'a> {
    let group = category(kind, group);
    let named = CATEGORIES.iter().position(|(name, _)| *name == group);
    let rank = named.and_then(|at| CATEGORIES[at].1.iter().position(|known| *known == kind)).unwrap_or(usize::MAX);
    (named.unwrap_or(CATEGORIES.len()), group, rank, title, label, kind, view)
}

pub fn build() -> Catalogue {
    let mut ordered: Vec<&'static views::View> = catalogue::views().collect();
    ordered.sort_by_key(|view| place(view.kind, view.group, view.title, view.label, view.view));
    let views: Vec<ViewEntry> = ordered
        .into_iter()
        .map(|view| ViewEntry {
            view: view_ref(view),
            title: view.title.to_owned(),
            category: category(view.kind, view.group).to_owned(),
            min: MIN,
            size: SIZE,
            options: view.options.iter().map(option).collect(),
            times: vec![TimeKind::Follow],
            map: false,
        })
        .collect();
    let columns = app_state::layout::COLUMNS / SIZE.w;
    let mut pages: Vec<DefaultPage> = Vec::new();
    for entry in &views {
        let at = match pages.iter().position(|page| page.label == entry.category) {
            Some(at) => at,
            None => {
                pages.push(DefaultPage { id: page_id(&entry.category), label: entry.category.clone(), views: Vec::new() });
                pages.len() - 1
            }
        };
        let page = &mut pages[at];
        let n = u16::try_from(page.views.len()).unwrap_or(u16::MAX);
        page.views.push((entry.view.clone(), Cell { x: n % columns * SIZE.w, y: n / columns * SIZE.h, w: SIZE.w, h: SIZE.h }));
    }
    Catalogue { views, pages }
}

fn page_id(group: &str) -> PageId {
    PageId(group.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-"))
}

pub fn unavailable() -> std::collections::BTreeMap<ViewRef, String> {
    catalogue::views()
        .filter_map(|view| {
            let why = match options(view, &std::collections::BTreeMap::new()) {
                Err(why) => Some(why),
                Ok(options) => match view.sources(&options) {
                    Err(error) => Some(error.to_string()),
                    Ok(sources) if sources.is_empty() => Some(NO_SOURCE.to_owned()),
                    Ok(_) => None,
                },
            };
            why.map(|why| (view_ref(view), why))
        })
        .collect()
}

pub const NO_SOURCE: &str = "This view reads no recorded table, so the dashboard can’t host it.";

pub fn find(view: &ViewRef) -> Option<&'static views::View> {
    catalogue::view(&view.kind, &view.view)
}

pub fn options(view: &'static views::View, given: &std::collections::BTreeMap<String, OptionValue>) -> Result<views::Options, String> {
    let given = given.iter().map(|(name, value)| {
        let value = match value {
            OptionValue::Choice(choice) => views::OptionValue::Choice(Arc::from(choice.as_str())),
            OptionValue::Toggle(on) => views::OptionValue::Toggle(*on),
            OptionValue::Count(count) => views::OptionValue::Count(*count),
            OptionValue::Country(country) => views::OptionValue::Country(country.as_deref().map(Arc::from)),
            OptionValue::Countries(countries) => views::OptionValue::Countries(countries.iter().map(|tag| Arc::from(tag.as_str())).collect()),
        };
        (name.clone(), value)
    });
    view.options(given).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{CATEGORIES, category, place};

    #[test]
    fn every_group_has_its_own_default_page_in_the_old_apps_category_order() {
        let built = super::build();
        let mut groups: Vec<&str> = CATEGORIES.iter().map(|(name, _)| *name).filter(|name| built.views.iter().any(|entry| entry.category == *name)).collect();
        let others: std::collections::BTreeSet<&str> = built.views.iter().map(|entry| entry.category.as_str()).filter(|group| !CATEGORIES.iter().any(|(name, _)| name == group)).collect();
        groups.extend(others);
        assert_eq!(built.pages.iter().map(|page| page.label.as_str()).collect::<Vec<_>>(), groups, "the old app's categories in its order, then every other group by name");
        for page in &built.pages {
            let places: Vec<_> = page
                .views
                .iter()
                .map(|(view, _)| {
                    assert!(built.views.iter().any(|entry| entry.view == *view && entry.category == page.label), "{} holds only its own group's views", page.label);
                    let found = super::find(view).unwrap_or_else(|| panic!("{} places a view of the catalogue", page.label));
                    place(found.kind, found.group, found.title, found.label, found.view)
                })
                .collect();
            assert!(places.is_sorted(), "{}: its views follow the old order of their kinds, then their names", page.label);
            let cells: std::collections::BTreeSet<(u16, u16)> = page.views.iter().map(|(_, cell)| (cell.x, cell.y)).collect();
            assert_eq!(cells.len(), page.views.len(), "{}: no two views share a cell", page.label);
        }
        assert_eq!(built.pages.iter().map(|page| page.views.len()).sum::<usize>(), built.views.len(), "every view is placed once");
    }

    #[test]
    fn the_page_order_does_not_depend_on_the_order_views_register_in() {
        let registered = [
            ("zeta", "Logistics", "Zeta", "Lines", "lines"),
            ("army-size", "Army", "Army size", "Table", "table"),
            ("nuclear-arsenal", "World", "Nuclear arsenal", "Lines", "lines"),
            ("navy-size", "Naval", "Navy size", "Lines", "lines"),
            ("unlisted", "Army", "Bridges", "Table", "table"),
            ("casualties", "Army", "Casualties", "Lines", "lines"),
            ("alpha", "Engineering", "Alpha", "Lines", "lines"),
            ("army-size", "Army", "Army size", "Lines", "lines"),
            ("game-score", "World", "Game score", "Table", "table"),
        ];
        let order = |views: &[(&'static str, &'static str, &'static str, &'static str, &'static str)]| {
            let mut sorted = views.to_vec();
            sorted.sort_by_key(|(kind, group, title, label, view)| place(kind, group, title, label, view));
            sorted.into_iter().map(|(kind, group, _, label, _)| (category(kind, group), kind, label)).collect::<Vec<_>>()
        };
        let mut reversed = registered;
        reversed.reverse();
        assert_eq!(order(&registered), order(&reversed), "the same pages whichever batch registers first");
        assert_eq!(
            order(&registered),
            [
                ("Overview", "game-score", "Table"),
                ("Research", "nuclear-arsenal", "Lines"),
                ("Army", "army-size", "Lines"),
                ("Army", "army-size", "Table"),
                ("Army", "casualties", "Lines"),
                ("Army", "unlisted", "Table"),
                ("Navy", "navy-size", "Lines"),
                ("Engineering", "alpha", "Lines"),
                ("Logistics", "zeta", "Lines"),
            ],
            "a kind the old app knew joins its old category in the old order, a kind it did not know follows by name, and a group it did not name follows the named ones by name"
        );
    }
}
