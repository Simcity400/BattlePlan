use std::collections::{BTreeMap, BTreeSet};

use crate::check::Explore;
use crate::layout::{self, Catalogue, Cell, Change, Countries, DefaultPage, LayoutId, OptionEntry, OptionKind, OptionValue, PageId, Placement, PlacementId, PresetEntry, PresetId, Size, TimeKind, TimeMode, ViewEntry, ViewRef, COLUMNS};
use crate::machine::{Ignored, Machine, Outcome};
use crate::pages::{Edit, Pages, PagesEffect, PagesEvent, Panel, SaveAs, Shift, KEEP_A_PAGE};

pub fn view(kind: &str) -> ViewRef {
    ViewRef { kind: kind.into(), view: "main".into() }
}

pub fn catalogue() -> Catalogue {
    let entry = |kind: &str, min: Size, size: Size, options: Vec<OptionEntry>, times: Vec<TimeKind>| ViewEntry { totals: None,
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
        widgets: Default::default(),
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
        32 => PagesEvent::AddRooted { source: id, root: vec!["r:land".into()], title: "Land".into() },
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
fn add_takes_the_first_free_slot_reading_down_and_moves_nothing_else() {
    let catalogue = catalogue();
    let cell = |x, y, w, h| Cell { x, y, w, h };
    let place = |id, c| Placement { cell: c, ..catalogue.placement(&view("chart"), PlacementId(id), None).unwrap() };
    let grid = vec![place(1, cell(0, 0, 12, 2)), place(2, cell(0, 2, 4, 6)), place(3, cell(8, 2, 4, 6)), place(4, cell(0, 8, 12, 4))];
    let sized = |id, w, h| Placement { cell: cell(0, 0, w, h), ..catalogue.placement(&view("bars"), PlacementId(id), None).unwrap() };
    let added = layout::add(grid.clone(), sized(5, 4, 6));
    assert_eq!(added.last().unwrap().cell, cell(4, 2, 4, 6), "a 4-wide widget fills the 4-wide gap in the second row");
    assert_eq!(&added[..4], &grid[..], "nothing else moves");
    grid_holds(&added);
    let wide = layout::add(grid.clone(), sized(5, 6, 3));
    assert_eq!(wide.last().unwrap().cell, cell(0, 12, 6, 3), "wider than every gap: the bottom, at column 0");
    assert_eq!(&wide[..4], &grid[..]);
    assert_eq!(layout::add(Vec::new(), sized(1, 20, 0)).last().unwrap().cell, cell(0, 0, 12, 1), "a size is held inside the grid");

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
    let added = placements.iter().find(|placement| placement.title.as_deref() == Some("Division race")).expect("added preset placement is present");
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

#[test]
fn breakdown_widgets_saved_before_version_8_read_as_the_three_view_breakdowns_once() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, view: &str, id: u32, options: &[(&str, OptionValue)]| Placement {
        view: ViewRef { kind: kind.into(), view: view.into() },
        options: options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let choice = |s: &str| OptionValue::Choice(s.into());
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("casualties-breakdown", "default", 1, &[("form", choice("mosaic")), ("namesInRing", OptionValue::Toggle(false))]),
        at("bombing-damage-breakdown", "default", 2, &[("form", choice("parts"))]),
        at("equipment-losses", "default", 3, &[]),
        at("construction-spending", "parts", 4, &[]),
        at("political-power-spending-breakdown", "mosaic", 5, &[("namesInRing", OptionValue::Toggle(true))]),
        at("territory-breakdown", "default", 6, &[("measure", choice("provinces")), ("rule", choice("owned")), ("form", choice("ring")), ("countries", OptionValue::Countries(vec!["GER".into()]))]),
        at("production-spending", "default", 7, &[("factories", choice("military")), ("refits", OptionValue::Toggle(false))]),
        at("production-spending", "mosaic", 8, &[("factories", choice("dockyards"))]),
        at("military-factory-spending", "parts", 9, &[("equipment", choice("land"))]),
        at("military-factory-spending", "months", 10, &[("equipment", choice("air"))]),
        at("dockyard-spending", "ring", 11, &[]),
        at("army-size", "race", 12, &[("form", choice("kept"))]),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":7", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let got: Vec<(String, String, Vec<(String, OptionValue)>)> = read.pages[0].layouts[0].placements.iter().map(|p| (p.view.kind.clone(), p.view.view.clone(), p.options.clone().into_iter().collect())).collect();
    let want = |kind: &str, view: &str, options: &[(&str, OptionValue)]| (kind.to_owned(), view.to_owned(), options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect::<Vec<_>>());
    assert_eq!(got, [
        want("casualties-breakdown", "mosaic", &[]),
        want("bombing-damage-breakdown", "parts", &[]),
        want("equipment-losses", "ring", &[]),
        want("construction-spending", "parts", &[]),
        want("political-power-spending-breakdown", "mosaic", &[]),
        want("territory", "share", &[("countries", OptionValue::Countries(vec!["GER".into()])), ("measure", choice("provinces")), ("rule", choice("owned"))]),
        want("military-factory-spending", "ring", &[("refits", OptionValue::Toggle(true)), ("scope", choice("all"))]),
        want("dockyard-spending", "mosaic", &[("refits", OptionValue::Toggle(true))]),
        want("military-factory-spending", "parts", &[("refits", OptionValue::Toggle(true)), ("scope", choice("land"))]),
        want("military-factory-spending", "months", &[("equipment", choice("air"))]),
        want("dockyard-spending", "ring", &[("refits", OptionValue::Toggle(true))]),
        want("army-size", "race", &[("form", choice("kept"))]),
    ], "a saved Ring stays Ring, the form option becomes the view, Territory Breakdown becomes Territory's Share, Military Production Spending splits by its factories, the old Count option is on, and nothing else moves");
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved at version 8 is read as it is");
    let older = serde_json::to_string(&Stored(catalogue.document())).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":6", 1);
    assert!(serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&older).is_err(), "versions before 7 stay refused by name");
}

#[test]
fn heat_lanes_saved_before_version_9_drop_their_old_options_and_weather_modifiers_reads_as_heat_lanes_once() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, view: &str, id: u32, options: &[(&str, OptionValue)]| Placement {
        view: ViewRef { kind: kind.into(), view: view.into() },
        options: options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let rows = |keys: &[&str]| OptionValue::Rows(keys.iter().map(|k| (*k).to_owned()).collect());
    let top = || ("top", OptionValue::Count(Some(7)));
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("weather-by-region", "modifiers", 1, &[("modifier", OptionValue::Row(Some("0".into()))), ("regions", rows(&["#10"])), ("playback", OptionValue::Choice("recent".into())), ("days", OptionValue::Count(Some(7)))]),
        at("weather-by-region", "default", 2, &[("playback", OptionValue::Choice("grow".into())), ("days", OptionValue::Count(Some(14)))]),
        at("air-superiority", "timeline", 3, &[top(), ("regions", rows(&["30", "8"])), ("theatres", rows(&["1"]))]),
        at("air-superiority", "timeline-sides", 4, &[top(), ("sides", rows(&["c:GER"]))]),
        at("naval-supremacy", "timeline", 5, &[top()]),
        at("convoy-health", "default", 6, &[top()]),
        at("naval-supremacy", "shares", 7, &[top()]),
        at("air-superiority", "region", 8, &[top()]),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":8", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let got: Vec<(String, String, Vec<(String, OptionValue)>)> = read.pages[0].layouts[0].placements.iter().map(|p| (p.view.kind.clone(), p.view.view.clone(), p.options.clone().into_iter().collect())).collect();
    let want = |kind: &str, view: &str, options: &[(&str, OptionValue)]| (kind.to_owned(), view.to_owned(), options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect::<Vec<_>>());
    assert_eq!(got, [
        want("weather-by-region", "default", &[("regions", rows(&["#10"]))]),
        want("weather-by-region", "default", &[]),
        want("air-superiority", "timeline", &[("regions", rows(&["30", "8"])), ("theatres", rows(&["1"]))]),
        want("air-superiority", "timeline-sides", &[("sides", rows(&["c:GER"]))]),
        want("naval-supremacy", "timeline", &[]),
        want("convoy-health", "default", &[]),
        want("naval-supremacy", "shares", &[top()]),
        want("air-superiority", "region", &[top()]),
    ], "Modifiers becomes Heat Lanes without its modifier, the count of regions shown and weather's window give way to the default set and Last Month, picks are kept, and other views keep their count");
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved at version 9 is read as it is");
}

#[test]
fn heat_matrices_saved_before_version_11_take_the_nearest_offered_count_and_decryption_drops_its_role_once() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, view: &str, id: u32, options: &[(&str, OptionValue)]| Placement {
        view: ViewRef { kind: kind.into(), view: view.into() },
        options: options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let top = |n: u32| ("top", OptionValue::Count(Some(n)));
    let choice = |s: &str| OptionValue::Choice(s.into());
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("intel-network-coverage", "default", 1, &[top(12), ("basis", choice("core")), ("measure", choice("strength"))]),
        at("intel-network-coverage", "default", 2, &[]),
        at("casualties-between", "matrix", 3, &[top(7), ("between", choice("between")), ("follow", OptionValue::Country(Some("GER".into())))]),
        at("trade-flows", "matrix", 4, &[top(50)]),
        at("decryption", "matrix", 5, &[("role", choice("target")), ("countries", OptionValue::Countries(vec!["ENG".into()]))]),
        at("decryption", "ciphers", 6, &[("role", choice("target"))]),
        at("casualties-between", "race", 7, &[top(12)]),
        at("who-spies-on-whom", "matrix", 8, &[top(15)]),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":10", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let got: Vec<(String, String, Vec<(String, OptionValue)>)> = read.pages[0].layouts[0].placements.iter().map(|p| (p.view.kind.clone(), p.view.view.clone(), p.options.clone().into_iter().collect())).collect();
    let want = |kind: &str, view: &str, options: &[(&str, OptionValue)]| (kind.to_owned(), view.to_owned(), options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect::<Vec<_>>());
    assert_eq!(got, [
        want("intel-network-coverage", "default", &[("basis", choice("core")), ("measure", choice("strength")), top(10)]),
        want("intel-network-coverage", "default", &[]),
        want("casualties-between", "matrix", &[("between", choice("between")), ("follow", OptionValue::Country(Some("GER".into()))), top(5)]),
        want("trade-flows", "matrix", &[top(20)]),
        want("decryption", "matrix", &[("countries", OptionValue::Countries(vec!["ENG".into()]))]),
        want("decryption", "ciphers", &[("role", choice("target"))]),
        want("casualties-between", "race", &[top(12)]),
        want("who-spies-on-whom", "matrix", &[top(15)]),
    ], "a matrix count not offered takes the nearest offered one, an unset count reads as the view's default, Decryption's matrix drops its role, and other views and options stay");
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved at version 11 is read as it is");
}

#[test]
fn equipment_produced_saved_before_version_10_reads_with_its_period_root_and_count_once() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |view: &str, id: u32, options: &[(&str, OptionValue)]| Placement {
        view: ViewRef { kind: "equipment-produced".into(), view: view.into() },
        options: options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let choice = |s: &str| OptionValue::Choice(s.into());
    let rows = |keys: &[&str]| OptionValue::Rows(keys.iter().map(|k| (*k).to_owned()).collect());
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("race", 1, &[("count", choice("units")), ("measure", choice("week")), ("equipment", rows(&["1326"])), ("refits", OptionValue::Toggle(false)), ("top", OptionValue::Count(Some(15)))]),
        at("lines", 2, &[("count", choice("units")), ("measure", choice("total")), ("equipment", rows(&["1326", "1327"]))]),
        at("race", 3, &[("count", choice("ic")), ("measure", choice("day")), ("equipment", rows(&[])), ("countries", OptionValue::Countries(vec!["GER".into()]))]),
        at("race", 4, &[("equipment", rows(&["7"]))]),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":9", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let got: Vec<(String, Vec<String>, Vec<(String, OptionValue)>)> = read.pages[0].layouts[0].placements.iter().map(|p| (p.view.view.clone(), p.root.clone(), p.options.clone().into_iter().collect())).collect();
    let want = |view: &str, root: &[&str], options: &[(&str, OptionValue)]| (view.to_owned(), root.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>(), options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect::<Vec<_>>());
    assert_eq!(got, [
        want("race", &["token:1326"], &[("conversions", OptionValue::Toggle(true)), ("count", choice("units")), ("period", choice("week")), ("top", OptionValue::Count(Some(15)))]),
        want("lines", &[], &[("count", choice("ic")), ("period", choice("total"))]),
        want("race", &[], &[("count", choice("ic")), ("countries", OptionValue::Countries(vec!["GER".into()])), ("period", choice("day"))]),
        want("race", &["token:7"], &[("count", choice("units"))]),
    ], "one saved type roots the widget at it, several open the whole widget, Measure becomes Period, Units stays only when rooted at a type (the old default counted units), and the old refits switch becomes Count Conversions, on");
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved at version 10 is read as it is");
}

#[test]
fn war_goals_saved_before_version_12_drop_show_names_once() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, id: u32, options: &[(&str, OptionValue)]| Placement {
        view: ViewRef { kind: kind.into(), view: "default".into() },
        options: options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let country = OptionValue::Country(Some("GER".into()));
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![at("war-goals", 1, &[("country", country.clone()), ("targetNames", OptionValue::Toggle(true))]), at("national-focus", 2, &[("country", country.clone()), ("targetNames", OptionValue::Toggle(true))])];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":11", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let got: Vec<Vec<(String, OptionValue)>> = read.pages[0].layouts[0].placements.iter().map(|p| p.options.clone().into_iter().collect()).collect();
    assert_eq!(got, [vec![("country".to_owned(), country.clone())], vec![("country".to_owned(), country), ("targetNames".to_owned(), OptionValue::Toggle(true))]], "War Goals drops Show Names, which names always show now; other widgets keep what they hold");
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved at version 12 is read as it is");
}

#[test]
fn placements_saved_before_version_15_drop_their_map_overrides_once() {
    use crate::document::Stored;
    let doc = catalogue().document();
    let written = serde_json::to_string(&Stored(doc.clone())).unwrap();
    let current = format!("\"version\":{}", <crate::layout::PagesDocument as crate::document::Document>::VERSION);
    assert!(written.starts_with(&format!("{{{current},")), "{written}");
    let older = written.replacen(&current, "\"version\":14", 1).replace("\"reads\":", "\"map\":{\"fog\":true,\"choices\":{\"switches\":{\"borders\":false},\"counters\":\"All\"}},\"reads\":");
    assert!(older.contains("\"map\":{\"fog\""), "{older}");
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&older).unwrap().0;
    assert_eq!(read, doc, "every placement's map overrides are dropped; the one global map setting applies");
    assert!(serde_json::to_string(&Stored(read)).unwrap().starts_with(&format!("{{\"version\":{},", <crate::layout::PagesDocument as crate::document::Document>::VERSION)));
}

#[test]
fn line_views_saved_before_version_14_trade_the_old_follow_mode_for_the_nearest_live_window_once() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, view: &str, id: u32, options: &[(&str, OptionValue)]| Placement {
        view: ViewRef { kind: kind.into(), view: view.into() },
        options: options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let choice = |s: &str| OptionValue::Choice(s.into());
    let (recent, grow) = (choice("Recent window"), choice("Grow to now"));
    let days = |n: u32| OptionValue::Count(Some(n));
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("naval-losses", "lines", 1, &[("playback", recent.clone()), ("days", days(14)), ("log", OptionValue::Toggle(true))]),
        at("political-power", "default", 2, &[("playback", recent.clone()), ("days", days(120))]),
        at("stability", "default", 3, &[("playback", recent), ("days", days(400))]),
        at("raid-tally", "lines", 4, &[("playback", grow), ("days", days(30))]),
        at("stability", "default", 5, &[]),
        at("command-power", "default", 6, &[]),
        at("army-size", "race", 7, &[("days", days(30))]),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":12", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let got: Vec<Vec<(String, OptionValue)>> = read.pages[0].layouts[0].placements.iter().map(|p| p.options.clone().into_iter().collect()).collect();
    let window = |w: &str| ("window".to_owned(), choice(w));
    assert_eq!(got, [
        vec![("log".to_owned(), OptionValue::Toggle(true)), window("month")],
        vec![window("quarter")],
        vec![window("year")],
        vec![window("start")],
        vec![window("month")],
        vec![window("start")],
        vec![("days".to_owned(), days(30))],
    ], "a recent window becomes the nearest Live window, growing to now becomes From Campaign Start, an unset mode keeps the view's old default, and other views keep what they hold");
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved at version 14 is read as it is");
}

#[test]
fn flows_saved_before_version_13_show_ten_countries_and_a_rate_only_measure_leaves_whole_campaign_and_ranges_once() {
    use crate::document::{Document, Stored};
    let catalogue = catalogue();
    let at = |kind: &str, view: &str, id: u32, options: &[(&str, OptionValue)], time: TimeMode| Placement {
        view: ViewRef { kind: kind.into(), view: view.into() },
        options: options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        time,
        ..catalogue.placement(&self::view("bars"), PlacementId(id), None).unwrap()
    };
    let choice = |s: &str| OptionValue::Choice(s.into());
    let top = |n: Option<u32>| ("top", OptionValue::Count(n));
    let mut doc = catalogue.document();
    doc.pages[0].layouts[0].placements = vec![
        at("trade-flows", "flow", 1, &[top(None)], TimeMode::Campaign),
        at("trade-flows", "flow", 2, &[top(Some(15)), ("measure", choice("ic"))], TimeMode::Range { from: 10, to: 40 }),
        at("volunteers", "default", 3, &[("follow", OptionValue::Country(Some("ITA".into())))], TimeMode::Range { from: 10, to: 40 }),
        at("production-licences", "default", 4, &[top(None)], TimeMode::Pin(30)),
        at("trade-flows", "matrix", 5, &[top(None)], TimeMode::Campaign),
    ];
    let written = serde_json::to_string(&Stored(doc)).unwrap().replacen(&format!("\"version\":{}", crate::layout::PagesDocument::VERSION), "\"version\":12", 1);
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    let got: Vec<(Vec<(String, OptionValue)>, TimeMode)> = read.pages[0].layouts[0].placements.iter().map(|p| (p.options.clone().into_iter().collect(), p.time)).collect();
    let want = |options: &[(&str, OptionValue)], time: TimeMode| (options.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect::<Vec<_>>(), time);
    assert_eq!(got, [
        want(&[top(Some(10))], TimeMode::Follow),
        want(&[("measure", choice("ic")), top(Some(15))], TimeMode::Range { from: 10, to: 40 }),
        want(&[("follow", OptionValue::Country(Some("ITA".into()))), top(Some(10))], TimeMode::Pin(40)),
        want(&[top(Some(10))], TimeMode::Pin(30)),
        want(&[top(None)], TimeMode::Campaign),
    ], "an unset count shows ten, a chosen count and Always Show stay, and a measure counted only as a rate leaves Whole Campaign for Live and a range for its end; the IC measure keeps its range as a total; other views stay");
    let again = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&serde_json::to_string(&Stored(read.clone())).unwrap()).unwrap().0;
    assert_eq!(again, read, "a document saved at version 13 is read as it is");
}

#[test]
fn a_drill_added_as_a_widget_takes_the_first_free_slot_keeps_its_root_and_reloads_with_it() {
    use crate::document::Stored;
    let mut pages = pages();
    let source = pages.placements()[0].clone();
    let before = pages.placements().to_vec();
    let root = vec!["r:land".to_owned(), "r:land\u{1f}heavy".to_owned(), "n:Heavy Tank".to_owned()];
    assert!(matches!(pages.step(PagesEvent::AddRooted { source: source.id, root: root.clone(), title: "Heavy Tank Spending".into() }).effects()[..], [PagesEffect::Save(_)]));
    let added = pages.placements().iter().find(|p| !p.root.is_empty()).expect("the drilled widget").clone();
    assert_ne!(added.id, source.id);
    assert_eq!((added.view.clone(), added.options.clone(), added.time, added.title.as_deref(), added.root.clone()), (source.view.clone(), source.options.clone(), source.time, Some("Heavy Tank Spending"), root.clone()), "same view, options and time, the drilled title, rooted at the drilled part");
    let size = catalogue().default_cell(&source.view).unwrap();
    assert_eq!(added.cell, layout::first_free(&before, size.w, size.h), "the view's default size, in the first free slot, as every add");
    assert!(pages.placements().iter().find(|p| p.id == source.id).is_some_and(|p| p.root.is_empty()), "the source stays as it was");
    let written = serde_json::to_string(&Stored(pages.document().clone())).unwrap();
    let read = serde_json::from_str::<Stored<crate::layout::PagesDocument>>(&written).unwrap().0;
    assert_eq!(read.shown().layout().placements.iter().find(|p| p.id == added.id).map(|p| p.root.clone()), Some(root), "the root is saved by part ids and read back as it was");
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
    let entry = ViewEntry { totals: Some("flow-period".into()), view: view("flows"), title: "Flows".into(), category: "Economy".into(), min: Size { w: 3, h: 4 }, size: Size { w: 6, h: 8 }, options: vec![measure, period], times: vec![TimeKind::Follow, TimeKind::Pin], map: false };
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
