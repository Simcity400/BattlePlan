use std::path::PathBuf;
use std::sync::Arc;

use app_shell::details::leaders::{
    self, Hit, Leaders, PIN_HISTORY_CHANGED, PIN_NO_CAMPAIGN, PIN_NO_REFERENCE, PIN_NO_WIDGET, PIN_NOT_FROM_WIDGET, PIN_OUTSIDE_HISTORY,
    PIN_UNRECORDED_TIME, configure_pinned, plan_pin,
};
use app_state::details::{Area, Clock, DetailId, Details, DetailsEvent, Opening, Origin, Read, Shown};
use app_state::settings::DossierColumns;
use app_state::layout::{Change, OptionValue, PageId, PlacementId, TimeMode, ViewRef, fresh_placement};
use app_state::pages::{Pages, PagesEffect, PagesEvent};
use app_state::session::{Branch, Recording, RecordingId};
use app_state::Machine;
use game_model::leader_career::{COMMAND_ARMY, COMMAND_NAVY, KIND_ARMY, KIND_NAVY};
use native_land::detail::leaders::{
    AssignmentEntry, AssignmentsRead, CombatRecordRead, CommanderChoice, CommanderDossier, ExperienceRead, HeldTraitEntry, ServiceStartRead,
    SkillComponent, TraitDateRead, TrainingRead, TrainingTraitEntry, TraitsRead,
};
use playback_clock::Extent;
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::art::NoArt;
use widget_core::value::Reason;
use widget_core::{Fixed, Text, TextValue, Value};

fn known_text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).unwrap())
}

fn known_int(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

fn shown() -> Shown {
    Shown { recording: RecordingId("campaign-1".into()), revision: "rev-1".into(), branch: 1 }
}

fn recording_with_gap() -> Recording {
    Recording {
        id: RecordingId("campaign-1".into()),
        origin: "capture-1".into(),
        revision: "rev-1".into(),
        path: PathBuf::from("/recordings/campaign-1.battleplan"),
        name: "Synthetic Campaign".into(),
        branches: vec![Branch {
            id: 1,
            player_slot: None,
            extent: Extent { first: 0, last: 100 },
            gaps: vec![Extent { first: 40, last: 49 }],
            fork: None,
            joins: Vec::new(),
            main: true,
        }],
        notices: Vec::new(),
        map_levels: Default::default(),
    }
}

fn army_pages() -> (Pages, PlacementId) {
    let catalogue = app_shell::catalogue::build();
    let army = PageId("army".into());
    let generals_id = PlacementId(1);
    let generals = catalogue.placement(&ViewRef { kind: "generals".into(), view: "default".into() }, generals_id, None).expect("the catalogue has generals/default");
    let mut document = catalogue.document();
    document.pages.iter_mut().find(|page| page.id == army).expect("the Army page is a default page").layouts[0].placements = vec![generals];
    let mut pages = Pages::new(catalogue, Some(document));
    pages.step(PagesEvent::Show(army));
    (pages, generals_id)
}

fn sample_dossier(reference: &str, name: &str, navy: bool, hour: i32) -> Arc<CommanderDossier> {
    let labels = if navy {
        ["Attack", "Defense", "Maneuvering", "Coordination"]
    } else {
        ["Attack", "Defense", "Planning", "Logistics"]
    };
    let choices = vec![
        CommanderChoice { reference: "101".into(), name: known_text("Varo Quill"), country: Some("K00".into()), kind: KIND_ARMY, serving: true },
        CommanderChoice { reference: "202".into(), name: known_text("Ossa Brine"), country: Some("K00".into()), kind: KIND_NAVY, serving: true },
    ];
    let assignment = AssignmentEntry {
        formation: if navy { 800 } else { 500 },
        kind: if navy { COMMAND_NAVY } else { COMMAND_ARMY },
        kind_label: if navy { "Fleet" } else { "Army" },
        name: known_text(if navy { "Northern Zed Fleet" } else { "First Zed Army" }),
        start: 0,
        end: None,
        after_gap: false,
        unseen: false,
    };
    Arc::new(CommanderDossier {
        reference: reference.to_owned(),
        hour,
        serving: true,
        status: None,
        name: known_text(name),
        portrait: None,
        portrait_missing: Some(Reason::label("Portrait not recorded").unwrap()),
        rank: known_text(if navy { "Captain of Tests" } else { "Marshal of Tests" }),
        country: known_text("K00"),
        flag: None,
        kind: Some(if navy { KIND_NAVY } else { KIND_ARMY }),
        skill: known_int(if navy { 7 } else { 5 }),
        max_skill: known_int(if navy { 7 } else { 9 }),
        components: std::array::from_fn(|i| SkillComponent { label: labels[i], value: known_int(4 - i as i64) }),
        service_start: ServiceStartRead::Before(0),
        combat: CombatRecordRead { fought: known_int(10), won: known_int(7), lost: known_int(2), unresolved: Some(1), win_share: Some(7.0 / 9.0) },
        experience: ExperienceRead {
            raw: known_int(30_000_000),
            required_raw: if navy { Value::NotApplicable(Reason::new("At the highest skill level").unwrap()) } else { known_int(60_000_000) },
            whole: Some(300),
            required_whole: if navy { None } else { Some(600) },
            exact_text: Some("300.0".into()),
            required_exact_text: if navy { None } else { Some("600.0".into()) },
            progress: Some(if navy { 1.0 } else { 0.5 }),
            at_max: navy,
        },
        assignments: AssignmentsRead { current_missing: None, current: vec![assignment], past: Vec::new() },
        traits: TraitsRead::Available(vec![HeldTraitEntry {
            name: known_text("Korr Alpha Knack"),
            art: None,
            date: TraitDateRead::HeldBefore(0),
        }]),
        training: TrainingRead::Available(vec![TrainingTraitEntry {
            key: format!("{reference}/x/0"),
            name: known_text("Beta Grasp"),
            art: None,
            experience: ExperienceRead {
                raw: known_int(15_000_000),
                required_raw: known_int(50_000_000),
                whole: Some(150),
                required_whole: Some(500),
                exact_text: Some("150.0".into()),
                required_exact_text: Some("500.0".into()),
                progress: Some(0.3),
                at_max: false,
            },
        }]),
        choices,
    })
}

struct Bench {
    renderer: Renderer,
    tokens: Tokens,
    styles: FamilyStyles,
    text: Arc<TextSystem>,
    details: Details,
    leaders: Leaders,
    ppp: f32,
    _gpu: app_shell::shell::Gpu,
}

impl Bench {
    fn new(viewport: Area, ppp: f32) -> Self {
        app_shell::install();
        let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
        let text = Arc::new(TextSystem::bundled_only());
        let renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
        let scale = Scale::new(ppp).expect("scale");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let mut details = Details::default();
        details.step(DetailsEvent::Shown(Some(shown())));
        details.step(DetailsEvent::Viewport(viewport));
        Bench { renderer, tokens, styles, text, details, leaders: Leaders::default(), ppp, _gpu: gpu }
    }

    fn reset(&mut self, viewport: Area) {
        self.details = Details::default();
        self.details.step(DetailsEvent::Shown(Some(shown())));
        self.details.step(DetailsEvent::Viewport(viewport));
        let _ = self.leaders.follow(&self.details, &mut self.renderer);
        self.leaders = Leaders::default();
    }

    fn open(&mut self, subject: &str, hour: i32, placement: PlacementId, follow: bool) -> DetailId {
        let spec = app_shell::details::spec(leaders::DETAIL).expect("commander dossier spec is registered");
        let opening = Opening {
            endpoint: leaders::DETAIL.into(),
            subject: subject.into(),
            title: leaders::TITLE.into(),
            from: Origin::Widget { placement, key: 1 },
            source: Some(Area::new(120.0, 140.0, 180.0, 32.0)),
            size: spec.size,
            fit: spec.fit,
            shown: shown(),
            hour,
            stamp: 1,
            parent: None,
            pauses: spec.pauses,
            clock: if follow { Clock::Playhead } else { Clock::Fixed },
        };
        self.details.step(DetailsEvent::Open(opening));
        self.details.top().expect("opened").id
    }

    fn sync(&mut self, recording: Option<&Recording>, pages: &Pages) {
        self.lay_out(recording, pages);
        if self.details.waiting().is_some() {
            self.lay_out(recording, pages);
        }
    }

    fn lay_out(&mut self, recording: Option<&Recording>, pages: &Pages) {
        let view = self.details.viewport().expect("viewport");
        let px = Rect::new(view.x * self.ppp, view.y * self.ppp, view.right() * self.ppp, view.bottom() * self.ppp);
        let active = recording.map(|r| (r, &r.branches[0]));
        let window_shown = self.details.shown();
        self.leaders
            .sync(
                &self.details,
                px,
                &mut self.renderer,
                &self.tokens,
                &self.styles,
                &*self.text,
                &NoArt,
                self.ppp,
                1,
                &|_: &str| None,
                |window, held| plan_pin(&held.subject, window.clock == Clock::Playhead, held.hour, window.from, window_shown, active, pages),
            )
            .expect("commander dossier draws");
        crate::common::see(&mut self.details, |window| self.leaders.ready(window));
    }
}

fn commander_switch_replaces_subject_invalidates_stale_read_and_updates_skill_labels(bench: &mut Bench) {
    let rec = recording_with_gap();
    let (pages, generals_id) = army_pages();
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0));
    let id = bench.open("101", 25, generals_id, false);
    assert_eq!(bench.leaders.find_for_widget(&bench.details, generals_id), Some(id));

    let wanted_a = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(wanted_a.len(), 1);
    assert_eq!((wanted_a[0].subject.as_str(), wanted_a[0].hour), ("101", 25));
    let ticket_a = wanted_a[0].ticket;

    assert!(bench.leaders.switch_commander(id, "202".into()));
    let wanted_b = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(wanted_b.len(), 1);
    assert_eq!(wanted_b[0].subject.as_str(), "202");
    let ticket_b = wanted_b[0].ticket;

    assert!(!bench.leaders.loaded(id, ticket_a, Read::Ready(sample_dossier("101", "Varo Quill", false, 25))), "a late reply for the previous commander is rejected after a commander switch");
    assert!(bench.leaders.dossier(id).is_none());
    bench.sync(Some(&rec), &pages);
    assert!(bench.leaders.access(&bench.details, 1.0).is_empty(), "nothing is shown before the first dossier is read");

    assert!(bench.leaders.loaded(id, ticket_b, Read::Ready(sample_dossier("202", "Ossa Brine", true, 25))));
    bench.sync(Some(&rec), &pages);
    let windows = bench.leaders.access(&bench.details, 1.0);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].title, "Ossa Brine");
    let node_names: Vec<&str> = windows[0].nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(node_names.contains(&"Maneuvering") && node_names.contains(&"Coordination"), "switching to an admiral shows naval skill labels: {node_names:?}");
    assert!(node_names.contains(&leaders::PREV_NAME) && node_names.contains(&leaders::NEXT_NAME), "switcher buttons are published");

    assert!(bench.leaders.step_commander(id, 1), "stepping commander cycles back to the army general");
    let wanted_back = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(wanted_back.len(), 1);
    assert_eq!(wanted_back[0].subject.as_str(), "101");
    assert!(bench.leaders.loaded(id, wanted_back[0].ticket, Read::Ready(sample_dossier("101", "Varo Quill", false, 25))));
    bench.sync(Some(&rec), &pages);
    let windows = bench.leaders.access(&bench.details, 1.0);
    assert_eq!(windows[0].title, "Varo Quill");
    let node_names: Vec<&str> = windows[0].nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(node_names.contains(&"Planning") && node_names.contains(&"Logistics"), "switching back to a general restores army skill labels: {node_names:?}");
    assert!(node_names.contains(&"Korr Alpha Knack"), "an open Traits fold lists the held traits: {node_names:?}");

    bench.leaders.toggle_fold(id, leaders::Fold::Traits);
    bench.sync(Some(&rec), &pages);
    let windows = bench.leaders.access(&bench.details, 1.0);
    let node_names: Vec<&str> = windows[0].nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(!node_names.contains(&"Korr Alpha Knack"), "a shut Traits fold hides its traits: {node_names:?}");
    assert!(node_names.contains(&"Beta Grasp"), "shutting one fold leaves the others open: {node_names:?}");
}

fn a_dossier_opened_while_time_plays_is_seen_with_its_first_answer_and_a_late_one_outlives_the_graphics_device(bench: &mut Bench) {
    let rec = recording_with_gap();
    let (pages, generals_id) = army_pages();
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0));
    let id = bench.open("101", 10, generals_id, true);
    let wanted = bench.leaders.follow(&bench.details, &mut bench.renderer);
    for hour in 11..14 {
        bench.details.step(DetailsEvent::Playhead(hour));
        assert!(bench.leaders.follow(&bench.details, &mut bench.renderer).is_empty(), "one read at a time");
        bench.sync(Some(&rec), &pages);
        assert_eq!(bench.details.waiting().map(|window| window.id), Some(id));
    }
    assert!(bench.leaders.loaded(id, wanted[0].ticket, Read::Ready(sample_dossier("101", "Varo Quill", false, 10))));
    bench.details.step(DetailsEvent::Playhead(14));
    assert_eq!(bench.leaders.follow(&bench.details, &mut bench.renderer).len(), 1, "the newer hour is read behind it");
    bench.sync(Some(&rec), &pages);
    assert_eq!(bench.leaders.access(&bench.details, 1.0).first().map(|window| window.title.as_str()), Some("Varo Quill"), "the dossier is seen with the answer that is there");

    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0));
    let id = bench.open("101", 25, generals_id, false);
    let _ = bench.leaders.follow(&bench.details, &mut bench.renderer);
    bench.details.step(DetailsEvent::Late(id));
    bench.sync(Some(&rec), &pages);
    bench.leaders.forget();
    bench.sync(Some(&rec), &pages);
    let shown = bench.leaders.order(&bench.details, [1280, 800]);
    assert_eq!(shown.iter().map(|(shown, ..)| *shown).collect::<Vec<_>>(), [id], "a dossier that is still loading is made again when the graphics device was replaced");
}

fn the_columns_setting_resizes_each_dossier_once_and_lays_traits_beside_trait_experience(bench: &mut Bench) {
    let rec = recording_with_gap();
    let (pages, generals_id) = army_pages();
    bench.reset(Area::new(0.0, 40.0, 1600.0, 960.0));
    let id = bench.open("101", 25, generals_id, false);
    let wanted = bench.leaders.follow(&bench.details, &mut bench.renderer);
    bench.leaders.loaded(id, wanted[0].ticket, Read::Ready(sample_dossier("101", "Varo Quill", false, 25)));
    bench.sync(Some(&rec), &pages);
    assert!(bench.leaders.take_resizes().is_empty(), "a dossier opened at the One size keeps it");
    let one = bench.leaders.access(&bench.details, 1.0);
    let trait_one = one[0].nodes.iter().find(|n| n.name == "Korr Alpha Knack").expect("trait listed").bounds;
    let training_one = one[0].nodes.iter().find(|n| n.name == "Beta Grasp").expect("trait experience listed").bounds;
    assert!(training_one.y0 >= trait_one.y1, "One column stacks Trait Experience under Traits");

    bench.leaders.set_columns(DossierColumns::Two);
    bench.sync(Some(&rec), &pages);
    let resized = bench.leaders.take_resizes();
    assert_eq!(resized.len(), 1);
    assert_eq!((resized[0].1.w, resized[0].1.h), leaders::TWO_SIZE, "Two columns widens the dossier to its two-column size");
    bench.details.step(DetailsEvent::Resize { id, rect: resized[0].1 });
    bench.sync(Some(&rec), &pages);
    assert!(bench.leaders.take_resizes().is_empty(), "a laid column count asks for its size once");
    let two = bench.leaders.access(&bench.details, 1.0);
    let trait_two = two[0].nodes.iter().find(|n| n.name == "Korr Alpha Knack").expect("trait listed").bounds;
    let training_two = two[0].nodes.iter().find(|n| n.name == "Beta Grasp").expect("trait experience listed").bounds;
    assert!(training_two.x0 >= trait_two.x1, "Two columns put Trait Experience beside Traits");

    bench.leaders.toggle_menu(id, leaders::Menu::Gear);
    bench.sync(Some(&rec), &pages);
    let menu = bench.leaders.access(&bench.details, 1.0);
    let two_choice = menu[0].nodes.iter().find(|n| n.key == leaders::key(Hit::Columns(DossierColumns::Two))).expect("the gear menu offers Two");
    assert_eq!(two_choice.value.as_deref(), Some("selected"));
}

fn pin_as_widget_succeeds_with_valid_history_for_following_and_pinned_states() {
    let rec = recording_with_gap();
    let branch = &rec.branches[0];
    let (mut pages, generals_id) = army_pages();
    let from = Origin::Widget { placement: generals_id, key: 1 };
    let bound = shown();

    let follow_plan = plan_pin("101", true, 25, from, Some(&bound), Some((&rec, branch)), &pages).expect("valid following history pins");
    assert_eq!(follow_plan.view, ViewRef { kind: "general-career".into(), view: "timeline".into() });
    assert_eq!(follow_plan.leader, "101");
    assert_eq!(follow_plan.time, TimeMode::Follow);

    let next_id = fresh_placement(pages.placements());
    let before = pages.placements().to_vec();
    let effects = pages.step(PagesEvent::Add(follow_plan.view.clone())).effects();
    assert!(matches!(effects[..], [PagesEffect::Save(_)]));
    let added = pages.placement(next_id).expect("the career widget is added").clone();
    let size = pages.catalogue().default_cell(&follow_plan.view).unwrap();
    assert_eq!(added.cell, app_state::layout::first_free(&before, size.w, size.h), "a pinned commander takes the first free slot, as every add");
    assert_eq!(&pages.placements()[..before.len()], &before[..], "nothing else moves");
    let configured = configure_pinned(&added, &follow_plan);
    let changed = pages.step(PagesEvent::Change(next_id, Change::Settings(Box::new(configured)))).effects();
    assert!(matches!(changed[..], [PagesEffect::Save(_)]));
    let saved = pages.placement(next_id).unwrap();
    assert_eq!(saved.options.get("leader"), Some(&OptionValue::Row(Some("101".into()))));
    assert_eq!(saved.time, TimeMode::Follow);

    let pinned_plan = plan_pin("202", false, 60, from, Some(&bound), Some((&rec, branch)), &pages).expect("valid pinned hour pins full history up to hour");
    assert_eq!(pinned_plan.time, TimeMode::Range { from: 0, to: 60 });
    let pinned_id = fresh_placement(pages.placements());
    pages.step(PagesEvent::Add(pinned_plan.view.clone()));
    let added_pinned = pages.placement(pinned_id).unwrap().clone();
    let configured_pinned = configure_pinned(&added_pinned, &pinned_plan);
    assert!(pages.step(PagesEvent::Change(pinned_id, Change::Settings(Box::new(configured_pinned)))).applied());
    let saved_pinned = pages.placement(pinned_id).unwrap();
    assert_eq!(saved_pinned.options.get("leader"), Some(&OptionValue::Row(Some("202".into()))));
    assert_eq!(saved_pinned.time, TimeMode::Range { from: 0, to: 60 });
}

fn pin_as_widget_refuses_by_name_without_a_valid_history(bench: &mut Bench) {
    let rec = recording_with_gap();
    let branch = &rec.branches[0];
    let (pages, generals_id) = army_pages();
    let from = Origin::Widget { placement: generals_id, key: 1 };
    let bound = shown();

    assert_eq!(plan_pin("101", false, 25, from, Some(&bound), None, &pages).unwrap_err(), PIN_NO_CAMPAIGN);

    let other_branch = Shown { branch: 9, ..bound.clone() };
    assert_eq!(plan_pin("101", false, 25, from, Some(&other_branch), Some((&rec, branch)), &pages).unwrap_err(), PIN_HISTORY_CHANGED);

    assert_eq!(plan_pin("101", false, 45, from, Some(&bound), Some((&rec, branch)), &pages).unwrap_err(), PIN_UNRECORDED_TIME, "an hour inside a recording gap cannot be pinned");
    assert_eq!(plan_pin("101", true, 45, from, Some(&bound), Some((&rec, branch)), &pages).unwrap_err(), PIN_UNRECORDED_TIME, "following at a gap hour also refuses pin by name");

    assert_eq!(plan_pin("101", false, 150, from, Some(&bound), Some((&rec, branch)), &pages).unwrap_err(), PIN_OUTSIDE_HISTORY);
    assert_eq!(plan_pin("101", false, -1, from, Some(&bound), Some((&rec, branch)), &pages).unwrap_err(), PIN_OUTSIDE_HISTORY);

    assert_eq!(plan_pin("101", false, 25, Origin::Widget { placement: PlacementId(999), key: 1 }, Some(&bound), Some((&rec, branch)), &pages).unwrap_err(), PIN_NO_WIDGET);
    assert_eq!(plan_pin("101", false, 25, Origin::Chrome, Some(&bound), Some((&rec, branch)), &pages).unwrap_err(), PIN_NOT_FROM_WIDGET);
    assert_eq!(plan_pin("not-a-number", false, 25, from, Some(&bound), Some((&rec, branch)), &pages).unwrap_err(), PIN_NO_REFERENCE);

    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0));
    let id = bench.open("101", 45, generals_id, false);
    let wanted = bench.leaders.follow(&bench.details, &mut bench.renderer);
    bench.leaders.loaded(id, wanted[0].ticket, Read::Ready(sample_dossier("101", "Varo Quill", false, 45)));
    bench.sync(Some(&rec), &pages);
    let windows = bench.leaders.access(&bench.details, 1.0);
    let pin_node = windows[0].nodes.iter().find(|n| n.key == leaders::key(Hit::Pin)).expect("pin button node");
    assert!(!pin_node.actionable, "pin button is disabled on a gap hour");
    assert_eq!(pin_node.name, format!("Can’t pin: {PIN_UNRECORDED_TIME}"));
}

fn a_dossier_takes_its_widgets_time_and_retains_no_colour_target(bench: &mut Bench) {
    let rec = recording_with_gap();
    let (pages, generals_id) = army_pages();

    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0));
    let before = bench.renderer.memory();
    let live = bench.open("101", 25, generals_id, true);
    let w1 = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(w1[0].hour, 25);
    bench.leaders.loaded(live, w1[0].ticket, Read::Ready(sample_dossier("101", "Varo Quill", false, 25)));
    bench.details.step(DetailsEvent::Playhead(30));
    let w2 = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(w2.len(), 1);
    assert_eq!(w2[0].hour, 30, "a dossier from a live widget moves with the timeline");
    bench.details.step(DetailsEvent::Playhead(31));
    assert!(bench.leaders.follow(&bench.details, &mut bench.renderer).is_empty(), "the hour moving on while a read is in flight asks nothing more");
    assert!(bench.leaders.loaded(live, w2[0].ticket, Read::Ready(sample_dossier("101", "Varo Quill", false, 30))), "the read in flight is never superseded");
    assert_eq!(bench.leaders.dossier(live).map(|dossier| dossier.hour), Some(30), "the newest finished read shows while the next is asked");
    let w3 = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(w3.iter().map(|wanted| wanted.hour).collect::<Vec<_>>(), [31], "once it lands the latest hour is asked");
    assert_eq!(bench.leaders.dossier(live).map(|dossier| dossier.hour), Some(30), "and the last picture stays until that reply");

    bench.details.step(DetailsEvent::Close(live));
    let _ = bench.leaders.follow(&bench.details, &mut bench.renderer);
    let id = bench.open("101", 30, generals_id, false);
    let w3 = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(w3[0].hour, 30);
    bench.leaders.loaded(id, w3[0].ticket, Read::Ready(sample_dossier("101", "Varo Quill", false, 30)));
    bench.details.step(DetailsEvent::Playhead(60));
    assert!(bench.leaders.follow(&bench.details, &mut bench.renderer).is_empty(), "a dossier from a pinned widget keeps its hour as the timeline moves");
    assert_eq!(bench.leaders.get(id).unwrap().hour, 30);

    bench.sync(Some(&rec), &pages);
    let census = bench.leaders.census();
    assert_eq!((census.windows, census.targets), (1, 0), "dossier draws in the shared page renderer with zero retained targets");
    let after = bench.renderer.memory();
    assert_eq!(after.gpu.glyph_atlas, before.gpu.glyph_atlas);
    assert_eq!(after.gpu.art_atlas, before.gpu.art_atlas);

    let rect = bench.details.window(id).unwrap().rect;
    assert_eq!(bench.leaders.at(&bench.details, [rect.x + 12.0, rect.y + 12.0]).map(|(_, _, h)| h), Some(Hit::Title));
    assert_eq!(bench.leaders.at(&bench.details, [rect.right() - 12.0, rect.y + 12.0]).map(|(_, _, h)| h), Some(Hit::Close));
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn recorded_fixture(name: &str, sessions: &[(std::ops::Range<i32>, i64)]) -> (Folder, PathBuf) {
    let folder = Folder(std::env::temp_dir().join(format!("bp-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let new = folder.0.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_leaders_recording(&new, b"campaign-leaders", sessions);
    (folder, new)
}

fn subject(id: u32) -> String {
    dashboard_base::test_fixtures::leader_handle(id).to_string()
}

type Seen = std::collections::BTreeMap<(u64, u32, i32), (String, String, String)>;

fn dossiers_at_hours(name: &str, sessions: &[(std::ops::Range<i32>, i64)], through: i32) -> (usize, Seen) {
    use dashboard_base::test_fixtures::{LEADERS_GAP, LEADERS_HOURS, LEADERS_LOAD};
    let (_folder, new) = recorded_fixture(name, sessions);
    let app_shell::native::Opened { native, recording: opened_new, .. } = app_shell::native::Native::open(&new, app_shell::native::campaign(&new).unwrap(), &Default::default()).expect("the new recording opens");
    let (mut compared, mut seen) = (0, Seen::new());
    for branch in &opened_new.branches {
        let live = native.window_live(branch.id).unwrap();
        for id in 1..=3 {
            for hour in [0, 3, 8, 12, 16, 19, LEADERS_GAP.0, LEADERS_GAP.1, LEADERS_LOAD, 29, 30, 35, 39, 40, 59, 60, LEADERS_HOURS - 1] {
                if hour < branch.extent.first || hour > branch.extent.last.min(through) {
                    continue;
                }
                let read = leaders::read_dossier(&live, &subject(id), hour);
                let shown = match &read {
                    Read::Ready(dossier) => (format!("{:?}|{:?}", dossier.rank, dossier.skill), format!("{:?}", dossier.assignments), format!("{:?}", dossier.experience)),
                    other => (format!("{other:?}"), String::new(), String::new()),
                };
                seen.insert((branch.id, id, hour), shown);
                compared += 1;
            }
        }
    }
    (compared, seen)
}

#[test]
fn commander_dossiers_follow_promotions_commands_and_experience_across_loads_and_gaps() {
    use dashboard_base::test_fixtures::{LEADERS_GAP, LEADERS_GAPPED, LEADERS_HOURS, LEADERS_LOAD, LEADERS_LOADED};
    let (loaded, seen) = dossiers_at_hours("dossier-loaded", &LEADERS_LOADED, LEADERS_HOURS);
    let differs = |id: u32, (from, to): (i32, i32), which: fn(&(String, String, String)) -> &String| {
        seen.iter().any(|((branch, held, hour), at)| *held == id && *hour == from && seen.get(&(*branch, id, to)).is_some_and(|later| which(at) != which(later)))
    };
    assert!(differs(1, (29, 40), |shown| &shown.0), "the promoted commander's rank and skill change between hours 29 and 40");
    assert!(differs(2, (8, 16), |shown| &shown.1), "the second commander's command history has a gap between two commands");
    assert!(differs(3, (19, 35), |shown| &shown.1) && differs(3, (19, 35), |shown| &shown.2), "the third commander takes a fleet and gains experience after the load");
    let (gapped, seen) = dossiers_at_hours("dossier-gapped", &LEADERS_GAPPED, LEADERS_LOAD - 1);
    assert!(seen.keys().any(|(_, _, hour)| (LEADERS_GAP.0..=LEADERS_GAP.1).contains(hour)), "hours inside the recording gap are compared: {:?}", seen.keys());
    println!("DOSSIER PAIRS EQUAL: {}", loaded + gapped);
    assert!(loaded + gapped >= 60, "a spread of hours and commanders is compared: {}", loaded + gapped);
}

fn a_dossier_window_on_the_reader_asks_once_for_its_first_picture_rejects_a_stale_reply_and_leaves_no_interest_when_closed(bench: &mut Bench) {
    let (_folder, new) = recorded_fixture("dossier-window", &dashboard_base::test_fixtures::LEADERS_LOADED);
    let opened = app_shell::native::Native::open(&new, app_shell::native::campaign(&new).unwrap(), &Default::default()).unwrap();
    let (native, branch) = (opened.native, opened.recording.branches[0].id);
    let (pages, generals_id) = army_pages();
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0));
    let id = bench.open(&subject(1), 35, generals_id, false);
    let wanted = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(wanted.len(), 1, "the first picture is one ask");
    let live = bench.leaders.reading(id, branch, || native.window_live(branch)).expect("the window is open").unwrap();
    let again = bench.leaders.reading(id, branch, || panic!("the window keeps its own handle")).unwrap().unwrap();
    assert!(Arc::ptr_eq(&live, &again));
    let on = Arc::clone(live.reader());
    let read = leaders::read_dossier(&live, &wanted[0].subject, wanted[0].hour);
    let counts = on.counts();
    assert!(matches!(&read, Read::Ready(dossier) if dossier.reference == subject(1)), "{read:?}");
    assert_eq!(counts.hours_read, 1, "the first picture reads one hour of the recording's tables, not a replay: {counts:?}");
    assert_eq!(counts.hours_fed, 0, "nothing is folded for the first picture: {counts:?}");
    assert!(bench.leaders.loaded(id, wanted[0].ticket, read));
    assert!(bench.leaders.follow(&bench.details, &mut bench.renderer).is_empty(), "the same commander and hour ask nothing again");
    assert_eq!(on.counts(), counts);

    bench.leaders.renew();
    let renewed = bench.leaders.follow(&bench.details, &mut bench.renderer);
    assert_eq!(renewed.len(), 1, "changed game content is asked for once");
    assert!(bench.leaders.dossier(id).is_some(), "the dossier stays until the new one is there");
    let fresh = bench.leaders.reading(id, branch, || native.window_live(branch)).unwrap().unwrap();
    assert!(!Arc::ptr_eq(&live, &fresh), "a handle from before the change is not used again");
    assert!(bench.leaders.loaded(id, renewed[0].ticket, leaders::read_dossier(&fresh, &renewed[0].subject, renewed[0].hour)));
    drop(fresh);

    assert!(bench.leaders.switch_commander(id, subject(2)));
    let switched = bench.leaders.follow(&bench.details, &mut bench.renderer);
    let stale = leaders::read_dossier(&live, &subject(1), 35);
    assert!(!bench.leaders.loaded(id, wanted[0].ticket, stale), "a reply for the earlier commander is rejected");
    assert!(bench.leaders.loaded(id, switched[0].ticket, leaders::read_dossier(&live, &switched[0].subject, switched[0].hour)));
    bench.sync(None, &pages);
    let handle = Arc::downgrade(&on);

    drop((live, again, on));
    bench.details.step(DetailsEvent::Close(id));
    assert!(bench.leaders.follow(&bench.details, &mut bench.renderer).is_empty());
    assert!(!bench.leaders.has(id));
    assert!(handle.upgrade().is_none(), "the closed window's own handle on the reader is released");
    assert!(native.reader().interest_held().is_empty(), "a closed dossier leaves no interest on the reader");
}

fn a_dossier_opened_while_results_are_made_waits_for_all_of_them_asks_again_by_itself_and_keeps_its_last_picture(bench: &mut Bench) {
    use app_details::io::{Reader, attach_shards, open_shard, open_watched_immediate_in};
    use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
    use replay::campaign::recorded::Threads;
    use std::sync::Mutex;

    let (folder, recording) = recorded_fixture("dossier-waits", &dashboard_base::test_fixtures::LEADERS_LOADED);
    let cache = folder.0.join("cache");
    let (opened, reader) = open_watched_immediate_in(&recording, &Default::default(), Some(&cache), || Ok(())).unwrap();
    let branch = opened.branches[0].id;
    let made = |reader: Reader, groups: &[String]| {
        let primary = reader.native().reader().primary_file().unwrap();
        let shown = Arc::new(Mutex::new(reader));
        let show = Arc::clone(&shown);
        let control = OpenControl {
            wanted_groups: Some(groups.iter().cloned().collect()),
            cache_root: Some(cache.clone()),
            on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| {
                let mut reader = show.lock().unwrap();
                *reader = attach_shards(&reader, &[open_shard(&primary, &path, groups).unwrap()]).unwrap();
            })),
            ..OpenControl::default()
        };
        assert!(matches!(refresh(&recording, Threads::Global, &control, || {}, None), Ok(Refreshed::Updated { .. })));
        drop(control);
        Arc::into_inner(shown).unwrap().into_inner().unwrap()
    };
    let read = |bench: &mut Bench, reader: &Reader, wanted: &leaders::Wanted| {
        let live = bench.leaders.reading(wanted.id, branch, || reader.native().window_live(branch)).unwrap().unwrap();
        leaders::read_up_to_date(&live, &wanted.subject, wanted.hour)
    };
    let (_, generals_id) = army_pages();
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0));
    let id = bench.open(&subject(1), 35, generals_id, true);
    let groups: Vec<String> = leaders::groups().collect();
    assert_eq!(groups.len(), 4);

    let first = bench.leaders.follow(&bench.details, &mut bench.renderer).remove(0);
    assert!(read(bench, &reader, &first).is_err(), "nothing is made yet");
    assert!(bench.leaders.waits_for_results(id, first.ticket, first.arrivals, true));
    assert!(bench.leaders.follow(&bench.details, &mut bench.renderer).is_empty(), "it waits");

    let reader = made(reader, &groups[..3]);
    bench.leaders.results_arrived();
    let second = bench.leaders.follow(&bench.details, &mut bench.renderer).remove(0);
    assert!(read(bench, &reader, &second).is_err(), "three of its four results are not enough");
    let reader = made(reader, &groups[3..]);
    bench.leaders.results_arrived();
    assert!(bench.leaders.waits_for_results(id, second.ticket, second.arrivals, true), "the last one arrived while it was read");
    let third = bench.leaders.follow(&bench.details, &mut bench.renderer).remove(0);
    let whole = read(bench, &reader, &third).expect("all four are there");
    assert!(matches!(&whole, Read::Ready(_)), "{whole:?}");
    assert!(bench.leaders.loaded(id, third.ticket, whole));
    assert_eq!(bench.leaders.dossier(id).map(|dossier| dossier.hour), Some(35));

    bench.details.step(DetailsEvent::Playhead(39));
    let later = bench.leaders.follow(&bench.details, &mut bench.renderer).remove(0);
    assert!(bench.leaders.waits_for_results(id, later.ticket, later.arrivals, true));
    assert_eq!(bench.leaders.dossier(id).map(|dossier| dossier.hour), Some(35), "its last picture stays while it waits");
    bench.leaders.results_arrived();
    let again = bench.leaders.follow(&bench.details, &mut bench.renderer).remove(0);
    assert_eq!(bench.leaders.dossier(id).map(|dossier| dossier.hour), Some(35), "and while it asks again");
    assert!(!bench.leaders.waits_for_results(id, again.ticket, again.arrivals, false), "with nothing more to come it says so");
    assert!(bench.leaders.loaded(id, again.ticket, Read::Failed("not up to date".to_owned())));
    bench.details.step(DetailsEvent::Close(id));
    let _ = bench.leaders.follow(&bench.details, &mut bench.renderer);
}

#[test]
fn commander_dossier_windows_switch_layout_pin_follow_and_read_on_one_renderer() {
    let mut bench = Bench::new(Area::new(0.0, 40.0, 1280.0, 760.0), 1.0);
    commander_switch_replaces_subject_invalidates_stale_read_and_updates_skill_labels(&mut bench);
    a_dossier_opened_while_time_plays_is_seen_with_its_first_answer_and_a_late_one_outlives_the_graphics_device(&mut bench);
    the_columns_setting_resizes_each_dossier_once_and_lays_traits_beside_trait_experience(&mut bench);
    pin_as_widget_succeeds_with_valid_history_for_following_and_pinned_states();
    pin_as_widget_refuses_by_name_without_a_valid_history(&mut bench);
    a_dossier_takes_its_widgets_time_and_retains_no_colour_target(&mut bench);
    a_dossier_window_on_the_reader_asks_once_for_its_first_picture_rejects_a_stale_reply_and_leaves_no_interest_when_closed(&mut bench);
    a_dossier_opened_while_results_are_made_waits_for_all_of_them_asks_again_by_itself_and_keeps_its_last_picture(&mut bench);
}
