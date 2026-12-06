use std::collections::{BTreeMap, BTreeSet};

use crate::check::Explore;
use crate::layout::{self, Catalogue, Cell, Change, Countries, DefaultPage, LayoutId, OptionEntry, OptionKind, OptionValue, PageId, Placement, PlacementId, PresetEntry, PresetId, Size, TimeKind, TimeMode, ViewEntry, ViewRef, COLUMNS};
use crate::machine::{Ignored, Machine, Outcome};
use crate::pages::{Edit, Pages, PagesEffect, PagesEvent, SaveAs, Shift, KEEP_A_PAGE};

pub fn view(kind: &str) -> ViewRef {
    ViewRef { kind: kind.into(), view: "main".into() }
}

pub fn catalogue() -> Catalogue {
    let entry = |kind: &str, min: Size, size: Size, options: Vec<OptionEntry>, times: Vec<TimeKind>| ViewEntry {
        view: view(kind),
        title: kind.to_uppercase(),
        category: "Army".into(),
        min,
        size,
        options,
        times,
        map: kind == "map",
    };
    let metric = OptionEntry { name: "metric".into(), label: "Measure".into(), kind: OptionKind::Choice { choices: vec!["men".into(), "divisions".into()], default: "men".into() }, single_country: false, when: None };
    let top = OptionEntry { name: "top".into(), label: "Countries Shown".into(), kind: OptionKind::Count { min: 1, max: 50, default: Some(10) }, single_country: false, when: None };
    let country = OptionEntry { name: "country".into(), label: "Country".into(), kind: OptionKind::Country, single_country: true, when: None };
    Catalogue {
        views: vec![
            entry("bars", Size { w: 3, h: 4 }, Size { w: 6, h: 8 }, vec![metric, top], vec![TimeKind::Follow, TimeKind::Pin]),
            entry("table", Size { w: 4, h: 6 }, Size { w: 12, h: 10 }, vec![country], vec![TimeKind::Follow]),
            entry("chart", Size { w: 2, h: 2 }, Size { w: 4, h: 5 }, Vec::new(), vec![TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin, TimeKind::Range]),
            entry("map", Size { w: 3, h: 6 }, Size { w: 6, h: 10 }, Vec::new(), vec![TimeKind::Follow]),
        ],
        presets: vec![PresetEntry {
            id: PresetId("bars:divisions".into()),
            view: view("bars"),
            title: "Division race".into(),
            category: "Army".into(),
            options: BTreeMap::from([("metric".into(), OptionValue::Choice("divisions".into()))]),
        }],
        pages: vec![
            DefaultPage { id: PageId("overview".into()), label: "Overview".into(), views: vec![(view("bars"), Cell { x: 0, y: 0, w: 6, h: 8 }), (view("chart"), Cell { x: 6, y: 0, w: 6, h: 8 })] },
            DefaultPage { id: PageId("land".into()), label: "Army".into(), views: vec![(view("table"), Cell { x: 0, y: 0, w: 12, h: 10 })] },
        ],
    }
}

pub fn grid_holds(placements: &[Placement]) {
    let ids: BTreeSet<_> = placements.iter().map(|p| p.id).collect();
    assert_eq!(ids.len(), placements.len(), "placement ids are unique");
    for (at, a) in placements.iter().enumerate() {
        assert!(a.cell.w >= 1 && a.cell.h >= 1 && a.cell.x + a.cell.w <= COLUMNS, "{a:?} is outside the grid");
        let meets = |b: &Placement| a.cell.x < b.cell.x + b.cell.w && b.cell.x < a.cell.x + a.cell.w;
        let rests = a.cell.y == 0 || placements.iter().any(|b| b.id != a.id && meets(b) && b.cell.y + b.cell.h == a.cell.y);
        assert!(rests, "{a:?} could move up");
        for b in &placements[at + 1..] {
            let overlap = meets(b) && a.cell.y < b.cell.y + b.cell.h && b.cell.y < a.cell.y + a.cell.h;
            assert!(!overlap, "{a:?} overlaps {b:?}");
        }
    }
}

fn pages() -> Pages {
    Pages::new(catalogue(), None)
}

#[test]
fn a_saved_line_chart_s_playback_window_becomes_the_nearest_live_window_rounding_up_once_on_load() {
    let choice = |name: &str, choices: &[&str], default: &str| OptionEntry { name: name.into(), label: name.into(), kind: OptionKind::Choice { choices: choices.iter().map(|c| (*c).to_owned()).collect(), default: default.into() }, single_country: false, when: None };
    let bound = |name: &str| OptionEntry { name: name.into(), label: name.into(), kind: OptionKind::Number { min: -10, max: 10 }, single_country: false, when: None };
    let mut built = catalogue();
    built.views[2].options = vec![choice("window", &["start", "year", "quarter", "month"], "start"), choice("axis", &["auto", "custom"], "auto"), bound("from"), bound("to")];
    let mut saved = built.document();
    let base = saved.pages[0].layouts[0].placements.iter().find(|p| p.view == view("chart")).cloned().unwrap();
    let old = |id: u32, playback: &str, days: Option<u32>, from: Option<i64>| {
        let mut p = base.clone();
        p.id = PlacementId(id);
        p.options = BTreeMap::from([
            ("playback".to_owned(), OptionValue::Choice(playback.into())),
            ("days".to_owned(), OptionValue::Count(days)),
            ("from".to_owned(), OptionValue::Number(from)),
            ("to".to_owned(), OptionValue::Number(None)),
            ("values".to_owned(), OptionValue::Choice("share".into())),
        ]);
        p
    };
    let cases = [("Grow to now", Some(14), "start"), ("Recent window", Some(7), "month"), ("Recent window", Some(31), "month"), ("Recent window", Some(32), "quarter"), ("Recent window", Some(92), "quarter"), ("Recent window", Some(93), "year"), ("Recent window", Some(3650), "year"), ("Recent window", None, "start")];
    saved.pages[0].layouts[0].placements = cases.iter().enumerate().map(|(i, (playback, days, _))| old(100 + i as u32, playback, *days, (i == 0).then_some(-5))).collect();
    let loaded = Pages::new(built.clone(), Some(saved));
    let placements = &loaded.document().pages[0].layouts[0].placements;
    for ((playback, days, want), p) in cases.iter().zip(placements) {
        assert_eq!(p.options.get("window"), Some(&OptionValue::Choice((*want).into())), "{playback} of {days:?} days");
        assert!(!p.options.contains_key("playback") && !p.options.contains_key("days"), "the old keys leave the widget");
        assert!(!p.options.contains_key("values"), "an option the view no longer offers leaves the widget");
        assert!(built.unavailable(p).is_none(), "the migrated widget shows: {p:?}");
    }
    assert_eq!(placements[0].options.get("axis"), Some(&OptionValue::Choice("custom".into())), "a saved bound keeps the value axis custom");
    assert_eq!(placements[1].options.get("axis"), None, "no bound, no axis choice: the default Auto applies");
    let again = Pages::new(built.clone(), Some(loaded.document().clone()));
    assert_eq!(again.document(), loaded.document(), "the migration runs once: a migrated document loads unchanged");
}

fn two_layouts() -> Pages {
    let mut doc = catalogue().document();
    let mut second = doc.pages[0].layouts[0].clone();
    second.id = LayoutId(2);
    second.name = "Second".into();
    second.placements.pop();
    doc.pages[0].layouts.push(second);
    let mut pages = Pages::new(catalogue(), Some(doc));
    pages.step(PagesEvent::Show(PageId("land".into())));
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Remove(pages.placements()[0].id));
    assert!(pages.dirty(&PageId("land".into())));
    pages.step(PagesEvent::Show(PageId("overview".into())));
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Remove(pages.placements()[0].id));
    pages
}

fn placement_id(pages: &Pages, pick: u32) -> PlacementId {
    let placements = pages.placements();
    placements.get(pick as usize % (placements.len() + 1)).map_or(PlacementId(99), |p| p.id)
}

fn decode(pages: &Pages, choice: u8, pick: u32) -> PagesEvent {
    let doc = pages.document();
    let page = doc.pages.get(pick as usize % (doc.pages.len() + 1)).map_or(PageId("gone".into()), |p| p.id.clone());
    let kinds = ["bars", "table", "chart", "missing"];
    let some_view = view(kinds[pick as usize % 4]);
    let some_preset = PresetId(["bars:divisions", "missing"][pick as usize % 2].into());
    let id = placement_id(pages, pick);
    match choice % 38 {
        0 | 1 => PagesEvent::Show(page),
        2 => PagesEvent::AddPage,
        3 => PagesEvent::BeginRename(page),
        32 => PagesEvent::AddBelow { source: id, view: some_view },
        4 => PagesEvent::MovePage(page, if pick % 2 == 0 { Shift::Up } else { Shift::Down }),
        5 => PagesEvent::DeletePage(page),
        6 => PagesEvent::ResetPages,
        7 => PagesEvent::Done,
        8 => PagesEvent::Save(SaveAs::New),
        9 | 10 => PagesEvent::Edit,
        11 => PagesEvent::Done,
        12 => PagesEvent::Discard,
        13 => PagesEvent::Reset,
        14 => PagesEvent::Confirm,
        15 => PagesEvent::Back,
        16 => PagesEvent::Picker,
        17 => PagesEvent::Query(["", "ba"][pick as usize % 2].into()),
        18 => PagesEvent::Pick(some_view),
        19 | 20 => PagesEvent::Add(some_view),
        36 => PagesEvent::PickPreset(some_preset),
        37 => PagesEvent::AddPreset(some_preset),
        21 => PagesEvent::Move(id, (pick % 14) as u16, (pick / 5 % 30) as u16),
        22 => PagesEvent::Resize(id, (pick % 14) as u16, (pick / 3 % 12) as u16),
        23 => PagesEvent::Remove(id),
        24 => PagesEvent::Name(["", "Default", "Wide", "default", "Second", "Air", " "][pick as usize % 7].into()),
        25 | 26 => PagesEvent::Save(if pick % 2 == 0 { SaveAs::Update } else { SaveAs::New }),
        28..=31 => PagesEvent::CommitAll,
        _ => PagesEvent::Change(
            id,
            match pick % 7 {
                0 => Change::Title(Some("Mine".into())),
                1 => Change::Zoom([40, 100, 150, 250][pick as usize / 7 % 4]),
                2 => Change::Option("metric".into(), OptionValue::Choice(["divisions", "ships"][pick as usize / 7 % 2].into())),
                3 => Change::Time([TimeMode::Pin(5), TimeMode::Campaign, TimeMode::Range { from: 9, to: 2 }][pick as usize / 7 % 3]),
                4 => Change::Countries(Countries::All),
                5 => Change::View(view(kinds[pick as usize / 7 % 4])),
                _ => Change::Title(None),
            },
        ),
    }
}

#[test]
fn pages_keep_the_grid_and_the_document_sound_and_never_stick() {
    Explore::<Pages> {
        seed: 0x9a6e_5001,
        cases: 2048,
        start: two_layouts,
        decode,
        users: |_| vec![PagesEvent::Back, PagesEvent::Done, PagesEvent::Confirm],
        holds: |pages| {
            crate::document::Document::check(pages.document()).unwrap();
            for page in &pages.document().pages {
                for layout in &page.layouts {
                    grid_holds(&layout.placements);
                }
                if let Edit::Editing { draft, .. } = pages.edit(&page.id) {
                    grid_holds(draft);
                    assert_eq!(pages.dirty(&page.id), *draft != page.layout().placements);
                }
            }
        },
    }
    .run();
}

#[test]
fn f10_editing_saving_and_discarding_are_one_state_and_dirty_is_derived() {
    let mut pages = pages();
    let overview = pages.shown().clone();
    pages.step(PagesEvent::Edit);
    assert!(!pages.dirty(&overview));
    pages.step(PagesEvent::Discard);
    assert_eq!(pages.kind(), "viewing", "discarding a clean draft just leaves editing");
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Picker);
    pages.step(PagesEvent::Add(view("table")));
    assert!(pages.dirty(&overview));
    assert_eq!(pages.step(PagesEvent::Discard), Outcome::Ignored(Ignored::NotNow), "an open picker takes only its own events");
    pages.step(PagesEvent::Back);
    pages.step(PagesEvent::Discard);
    assert_eq!(pages.kind(), "confirming-discard", "a dirty discard asks first");
    pages.step(PagesEvent::Back);
    pages.step(PagesEvent::Reset);
    assert_eq!(pages.kind(), "confirming-reset", "a dirty reset asks first");
    pages.step(PagesEvent::Back);
    let draft = pages.placements().to_vec();
    let effects = pages.step(PagesEvent::Done).effects();
    assert!(matches!(&effects[..], [PagesEffect::Save(doc)] if doc.shown().layout().placements == draft && doc.shown().layouts.len() == 1), "done while dirty saves the layout at once, never asking for a name");
    assert_eq!(pages.kind(), "viewing", "a save commits at once");
    assert_eq!(pages.step(PagesEvent::Edit), Outcome::none());
    assert_eq!(pages.step(PagesEvent::Reset), Outcome::none());
    assert_eq!(pages.kind(), "editing", "with nothing unsaved a reset has nothing to lose, so it does not ask");
    assert!(pages.dirty(&overview), "the reset draft is the default arrangement, not the saved one");
}

#[test]
fn save_as_a_new_page_puts_the_draft_on_a_page_after_this_one_and_leaves_this_page_as_saved() {
    let mut pages = pages();
    let overview = pages.shown().clone();
    let saved = pages.document().shown().layout().placements.clone();
    assert_eq!(pages.step(PagesEvent::Save(SaveAs::New)), Outcome::Ignored(Ignored::NotNow), "only a draft can be saved as a page");
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Remove(pages.placements()[0].id));
    let draft = pages.placements().to_vec();
    let effects = pages.step(PagesEvent::Save(SaveAs::New)).effects();
    let [PagesEffect::Save(doc)] = &effects[..] else { panic!("saving as a page writes the document: {effects:?}") };
    let labels: Vec<&str> = doc.pages.iter().map(|page| page.label.as_str()).collect();
    assert_eq!(labels, ["Overview", layout::NEW_PAGE, "Army"], "the new page sits right after the page it came from");
    assert_eq!(doc.pages[0].layout().placements, saved, "the page it came from keeps its saved layout");
    assert_eq!((doc.shown().layout().placements.clone(), doc.shown().layouts.len()), (draft, 1), "the new page shows the draft as its one layout");
    assert_ne!(doc.shown, overview);
    assert_eq!(pages.kind(), "renaming-page", "the new page opens for its name");
    assert!(!pages.dirty(&overview) && matches!(pages.edit(&overview), Edit::Viewing), "the draft left the page it came from");
    assert!(crate::document::Document::check(doc).is_ok());
    pages.step(PagesEvent::Name("Logistics".into()));
    pages.step(PagesEvent::Confirm);
    assert_eq!((pages.kind(), pages.document().shown().label.as_str()), ("viewing", "Logistics"));
}

#[test]
fn a_draft_survives_a_page_switch_with_its_panel_closed() {
    let mut pages = pages();
    let overview = pages.shown().clone();
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Picker);
    pages.step(PagesEvent::Add(view("chart")));
    assert_eq!(pages.step(PagesEvent::Show(PageId("land".into()))), Outcome::Ignored(Ignored::NotNow));
    pages.step(PagesEvent::Back);
    pages.step(PagesEvent::Show(PageId("land".into())));
    assert_eq!(pages.kind(), "viewing");
    assert_eq!(pages.unsaved(), vec![(overview.clone(), "Overview".into())]);
    pages.step(PagesEvent::Show(overview.clone()));
    assert_eq!(pages.kind(), "editing");
    assert!(pages.dirty(&overview));
}

#[test]
fn changes_outside_editing_save_into_the_layout_and_inside_go_to_the_draft() {
    let mut pages = pages();
    let id = pages.placements()[0].id;
    let effects = pages.step(PagesEvent::Change(id, Change::Title(Some(" Mine ".into())))).effects();
    assert!(matches!(&effects[..], [PagesEffect::Save(_)]), "{effects:?}");
    assert_eq!(pages.document().shown().layout().placements[0].title.as_deref(), Some("Mine"));
    pages.step(PagesEvent::Edit);
    assert_eq!(pages.step(PagesEvent::Change(id, Change::Zoom(150))), Outcome::none());
    assert_eq!(pages.document().shown().layout().placements[0].zoom, 100);
    assert_eq!(pages.placement(id).unwrap().zoom, 150);
    assert_eq!(pages.step(PagesEvent::Change(id, Change::Zoom(300))), Outcome::refuse("Zoom runs from 50% to 200%."));
    assert_eq!(pages.step(PagesEvent::Change(id, Change::Time(TimeMode::Campaign))), Outcome::refuse(layout::UNSUPPORTED_TIME));
}

#[test]
fn moving_a_widget_onto_another_pushes_it_down_and_the_grid_compacts_up() {
    let catalogue = catalogue();
    let cell = |x, y, w, h| Cell { x, y, w, h };
    let place = |id, kind, c| Placement { cell: c, ..catalogue.placement(&view(kind), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, "chart", cell(0, 0, 6, 4)), place(2, "chart", cell(6, 0, 6, 4)), place(3, "chart", cell(0, 4, 12, 4))];
    let moved = layout::arrange(grid, PlacementId(3), cell(3, 0, 12, 4), Size { w: 2, h: 2 }).unwrap();
    let at = |grid: &[Placement], id| grid.iter().find(|p| p.id == PlacementId(id)).unwrap().cell;
    assert_eq!(at(&moved, 3), cell(0, 0, 12, 4), "the moved widget keeps its width inside the columns and rises");
    assert_eq!((at(&moved, 1).y, at(&moved, 2).y), (4, 4), "the widgets it landed on are pushed below it");
    grid_holds(&moved);
    let removed = layout::remove(moved, PlacementId(3)).unwrap();
    assert_eq!((at(&removed, 1).y, at(&removed, 2).y), (0, 0));
    let added = layout::add(removed, place(4, "table", cell(5, 0, 12, 10)));
    assert_eq!(at(&added, 4), cell(0, 4, 12, 10), "a new widget lands at the bottom on the left");
    grid_holds(&added);
}

#[test]
fn the_arrangement_previewed_during_a_drag_is_the_one_the_drop_commits() {
    let mut pages = pages();
    let (bars, chart) = (pages.placements()[0].id, pages.placements()[1].id);
    let cell_of = |pages: &Pages, id| pages.placement(id).unwrap().cell;
    assert_eq!(pages.arranged_with(bars, Cell { x: 6, y: 0, w: 6, h: 8 }), None, "nothing is previewed outside editing");
    pages.step(PagesEvent::Edit);
    let before = pages.placements().to_vec();
    let preview = pages.arranged_with(chart, Cell { x: 0, y: 0, w: 6, h: 8 }).unwrap();
    assert_eq!(pages.placements(), before, "a preview changes nothing");
    assert_eq!(preview.iter().find(|p| p.id == bars).unwrap().cell.y, 8, "the preview reflows the widget it lands on");
    pages.step(PagesEvent::Move(chart, 0, 0));
    assert_eq!(pages.placements(), preview, "the drop commits exactly the arrangement shown while dragging");
    let shrunk = pages.arranged_with(chart, Cell { w: 1, h: 1, ..cell_of(&pages, chart) }).unwrap();
    pages.step(PagesEvent::Resize(chart, 1, 1));
    assert_eq!(pages.placements(), shrunk);
    assert_eq!((cell_of(&pages, chart).w, cell_of(&pages, chart).h), (2, 2), "preview and commit both stop at the catalogue minimum");
    assert_eq!(pages.arranged_with(PlacementId(99), Cell { x: 0, y: 0, w: 2, h: 2 }), None);
}

#[test]
fn page_structure_keeps_one_page_and_one_layout() {
    let mut pages = pages();
    assert!(pages.at_defaults(), "a fresh profile has the built-in pages");
    pages.step(PagesEvent::DeletePage(PageId("land".into())));
    assert_eq!(pages.kind(), "confirming-delete");
    assert_eq!(pages.step(PagesEvent::Edit), Outcome::Ignored(Ignored::NotNow), "a half-done delete takes only its own answer");
    pages.step(PagesEvent::Confirm);
    assert_eq!(pages.step(PagesEvent::DeletePage(pages.shown().clone())), Outcome::refuse(KEEP_A_PAGE));
    pages.step(PagesEvent::AddPage);
    assert_eq!((pages.shown(), pages.kind()), (&PageId("page-1".into()), "renaming-page"), "a new page opens with its name in edit");
    pages.step(PagesEvent::Name("  Logistics ".into()));
    pages.step(PagesEvent::Confirm);
    assert_eq!(pages.document().shown().label, "Logistics");
    pages.step(PagesEvent::BeginRename(PageId("page-1".into())));
    pages.step(PagesEvent::Name(" ".into()));
    assert_eq!(pages.step(PagesEvent::Confirm), Outcome::none(), "an empty name keeps the old one");
    assert_eq!(pages.document().shown().label, "Logistics");
    assert_eq!(pages.step(PagesEvent::MovePage(PageId("page-1".into()), Shift::Down)), Outcome::Ignored(Ignored::NotNow));
    assert!(!pages.at_defaults(), "a page added or removed is off the defaults, so Reset pages is offered");
    pages.step(PagesEvent::ResetPages);
    assert_eq!(*pages.document(), catalogue().document());
    assert!(pages.at_defaults());
}

#[test]
fn the_pages_document_round_trips_and_refuses_an_unknown_version() {
    let mut doc = catalogue().document();
    doc.pages[0].layouts[0].placements[0].options.insert("top".into(), OptionValue::Count(None));
    super::document::unknown_version_is_refused_by_name(doc);
}

#[test]
fn a_race_saved_on_a_date_range_or_the_whole_campaign_before_version_2_reads_pinned_to_the_range_end_or_live() {
    use crate::document::{Document, Stored};
    use crate::layout::PagesDocument;
    let catalogue = catalogue();
    let race = ViewRef { kind: "army-size".into(), view: "race".into() };
    let placed = |id: u32, view: &ViewRef, time: TimeMode| Placement { view: view.clone(), time, ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap() };
    let saved = [
        (TimeMode::Range { from: 100, to: 900 }, TimeMode::Pin(900)),
        (TimeMode::Campaign, TimeMode::Follow),
        (TimeMode::Pin(40), TimeMode::Pin(40)),
        (TimeMode::Follow, TimeMode::Follow),
    ];
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = saved.iter().zip(1..).map(|((time, _), id)| placed(id, &race, *time)).collect();
    doc.pages[1].layouts[0].placements = vec![placed(1, &race, TimeMode::Campaign), placed(2, &view("chart"), TimeMode::Range { from: 100, to: 900 }), placed(3, &view("chart"), TimeMode::Campaign)];
    let written = |version: u32| serde_json::to_string(&Stored(doc.clone())).unwrap().replacen(&format!("\"version\":{}", PagesDocument::VERSION), &format!("\"version\":{version}"), 1);
    let read = |text: &str| serde_json::from_str::<Stored<PagesDocument>>(text).unwrap().0;
    let times = |doc: &PagesDocument, page: usize| doc.pages[page].layouts[0].placements.iter().map(|p| p.time).collect::<Vec<_>>();

    let upgraded = read(&written(1));
    assert_eq!(times(&upgraded, 0), saved.map(|(_, now)| now), "a race keeps its picture: a range shows its end, the whole campaign shows the playback date");
    assert_eq!(times(&upgraded, 1), [TimeMode::Follow, TimeMode::Range { from: 100, to: 900 }, TimeMode::Campaign], "on every page, and only races change");
    assert!(upgraded.check().is_ok());
    assert_eq!(read(&written(PagesDocument::VERSION)), doc, "a document saved since is read as it was, so the change runs once");
    let rewritten = serde_json::to_string(&Stored(upgraded)).unwrap();
    assert!(rewritten.starts_with(&format!("{{\"version\":{},", PagesDocument::VERSION)), "{rewritten}");
}

#[test]
fn a_bars_mix_saved_on_a_date_range_or_the_whole_campaign_before_version_3_reads_pinned_to_the_range_end_or_live() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, view: &str, id: u32, time: TimeMode| Placement { view: ViewRef { kind: kind.into(), view: view.into() }, time, ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap() };
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("army-size", "mix", 1, TimeMode::Range { from: 100, to: 900 }),
        at("navy-size", "mix", 2, TimeMode::Campaign),
        at("occupation-trend", "mix", 3, TimeMode::Range { from: 100, to: 900 }),
        at("army-size", "lines", 4, TimeMode::Campaign),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":2", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let times: Vec<TimeMode> = read.pages[0].layouts[0].placements.iter().map(|p| p.time).collect();
    assert_eq!(times, [TimeMode::Pin(900), TimeMode::Follow, TimeMode::Range { from: 100, to: 900 }, TimeMode::Campaign], "a bars mix shows one moment; the occupation trend mix and the lines draw time and keep it");
}

#[test]
fn a_paired_bars_air_kills_and_losses_widget_saved_before_version_4_reads_as_its_butterfly() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, view: &str, id: u32| Placement { view: ViewRef { kind: kind.into(), view: view.into() }, ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap() };
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![at("air-kills-losses", "paired", 1), at("air-kills-losses", "lines", 2), at("casualties", "paired", 3)];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":3", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let views: Vec<(&str, &str)> = read.pages[0].layouts[0].placements.iter().map(|p| (p.view.kind.as_str(), p.view.view.as_str())).collect();
    assert_eq!(views, [("air-kills-losses", "butterfly"), ("air-kills-losses", "lines"), ("casualties", "paired")], "only the retired Paired Bars view moves, once, to the Butterfly");
    let current = serde_json::to_string(&Stored(read)).unwrap();
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&current).unwrap().0;
    assert_eq!(again.pages[0].layouts[0].placements[0].view.view, "butterfly");
}

#[test]
fn an_idea_timeline_saved_before_version_5_keeps_its_one_category_as_a_choice_of_many() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, options: &[(&str, OptionValue)], id: u32| Placement {
        view: ViewRef { kind: kind.into(), view: "default".into() },
        options: options.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect(),
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("idea-timeline", &[("category", OptionValue::Row(Some("military_staff".into()))), ("country", OptionValue::Country(Some("GER".into())))], 1),
        at("idea-timeline", &[("category", OptionValue::Row(None))], 2),
        at("factions", &[("category", OptionValue::Row(Some("kept".into())))], 3),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":4", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let options = |at: usize| read.pages[0].layouts[0].placements[at].options.clone();
    assert_eq!(options(0), BTreeMap::from([("categories".to_owned(), OptionValue::Rows(vec!["military_staff".into()])), ("country".to_owned(), OptionValue::Country(Some("GER".into())))]), "a chosen category is kept as the one chosen of many");
    assert_eq!(options(1), BTreeMap::new(), "a widget that followed the first category reads every category");
    assert_eq!(options(2).get("category"), Some(&OptionValue::Row(Some("kept".into()))), "only the Idea Timeline's option moves");
    let current = serde_json::to_string(&Stored(read)).unwrap();
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&current).unwrap().0;
    assert_eq!(again.pages[0].layouts[0].placements[0].options.get("categories"), Some(&OptionValue::Rows(vec!["military_staff".into()])), "and the move runs once");
}

#[test]
fn a_top_list_saved_before_version_7_without_a_fixed_country_shows_the_followed_country_and_a_fixed_one_stays() {
    use crate::country::Followed;
    use crate::document::{Document, Stored};
    use crate::layout::PagesDocument;
    let catalogue = catalogue();
    let at = |id: u32, follow: Option<&str>| {
        let mut placement = catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap();
        placement.options.insert("follow".into(), OptionValue::Country(follow.map(str::to_owned)));
        placement
    };
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![at(1, None), at(2, Some("GER"))];
    let written = |doc: &PagesDocument, version: u32| serde_json::to_string(&Stored(doc.clone())).unwrap().replacen(&format!("\"version\":{}", PagesDocument::VERSION), &format!("\"version\":{version}"), 1);
    let read = |text: &str| serde_json::from_str::<Stored<PagesDocument>>(text).unwrap().0;
    let mut follows = catalogue.clone();
    follows.views[0].options.push(OptionEntry { name: "follow".into(), label: "Always Show".into(), kind: OptionKind::Country, single_country: true, when: None });
    let pinned = |doc: &PagesDocument| doc.pages[0].layouts[0].placements.iter().map(|p| follows.effective_options(p, Followed::Country { tag: "ESP", slot: 1 }, None).remove("follow")).collect::<Vec<_>>();

    let upgraded = read(&written(&doc, 6));
    assert_eq!(pinned(&upgraded), [Some(OptionValue::Country(Some("ESP".into()))), Some(OptionValue::Country(Some("GER".into())))], "never set reads as the followed country; a fixed country is kept");
    let mut none = upgraded;
    none.pages[0].layouts[0].placements[0].options.insert("follow".into(), OptionValue::NoCountry);
    let again = read(&written(&none, PagesDocument::VERSION));
    assert_eq!(again, none, "None is saved apart from never set");
    assert_eq!(pinned(&again)[0], Some(OptionValue::Country(None)));
}

#[test]
fn every_extra_layout_saved_before_version_6_becomes_its_own_page_after_its_page_and_the_move_runs_once() {
    use crate::document::{Document, Stored};
    use crate::layout::PagesDocument;
    let mut doc = catalogue().document();
    let first = doc.pages[0].layouts[0].clone();
    let named = |id: u32, name: &str, keep: usize| {
        let mut layout = first.clone();
        layout.id = LayoutId(id);
        layout.name = name.into();
        layout.placements.truncate(keep);
        layout
    };
    doc.pages[0].layouts = vec![named(1, "Default", 2), named(2, "Wide", 1), named(3, "Bare", 0)];
    doc.pages[0].current = LayoutId(2);
    doc.pages.push(crate::layout::Page { id: PageId("page-1".into()), label: "Mine".into(), layouts: vec![named(1, "Only", 1)], current: LayoutId(1) });
    let written = serde_json::to_string(&Stored(doc.clone())).unwrap().replacen(&format!("\"version\":{}", PagesDocument::VERSION), "\"version\":5", 1);
    let read = serde_json::from_str::<Stored<PagesDocument>>(&written).unwrap().0;
    let pages: Vec<(&str, &str, &str, usize)> = read.pages.iter().map(|page| (page.id.0.as_str(), page.label.as_str(), page.layout().name.as_str(), page.layout().placements.len())).collect();
    assert_eq!(
        pages,
        [("overview", "Overview", "Wide", 1), ("page-2", "Overview · Default", "Default", 2), ("page-3", "Overview · Bare", "Bare", 0), ("land", "Army", "Default", 1), ("page-1", "Mine", "Only", 1)],
        "the page keeps the layout it showed; each other layout follows it as a page named for both, with a fresh id"
    );
    assert!(read.pages.iter().all(|page| page.layouts.len() == 1), "no page holds more than one layout");
    assert_eq!(read.shown, doc.shown, "the shown page stays shown");
    assert!(read.check().is_ok());
    let again = serde_json::from_str::<Stored<PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved since loads unchanged, so the move runs once");
}

#[test]
fn a_placement_whose_view_is_gone_or_retired_is_named_unavailable() {
    let catalogue = catalogue();
    let mut placement = catalogue.placement(&view("bars"), PlacementId(1), None).unwrap();
    assert_eq!(catalogue.unavailable(&placement), None);
    placement.options.insert("metric".into(), OptionValue::Choice("tanks".into()));
    assert_eq!(catalogue.unavailable(&placement), Some(layout::retired("Measure")));
    placement.view = view("gone");
    assert_eq!(catalogue.unavailable(&placement), Some(layout::not_installed("gone")));
}


#[test]
fn a_save_commits_the_draft_into_the_document_at_once() {
    let mut pages = pages();
    let overview = pages.shown().clone();
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Remove(pages.placements()[0].id));
    let draft = pages.placements().to_vec();
    assert!(matches!(pages.step(PagesEvent::Save(SaveAs::Update)).effects()[..], [PagesEffect::Save(_)]));
    assert_eq!((pages.kind(), pages.dirty(&overview)), ("viewing", false));
    assert_eq!(pages.document().shown().layout().placements, draft);
    assert_eq!(pages.step(PagesEvent::Discard), Outcome::Ignored(Ignored::NotNow), "there is no draft left to discard");
}

#[test]
fn a_cell_is_placed_in_pixels_by_the_old_grid_rule_and_the_arrangement_draws_exactly_that() {
    use layout::{cell_rect, GridMetrics, Rect};
    let metrics = GridMetrics { row: 26.0, gap: 6.0 };
    let cell = |x, y, w, h| Cell { x, y, w, h };
    assert_eq!(cell_rect(cell(1, 2, 3, 4), 12, 1200.0, metrics), Rect { x: 101.0, y: 64.0, w: 296.0, h: 122.0 }, "columns of 94.5 px, the old 26 px row and 6 px gap, no outer padding, each edge rounded");
    assert_eq!(cell_rect(cell(0, 0, 12, 1), 12, 1200.0, metrics), Rect { x: 0.0, y: 0.0, w: 1200.0, h: 26.0 }, "a full-width widget spans the grid exactly");
    assert_eq!(cell_rect(cell(0, 0, 2, 3), 2, 400.0, metrics).w, 400.0);
    let catalogue = catalogue();
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, cell(6, 0, 6, 5)), place(2, cell(0, 0, 6, 8)), place(3, cell(0, 8, 12, 4))];
    for width in [1400, 900, 700, 300] {
        let arranged = layout::arranged(&grid, width, metrics);
        for widget in &arranged.widgets {
            assert_eq!(widget.rect, cell_rect(widget.cell, arranged.columns, width as f32, metrics), "at {width} px");
        }
        let bottom = arranged.widgets.iter().map(|w| w.rect.y + w.rect.h).fold(0.0, f32::max);
        assert_eq!(arranged.height, bottom, "the grid is as tall as its lowest widget at {width} px");
    }
    assert_eq!(layout::arranged(&[], 1400, metrics).height, 0.0);
}

#[test]
fn a_point_finds_the_cell_drawn_there_and_a_size_finds_the_span_drawn_that_size() {
    use layout::{cell_at, cell_rect, span_at, GridMetrics};
    let metrics = GridMetrics { row: 26.0, gap: 6.0 };
    for (columns, width) in [(12u16, 1400.0f32), (12, 1200.0), (12, 907.0), (6, 700.0), (2, 400.0), (1, 300.0)] {
        for x in 0..columns {
            for y in [0u16, 1, 7, 40] {
                let one = cell_rect(Cell { x, y, w: 1, h: 1 }, columns, width, metrics);
                for (px, py) in [(one.x, one.y), (one.x + one.w - 0.5, one.y + one.h - 0.5), (one.x + one.w * 0.5, one.y + one.h * 0.5)] {
                    assert_eq!(cell_at((px, py), columns, width, metrics), (x, y), "the point ({px}, {py}) at {columns} columns and {width} px");
                }
                if x + 1 < columns {
                    assert_eq!(cell_at((one.x + one.w + metrics.gap * 0.5, one.y), columns, width, metrics).0, x, "the gap after a cell belongs to it");
                }
                for w in 1..=columns - x {
                    for h in [1u16, 2, 5, 12] {
                        let rect = cell_rect(Cell { x, y, w, h }, columns, width, metrics);
                        assert_eq!(span_at((rect.w, rect.h), columns, width, metrics), (w, h), "the size ({}, {}) at {columns} columns and {width} px", rect.w, rect.h);
                    }
                }
            }
        }
        assert_eq!(cell_at((-5.0, -5.0), columns, width, metrics), (0, 0), "a point before the grid is its first cell");
        assert_eq!(cell_at((width * 4.0, 0.0), columns, width, metrics).0, columns - 1, "a point past the grid is its last column");
        assert_eq!(span_at((0.0, 0.0), columns, width, metrics), (1, 1), "a widget is never less than one cell");
        assert_eq!(span_at((width * 4.0, 26.0), columns, width, metrics).0, columns, "a widget is never wider than the grid");
    }
    for bad in [f32::NAN, f32::INFINITY, 0.0, -100.0] {
        assert_eq!(cell_at((10.0, 10.0), 12, bad, metrics), (0, 0), "a width of {bad} has one answer");
        assert_eq!(span_at((10.0, 10.0), 12, bad, metrics), (1, 1), "a width of {bad} has one answer");
    }
    assert_eq!(cell_at((f32::NAN, f32::NAN), 12, 1200.0, metrics), (0, 0));
}

#[test]
fn a_narrow_window_stacks_the_one_stored_arrangement_at_full_width_in_reading_order() {
    let catalogue = catalogue();
    let cell = |x, y, w, h| Cell { x, y, w, h };
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, cell(6, 0, 6, 5)), place(2, cell(0, 0, 6, 8)), place(3, cell(0, 8, 12, 4))];
    let cells = |width| layout::arranged(&grid, width, super::app::GRID).widgets.into_iter().map(|w| (w.id, w.cell)).collect::<Vec<_>>();
    assert_eq!(cells(1300), grid.iter().map(|p| (p.id, p.cell)).collect::<Vec<_>>(), "wide windows draw what is stored");
    assert_eq!(layout::arranged(&grid, 900, super::app::GRID).columns, 12);
    assert_eq!(layout::arranged(&grid, 700, super::app::GRID).columns, 6);
    assert_eq!(cells(700), vec![(PlacementId(2), cell(0, 0, 6, 8)), (PlacementId(1), cell(0, 8, 6, 5)), (PlacementId(3), cell(0, 13, 6, 4))]);
    assert_eq!(cells(300)[2], (PlacementId(3), cell(0, 13, 2, 4)));
    assert!(layout::narrow(519) && layout::narrow(849) && !layout::narrow(850));
}

#[test]
fn add_below_opens_the_new_widget_under_its_source_and_pushes_the_rest_down() {
    let catalogue = catalogue();
    let cell = |x, y, w, h| Cell { x, y, w, h };
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, cell(0, 0, 6, 4)), place(2, cell(6, 0, 6, 8)), place(3, cell(0, 4, 6, 4))];
    let career = catalogue.placement(&view("bars"), PlacementId(4), None).unwrap();
    let below = layout::add_below(grid, PlacementId(1), career).unwrap();
    let at = |id| below.iter().find(|p| p.id == PlacementId(id)).unwrap().cell;
    assert_eq!(at(4), cell(0, 4, 6, 8), "the new widget takes its source's column and width, at the default height");
    assert_eq!((at(2).y, at(3).y), (0, 12), "what sat below the source moves down; the column beside it stays");
    grid_holds(&below);
    let mut pages = pages();
    let source = pages.placements()[0].id;
    assert!(matches!(pages.step(PagesEvent::AddBelow { source, view: view("table") }).effects()[..], [PagesEffect::Save(_)]), "outside editing the layout is saved");
}

#[test]
fn extreme_drag_coordinates_cannot_overflow_a_widgets_bottom_row() {
    use layout::{cell_at, span_at, GridMetrics};
    let metrics = GridMetrics { row: 26.0, gap: 6.0 };
    let catalogue = catalogue();
    let cell = |x, y, w, h| Cell { x, y, w, h };
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    for far in [f32::INFINITY, f32::MAX, 1.0e12, 3.0e6] {
        for near in [0.0f32, 400.0, far] {
            let (x, y) = cell_at((10.0, near), 12, 1200.0, metrics);
            let (w, h) = span_at((100.0, far), 12, 1200.0, metrics);
            assert!(y.checked_add(h).is_some(), "row {y} and span {h} from ({near}, {far}) are a representable placement");
            let grid = vec![place(1, cell(0, 0, 6, 4)), place(2, cell(0, 4, 12, 4))];
            let moved = layout::arrange(grid, PlacementId(2), cell(x, y, w, h), Size { w: 2, h: 2 }).unwrap();
            assert!(moved.iter().all(|placed| placed.cell.y.checked_add(placed.cell.h).is_some()), "{moved:?}");
        }
    }
}

#[test]
fn narrowing_a_layout_with_three_valid_tall_widgets_keeps_every_bottom_representable() {
    use layout::GridMetrics;
    let catalogue = catalogue();
    let tall = layout::ROWS;
    let place = |id, x| Placement { cell: Cell { x, y: 0, w: 4, h: tall }, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, 0), place(2, 4), place(3, 8)];
    for width in [1400, 700, 300] {
        let arranged = layout::arranged(&grid, width, GridMetrics { row: 26.0, gap: 6.0 });
        assert!(arranged.widgets.iter().all(|widget| widget.cell.y.checked_add(widget.cell.h).is_some()), "{width}: {:?}", arranged.widgets.iter().map(|w| w.cell).collect::<Vec<_>>());
    }
    let below = layout::add_below(grid, PlacementId(1), place(4, 0)).unwrap();
    assert!(below.iter().all(|placed| placed.cell.y.checked_add(placed.cell.h).is_some()), "{below:?}");
}

#[test]
fn a_restored_country_filtered_placement_cannot_display_unfiltered_figures() {
    let catalogue = catalogue();
    let placement = catalogue.placement(&view("chart"), PlacementId(1), None).unwrap();
    let mut saved = serde_json::to_value(&placement).unwrap();
    saved["countries"] = serde_json::json!({ "Tags": ["GER"] });
    let restored = serde_json::from_value::<Placement>(saved);
    assert!(restored.is_err(), "a placement carrying the old country tags is refused, never shown unfiltered: {restored:?}");
}

#[test]
fn a_restored_humans_group_cannot_show_all_countries() {
    let catalogue = catalogue();
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements[0].countries = Countries::Group(layout::Group::Humans);
    let restored: crate::layout::PagesDocument = serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
    let placement = &restored.pages[0].layouts[0].placements[0];
    assert_eq!(placement.countries, Countries::Group(layout::Group::Humans), "the saved group loads");
    assert_eq!(catalogue.unavailable(placement), Some(layout::GROUP_UNAVAILABLE.to_owned()), "a group the widget does not apply is named unavailable, never drawn as every country");
    for (countries, time) in [
        (Countries::Ever(layout::Group::Faction("77".into())), TimeMode::Range { from: 10, to: 90 }),
        (Countries::Group(layout::Group::War("GER".into())), TimeMode::Pin(40)),
        (Countries::Group(layout::Group::Top(5)), TimeMode::Follow),
    ] {
        doc.pages[0].layouts[0].placements[0].countries = countries.clone();
        doc.pages[0].layouts[0].placements[0].time = time;
        let restored: crate::layout::PagesDocument = serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
        let placement = &restored.pages[0].layouts[0].placements[0];
        assert_eq!((&placement.countries, placement.time), (&countries, time), "the group and its time are saved with the layout");
    }
}

#[test]
fn a_preset_round_trips_through_a_saved_layout_and_keeps_its_title_and_options() {
    let catalogue = catalogue();
    let preset = catalogue.preset(&PresetId("bars:divisions".into())).expect("sample preset is registered").clone();
    let round_tripped_entry: PresetEntry = serde_json::from_value(serde_json::to_value(&preset).unwrap()).unwrap();
    assert_eq!(round_tripped_entry, preset, "PresetEntry itself round-trips through JSON");

    let mut pages = Pages::new(catalogue.clone(), None);
    let before = pages.placements().len();
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Picker);
    assert_eq!(pages.step(PagesEvent::PickPreset(PresetId("absent".into()))), Outcome::Refused(crate::machine::Refusal(layout::unknown_preset(&PresetId("absent".into())))));
    assert_eq!(pages.step(PagesEvent::AddPreset(PresetId("absent".into()))), Outcome::Refused(crate::machine::Refusal(layout::unknown_preset(&PresetId("absent".into())))));
    assert!(pages.step(PagesEvent::PickPreset(preset.id.clone())).applied());
    assert!(pages.step(PagesEvent::AddPreset(preset.id.clone())).applied());
    pages.step(PagesEvent::Back);
    let effects = pages.step(PagesEvent::Done).effects();
    let [PagesEffect::Save(saved)] = &effects[..] else { panic!("saving the preset layout emits Save: {effects:?}") };

    let restored: crate::layout::PagesDocument = serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
    assert_eq!(restored, *saved);
    assert!(crate::document::Document::check(&restored).is_ok());

    let placements = &restored.shown().layout().placements;
    assert_eq!(placements.len(), before + 1);
    let added = placements.iter().find(|placement| placement.title.as_deref() == Some("Division race")).expect("added preset placement is present");
    assert_eq!(added.view, view("bars"));
    assert_eq!(added.options.get("metric"), Some(&OptionValue::Choice("divisions".into())));
    assert_eq!(added.options.get("top"), Some(&OptionValue::Count(Some(10))), "non-preset options keep the view defaults");
    assert_eq!(catalogue.unavailable(added), None);
    assert!(preset.matches(added));
    assert!(!catalogue.matches_view_entry(added, &view("bars")), "a placement matching a non-default preset does not count as the default view");

    let mut dynamic = Pages::new(catalogue, None);
    let recorded = PresetEntry {
        id: PresetId("recording:cat_a".into()),
        view: view("bars"),
        title: "Category A".into(),
        category: "Army".into(),
        options: BTreeMap::from([("metric".into(), OptionValue::Choice("divisions".into()))]),
    };
    dynamic.set_recording_presets(vec![recorded.clone()]);
    assert!(dynamic.catalogue().preset(&recorded.id).is_some());
    dynamic.set_recording_presets(Vec::new());
    assert!(dynamic.catalogue().preset(&recorded.id).is_none(), "a recording preset absent from the next recording is not offered");
    assert!(dynamic.catalogue().preset(&preset.id).is_some(), "static presets survive recording preset updates");
}

#[test]
fn a_page_dragged_to_another_place_lands_there_and_the_others_keep_their_order() {
    let mut pages = pages();
    for _ in 0..3 {
        pages.step(PagesEvent::AddPage);
        pages.step(PagesEvent::Confirm);
    }
    let order = |pages: &Pages| pages.document().pages.iter().map(|page| page.id.0.clone()).collect::<Vec<_>>();
    let before = order(&pages);
    assert!(before.len() >= 4, "{before:?}");
    assert!(pages.step(PagesEvent::MovePage(PageId(before[0].clone()), Shift::To(2))).applied());
    let mut expected = before;
    let moved = expected.remove(0);
    expected.insert(2, moved);
    assert_eq!(order(&pages), expected, "the dragged page lands at the drop place and the others keep their order");
    let last = PageId(expected.last().unwrap().clone());
    assert!(pages.step(PagesEvent::MovePage(last, Shift::To(0))).applied());
    let moved = expected.pop().unwrap();
    expected.insert(0, moved);
    assert_eq!(order(&pages), expected, "a page dragged to the top is first");
    let first = PageId(expected[0].clone());
    assert!(!pages.step(PagesEvent::MovePage(first.clone(), Shift::To(0))).applied(), "a drop where it already is changes nothing");
    assert!(!pages.step(PagesEvent::MovePage(first, Shift::To(expected.len()))).applied(), "a drop past the last page is refused");
    assert_eq!(order(&pages), expected);
}
