use std::collections::{BTreeMap, BTreeSet};

use crate::check::Explore;
use crate::layout::{self, Catalogue, Cell, Change, Countries, DefaultPage, LayoutId, OptionEntry, OptionKind, OptionValue, PageId, Placement, PlacementId, PresetEntry, PresetId, Share, Size, TimeKind, TimeMode, ViewEntry, ViewRef};
use crate::machine::{Ignored, Machine, Outcome};
use crate::pages::{Edit, Pages, PagesEffect, PagesEvent, Panel, SaveAs, Shift, KEEP_A_PAGE};

pub fn tw(n: u32) -> Share {
    Share::new(n, 12)
}

pub fn twelfths(x: u32, y: u16, w: u32, h: u16) -> Cell {
    Cell { x: tw(x), y, w: tw(w), h }
}

pub fn cell(x: u32, y: u16, w: u32, h: u16) -> Cell {
    twelfths(x, y, w, h)
}

pub fn view(kind: &str) -> ViewRef {
    ViewRef { kind: kind.into(), view: "main".into() }
}

pub fn catalogue() -> Catalogue {
    let entry = |kind: &str, least_rows: u16, size: Size, options: Vec<OptionEntry>, times: Vec<TimeKind>| ViewEntry { totals: None,
        view: view(kind),
        title: kind.to_uppercase(),
        category: "Army".into(),
        least_rows,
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
            entry("bars", 4, Size { w: tw(6), h: 8 }, vec![metric, top], vec![TimeKind::Follow, TimeKind::Pin]),
            entry("table", 6, Size { w: tw(12), h: 10 }, vec![country], vec![TimeKind::Follow]),
            entry("chart", 2, Size { w: tw(4), h: 5 }, Vec::new(), vec![TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin, TimeKind::Range]),
            entry("map", 6, Size { w: tw(6), h: 10 }, Vec::new(), vec![TimeKind::Follow]),
        ],
        presets: vec![PresetEntry {
            id: PresetId("bars:divisions".into()),
            view: view("bars"),
            title: "Division race".into(),
            category: "Army".into(),
            options: BTreeMap::from([("metric".into(), OptionValue::Choice("divisions".into()))]),
            recorded: false,
        }],
        pages: vec![
            DefaultPage { id: PageId("overview".into()), label: "Overview".into(), views: vec![(view("bars"), twelfths(0, 0, 6, 8)), (view("chart"), twelfths(6, 0, 6, 8))] },
            DefaultPage { id: PageId("land".into()), label: "Army".into(), views: vec![(view("table"), twelfths(0, 0, 12, 10))] },
        ],
        widgets: Default::default(),
    }
}

pub fn grid_holds(placements: &[Placement]) {
    let ids: BTreeSet<_> = placements.iter().map(|p| p.id).collect();
    assert_eq!(ids.len(), placements.len(), "placement ids are unique");
    for (at, a) in placements.iter().enumerate() {
        assert!(!a.cell.w.is_zero() && a.cell.h >= 1 && a.cell.right() <= Share::WHOLE, "{a:?} is outside the page");
        let meets = |b: &Placement| a.cell.x < b.cell.right() && b.cell.x < a.cell.right();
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

fn two_layouts() -> Pages {
    let mut doc = catalogue().document();
    let mut second = doc.pages[0].layouts[0].clone();
    second.id = LayoutId(2);
    second.name = Some("Second".into());
    second.placements.pop();
    doc.pages[0].layouts.push(second);
    let mut pages = Pages::new(catalogue(), Some(doc));
    pages.step(PagesEvent::Show(PageId("land".into())));
    pages.step(PagesEvent::Edit);
    pages.step(PagesEvent::Remove(pages.placements()[0].id));
    pages.step(PagesEvent::Add(view("bars")));
    pages.step(PagesEvent::Change(pages.placements()[0].id, Change::Option("top".into(), OptionValue::Count(Some(15)))));
    assert!(pages.dirty(&PageId("land".into())));
    pages.step(PagesEvent::Show(PageId("overview".into())));
    pages.step(PagesEvent::Edit);
    let chart = pages.placements().iter().find(|p| p.view == view("chart")).unwrap().id;
    pages.step(PagesEvent::Remove(chart));
    assert_eq!(pages.overriding(crate::widget_defaults::Key::Top).len(), 1, "only the draft on Army holds a top override, and the draft on Overview keeps a top list");
    pages
}

#[test]
fn saved_decimal_options_keep_widgets_available_at_the_new_maximum() {
    let mut catalogue = catalogue();
    catalogue.views[0].options.push(OptionEntry {
        name: "decimals".into(),
        label: "Decimals".into(),
        kind: OptionKind::Count { min: 0, max: 2, default: Some(0) },
        single_country: false,
        when: None,
    });
    let mut doc = catalogue.document();
    let saved = &mut doc.pages[0].layouts[0].placements[0];
    saved.options.insert("top".into(), OptionValue::Count(Some(5)));
    saved.options.insert("decimals".into(), OptionValue::Count(Some(3)));
    saved.aside.insert("fuelDecimals".into(), OptionValue::Count(Some(5)));
    let pages = Pages::new(catalogue.clone(), Some(doc));
    let placed = &pages.placements()[0];
    assert_eq!(catalogue.unavailable(placed), None);
    assert_eq!(placed.options["top"], OptionValue::Count(Some(5)));
    assert_eq!(placed.options["decimals"], OptionValue::Count(Some(2)));
    assert_eq!(placed.aside["fuelDecimals"], OptionValue::Count(Some(2)));
}

fn top_list(pages: &Pages, pick: u32) -> PlacementId {
    let lists: Vec<PlacementId> = pages.placements().iter().filter(|p| p.view == view("bars")).map(|p| p.id).collect();
    lists.get(pick as usize % lists.len().max(1)).copied().unwrap_or_else(|| placement_id(pages, pick))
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
    match choice % 40 {
        0 | 1 => PagesEvent::Show(page),
        2 => PagesEvent::AddPage,
        3 => PagesEvent::BeginRename(page),
        32 => PagesEvent::AddRooted { source: id, root: vec!["r:land".into()] },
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
        36 | 37 => PagesEvent::AddPreset(some_preset),
        38 | 39 => PagesEvent::ResetOverrides(crate::widget_defaults::Key::Top),
        33 | 34 => PagesEvent::Change(top_list(pages, pick), Change::Option("top".into(), OptionValue::Count(Some([15, 10][pick as usize / 3 % 2])))),
        21 => PagesEvent::Move(id, Share::new(pick % 14, [12, 5, 7][pick as usize / 3 % 3]), (pick / 5 % 30) as u16),
        22 => PagesEvent::Resize(id, Share::new(pick % 14, [12, 5, 7][pick as usize / 7 % 3]), (pick / 3 % 12) as u16),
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
    pages.step(PagesEvent::Pick(view("chart")));
    pages.step(PagesEvent::Add(view("table")));
    assert!(pages.dirty(&overview));
    assert!(matches!(pages.edit(&overview), Edit::Editing { panel: Panel::Picker { chosen: Some(chosen), .. }, .. } if *chosen == view("chart")), "adding keeps the picker open on its chosen view");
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
    let labels: Vec<&str> = doc.pages.iter().map(|page| pages.label(page)).collect();
    assert_eq!(labels, ["Overview", layout::NEW_PAGE, "Army"], "the new page sits right after the page it came from");
    assert!(doc.pages.iter().all(|page| page.label.is_none()), "no page saves a name the user did not give it");
    assert_eq!(doc.pages[0].layout().placements, saved, "the page it came from keeps its saved layout");
    assert_eq!((doc.shown().layout().placements.clone(), doc.shown().layouts.len()), (draft, 1), "the new page shows the draft as its one layout");
    assert_ne!(doc.shown, overview);
    assert_eq!(pages.kind(), "renaming-page", "the new page opens for its name");
    assert!(!pages.dirty(&overview) && matches!(pages.edit(&overview), Edit::Viewing), "the draft left the page it came from");
    assert!(crate::document::Document::check(doc).is_ok());
    pages.step(PagesEvent::Name("Logistics".into()));
    pages.step(PagesEvent::Confirm);
    assert_eq!((pages.kind(), pages.document().shown().label.as_deref()), ("viewing", Some("Logistics")));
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
    assert!(pages.step(PagesEvent::Change(id, Change::Title(Some("BARS".into())))).applied());
    assert_eq!((pages.placement(id).unwrap().title.as_deref(), &*pages.title(pages.placement(id).unwrap())), (None, "BARS"), "a widget named back to its built-in title holds no title of its own");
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
    let cell = twelfths;
    let place = |id, kind, c| Placement { cell: c, ..catalogue.placement(&view(kind), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, "chart", cell(0, 0, 6, 4)), place(2, "chart", cell(6, 0, 6, 4)), place(3, "chart", cell(0, 4, 12, 4))];
    let moved = layout::arrange(grid, PlacementId(3), cell(3, 0, 12, 4), 2).unwrap();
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
    assert_eq!(pages.arranged_with(bars, twelfths(6, 0, 6, 8)), None, "nothing is previewed outside editing");
    pages.step(PagesEvent::Edit);
    let before = pages.placements().to_vec();
    let preview = pages.arranged_with(chart, twelfths(0, 0, 6, 8)).unwrap();
    assert_eq!(pages.placements(), before, "a preview changes nothing");
    assert_eq!(preview.iter().find(|p| p.id == bars).unwrap().cell.y, 8, "the preview reflows the widget it lands on");
    pages.step(PagesEvent::Move(chart, Share::ZERO, 0));
    assert_eq!(pages.placements(), preview, "the drop commits exactly the arrangement shown while dragging");
    let shrunk = pages.arranged_with(chart, Cell { w: tw(1), h: 1, ..cell_of(&pages, chart) }).unwrap();
    pages.step(PagesEvent::Resize(chart, tw(1), 1));
    assert_eq!(pages.placements(), shrunk);
    assert_eq!((cell_of(&pages, chart).w, cell_of(&pages, chart).h), (tw(1), 2), "preview and commit both stop at the catalogue's least rows");
    assert_eq!(pages.arranged_with(PlacementId(99), twelfths(0, 0, 2, 2)), None);
}

#[test]
fn page_structure_keeps_one_page_and_one_layout() {
    let mut pages = pages();
    assert!(pages.at_defaults(), "a fresh profile has the built-in pages");
    let overview = pages.shown().clone();
    pages.step(PagesEvent::Show(PageId("land".into())));
    assert!(pages.at_defaults(), "visiting another page changes no layout");
    pages.step(PagesEvent::Edit);
    assert!(pages.at_defaults(), "an untouched draft has nothing to reset");
    pages.step(PagesEvent::Remove(PlacementId(1)));
    pages.step(PagesEvent::Show(overview));
    assert!(!pages.at_defaults(), "a changed draft on another page counts");
    pages.step(PagesEvent::Show(PageId("land".into())));
    pages.step(PagesEvent::Reset);
    assert_eq!(pages.kind(), "confirming-reset");
    pages.step(PagesEvent::Confirm);
    assert!(pages.at_defaults(), "a reset draft is back at its defaults");
    pages.step(PagesEvent::Done);
    pages.step(PagesEvent::DeletePage(PageId("land".into())));
    assert_eq!(pages.kind(), "confirming-delete");
    assert_eq!(pages.step(PagesEvent::Edit), Outcome::Ignored(Ignored::NotNow), "a half-done delete takes only its own answer");
    pages.step(PagesEvent::Confirm);
    assert_eq!(pages.step(PagesEvent::DeletePage(pages.shown().clone())), Outcome::refuse(KEEP_A_PAGE));
    pages.step(PagesEvent::AddPage);
    assert_eq!((pages.shown(), pages.kind()), (&PageId("page-1".into()), "renaming-page"), "a new page opens with its name in edit");
    pages.step(PagesEvent::Name("  Logistics ".into()));
    pages.step(PagesEvent::Confirm);
    assert_eq!(pages.document().shown().label.as_deref(), Some("Logistics"));
    pages.step(PagesEvent::BeginRename(PageId("page-1".into())));
    pages.step(PagesEvent::Name(" ".into()));
    assert_eq!(pages.step(PagesEvent::Confirm), Outcome::none(), "an empty name keeps the old one");
    assert_eq!(pages.document().shown().label.as_deref(), Some("Logistics"));
    pages.step(PagesEvent::BeginRename(PageId("page-1".into())));
    pages.step(PagesEvent::Name(layout::NEW_PAGE.into()));
    assert!(pages.step(PagesEvent::Confirm).applied());
    assert_eq!((pages.document().shown().label.as_deref(), pages.label(pages.document().shown())), (None, layout::NEW_PAGE), "a page named back to its built-in name holds no name of its own");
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
fn a_saved_top_list_follows_the_country_unless_a_fixed_one_is_set() {
    use crate::country::Followed;
    use crate::document::Stored;
    use crate::layout::PagesDocument;
    let catalogue = catalogue();
    let at = |id: u32, follow: Option<&str>| {
        let mut placement = catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap();
        placement.options.insert("follow".into(), OptionValue::Country(follow.map(str::to_owned)));
        placement
    };
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![at(1, None), at(2, Some("GER"))];
    let written = |doc: &PagesDocument| serde_json::to_string(&Stored(doc.clone())).unwrap();
    let read = |text: &str| serde_json::from_str::<Stored<PagesDocument>>(text).unwrap().0;
    let mut follows = catalogue.clone();
    follows.views[0].options.push(OptionEntry { name: "follow".into(), label: "Always Show".into(), kind: OptionKind::Country, single_country: true, when: None });
    let pinned = |doc: &PagesDocument| doc.pages[0].layouts[0].placements.iter().map(|p| follows.effective_options(p, Followed::Country { tag: "ESP", slot: 1 }, None).remove("follow")).collect::<Vec<_>>();

    let restored = read(&written(&doc));
    assert_eq!(pinned(&restored), [Some(OptionValue::Country(Some("ESP".into()))), Some(OptionValue::Country(Some("GER".into())))], "never set reads as the followed country; a fixed country is kept");
    let mut none = restored;
    none.pages[0].layouts[0].placements[0].options.insert("follow".into(), OptionValue::NoCountry);
    let again = read(&written(&none));
    assert_eq!(again, none, "None is saved apart from never set");
    assert_eq!(pinned(&again)[0], Some(OptionValue::Country(None)));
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
    use layout::{GridMetrics, Rect, Room};
    let metrics = GridMetrics { row: 26.0, gap: 6.0, least: 300.0 };
    let page = |width: f32| Room::new(width, metrics);
    assert_eq!(page(1200.0).rect(cell(1, 2, 3, 4)), Rect { x: 101.0, y: 64.0, w: 296.0, h: 122.0 }, "twelfths of 94.5 px, the old 26 px row and 6 px gap, no outer padding, each edge rounded");
    assert_eq!(page(1200.0).rect(cell(0, 0, 12, 1)), Rect { x: 0.0, y: 0.0, w: 1200.0, h: 26.0 }, "a full-width widget spans the page exactly");
    for width in [850.0f32, 907.0, 1200.0, 1534.0, 1914.0, 2520.0, 5108.0] {
        let old = |x: f32, w: f32| {
            let column = (width - 6.0 * 11.0) / 12.0;
            (((column + 6.0) * x).round(), (column * w + 6.0 * (w - 1.0)).round())
        };
        for x in 0..12u32 {
            for w in 1..=12 - x {
                let rect = page(width).rect(cell(x, 0, w, 1));
                let (ox, ow) = old(x as f32, w as f32);
                assert!((rect.x - ox).abs() <= 1.0 && (rect.w - ow).abs() <= 1.0, "{x} and {w} twelfths draw where the twelve-column grid drew them at {width} px: {rect:?} against {ox}, {ow}");
            }
        }
        for n in 2..=page(width).across() {
            let drawn: Vec<Rect> = (0..n).map(|k| page(width).rect(Cell { x: Share::new(k, n), y: 0, w: Share::new(1, n), h: 1 })).collect();
            let widths: BTreeSet<i32> = drawn.iter().map(|rect| rect.w as i32).collect();
            assert!(widths.last().unwrap() - widths.first().unwrap() <= 1, "{n} across at {width} px share one width to the pixel: {drawn:?}");
            assert!(drawn.last().is_some_and(|rect| (rect.x + rect.w - width).abs() <= 1.0), "and fill the row: {drawn:?}");
            assert!(drawn.windows(2).all(|pair| (pair[1].x - (pair[0].x + pair[0].w) - metrics.gap).abs() <= 1.0), "{n} across keep the gap: {drawn:?}");
            assert!(drawn.iter().all(|rect| rect.w + 1.0 >= metrics.least), "{n} across fit at {width} px: {drawn:?}");
        }
    }
    let catalogue = catalogue();
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, cell(6, 0, 6, 5)), place(2, cell(0, 0, 6, 8)), place(3, cell(0, 8, 12, 4))];
    for width in [1400, 900, 700, 300] {
        let arranged = layout::arranged(&grid, width, metrics, |_| 1);
        for widget in &arranged.widgets {
            assert_eq!(widget.rect, page(width as f32).rect(widget.cell), "at {width} px");
        }
        let bottom = arranged.widgets.iter().map(|w| w.rect.y + w.rect.h).fold(0.0, f32::max);
        assert_eq!(arranged.height, bottom, "the page is as tall as its lowest widget at {width} px");
    }
    assert_eq!(layout::arranged(&[], 1400, metrics, |_| 1).height, 0.0);
    let least = |placement: &Placement| if placement.id == PlacementId(1) { 7 } else { 1 };
    for width in [1400, 300] {
        let arranged = layout::arranged(&grid, width, metrics, least);
        let at = |id: u32| arranged.widgets.iter().find(|w| w.id == PlacementId(id)).unwrap().cell;
        assert_eq!(at(1).h, 7, "at {width} px a widget saved below its least rows is drawn at them");
        for (i, a) in arranged.widgets.iter().enumerate() {
            for b in &arranged.widgets[i + 1..] {
                let apart = a.rect.x + a.rect.w <= b.rect.x || b.rect.x + b.rect.w <= a.rect.x || a.rect.y + a.rect.h <= b.rect.y || b.rect.y + b.rect.h <= a.rect.y;
                assert!(apart, "at {width} px {:?} and {:?} overlap once one is drawn at its least rows", a.id, b.id);
            }
        }
    }
    assert_eq!(layout::arranged(&grid, 1400, metrics, least).widgets.iter().map(|w| w.cell).collect::<Vec<_>>().len(), 3);
    assert!(!layout::arranged(&grid, 1400, metrics, |_| 1).derived, "a layout every widget of which is at least its least size is drawn as saved");
}

#[test]
fn a_point_finds_the_row_drawn_there_and_a_height_finds_the_rows_drawn_that_tall() {
    use layout::{GridMetrics, Room};
    let page = Room::new(1200.0, GridMetrics { row: 26.0, gap: 6.0, least: 300.0 });
    for y in [0u16, 1, 7, 40] {
        let one = page.rect(Cell { y, h: 1, ..cell(0, 0, 1, 1) });
        for py in [one.y, one.y + one.h - 0.5, one.y + one.h * 0.5] {
            assert_eq!(page.row_at(py), y, "the point {py}");
        }
        for h in [1u16, 2, 5, 12] {
            assert_eq!(page.rows_in(page.rect(Cell { y, h, ..cell(0, 0, 1, 1) }).h), h);
        }
    }
    assert_eq!(page.row_at(-5.0), 0, "a point above the page is its first row");
    assert_eq!(page.row_at(f32::NAN), 0);
    assert_eq!(page.rows_in(0.0), 1, "a widget is never less than one row");
    assert_eq!(page.rows_in(f32::INFINITY), layout::ROWS);
    assert!(Room::new(f32::NAN, GridMetrics { row: 26.0, gap: 6.0, least: 300.0 }).share_at(10.0).is_finite(), "a width of NaN has one answer");
}

#[test]
fn the_stops_are_the_equal_divisions_that_fit_and_the_other_widgets_edges_and_the_simpler_wins_when_two_are_close() {
    use layout::{GridMetrics, Room};
    let metrics = GridMetrics { row: 26.0, gap: 6.0, least: 300.0 };
    let page = |width: f32| Room::new(width, metrics);
    let s = |n, d| Share::new(n, d);
    assert_eq!(page(1914.0).across(), 6, "six widgets of 300 points fit across a 1914-point page");
    assert_eq!(page(1676.0).across(), 5);
    assert_eq!(page(5108.0).across(), 16, "and sixteen across 5,108, with no number written anywhere");
    assert_eq!(page(200.0).across(), 1, "a page narrower than the least width still holds one");
    let stops = page(1914.0).stops(&[]);
    for n in 1..=6 {
        for k in 0..=n {
            assert!(stops.contains(&s(k, n)), "{k}/{n} is a stop at 1914 points");
        }
    }
    assert!(!stops.iter().any(|stop| stop.denominator() == 7), "sevenths do not fit at 1914 points");
    assert!(page(2520.0).stops(&[]).contains(&s(3, 7)), "and do at 2520");
    let with = page(1914.0).stops(&[cell(0, 0, 1, 4)]);
    assert!(with.contains(&tw(1)), "another widget's edge is a stop: {with:?}");
    let close = page(1914.0).stops(&[Cell { x: Share::ZERO, y: 0, w: s(201, 1000), h: 4 }]);
    assert!(close.contains(&s(1, 5)) && !close.contains(&s(201, 1000)), "an edge within a few points of a fifth gives way to the fifth: {close:?}");
    let sorted = { let mut sorted = stops.clone(); sorted.sort(); sorted.dedup(); sorted };
    assert_eq!(stops, sorted, "the stops are in order, once each");

    let fifth = s(1, 5);
    assert_eq!(page(1914.0).landing(&[], fifth, 0.21), fifth, "a fifth dropped near the first fifth lands on it");
    assert_eq!(page(1914.0).landing(&[], fifth, -2.0), Share::ZERO, "past the left edge is the left edge");
    assert_eq!(page(1914.0).landing(&[], fifth, 3.0), s(4, 5), "past the right edge is flush right");
    assert_eq!(page(1914.0).landing(&[], s(2, 7), 0.70), s(5, 7), "a width no stop ends at can still sit flush right");
    assert_eq!(page(1914.0).landing(&[], fifth, f32::NAN), Share::ZERO);
    let neighbour = [Cell { x: Share::ZERO, y: 0, w: s(3, 10), h: 4 }];
    assert_eq!(page(1914.0).landing(&neighbour, fifth, 0.29), s(3, 10), "a widget lines up with its neighbour's edge");
    assert_eq!(page(1914.0).reach(&[], Share::ZERO, 0.34), s(1, 3), "a resize ends on the nearest stop");
    assert_eq!(page(1914.0).reach(&[], Share::ZERO, 0.02), s(1, 6), "and never narrower than the least width");
    assert_eq!(page(1914.0).reach(&[], s(1, 5), 4.0), s(4, 5), "and never past the right edge");
    assert_eq!(page(1914.0).reach(&[], s(19, 20), 1.0), s(1, 6), "a least width that cannot fit is left for the arrangement to shift");
}

#[test]
fn a_version_one_pages_document_opens_as_twelfths_of_the_page_exactly_as_it_was_drawn() {
    use crate::document::Stored;
    use layout::{GridMetrics, PagesDocument, Room};
    let metrics = GridMetrics { row: 26.0, gap: 6.0, least: 300.0 };
    let old = r#"{"version":1,"document":{"pages":[{"id":"overview","label":"Overview","layouts":[{"id":1,"name":"Default","placements":[
        {"id":1,"view":{"kind":"chart","view":"main"},"options":{},"cell":{"x":0,"y":0,"w":4,"h":10},"title":null,"zoom":100,"countries":"Follow","time":"Follow","reads":"Shown"},
        {"id":2,"view":{"kind":"chart","view":"main"},"options":{},"cell":{"x":4,"y":0,"w":8,"h":13},"title":null,"zoom":100,"countries":"Follow","time":"Follow","reads":"Shown"},
        {"id":3,"view":{"kind":"chart","view":"main"},"options":{},"cell":{"x":3,"y":13,"w":3,"h":6},"title":null,"zoom":100,"countries":"Follow","time":"Follow","reads":"Shown"},
        {"id":4,"view":{"kind":"gone","view":"main"},"options":{},"cell":{"x":0,"y":19,"w":12,"h":2},"title":"Kept","zoom":100,"countries":"Follow","time":"Follow","reads":"Shown"}]}],"current":1},
        {"id":"land","label":"Army","layouts":[{"id":1,"name":"Default","placements":[{"id":1,"view":{"kind":"table","view":"main"},"options":{},"cell":{"x":6,"y":0,"w":6,"h":10},"title":null,"zoom":100,"countries":"Follow","time":"Follow","reads":"Shown"}]}],"current":1}],"shown":"overview"}}"#;
    let read = serde_json::from_str::<Stored<PagesDocument>>(old).expect("a version 1 document is read").0;
    crate::document::Document::check(&read).unwrap();
    let cells: Vec<Cell> = read.pages[0].layouts[0].placements.iter().map(|placement| placement.cell).collect();
    assert_eq!(cells, [cell(0, 0, 4, 10), cell(4, 0, 8, 13), cell(3, 13, 3, 6), cell(0, 19, 12, 2)], "each column becomes a twelfth of the page and rows are as they were");
    assert_eq!(cells[0].w, Share::new(1, 3), "kept as the reduced fraction");
    assert_eq!(read.pages[1].layouts[0].placements[0].cell, cell(6, 0, 6, 10), "every page converts");
    assert_eq!(read.pages[0].layouts[0].placements[3].title.as_deref(), Some("Kept"), "a widget whose kind is gone converts and keeps its settings");
    assert!(layout::arranged(&read.pages[0].layouts[0].placements, 850, metrics, |_| 1).derived, "a quarter of an 850-point page is under the least width, so that page is derived for it");
    for width in [1280, 1534, 1914] {
        let drawn = layout::arranged(&read.pages[0].layouts[0].placements, width, metrics, |_| 1);
        assert!(!drawn.derived);
        let column = (width as f32 - 66.0) / 12.0;
        for (widget, (x, w)) in drawn.widgets.iter().zip([(0.0, 4.0), (4.0, 8.0), (3.0, 3.0), (0.0, 12.0)]) {
            assert!((widget.rect.x - ((column + 6.0) * x).round()).abs() <= 1.0 && (widget.rect.w - (column * w + 6.0 * (w - 1.0)).round()).abs() <= 1.0, "{widget:?} draws where it did at {width} px");
            assert_eq!(widget.rect, Room::new(width as f32, metrics).rect(widget.cell));
        }
    }
    let written = serde_json::to_string(&Stored(read.clone())).unwrap();
    let current = format!("{{\"version\":{},", <PagesDocument as crate::document::Document>::VERSION);
    assert!(written.starts_with(&current) && written.contains("\"x\":\"1/3\""), "the converted document is written at the current version with shares of the page: {written}");
    assert_eq!(serde_json::from_str::<Stored<PagesDocument>>(&written).unwrap().0, read, "and reads back without converting again");
}

#[test]
fn a_page_too_narrow_for_its_layout_shows_one_derived_for_its_width_and_the_saved_one_returns_when_it_widens() {
    use layout::{GridMetrics, Room};
    let metrics = GridMetrics { row: 26.0, gap: 6.0, least: 300.0 };
    let catalogue = catalogue();
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let sixths: Vec<Placement> = (0..6).map(|k| place(k + 1, Cell { x: Share::new(k, 6), y: 0, w: Share::new(1, 6), h: 5 })).chain([place(7, cell(0, 5, 12, 4))]).collect();
    let saved = |width| layout::arranged(&sixths, width, metrics, |_| 1);
    assert!(!saved(1914).derived, "six sixths fit a 1914-point page as saved");
    assert_eq!(saved(1914).widgets.iter().map(|w| w.cell).collect::<Vec<_>>(), sixths.iter().map(|p| p.cell).collect::<Vec<_>>());
    let narrow = saved(1280);
    assert!(narrow.derived, "a 1280-point page cannot hold six of 300 points");
    let across = Room::new(1280.0, metrics).across();
    assert_eq!(across, 4);
    for widget in &narrow.widgets {
        assert!(widget.rect.w + 1.0 >= metrics.least, "every widget is at least its least width: {widget:?}");
    }
    let order: Vec<(u16, Share)> = narrow.widgets.iter().map(|w| (w.cell.y, w.cell.x)).collect();
    assert_eq!(&order[..6], &[(0, Share::ZERO), (0, Share::new(1, 4)), (0, Share::new(1, 2)), (0, Share::new(3, 4)), (5, Share::ZERO), (5, Share::new(1, 4))], "wrapped in reading order");
    assert_eq!(narrow.widgets[6].cell, Cell { x: Share::ZERO, y: 10, w: Share::WHOLE, h: 4 }, "a full-width widget stays full width below them");
    let stacked = layout::arranged(&sixths, 400, metrics, |_| 1);
    assert!(stacked.derived && stacked.widgets.iter().all(|w| w.cell.w == Share::WHOLE), "a page narrower than two least widths stacks");
    let ys: Vec<u16> = stacked.widgets.iter().map(|w| w.cell.y).collect();
    assert_eq!(ys, [0, 5, 10, 15, 20, 25, 30], "in reading order");
    let thirds: Vec<Placement> = (0..3).map(|k| place(k + 1, cell(k * 4, 0, 4, 5))).collect();
    assert!(!layout::arranged(&thirds, 1000, metrics, |_| 1).derived, "a layout that fits is drawn as saved");
    assert!(layout::arranged(&thirds, 800, metrics, |_| 1).derived);
    assert!(!layout::drawn(&sixths, 400, metrics).derived, "the saved layout is what editing draws at any width");
}

#[test]
fn add_takes_the_first_free_slot_reading_down_and_moves_nothing_else() {
    let catalogue = catalogue();
    let cell = twelfths;
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, cell(0, 0, 12, 2)), place(2, cell(0, 2, 4, 6)), place(3, cell(8, 2, 4, 6)), place(4, cell(0, 8, 12, 4))];
    let sized = |id, w: u32, h| Placement { cell: cell(0, 0, w, h), ..catalogue.placement(&view("bars"), PlacementId(id), None).unwrap() };
    let added = layout::add(grid.clone(), sized(5, 4, 6));
    assert_eq!(added.last().unwrap().cell, cell(4, 2, 4, 6), "a 4-wide widget fills the 4-wide gap in the second row");
    assert_eq!(&added[..4], &grid[..], "nothing else moves");
    grid_holds(&added);
    let wide = layout::add(grid.clone(), sized(5, 6, 3));
    assert_eq!(wide.last().unwrap().cell, cell(0, 12, 6, 3), "wider than every gap: the bottom, at column 0");
    assert_eq!(&wide[..4], &grid[..]);
    assert_eq!(layout::add(Vec::new(), Placement { cell: Cell { w: Share::new(20, 12), ..cell(0, 0, 0, 0) }, ..sized(1, 1, 0) }).last().unwrap().cell, cell(0, 0, 12, 1), "a size is held inside the page");

    let mut pages = pages();
    let before = pages.placements().to_vec();
    assert!(matches!(pages.step(PagesEvent::Add(view("table"))).effects()[..], [PagesEffect::Save(_)]), "outside editing the layout is saved");
    let size = catalogue.default_cell(&view("table")).unwrap();
    assert_eq!(pages.placements().last().unwrap().cell, layout::first_free(&before, size.w, size.h), "the catalogue's default size, in the first free slot");
    assert_eq!(&pages.placements()[..before.len()], &before[..]);
    pages.step(PagesEvent::Edit);
    let drafted = pages.placements().to_vec();
    let bars = catalogue.default_cell(&view("bars")).unwrap();
    assert!(pages.step(PagesEvent::Add(view("bars"))).effects().is_empty(), "while editing it lands in the draft");
    assert_eq!(pages.placements().last().unwrap().cell, layout::first_free(&drafted, bars.w, bars.h));
    pages.step(PagesEvent::Picker);
    let picking = pages.placements().to_vec();
    pages.step(PagesEvent::AddPreset(PresetId("bars:divisions".into())));
    assert_eq!(pages.placements().last().unwrap().cell, layout::first_free(&picking, bars.w, bars.h), "a ready-made takes the same rule");
}

#[test]
fn extreme_drag_coordinates_cannot_overflow_a_widgets_bottom_row() {
    use layout::{GridMetrics, Room};
    let page = Room::new(1200.0, GridMetrics { row: 26.0, gap: 6.0, least: 300.0 });
    let catalogue = catalogue();
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    for far in [f32::INFINITY, f32::MAX, 1.0e12, 3.0e6] {
        for near in [0.0f32, 400.0, far] {
            let (y, h) = (page.row_at(near), page.rows_in(far));
            let x = page.landing(&[], tw(6), far);
            assert!(y.checked_add(h).is_some(), "row {y} and span {h} from ({near}, {far}) are a representable placement");
            let grid = vec![place(1, cell(0, 0, 6, 4)), place(2, cell(0, 4, 12, 4))];
            let moved = layout::arrange(grid, PlacementId(2), Cell { x, y, w: page.reach(&[], x, far), h }, 2).unwrap();
            assert!(moved.iter().all(|placed| placed.cell.y.checked_add(placed.cell.h).is_some() && placed.cell.right() <= Share::WHOLE), "{moved:?}");
        }
    }
}

#[test]
fn narrowing_a_layout_with_three_valid_tall_widgets_keeps_every_bottom_representable() {
    use layout::GridMetrics;
    let catalogue = catalogue();
    let tall = layout::ROWS;
    let place = |id, x| Placement { cell: Cell { x: tw(x), y: 0, w: tw(4), h: tall }, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, 0), place(2, 4), place(3, 8)];
    for width in [1400, 700, 300] {
        let arranged = layout::arranged(&grid, width, GridMetrics { row: 26.0, gap: 6.0, least: 300.0 }, |_| 1);
        assert!(arranged.widgets.iter().all(|widget| widget.cell.y.checked_add(widget.cell.h).is_some()), "{width}: {:?}", arranged.widgets.iter().map(|w| w.cell).collect::<Vec<_>>());
    }
    let added = layout::add(grid, place(4, 0));
    assert!(added.iter().all(|placed| placed.cell.y.checked_add(placed.cell.h).is_some()), "{added:?}");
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
    assert_eq!(pages.step(PagesEvent::AddPreset(PresetId("absent".into()))), Outcome::Refused(crate::machine::Refusal(layout::unknown_preset(&PresetId("absent".into())))));
    assert!(pages.step(PagesEvent::AddPreset(preset.id.clone())).applied());
    pages.step(PagesEvent::Back);
    let effects = pages.step(PagesEvent::Done).effects();
    let [PagesEffect::Save(saved)] = &effects[..] else { panic!("saving the preset layout emits Save: {effects:?}") };

    let restored: crate::layout::PagesDocument = serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
    assert_eq!(restored, *saved);
    assert!(crate::document::Document::check(&restored).is_ok());

    let placements = &restored.shown().layout().placements;
    assert_eq!(placements.len(), before + 1);
    let added = placements.iter().find(|placement| placement.preset.as_ref() == Some(&preset.id)).expect("added preset placement remembers its preset");
    assert_eq!((added.title.as_deref(), &*catalogue.title(added)), (None, "Division race"), "the preset's title is looked up, never saved as the user's");
    assert_eq!(added.view, view("bars"));
    assert_eq!(added.options.get("metric"), Some(&OptionValue::Choice("divisions".into())));
    assert_eq!(added.options.get("top"), None, "a bound option the preset leaves alone follows Settings › Widgets");
    assert_eq!(catalogue.unavailable(added), None);
    assert!(preset.matches(added));

    let mut dynamic = Pages::new(catalogue, None);
    let recorded = PresetEntry {
        id: PresetId("recording:cat_a".into()),
        view: view("bars"),
        title: "Category A".into(),
        category: "Army".into(),
        options: BTreeMap::from([("metric".into(), OptionValue::Choice("divisions".into()))]),
        recorded: true,
    };
    dynamic.set_recording_presets(vec![recorded.clone()]);
    assert!(dynamic.catalogue().preset(&recorded.id).is_some());
    let placed = dynamic.catalogue().place_preset(&recorded, PlacementId(900), None).expect("the recording preset places");
    assert_eq!(placed.title.as_deref(), Some("Category A"), "a title the recording gave is game text and is saved, so it shows before and without that recording's presets");
    dynamic.set_recording_presets(Vec::new());
    assert_eq!(dynamic.catalogue().title(&placed), "Category A");
    assert!(dynamic.catalogue().preset(&recorded.id).is_none(), "a recording preset absent from the next recording is not offered");
    assert!(dynamic.catalogue().preset(&preset.id).is_some(), "static presets survive recording preset updates");
}

#[test]
fn settings_saved_by_an_earlier_release_load_with_our_built_in_names_absent_and_a_users_own_names_survive() {
    let catalogue = catalogue();
    let mut doc = catalogue.document();
    let army = doc.pages.iter_mut().find(|page| page.id == PageId("land".into())).expect("the sample Army page");
    let placements = std::mem::take(&mut army.layout_mut().placements);
    let mut preset = catalogue.preset_placement(&PresetId("bars:divisions".into()), layout::fresh_placement(&placements), None).expect("the sample preset places");
    (preset.preset, preset.title) = (None, Some("Division race".into()));
    let mut renamed = catalogue.placement(&view("chart"), PlacementId(preset.id.0 + 1), None).expect("a chart places");
    renamed.title = Some("Mine".into());
    let mut viewed = catalogue.placement(&view("bars"), PlacementId(preset.id.0 + 2), None).expect("bars place");
    viewed.title = Some("BARS".into());
    army.layout_mut().placements = [preset, renamed, viewed].into_iter().fold(placements, layout::add);
    let mut older = serde_json::to_value(&doc).unwrap();
    for page in older["pages"].as_array_mut().unwrap() {
        let label = if page["id"] == "land" { "Army" } else { "Logistics" };
        page["label"] = label.into();
        for layout in page["layouts"].as_array_mut().unwrap() {
            layout["name"] = layout::DEFAULT_LAYOUT.into();
        }
    }
    let crate::document::Stored(saved) = serde_json::from_str::<crate::document::Stored<crate::layout::PagesDocument>>(&format!(r#"{{"version":2,"document":{older}}}"#)).expect("a version 2 document is read");

    let pages = Pages::new(catalogue, Some(saved));
    let loaded = pages.document();
    let names: Vec<(Option<&str>, &str)> = loaded.pages.iter().map(|page| (page.label.as_deref(), pages.label(page))).collect();
    assert_eq!(names, [(Some("Logistics"), "Logistics"), (None, "Army")], "a saved built-in page name is dropped and still shows; a rename is kept");
    assert!(loaded.pages.iter().flat_map(|page| &page.layouts).all(|layout| layout.name.is_none() && layout.shown_name() == layout::DEFAULT_LAYOUT), "the built-in layout name is not the user's");
    let shown: Vec<(Option<&str>, Option<&str>, std::borrow::Cow<str>)> = loaded.page(&PageId("land".into())).unwrap().layout().placements.iter().map(|placement| (placement.preset.as_ref().map(|id| id.0.as_str()), placement.title.as_deref(), pages.title(placement))).collect();
    assert_eq!(
        shown,
        [(None, None, "TABLE"), (Some("bars:divisions"), None, "Division race"), (None, Some("Mine"), "Mine"), (None, None, "BARS")].map(|(preset, title, shown)| (preset, title, std::borrow::Cow::Borrowed(shown))),
        "a preset's copied title becomes the preset it came from, a view's own title is dropped, and the user's title is kept"
    );

    let written = serde_json::to_string(&crate::document::Stored(loaded.clone())).unwrap();
    for ours in ["\"Army\"", "\"Default\"", "\"Division race\"", "\"BARS\""] {
        assert!(!written.contains(ours), "{ours} is not written back: {written}");
    }
    let crate::document::Stored(again) = serde_json::from_str::<crate::document::Stored<crate::layout::PagesDocument>>(&written).unwrap();
    assert_eq!(again, *loaded, "the user's own names round-trip through a save");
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

#[test]
fn a_drill_added_as_a_widget_takes_the_first_free_slot_keeps_its_root_and_reloads_with_it() {
    use crate::document::Stored;
    let mut pages = pages();
    let source = pages.placements()[0].clone();
    let before = pages.placements().to_vec();
    let root = vec!["r:land".to_owned(), "r:land\u{1f}heavy".to_owned(), "n:Heavy Tank".to_owned()];
    assert!(matches!(pages.step(PagesEvent::AddRooted { source: source.id, root: root.clone() }).effects()[..], [PagesEffect::Save(_)]));
    let added = pages.placements().iter().find(|p| !p.root.is_empty()).expect("the drilled widget").clone();
    assert_ne!(added.id, source.id);
    assert_eq!((added.view.clone(), added.options.clone(), added.time, added.title.as_deref(), added.root.clone()), (source.view.clone(), source.options.clone(), source.time, None, root.clone()), "same view, options and time, no title of ours, rooted at the drilled part");
    let derived = format!("{} \u{203a} Heavy Tank", catalogue().view(&source.view).unwrap().title);
    assert_eq!((&*pages.title(&added), pages.catalogue().named_title(&added).as_deref()), (derived.as_str(), Some(derived.as_str())), "its title is the view's and the drilled part's recorded name, looked up where shown");
    let purpose = |kind: &str| Placement { root: vec![format!("y:{kind}"), "p:new".to_owned(), format!("n:{kind}"), "n:New Production".to_owned()], ..added.clone() };
    let (medium, light) = (purpose("Medium Tank"), purpose("Light Tank"));
    assert_eq!((&*pages.title(&medium), &*pages.title(&light)), (format!("{} \u{203a} Medium Tank \u{203a} New Production", catalogue().view(&source.view).unwrap().title).as_str(), format!("{} \u{203a} Light Tank \u{203a} New Production", catalogue().view(&source.view).unwrap().title).as_str()), "one purpose drilled under two types keeps each type in its title");
    let size = catalogue().default_cell(&source.view).unwrap();
    assert_eq!(added.cell, layout::first_free(&before, size.w, size.h), "the view's default size, in the first free slot, as every add");
    assert!(pages.placements().iter().find(|p| p.id == source.id).is_some_and(|p| p.root.is_empty()), "the source stays as it was");
    let written = serde_json::to_string(&Stored(pages.document().clone())).unwrap();
    assert!(!written.contains(&derived), "the derived title is not saved: {written}");
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    assert_eq!(read.shown().layout().placements.iter().find(|p| p.id == added.id).map(|p| p.root.clone()), Some(root), "the root is saved by part ids and read back as it was");
    let mut saved = read;
    let rooted = saved.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements).find(|p| p.id == added.id).unwrap();
    rooted.title = Some(derived.clone());
    let mut older = rooted.clone();
    older.id = PlacementId(added.id.0 + 100);
    older.title = Some("Heavy Tank Spending".into());
    let layout = saved.pages.iter_mut().find(|page| page.id == saved.shown).unwrap().layout_mut();
    layout.placements = layout::add(std::mem::take(&mut layout.placements), older.clone());
    let reloaded = Pages::new(catalogue(), Some(saved));
    let shown = |id: PlacementId| reloaded.placement(id).map(|p| (p.title.as_deref(), reloaded.title(p).into_owned()));
    assert_eq!(shown(added.id), Some((None, derived)), "a saved title equal to the derived one is dropped on load and still shows");
    assert_eq!(shown(older.id), Some((Some("Heavy Tank Spending"), "Heavy Tank Spending".to_owned())), "an older saved drill title is kept and shows as before");

    let drawn = Placement { time: crate::layout::TimeMode::Pin(900), title: Some("Germany".into()), ..source.clone() };
    let before = pages.placements().to_vec();
    assert!(pages.step(PagesEvent::AddDrawn(Box::new(drawn.clone()))).applied());
    let added = pages.placements().iter().find(|p| !before.iter().any(|was| was.id == p.id)).expect("the drawn view is added").clone();
    assert_eq!((added.view.clone(), added.options.clone(), added.time, added.title.clone(), added.root.clone()), (drawn.view.clone(), drawn.options.clone(), drawn.time, drawn.title, drawn.root), "a drill drawn by another view is added as that view, with its options and hour");
    assert_eq!(added.cell, layout::first_free(&before, size.w, size.h), "in the first free slot at the view's default size");
    assert_eq!(pages.placements().iter().find(|p| p.id == source.id), Some(&source), "the source stays as it was");
}

#[test]
fn a_flow_measure_counted_as_a_total_offers_whole_campaign_and_ranges_and_a_rate_only_one_leaves_them() {
    let measure = OptionEntry { name: "measure".into(), label: "Measure".into(), kind: OptionKind::Choice { choices: vec!["units".into(), "ic".into()], default: "units".into() }, single_country: false, when: None };
    let period = OptionEntry {
        name: "flow-period".into(),
        label: "Period".into(),
        kind: OptionKind::Choice { choices: vec!["rate".into(), "total".into()], default: "rate".into() },
        single_country: false,
        when: Some(layout::When { option: "measure".into(), is: layout::Is::Choices(vec!["ic".into()]) }),
    };
    let entry = ViewEntry { totals: Some("flow-period".into()), view: view("flows"), title: "Flows".into(), category: "Economy".into(), least_rows: 4, size: Size { w: tw(6), h: 8 }, options: vec![measure, period], times: vec![TimeKind::Follow, TimeKind::Pin], map: false };
    let catalogue = Catalogue { views: vec![entry.clone()], presets: Vec::new(), pages: Vec::new(), ..Catalogue::default() };
    let placement = catalogue.placement(&view("flows"), PlacementId(1), None).unwrap();
    let ic = BTreeMap::from([("measure".to_owned(), OptionValue::Choice("ic".into()))]);
    assert_eq!(entry.times_for(&placement.options), [TimeKind::Follow, TimeKind::Pin], "units are a rate: Live and Pin only");
    assert_eq!(entry.times_for(&ic), [TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin, TimeKind::Range], "IC is also counted over a period");
    assert!(catalogue.changed(&placement, Change::Time(TimeMode::Campaign)).is_err(), "Whole Campaign is refused for a rate");
    let totalled = catalogue.changed(&placement, Change::Option("measure".into(), OptionValue::Choice("ic".into()))).unwrap();
    let ranged = catalogue.changed(&totalled, Change::Time(TimeMode::Range { from: 10, to: 40 })).unwrap();
    assert_eq!(ranged.time, TimeMode::Range { from: 10, to: 40 });
    let back = catalogue.changed(&ranged, Change::Option("measure".into(), OptionValue::Choice("units".into()))).unwrap();
    assert_eq!(back.time, TimeMode::Pin(40), "a rate-only measure keeps the range's end as a pinned date");
    let whole = catalogue.changed(&totalled, Change::Time(TimeMode::Campaign)).unwrap();
    assert_eq!(catalogue.changed(&whole, Change::Option("measure".into(), OptionValue::Choice("units".into()))).unwrap().time, TimeMode::Follow, "and Whole Campaign becomes Live");
}

#[test]
fn a_saved_factory_spending_equipment_choice_opens_as_its_scope() {
    let scope = OptionEntry { name: "scope".into(), label: "Scope".into(), kind: OptionKind::Choice { choices: vec!["all".into(), "land".into(), "air".into()], default: "all".into() }, single_country: false, when: None };
    let kind = "military-factory-spending";
    let entry = ViewEntry { totals: None, view: view(kind), title: "Military Factory Spending".into(), category: "Production".into(), least_rows: 4, size: Size { w: tw(6), h: 8 }, options: vec![scope], times: vec![TimeKind::Follow], map: false };
    let catalogue = Catalogue { views: vec![entry], presets: Vec::new(), pages: vec![DefaultPage { id: PageId("p".into()), label: "P".into(), views: vec![(view(kind), twelfths(0, 0, 6, 8))] }], ..Catalogue::default() };
    let mut doc = catalogue.document();
    let saved = &mut doc.pages[0].layouts[0].placements[0];
    saved.options.remove("scope");
    saved.options.insert("equipment".into(), OptionValue::Choice("air".into()));
    let pages = Pages::new(catalogue, Some(doc));
    let options = &pages.placements()[0].options;
    assert_eq!((options.get("scope"), options.get("equipment")), (Some(&OptionValue::Choice("air".into())), None), "a layout saved before Equipment became Scope keeps its air choice");
}
