use std::sync::Arc;

use app_state::layout::{Catalogue, Cell, DefaultPage, OptionEntry, OptionKind, OptionValue, PageId, Size, TimeKind, ViewEntry, ViewRef};

pub const OVERVIEW: &str = "overview";
pub const OVERVIEW_LABEL: &str = "Overview";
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

pub fn build() -> Catalogue {
    let views: Vec<ViewEntry> = catalogue::views()
        .map(|view| ViewEntry {
            view: view_ref(view),
            title: view.title.to_owned(),
            category: view.group.to_owned(),
            min: MIN,
            size: SIZE,
            options: view.options.iter().map(option).collect(),
            times: vec![TimeKind::Follow],
            map: false,
        })
        .collect();
    let columns = app_state::layout::COLUMNS / SIZE.w;
    let cells = views.iter().enumerate().map(|(at, entry)| {
        let at = u16::try_from(at).unwrap_or(u16::MAX);
        (entry.view.clone(), Cell { x: at % columns * SIZE.w, y: at / columns * SIZE.h, w: SIZE.w, h: SIZE.h })
    });
    let pages = vec![DefaultPage { id: PageId(OVERVIEW.into()), label: OVERVIEW_LABEL.into(), views: cells.collect() }];
    Catalogue { views, pages }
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
