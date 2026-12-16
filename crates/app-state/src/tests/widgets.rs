use std::collections::BTreeMap;

use crate::document::Stored;
use crate::layout::{Catalogue, Cell, Change, Layout, LayoutId, OptionEntry, OptionKind, OptionValue, Page, PageId, PagesDocument, Placement, PlacementId, Share, Size, TimeKind, ViewEntry, ViewRef};
use crate::machine::Machine;
use crate::pages::{Pages, PagesEvent};
use crate::settings::Settings;
use crate::table::{Bars, RowHeight, TableChoices};
use crate::widget_defaults::{bound, AlwaysShow, CountFor, CountriesShown, Key, RankChanges, WidgetDefaults};

fn view(kind: &str) -> ViewRef {
    ViewRef { kind: kind.into(), view: "main".into() }
}

fn option(name: &str, kind: OptionKind) -> OptionEntry {
    OptionEntry { name: name.into(), label: name.into(), kind, single_country: name == "follow", when: None }
}

fn toggle(name: &str) -> OptionEntry {
    option(name, OptionKind::Toggle { default: true })
}

fn choice(name: &str, choices: &[&str]) -> OptionEntry {
    option(name, OptionKind::Choice { choices: choices.iter().map(|c| (*c).to_owned()).collect(), default: choices[0].to_owned() })
}

fn top(default: u32) -> OptionEntry {
    option("top", OptionKind::Count { min: 1, max: 1_500, default: Some(default) })
}

fn catalogue() -> Catalogue {
    let entry = |kind: &str, options: Vec<OptionEntry>| ViewEntry { totals: None, view: view(kind), title: kind.to_uppercase(), category: "Army".into(), least_rows: 4, size: Size { w: Share::new(4, 12), h: 8 }, options, times: vec![TimeKind::Follow], map: false };
    Catalogue {
        views: vec![
            entry("race", vec![choice("measure", &["men", "divisions"]), top(10), option("follow", OptionKind::Country), toggle("highlight"), toggle("rankChanges"), choice("legend", &["top", "bottom", "side"]), toggle("log")]),
            entry("lines", vec![top(10), option("follow", OptionKind::Country), toggle("highlight"), toggle("endLabels"), choice("time", &["fold", "true"])]),
            entry("air", vec![choice("ownership", &["roster", "effective"]), top(10)]),
            entry("tension", vec![top(9), option("follow", OptionKind::Country)]),
            entry("table", vec![top(10), option("follow", OptionKind::Country), toggle("highlight")]),
        ],
        ..Catalogue::default()
    }
}

fn placed(catalogue: &Catalogue, kind: &str, id: u32) -> Placement {
    catalogue.placement(&view(kind), PlacementId(id), Some(Cell { x: Share::ZERO, y: id as u16 * 8, w: Share::new(1, 3), h: 8 })).expect("a catalogued view places")
}

fn entry_option<'c>(catalogue: &'c Catalogue, kind: &str, name: &str) -> &'c OptionEntry {
    catalogue.view(&view(kind)).and_then(|entry| entry.options.iter().find(|option| option.name == name)).expect("the view offers the option")
}

#[test]
fn a_bound_option_resolves_the_widgets_own_value_then_settings_then_the_code_default_for_every_kind() {
    let mut catalogue = catalogue();
    let race = placed(&catalogue, "race", 1);
    let air = placed(&catalogue, "air", 2);
    let resolved = |catalogue: &Catalogue, placement: &Placement, name: &str| catalogue.resolved(placement).get(name).cloned();
    assert_eq!(resolved(&catalogue, &race, "highlight"), Some(OptionValue::Toggle(true)), "a toggle with nothing set draws its code default");
    assert_eq!(resolved(&catalogue, &race, "top"), Some(OptionValue::Count(Some(10))));
    assert_eq!(resolved(&catalogue, &race, "legend"), Some(OptionValue::Choice("top".into())));
    assert_eq!(resolved(&catalogue, &race, "follow"), Some(OptionValue::Country(None)));
    assert_eq!(resolved(&catalogue, &air, "ownership"), Some(OptionValue::Choice("roster".into())));
    catalogue.widgets = WidgetDefaults { highlight: Some(false), top: Some(CountriesShown::Fifteen), legend: Some(crate::widget_defaults::LegendAt::Side), always_show: Some(AlwaysShow::None), count_for: Some(CountFor::Host), ..WidgetDefaults::default() };
    assert_eq!(resolved(&catalogue, &race, "highlight"), Some(OptionValue::Toggle(false)), "a following toggle draws the global");
    assert_eq!(resolved(&catalogue, &race, "top"), Some(OptionValue::Count(Some(15))));
    assert_eq!(resolved(&catalogue, &race, "legend"), Some(OptionValue::Choice("side".into())));
    assert_eq!(resolved(&catalogue, &race, "follow"), Some(OptionValue::NoCountry));
    assert_eq!(resolved(&catalogue, &air, "ownership"), Some(OptionValue::Choice("effective".into())), "Host maps to the air family's own word");
    let own = catalogue.changed(&race, Change::Option("top".into(), OptionValue::Count(Some(5)))).unwrap();
    assert_eq!(resolved(&catalogue, &own, "top"), Some(OptionValue::Count(Some(5))), "the widget's own value wins over the global");
    assert_eq!(resolved(&catalogue, &race, "measure"), race.options.get("measure").cloned(), "an unbound option is the widget's alone");
    assert_eq!(catalogue.resolved(&placed(&catalogue, "tension", 3)).get("top"), Some(&OptionValue::Count(Some(9))), "World Tension's top shares a name, not a spec: it never follows Countries Shown");
    assert_eq!(bound(entry_option(&catalogue, "tension", "top")), None);
    assert_eq!(bound(entry_option(&catalogue, "race", "log")), None);
    let effective = catalogue.effective_options(&race, crate::country::Followed::Country { tag: "ESP", slot: 1 }, None);
    assert_eq!(effective.get("follow"), Some(&OptionValue::Country(None)), "Always Show None globally reaches the effective options");
    assert_eq!(effective.get("top"), Some(&OptionValue::Count(Some(15))), "every surface reads the resolved value through the effective options");
}

#[test]
fn table_choices_follow_the_global_row_height_bars_and_rank_changes_until_a_widget_overrides() {
    let widgets = WidgetDefaults { row_height: Some(RowHeight::Compact), bars: Some(Bars::Off), rank_changes: Some(RankChanges::BarsAndTables), ..WidgetDefaults::default() };
    assert_eq!((widgets.row_height(), widgets.bars(), widgets.table_ranks()), (Some(RowHeight::Compact), Some(Bars::Off), Some(true)));
    assert_eq!(WidgetDefaults { rank_changes: Some(RankChanges::BarsOnly), ..WidgetDefaults::default() }.table_ranks(), Some(false), "Bars Only leaves tables without triangles");
    assert_eq!(WidgetDefaults::default().table_ranks(), None, "with nothing set each table keeps its own default");
    let race = entry_option(&catalogue(), "race", "rankChanges").clone();
    assert_eq!(Key::RankChanges.value(&race, crate::widget_defaults::BARS_ONLY), Some(OptionValue::Toggle(true)), "Bars Only keeps the Race's triangles");
    assert_eq!(Key::RankChanges.value(&race, "off"), Some(OptionValue::Toggle(false)));
}

#[test]
fn settings_write_only_the_widget_defaults_set() {
    let text = serde_json::to_string(&Stored(Settings::default())).unwrap();
    assert!(!text.contains("\"widgets\""), "no global set writes no widgets field: {text}");
    assert!(serde_json::from_str::<Stored<Settings>>(&text).unwrap().0.widgets.is_empty());
    let mut set = Settings::default();
    set.widgets = set.widgets.with(Key::Highlight, Some("off")).with(Key::Top, Some("15")).with(Key::Footers, Some("off"));
    let written = serde_json::to_string(&Stored(set.clone())).unwrap();
    assert!(written.contains("\"widgets\":{\"footers\":false,\"highlight\":false,\"top\":\"Fifteen\"}"), "{written}");
    assert_eq!(serde_json::from_str::<Stored<Settings>>(&written).unwrap().0, set);
    assert_eq!(set.widgets.with(Key::Top, Some("10")).top, None, "choosing the code default clears the global instead of pinning it");
}

fn overridden_document(catalogue: &Catalogue) -> PagesDocument {
    let race = placed(catalogue, "race", 1);
    let mut chose = placed(catalogue, "race", 2);
    let mut table = placed(catalogue, "table", 3);
    let mut tension = placed(catalogue, "tension", 4);
    let mut pinned = placed(catalogue, "race", 5);
    let mut none = placed(catalogue, "lines", 6);
    chose.options.insert("top".into(), OptionValue::Count(Some(7)));
    chose.options.insert("highlight".into(), OptionValue::Toggle(false));
    chose.aside.insert("time".into(), OptionValue::Choice("true".into()));
    table.table = Box::new(TableChoices { bars: Some(Bars::Every), ..TableChoices::default() });
    tension.options.insert("top".into(), OptionValue::Count(Some(10)));
    pinned.options.insert("follow".into(), OptionValue::Country(Some("ESP".into())));
    none.options.insert("follow".into(), OptionValue::NoCountry);
    let mut ranked = placed(catalogue, "table", 7);
    ranked.table = Box::new(TableChoices { rank: Some(true), ..TableChoices::default() });
    let layout = |id: u32, placements: Vec<Placement>| Layout { id: LayoutId(id), name: Some(format!("Layout {id}")), placements, alignment: crate::compare::Alignment::Calendar };
    PagesDocument {
        pages: vec![
            Page { id: PageId("one".into()), label: Some("One".into()), layouts: vec![layout(1, vec![race, chose, table, tension]), layout(2, vec![pinned, none])], current: LayoutId(1) },
            Page { id: PageId("two".into()), label: Some("Two".into()), layouts: vec![layout(1, vec![ranked])], current: LayoutId(1) },
        ],
        shown: PageId("one".into()),
    }
}

fn found<'d>(doc: &'d PagesDocument, id: u32) -> &'d Placement {
    doc.pages.iter().flat_map(|page| &page.layouts).flat_map(|layout| &layout.placements).find(|placement| placement.id == PlacementId(id)).expect("the placement is kept")
}

#[test]
fn a_widget_writes_no_bound_default_and_a_change_to_the_default_clears_its_override() {
    let mut catalogue = catalogue();
    let race = placed(&catalogue, "race", 1);
    for name in ["top", "follow", "highlight", "rankChanges", "legend"] {
        assert!(!race.options.contains_key(name), "a new widget follows {name}");
    }
    assert!(race.options.contains_key("measure"), "unbound options are still placed with their defaults");
    let flipped = catalogue.changed(&race, Change::View(view("lines"))).unwrap();
    assert!(!flipped.options.contains_key("endLabels") && !flipped.options.contains_key("time"), "a view change writes no bound option");
    catalogue.widgets = catalogue.widgets.with(Key::Top, Some("15"));
    let five = catalogue.changed(&race, Change::Option("top".into(), OptionValue::Count(Some(5)))).unwrap();
    assert_eq!(five.options.get("top"), Some(&OptionValue::Count(Some(5))));
    let ten = catalogue.changed(&five, Change::Option("top".into(), OptionValue::Count(Some(10)))).unwrap();
    assert_eq!(ten.options.get("top"), Some(&OptionValue::Count(Some(10))), "the code default is an override while the global is 15");
    let back = catalogue.changed(&five, Change::Option("top".into(), OptionValue::Count(Some(15)))).unwrap();
    assert!(!back.options.contains_key("top"), "landing on the resolved default clears the override");
    let used = catalogue.changed(&five, Change::UseDefault("top".into())).unwrap();
    assert!(!used.options.contains_key("top"), "Use Default clears the override");
    let reset = catalogue.placement(&five.view, five.id, Some(five.cell)).unwrap();
    assert!(!reset.options.contains_key("top"), "Reset Widget returns every bound option to following");
    let pasted = catalogue.changed(&five, Change::Settings(Box::new(race))).unwrap();
    assert!(!pasted.options.contains_key("top"), "pasting settings copies overrides only, so a following source leaves the target following");
}

#[test]
fn a_mapped_option_follows_while_it_holds_the_familys_word_for_the_global() {
    let mut catalogue = catalogue();
    let air = placed(&catalogue, "air", 1);
    let roster = catalogue.changed(&air, Change::Option("ownership".into(), OptionValue::Choice("roster".into()))).unwrap();
    assert!(!roster.options.contains_key("ownership"), "Roster Owner is the family's word for Owner, so it follows");
    catalogue.widgets = catalogue.widgets.with(Key::CountFor, Some("host"));
    let held = catalogue.changed(&air, Change::Option("ownership".into(), OptionValue::Choice("roster".into()))).unwrap();
    assert_eq!(held.options.get("ownership"), Some(&OptionValue::Choice("roster".into())), "with Host global, Roster Owner stays an override");
    assert_eq!(catalogue.followed_default(entry_option(&catalogue, "air", "ownership")), OptionValue::Choice("effective".into()));
}

#[test]
fn overrides_are_counted_over_every_page_and_layout_and_reset_one_key_on_those_widgets_only() {
    let catalogue = catalogue();
    let mut pages = Pages::new(catalogue.clone(), Some(overridden_document(&catalogue)));
    let ids = |key: Key| pages_ids(&pages, key);
    assert_eq!(ids(Key::Highlight), vec![2]);
    assert_eq!(ids(Key::Top), vec![2]);
    assert_eq!(ids(Key::AlwaysShow), vec![5, 6], "overrides on another layout count");
    assert_eq!(ids(Key::RankChanges), vec![7], "overrides on another page count");
    assert_eq!(ids(Key::Bars), vec![3]);
    assert!(ids(Key::Legend).is_empty());
    let before = pages.document().clone();
    assert!(pages.step(PagesEvent::ResetOverrides(Key::AlwaysShow)).applied());
    assert!(pages_ids(&pages, Key::AlwaysShow).is_empty());
    assert!(!found(pages.document(), 5).options.contains_key("follow") && !found(pages.document(), 6).options.contains_key("follow"));
    assert_eq!(found(pages.document(), 2), found(&before, 2), "a widget that did not override the key is untouched");
    assert_eq!(pages_ids(&pages, Key::Top), vec![2], "other keys keep their overrides");
    assert!(pages.step(PagesEvent::ResetOverrides(Key::Bars)).applied());
    assert_eq!(found(pages.document(), 3).table.bars, None);
    assert!(!pages.step(PagesEvent::ResetOverrides(Key::Bars)).applied(), "nothing left to reset changes nothing");
}

fn pages_ids(pages: &Pages, key: Key) -> Vec<u32> {
    let mut ids: Vec<u32> = pages.overriding(key).iter().map(|held| held.placement.0).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn every_global_value_and_label_is_named_and_its_id_finds_it() {
    let labels: BTreeMap<Key, &str> = Key::ALL.into_iter().map(|key| (key, key.label())).collect();
    assert_eq!(labels.len(), Key::ALL.len());
    for key in Key::ALL {
        assert_eq!(Key::of(key.id()), Some(key));
        assert!(key.values().iter().any(|(token, _)| *token == key.code_default()), "{key:?}'s code default is one of its values");
        assert_eq!(WidgetDefaults::default().token(key), key.code_default());
    }
}

#[test]
fn a_widget_stacks_views_of_its_own_kind_in_order_and_one_view_chosen_alone_unstacks_it() {
    use crate::layout::{STACK_VIEWS, Stacked};
    let entry = |kind: &str, at: &str, options: Vec<OptionEntry>| ViewEntry { totals: None, view: ViewRef { kind: kind.into(), view: at.into() }, title: at.to_uppercase(), category: "Army".into(), least_rows: 4, size: Size { w: Share::new(4, 12), h: 8 }, options, times: vec![TimeKind::Follow], map: false };
    let catalogue = Catalogue { views: vec![entry("army", "race", vec![top(10), choice("measure", &["men", "divisions"])]), entry("army", "lines", vec![top(10), choice("measure", &["men", "divisions"])]), entry("air", "main", vec![top(10)])], ..Catalogue::default() };
    let race = catalogue.placement(&ViewRef { kind: "army".into(), view: "race".into() }, PlacementId(1), None).expect("a race places");
    let part = |view: &str, weight: u16| Stacked { view: view.into(), weight };
    let measured = catalogue.changed(&race, Change::Option("measure".into(), OptionValue::Choice("divisions".into()))).unwrap();
    let both = catalogue.changed(&measured, Change::Stack(vec![part("race", 1000), part("lines", 500)])).unwrap();
    assert_eq!((both.view.view.as_str(), both.stack.len()), ("race", 2), "the top of the stack is the view the header names");
    assert_eq!(both.options.get("measure"), Some(&OptionValue::Choice("divisions".into())), "stacking keeps the widget's settings");
    let flipped = catalogue.changed(&both, Change::Stack(vec![part("lines", 500), part("race", 1000)])).unwrap();
    assert_eq!((flipped.view.view.as_str(), flipped.stack[1].view.as_str()), ("lines", "race"), "moving another view to the top makes it the one the header names");
    assert_eq!(flipped.options.get("measure"), Some(&OptionValue::Choice("divisions".into())), "and the settings the views share carry over");
    let alone = catalogue.changed(&flipped, Change::Stack(vec![part("race", 1000)])).unwrap();
    assert_eq!((alone.view.view.as_str(), alone.stack.is_empty()), ("race", true), "a stack of one is that view alone, saved as no stack");
    let chosen = catalogue.changed(&both, Change::View(ViewRef { kind: "army".into(), view: "lines".into() })).unwrap();
    assert!(chosen.stack.is_empty(), "choosing a view outright shows it alone");
    assert!(catalogue.changed(&race, Change::Stack(vec![part("race", 1000), part("main", 1000)])).is_err(), "a view of another kind never stacks");
    let twice = Placement { stack: vec![part("race", 1000), part("race", 1000)], ..race.clone() };
    assert_eq!(twice.check().err().map(|refusal| refusal.0), Some(STACK_VIEWS.to_owned()), "a view stacks once");
    let pasted = catalogue.changed(&race, Change::Settings(Box::new(flipped.clone()))).unwrap();
    assert_eq!(pasted.stack, flipped.stack, "pasting a widget's settings pastes its stack");
    let saved = serde_json::to_string(&race).unwrap();
    assert!(!saved.contains("stack"), "a widget showing one view saves no stack, so its file is as before: {saved}");
}
