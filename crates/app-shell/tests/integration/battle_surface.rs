use std::sync::Arc;

use app_shell::details::battle::{self, Battles, Hit, Side};
use app_state::settings::BattleView;
use app_state::details::{Area, DetailId, Details, DetailsEffect, DetailsEvent, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use app_state::Machine;
use dataset::log::Occurrence;
use dataset::log_read::{Ask, Page, Row};
use game_model::battle_link::{BattleKind, HourSpan, LandBattleKey, OccurrenceId, Scope, encode_spans};
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::model::{Cell, RowKey};
use widget_core::{Text, TextValue};

const KEY: LandBattleKey = LandBattleKey { combat: 42, start_hour: 100, result_only_hour: None };

fn shown() -> Shown {
    Shown { recording: RecordingId("one campaign".into()), revision: "r1".into(), branch: 1 }
}

fn opening(endpoint: &str, subject: &str) -> Opening {
    let spec = app_shell::details::spec(endpoint).expect("the battle surface is registered");
    Opening {
        endpoint: endpoint.into(),
        subject: subject.into(),
        title: battle::LAND_TITLE.into(),
        from: Origin::Widget { placement: PlacementId(2), key: 1 },
        source: Some(Area::new(100.0, 100.0, 40.0, 20.0)),
        size: spec.size,
        fit: spec.fit,
        shown: shown(),
        hour: 200,
        stamp: 3,
        parent: None,
        pauses: spec.pauses,
        clock: Default::default(),
    }
}

fn link_row(lead_tag: Option<&str>) -> Row {
    let tag = lead_tag.map_or_else(|| Cell::Text(TextValue::NotRecorded(dataset::rows::reason(game_model::battle_link::LEAD_TAG_NOT_RECORDED))), |tag| Cell::Text(TextValue::Known(Text::new(tag).unwrap())));
    let spans = [HourSpan { first: 100, last: 110 }, HourSpan { first: 116, last: 130 }];
    let cells = vec![
        Cell::Key(RowKey::new(KEY.encode())),
        Cell::Empty,
        Cell::Int(100),
        Cell::Int(131),
        Cell::Int(1),
        Cell::Int(9),
        Cell::Int(3),
        tag,
        Cell::Text(TextValue::Known(Text::new(encode_spans(&spans)).unwrap())),
        Cell::Empty,
    ];
    Row { position: 0, occurrence: Occurrence { born: 100, id: 0, index: Vec::new(), cells, children: Vec::new(), amended: None } }
}

fn links(lead_tag: Option<&'static str>) -> impl FnMut(i32, Ask) -> Result<Page, String> {
    move |hour, ask| Ok(Page { hour, ask, total: 1, bounded: false, rows: vec![link_row(lead_tag)], gaps: Vec::new(), light: None, cost: Default::default() })
}

struct Bench {
    renderer: Renderer,
    tokens: Tokens,
    text: Arc<TextSystem>,
    details: Details,
    battles: Battles,
    ppp: f32,
    _gpu: &'static app_shell::shell::Gpu,
}

fn shared_gpu() -> &'static app_shell::shell::Gpu {
    static GPU: std::sync::OnceLock<app_shell::shell::Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(|| app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device"))
}

impl Bench {
    fn new(viewport: Area, ppp: f32) -> Self {
        let gpu = shared_gpu();
        let text = Arc::new(TextSystem::bundled_only());
        let renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(ppp).expect("scale"));
        let mut details = Details::default();
        details.step(DetailsEvent::Shown(Some(shown())));
        details.step(DetailsEvent::Viewport(viewport));
        let mut battles = Battles::default();
        battles.set_reduced(true);
        Bench { renderer, tokens, text, details, battles, ppp, _gpu: gpu }
    }

    fn reset(&mut self, viewport: Area, ppp: f32) {
        self.details = Details::default();
        self.details.step(DetailsEvent::Shown(Some(shown())));
        self.details.step(DetailsEvent::Viewport(viewport));
        self.battles.follow(&self.details, &mut self.renderer, &BattleView::default());
        self.tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(ppp).expect("scale"));
        self.ppp = ppp;
    }

    fn open(&mut self, lead_tag: Option<&'static str>) -> DetailId {
        let subject = battle::subject(&KEY.encode(), OccurrenceId { born: 100, id: 0 });
        self.details.step(DetailsEvent::Open(opening(battle::LAND, &subject)));
        let id = self.details.top().expect("opened").id;
        let wanted = self.battles.follow(&self.details, &mut self.renderer, &BattleView::default());
        let want = wanted.into_iter().find(|want| want.id == id).expect("a new battle window asks for its battle once");
        assert_eq!((want.kind, want.as_of), (BattleKind::Land, 200));
        let mut read = links(lead_tag);
        let linked = battle::resolve(want.kind, &want.subject, &Scope::new("r1", 1), want.as_of, HourSpan { first: 0, last: 1000 }, &mut read).expect("the links read");
        self.battles.linked(id, linked);
        id
    }

    fn sync(&mut self) {
        for _ in 0..4 {
            self.lay_out();
            if self.details.waiting().is_none() {
                break;
            }
        }
    }

    fn lay_out(&mut self) {
        let view = self.details.viewport().expect("viewport");
        let px = Rect::new(view.x * self.ppp, view.y * self.ppp, view.right() * self.ppp, view.bottom() * self.ppp);
        let countries = |_: u32| None;
        self.battles.sync(&self.details, px, &mut self.renderer, &self.tokens, &*self.text, &NoArt, self.ppp, 1, None, None, &countries, 0).expect("battle windows draw");
        for (id, rect) in self.battles.take_resizes() {
            self.details.step(DetailsEvent::Resize { id, rect });
        }
        crate::common::see(&mut self.details, |window| self.battles.ready(window));
    }
}

struct NoArt;

impl widget_core::art::ArtAtlas for NoArt {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        None
    }
}

fn a_land_battle_row_opens_a_window_that_finds_its_battle_and_plays_it_as_the_lead_attacker(bench: &mut Bench) {
    let row_subject = format!("{}@100.0", KEY.encode());
    assert_eq!(battle::parse(&row_subject), Some((KEY.encode().as_str(), OccurrenceId { born: 100, id: 0 })), "the subject a land-battles row carries is the one the window parses");
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0), 1.0);
    let id = bench.open(Some("ATT"));
    let held = bench.battles.get(id).unwrap();
    let selection = held.selection().expect("the row's battle is proven from the recording");
    assert_eq!((selection.combat, selection.province, selection.playback_span), (Some(42), Some(9), HourSpan::new(100, 131)));
    let clock = held.clock.as_ref().expect("a playable battle has its own clock");
    assert_eq!(clock.hour(), 100, "the window opens at the battle's first hour, not the campaign's");
    let request = app_shell::map::battle_request(selection, clock, held.ending.as_ref()).unwrap();
    assert_eq!((request.lead_slot, request.lead_tag.as_str(), request.hour), (3, "ATT", 100));
    assert_eq!(request.live, vec![[100, 110], [116, 130]]);
    assert!(held.wants_view());
}

fn a_battle_whose_attacker_country_is_not_recorded_says_data_missing_and_asks_for_no_window(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0), 1.0);
    let id = bench.open(None);
    let held = bench.battles.get(id).unwrap();
    assert!(!held.wants_view());
    assert_eq!(held.battle_note().as_deref(), Some(app_shell::missing::BLANK_VALUE));
    bench.sync();
    let faults = bench.battles.faults(id).expect("the window is held");
    assert!(faults.is_empty(), "the window draws its note beside its body, and neither mark is dropped: {faults}");
    let mut read = links(Some("ATT"));
    let refused = battle::resolve(BattleKind::Land, "not a battle", &Scope::new("r1", 1), 200, HourSpan { first: 0, last: 1000 }, &mut read).unwrap();
    assert_eq!(refused.unwrap_err(), battle::NOT_A_BATTLE);
}

fn two_battle_windows_play_their_own_clocks_and_neither_moves_the_other_or_the_campaign(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0), 1.0);
    let first = bench.open(Some("ATT"));
    let second_subject = battle::subject(&KEY.encode(), OccurrenceId { born: 100, id: 0 });
    let mut later = opening(battle::LAND, &second_subject);
    later.hour = 300;
    bench.details.step(DetailsEvent::Open(later));
    let second = bench.details.top().unwrap().id;
    assert_ne!(first, second);
    bench.battles.follow(&bench.details, &mut bench.renderer, &BattleView::default());
    let mut read = links(Some("ATT"));
    bench.battles.linked(second, battle::resolve(BattleKind::Land, &second_subject, &Scope::new("r1", 1), 300, HourSpan { first: 0, last: 1000 }, &mut read).unwrap());
    let campaign = bench.details.clone();
    bench.battles.get_mut(first).unwrap().clock.as_mut().unwrap().play();
    bench.battles.get_mut(second).unwrap().clock.as_mut().unwrap().seek(120.0);
    assert!(bench.battles.advance(2.0, false));
    let [a, b] = [first, second].map(|id| bench.battles.get(id).unwrap().clock.clone().unwrap());
    assert_eq!((a.rate(), a.hour()), (31.0 / 12.0, 105), "the playing window plays its 31 hours in twelve seconds, whatever the campaign speed");
    assert_eq!((b.hour(), b.playing()), (120, false), "the paused window stayed where it was sought");
    assert_eq!(bench.details, campaign, "the battle clocks change nothing the campaign holds");
    bench.sync();
    bench.battles.get_mut(first).unwrap().press(Hit::Side(Side::Map));
    bench.sync();
    let lend = bench.battles.lend(&bench.details).expect("a Map side with a recorded place borrows the map");
    assert_eq!(lend.id, first);
    assert_eq!((lend.sample.position, lend.sample.generation, lend.province), (a.position(), a.jumps(), 9), "the map follows the battle's clock, not the campaign's");
    bench.battles.get_mut(second).unwrap().press(Hit::Side(Side::Map));
    bench.sync();
    assert_eq!(bench.battles.lend(&bench.details).map(|lend| lend.id), Some(second), "of two battles on their Map side the topmost gets the map");
    bench.battles.get_mut(second).unwrap().clock = None;
    assert_eq!(bench.battles.lend(&bench.details).map(|lend| lend.id), Some(first), "one that has no hour to show leaves the map to the battle under it");
}

fn opening_a_battle_while_the_campaign_plays_pauses_it_and_only_the_last_close_resumes() {
    app_shell::install();
    let mut details = Details::default();
    details.step(DetailsEvent::Shown(Some(shown())));
    details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1280.0, 800.0)));
    let subject = battle::subject(&KEY.encode(), OccurrenceId { born: 100, id: 0 });
    assert!(details.step(DetailsEvent::Open(opening(battle::LAND, &subject))).effects().is_empty(), "a window nobody sees yet neither pauses nor takes the keyboard");
    let first = details.top().unwrap().id;
    assert_eq!(details.waiting().map(|window| window.id), Some(first));
    assert!(details.step(DetailsEvent::Open(opening(battle::LAND, &subject))).effects().is_empty() && details.windows().len() == 1, "asking for it again changes nothing");
    assert!(details.step(DetailsEvent::Raise(first)).effects().is_empty(), "nor does raising it");
    let seen = details.step(DetailsEvent::Seen { id: first, playing: true }).effects();
    assert_eq!(seen, [DetailsEffect::Pause], "the first battle window pauses a playing campaign once it is seen");
    assert!(details.waiting().is_none() && details.step(DetailsEvent::Seen { id: first, playing: true }).effects().is_empty());
    let mut naval = opening(battle::NAVAL, "combat:7:90@90.0");
    naval.title = battle::NAVAL_TITLE.into();
    details.step(DetailsEvent::Open(naval));
    let second = details.top().unwrap().id;
    assert!(details.step(DetailsEvent::Seen { id: second, playing: false }).effects().is_empty(), "a second window does not pause twice");
    assert!(!details.step(DetailsEvent::Close(first)).effects().contains(&DetailsEffect::Resume), "closing one battle cannot resume under another");
    assert!(details.step(DetailsEvent::Close(second)).effects().contains(&DetailsEffect::Resume), "the last owned close resumes");
    details.step(DetailsEvent::Open(opening(battle::LAND, &subject)));
    let third = details.top().unwrap().id;
    details.step(DetailsEvent::Seen { id: third, playing: true });
    details.step(DetailsEvent::Open(opening(battle::NAVAL, "combat:8:90@90.0")));
    assert!(details.step(DetailsEvent::Close(third)).effects().contains(&DetailsEffect::Resume), "a battle that nobody has seen yet holds no pause");
    assert_eq!(app_shell::details::spec(battle::LAND).map(|spec| (spec.fit, spec.pauses)), Some((app_state::details::Fit::Centred, true)));
}

fn a_battle_window_hit_tests_its_controls_and_publishes_them_to_a_screen_reader(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0), 1.0);
    let id = bench.open(Some("ATT"));
    bench.sync();
    let rect = bench.details.window(id).unwrap().rect;
    let at = |x: f32, y: f32| bench.battles.at(&bench.details, [x, y]).map(|(_, over, hit)| (over, hit));
    let header = bench.battles.get(id).unwrap().arranged.unwrap().header;
    let game = bench.battles.get(id).unwrap().arranged.unwrap().game;
    assert_eq!(at(rect.x + 10.0, rect.y + 10.0), Some((id, Hit::Title)), "the title bar is the drag grip");
    let close = bench.battles.access(&bench.details, 1.0)[0].nodes.iter().find(|node| node.name == battle::CLOSE).expect("close").bounds;
    assert_eq!(at(rect.x + (close.x0 + close.x1) / 2.0, rect.y + header.height() / 2.0), Some((id, Hit::Close)));
    assert_eq!(at(rect.x + (game.x0 + game.x1) / 2.0, rect.y + (game.y0 + game.y1) / 2.0), Some((id, Hit::Game)));
    assert_eq!(at(rect.x - 10.0, rect.y - 10.0), None);
    let windows = bench.battles.access(&bench.details, 1.0);
    let names: Vec<(egui::accesskit::Role, String, Option<String>)> = windows[0].nodes.iter().map(|node| (node.role, node.name.clone(), node.value.clone())).collect();
    assert!(names.contains(&(egui::accesskit::Role::Tab, battle::DETAILS_TAB.into(), Some("selected".into()))));
    assert!(names.contains(&(egui::accesskit::Role::Tab, battle::MAP_TAB.into(), None)));
    assert!(names.contains(&(egui::accesskit::Role::Button, battle::PLAY.into(), None)));
    let slider = windows[0].nodes.iter().find(|node| node.role == egui::accesskit::Role::Slider).expect("the battle time slider");
    assert_eq!(slider.value.as_deref(), Some(widget_core::date::format_date_time(100).as_str()));
    let map_tab = windows[0].nodes.iter().find(|node| node.name == battle::MAP_TAB).unwrap();
    assert_eq!(bench.battles.hit_of(id, map_tab.key), Some(Hit::Side(Side::Map)), "a screen reader's click reaches the tab it read");
    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(113.0);
    bench.sync();
    let windows = bench.battles.access(&bench.details, 1.0);
    let slider = windows[0].nodes.iter().find(|node| node.role == egui::accesskit::Role::Slider).unwrap();
    assert!(slider.value.as_deref().is_some_and(|value| value.ends_with(widget_core::body::STATE_NOT_RECORDED)), "an hour in a gap reads Not Recorded: {:?}", slider.value);
    let body = windows[0].nodes.iter().find(|node| node.name == battle::BATTLE_WINDOW).unwrap();
    assert_eq!(body.value.as_deref(), Some(app_shell::missing::BLANK_VALUE));
}

fn a_battle_window_retains_no_colour_target_of_its_own_until_the_game_window_draws_and_reports_its_cost(bench: &mut Bench) {
    for (size, ppp) in [([1280u32, 800u32], 1.0f32), ([3840, 2160], 2.0)] {
        let viewport = Area::new(0.0, 40.0, size[0] as f32 / ppp, size[1] as f32 / ppp - 40.0);
        bench.reset(viewport, ppp);
        let id = bench.open(Some("ATT"));
        bench.sync();
        let census = bench.battles.census();
        assert_eq!((census.windows, census.targets), (1, 0));
        let body = bench.battles.get(id).unwrap().body().expect("laid out");
        let most = viewer::battle::picture_bytes([body.width() as u32, body.height() as u32]);
        println!(
            "B2_CENSUS {}x{} @{ppp}: windows={} targets_before_picture={} window_gpu_bytes={} window_cpu_bytes={} body_px={}x{} picture_bytes_at_most={most}",
            size[0],
            size[1],
            census.windows,
            census.targets,
            census.gpu_bytes,
            census.cpu_bytes,
            body.width(),
            body.height(),
        );
    }
}

#[test]
fn battle_surface_windows_play_pause_hit_test_and_report_cost() {
    app_shell::install();
    let mut bench = Bench::new(Area::new(0.0, 40.0, 1280.0, 760.0), 1.0);
    a_land_battle_row_opens_a_window_that_finds_its_battle_and_plays_it_as_the_lead_attacker(&mut bench);
    a_battle_whose_attacker_country_is_not_recorded_says_data_missing_and_asks_for_no_window(&mut bench);
    two_battle_windows_play_their_own_clocks_and_neither_moves_the_other_or_the_campaign(&mut bench);
    opening_a_battle_while_the_campaign_plays_pauses_it_and_only_the_last_close_resumes();
    a_battle_window_hit_tests_its_controls_and_publishes_them_to_a_screen_reader(&mut bench);
    a_battle_window_retains_no_colour_target_of_its_own_until_the_game_window_draws_and_reports_its_cost(&mut bench);
}
