use std::sync::Arc;

use app_shell::details::battle::{self, Battles, Country, Hit, Section, Side, SinkingResolution};
use app_shell::details::battle_pane;
use app_state::map::Borrow;
use app_state::settings::BattleView;
use app_shell::details::naval_battle;
use app_state::details::{Area, DetailId, Details, DetailsEvent, Opening, Origin, Owner, Read, ReadKey, Reads, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use app_state::Machine;
use dataset::log::Occurrence;
use dataset::log_read::{Ask, Page, Row};
use game_model::battle_link::{BattleKind, BattleSelection, HourSpan, LandBattleKey, NavalBattleKey, OccurrenceId, Scope, encode_spans};
use game_model::land_battle::{BattleResult, CourseRun, EquipmentEntry, LandBattleCourse, LossRead};
use app_shell::missing::BLANK_VALUE;
use game_model::naval_battle::{
    NavalBattleDetail, NavalBattleStatus, NavalCourseRead, NavalFleetRead, NavalFleetSide,
    NavalNamedShip, SinkingSummary, encode_sinking_subject,
};
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::model::{Cell, RowKey};
use widget_core::{Text, TextValue};

const LAND_KEY: LandBattleKey = LandBattleKey { combat: 42, start_hour: 100, result_only_hour: None };

#[test]
fn battle_progress_uses_each_divisions_organisation_and_names_a_missing_participant() {
    use native_land::battle_forces::{HourRows, forces_at};
    use replay_data::rows::{DivisionRow, LandCombatRow};

    app_shell::install();
    let battle = LandCombatRow { attackers: vec![1, 2], defenders: vec![3], ..Default::default() };
    let divisions = [(1, 20), (2, 10), (3, 70)].map(|(id, organisation)| DivisionRow {
        id, organisation, ..Default::default()
    });
    let progress = |rows: &[DivisionRow]| {
        forces_at(100, &HourRows { details: Ok(None), combat: Ok(Some(&battle)), divisions: Ok(rows) })
            .unwrap().progress
    };
    assert_eq!(progress(&divisions), Ok(30_000));
    assert!(progress(&divisions[..2]).unwrap_err().contains("division 3"));
}

fn shown() -> Shown {
    Shown { recording: RecordingId("campaign-one".into()), revision: "r1".into(), branch: 1 }
}

fn opening(endpoint: &str, subject: &str, title: &str, hour: i32) -> Opening {
    let spec = app_shell::details::spec(endpoint).expect("detail spec registered");
    Opening {
        endpoint: endpoint.into(),
        subject: subject.into(),
        title: title.into(),
        from: Origin::Widget { placement: PlacementId(2), key: 1 },
        source: Some(Area::new(100.0, 100.0, 40.0, 20.0)),
        size: spec.size,
        fit: spec.fit,
        shown: shown(),
        hour,
        stamp: 3,
        parent: None,
        pauses: spec.pauses,
        clock: Default::default(),
    }
}

fn land_link_row() -> Row {
    let spans = [HourSpan { first: 100, last: 110 }, HourSpan { first: 116, last: 130 }];
    let cells = vec![
        Cell::Key(RowKey::new(LAND_KEY.encode())),
        Cell::Empty,
        Cell::Int(100),
        Cell::Int(131),
        Cell::Int(1),
        Cell::Int(9),
        Cell::Int(3),
        Cell::Text(TextValue::Known(Text::new("ATT").unwrap())),
        Cell::Text(TextValue::Known(Text::new(encode_spans(&spans)).unwrap())),
        Cell::Empty,
    ];
    Row { position: 0, occurrence: Occurrence { born: 100, id: 0, index: Vec::new(), cells, children: Vec::new(), amended: None } }
}

fn sample_land_course() -> LandBattleCourse {
    LandBattleCourse {
        key: LAND_KEY,
        start_hour: 100,
        start_exact: true,
        end_hour: Some(131),
        end_seen: true,
        end_missing: None,
        province: Some(9),
        place: Some("River Crossing".into()),
        place_missing: None,
        terrain: Some("Forest".into()),
        terrain_missing: None,
        result: BattleResult::AttackerWon,
        result_missing: None,
        final_countries: [vec![3], vec![4]],
        final_countries_unknown: [false, false],
        peak_divisions: [Some(6), Some(4)],
        men_missing: None,
        ic_missing: None,
        runs: vec![
            CourseRun {
                first_hour: 100,
                last_hour: 110,
                divisions: [Some(5), Some(4)],
                men: [Ok(48_000), Ok(36_000)],
                countries: [vec![3], vec![4]],
                countries_unknown: [false, false],
            },
            CourseRun {
                first_hour: 116,
                last_hour: 130,
                divisions: [Some(6), Some(3)],
                men: [Ok(54_000), Ok(24_000)],
                countries: [vec![3], vec![4]],
                countries_unknown: [false, false],
            },
        ],
        reads: vec![
            LossRead {
                hour: 105,
                terminal: false,
                manpower: [Ok(1_200), Ok(2_400)],
                ic_fixed5: [Ok(500_000), Ok(900_000)],
                equipment: [
                    Ok(vec![EquipmentEntry {
                        variant: 10,
                        name: Some("Rifle Mk I".into()),
                        name_missing: None,
                        amount_raw: 1_000_000,
                        ic_fixed5: Some(500_000),
                    }]),
                    Ok(vec![EquipmentEntry {
                        variant: 20,
                        name: Some("Artillery Mk I".into()),
                        name_missing: None,
                        amount_raw: 300_000,
                        ic_fixed5: Some(900_000),
                    }]),
                ],
            },
            LossRead {
                hour: 131,
                terminal: true,
                manpower: [Ok(3_500), Ok(7_800)],
                ic_fixed5: [Ok(1_250_000), Ok(2_400_000)],
                equipment: [
                    Ok(vec![
                        EquipmentEntry {
                            variant: 10,
                            name: Some("Rifle Mk I".into()),
                            name_missing: None,
                            amount_raw: 2_000_000,
                            ic_fixed5: Some(1_000_000),
                        },
                        EquipmentEntry {
                            variant: 11,
                            name: Some("Rifle Mk I".into()),
                            name_missing: None,
                            amount_raw: 500_000,
                            ic_fixed5: Some(250_000),
                        },
                    ]),
                    Ok(vec![EquipmentEntry {
                        variant: 20,
                        name: Some("Artillery Mk I".into()),
                        name_missing: None,
                        amount_raw: 800_000,
                        ic_fixed5: Some(2_400_000),
                    }]),
                ],
            },
        ],
        progress: Vec::new(),
        gaps: vec![HourSpan { first: 111, last: 115 }],
    }
}

struct Bench {
    renderer: Renderer,
    tokens: Tokens,
    text: Arc<TextSystem>,
    details: Details,
    battles: Battles,
    ppp: f32,
    _gpu: app_shell::shell::Gpu,
}

impl Bench {
    fn new() -> Self {
        let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
        let text = Arc::new(TextSystem::bundled_only());
        let renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(1.0).expect("scale"));
        let mut details = Details::default();
        details.step(DetailsEvent::Shown(Some(shown())));
        details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
        let mut battles = Battles::default();
        battles.set_reduced(true);
        Self { renderer, tokens, text, details, battles, ppp: 1.0, _gpu: gpu }
    }

    fn reset(&mut self) {
        self.details = Details::default();
        self.details.step(DetailsEvent::Shown(Some(shown())));
        self.details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
        self.battles.set_reduced(true);
        self.battles.follow(&self.details, &mut self.renderer, &BattleView::default());
        self.sync();
    }

    fn open_land(&mut self, as_of: i32) -> DetailId {
        let want = self.ask_land(as_of);
        self.link_land(&want)
    }

    fn ask_land(&mut self, as_of: i32) -> battle::Wanted {
        let subject = battle::subject(&LAND_KEY.encode(), OccurrenceId { born: 100, id: 0 });
        self.details.step(DetailsEvent::Open(opening(battle::LAND, &subject, battle::LAND_TITLE, as_of)));
        let id = self.details.top().expect("opened").id;
        let wanted = self.battles.follow(&self.details, &mut self.renderer, &BattleView::default());
        wanted.into_iter().find(|w| w.id == id).expect("link wanted")
    }

    fn link_land(&mut self, want: &battle::Wanted) -> DetailId {
        let id = want.id;
        let mut read = |hour: i32, ask: Ask| {
            Ok(Page { hour, ask, total: 1, bounded: false, rows: vec![land_link_row()], gaps: Vec::new(), light: None, cost: Default::default() })
        };
        let linked = battle::resolve(want.kind, &want.subject, &Scope::new("r1", 1), want.as_of, HourSpan { first: 0, last: 1000 }, &mut read).expect("link read");
        self.battles.linked(id, linked);
        let courses = self.battles.follow_courses(&self.details);
        assert!(courses.iter().any(|c| c.id == id && c.kind == BattleKind::Land));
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
        let px = Rect::new((view.x * self.ppp).round(), (view.y * self.ppp).round(), (view.right() * self.ppp).round(), (view.bottom() * self.ppp).round());
        let resolve = |slot: u32| match slot {
            3 => Some(Country { name: "Northern Republic".to_owned(), art: None }),
            4 => Some(Country { name: "Southern Union".to_owned(), art: None }),
            _ => None,
        };
        self.battles
            .sync(&self.details, px, &mut self.renderer, &self.tokens, &*self.text, &NoArt, self.ppp, 1, None, None, &resolve, 7)
            .expect("sync battle windows");
        for (id, rect) in self.battles.take_resizes() {
            self.details.step(DetailsEvent::Resize { id, rect });
        }
        crate::common::see(&mut self.details, |window| self.battles.ready(window));
    }

    fn settled(&mut self, id: DetailId) -> Area {
        for _ in 0..8 {
            let before = self.details.window(id).unwrap().rect;
            self.sync();
            if self.details.window(id).is_some_and(|window| window.seen && window.rect == before) {
                return before;
            }
        }
        panic!("the window never came to rest where it is seen: {:?}", self.details.window(id))
    }

    fn open_sinking(&mut self, retryable: bool) -> DetailId {
        let subject = encode_sinking_subject(105, OccurrenceId { born: 105, id: 1 });
        self.details.step(DetailsEvent::Open(opening(battle::SINKING, &subject, battle::SINKING_TITLE, 200)));
        let id = self.details.top().unwrap().id;
        let _ = self.battles.follow(&self.details, &mut self.renderer, &BattleView::default());
        self.sync();
        assert_eq!(self.details.waiting().map(|window| window.id), Some(id), "nothing is shown before it is known whether there is a battle");
        assert!(self.battles.access(&self.details, 1.0).iter().all(|window| window.id != id), "nor heard of");
        assert_eq!(self.details.find(battle::SINKING, &subject, 201).map(|window| window.id), Some(id), "a second press an hour later asks for the window that is already on its way");
        let resolution = SinkingResolution { summary: Some(sample_sinking(None)), linked: Err(game_model::battle_link::NO_BATTLE_FOR_SINKING.to_owned()), retryable };
        self.battles.sinking_resolved(id, Ok(resolution));
        id
    }

    fn nodes(&self, id: DetailId) -> Vec<app_shell::access::Node> {
        self.battles.access(&self.details, 1.0).into_iter().find(|window| window.id == id).expect("window announced").nodes
    }
}

struct NoArt;

impl widget_core::art::ArtAtlas for NoArt {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        None
    }
}

fn nothing_of_ours_over_the_game(bench: &Bench, id: DetailId) {
    let held = bench.battles.get(id).expect("window");
    let arranged = held.arranged.expect("laid out");
    let game = arranged.game;
    let window = bench.details.window(id).expect("window").rect;
    let over = |rect: Rect| rect.x1 > game.x0 && rect.x0 < game.x1 && rect.y1 > game.y0 && rect.y0 < game.y1;
    for node in bench.nodes(id) {
        if node.key != battle::key(Hit::Game) {
            assert!(!over(node.bounds), "{} sits on the game's window: {:?} over {game:?}", node.name, node.bounds);
        }
    }
    let inside = [window.x + (game.x0 + game.x1) / 2.0, window.y + (game.y0 + game.y1) / 2.0];
    assert_eq!(bench.battles.at(&bench.details, inside).map(|(_, _, hit)| hit), Some(Hit::Game), "the game's window takes its own pointer");
}

fn a_land_battle_shows_the_game_window_beside_its_details_and_the_result_only_once_the_game_wrote_it(bench: &mut Bench) {
    bench.reset();
    let id = bench.open_land(200);
    bench.battles.land_course_loaded(id, Ok(Some(sample_land_course())));
    bench.sync();
    bench.sync();
    assert_eq!(bench.battles.borrow_map(&bench.details), Borrow::Read, "the game's window reads what the campaign map has loaded, and leaves the map where it is");
    assert!(bench.battles.lend(&bench.details).is_none(), "the Details side lends the map nowhere");

    let nodes = bench.nodes(id);
    let title = nodes.iter().find(|n| n.name == "River Crossing").expect("header names the recorded place");
    assert!(title.value.as_deref().is_some_and(|v| v.contains("Forest")), "land summary carries the terrain: {:?}", title.value);
    assert!(nodes.iter().any(|n| n.role == egui::accesskit::Role::Tab && n.name == battle::DETAILS_TAB));
    assert!(nodes.iter().any(|n| n.role == egui::accesskit::Role::Tab && n.name == battle::MAP_TAB));
    assert!(!nodes.iter().any(|n| n.name == battle::ATTACKER_WON || n.name == battle::DEFENDER_WON), "an ongoing hour shows no result");
    let attacker = nodes.iter().find(|n| n.name == battle_pane::ATTACKER).expect("attacker names");
    assert!(attacker.value.as_deref().is_some_and(|v| v.contains("Northern Republic")));
    nothing_of_ours_over_the_game(&bench, id);

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(105.0);
    bench.sync();
    let nodes = bench.nodes(id);
    let casualties = nodes.iter().find(|n| n.name == battle_pane::CASUALTIES && n.role == egui::accesskit::Role::Row).expect("hero row");
    assert_eq!(casualties.value.as_deref(), Some("Attacker 1,200, Defender 2,400"));
    let men = nodes.iter().find(|n| n.name == battle_pane::MEN).expect("men row");
    assert_eq!(men.value.as_deref(), Some("Attacker 48,000, Defender 36,000"));
    let joined = nodes.iter().find(|n| n.name == battle_pane::DIVISIONS_JOINED).expect("divisions joined row");
    assert_eq!(joined.value.as_deref(), Some(&*format!("Attacker {BLANK_VALUE}, Defender {BLANK_VALUE}")), "before the hours are read, joined is not recorded, never zero");

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(131.0);
    bench.sync();
    let nodes = bench.nodes(id);
    let chip = nodes.iter().find(|n| n.name == battle::ATTACKER_WON).expect("the result chip appears when the battle ends");
    assert!(chip.value.is_some(), "the chip names the end hour");
    assert!(nodes.iter().any(|n| n.name == battle_pane::ATTACKER && n.value.as_deref().is_some_and(|v| v.ends_with(battle_pane::WON))), "the winner's column says Won");

    bench.battles.get_mut(id).unwrap().press(Hit::Side(Side::Map));
    bench.sync();
    assert!(bench.battles.borrow_map(&bench.details) == Borrow::Show && bench.battles.lend(&bench.details).is_some(), "the Map side borrows the campaign map for the pane");
    assert_eq!(bench.battles.lend(&bench.details).unwrap().body, bench.battles.get(id).unwrap().pane().unwrap(), "the map fills the pane, never the game's window");

    let wide = bench.details.window(id).unwrap().rect;
    bench.battles.get_mut(id).unwrap().press(Hit::Panel);
    bench.sync();
    bench.sync();
    let narrow = bench.details.window(id).unwrap().rect;
    assert!(bench.battles.get(id).unwrap().pane().is_none() && narrow.w < wide.w, "the panel button hides the pane and the window narrows");
    let game = bench.battles.get(id).unwrap().arranged.unwrap().game;
    assert!((narrow.x + (game.x0 + game.x1) / 2.0 - (wide.x + game.width() / 2.0)).abs() < 1.0, "the window stays centred on the battle");
    assert!(bench.battles.borrow_map(&bench.details) == Borrow::Read && bench.battles.lend(&bench.details).is_none(), "a collapsed pane gives the map back while the game's window still reads from it");
    let held = bench.battles.get(id).unwrap();
    let saved = held.saved(&held.saved(&BattleView::default(), Hit::Panel).unwrap(), Hit::Side(Side::Map)).unwrap();
    assert!(saved.collapsed && saved.land == app_state::settings::BattleSide::Map, "the side and the collapse are saved");
}

fn sections_fold_and_toggle_and_reopen_as_they_were_left(bench: &mut Bench) {
    bench.reset();
    let id = bench.open_land(200);
    bench.battles.land_course_loaded(id, Ok(Some(sample_land_course())));
    bench.sync();
    let held = bench.battles.get_mut(id).unwrap();
    assert!(held.is_open(Section::Course) && !held.is_open(Section::Equipment));
    held.press(Hit::Fold(Section::Equipment));
    held.press(Hit::Segment(Section::Course, 4));
    held.clock.as_mut().unwrap().seek(131.0);
    let meanwhile = BattleView { folds: [("land.Tactics".to_owned(), true)].into(), ..BattleView::default() };
    let saved = held.saved(&held.saved(&meanwhile, Hit::Fold(Section::Equipment)).unwrap(), Hit::Segment(Section::Course, 4)).unwrap();
    assert_eq!(saved.folds, [("land.Equipment".to_owned(), true), ("land.Tactics".to_owned(), true)].into(), "a press saves its own section and leaves what changed since the window opened");
    assert_eq!(saved.choices.get("land.Course"), Some(&4));
    bench.sync();
    bench.sync();
    let nodes = bench.nodes(id);
    assert!(nodes.iter().any(|n| n.role == egui::accesskit::Role::Tab && n.name == battle_pane::PROGRESS && n.value.as_deref() == Some("selected")));
    assert!(nodes.iter().any(|n| n.name == "Rifle Mk I"), "an open Equipment Lost lists its designs");
    let subject = battle::subject(&LAND_KEY.encode(), OccurrenceId { born: 100, id: 1 });
    bench.details.step(DetailsEvent::Open(opening(battle::LAND, &subject, battle::LAND_TITLE, 201)));
    let again = bench.details.top().unwrap().id;
    let _ = bench.battles.follow(&bench.details, &mut bench.renderer, &saved);
    let reopened = bench.battles.get(again).unwrap();
    assert!(reopened.is_open(Section::Equipment) && reopened.chosen(Section::Course) == 4, "a new window opens with the saved folds and choices");
}

fn equipment_lost_reads_the_games_names_and_a_closed_section_reads_as_its_title(bench: &mut Bench) {
    bench.reset();
    let id = bench.open_land(200);
    let mut course = sample_land_course();
    for read in &mut course.reads {
        for entry in read.equipment.iter_mut().flat_map(|side| side.as_mut().unwrap()) {
            entry.name = Some("infantry_equipment_1".into());
        }
    }
    bench.battles.land_course_loaded(id, Ok(Some(course)));
    let design_names = Arc::new([(10, "Long Rifle".to_owned()), (11, "Short Rifle".to_owned())].into());
    bench.battles.rows_loaded(id, Ok(Arc::new(app_shell::details::battle_rows::BattleRows { design_names, ..Default::default() })));
    let held = bench.battles.get_mut(id).unwrap();
    held.press(Hit::Fold(Section::Equipment));
    held.clock.as_mut().unwrap().seek(131.0);
    bench.sync();
    bench.sync();
    let nodes = bench.nodes(id);
    let units = |name: &str| nodes.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("{name} is listed")).value.clone().unwrap();
    assert!(units("Long Rifle").contains("20") && units("Short Rifle").contains('5'), "two designs of one type are two rows");
    assert!(nodes.iter().any(|n| n.name == "infantry_equipment_1"), "a design the recording cannot name keeps what was recorded");

    let tabs = |bench: &Bench| bench.nodes(id).iter().filter(|n| n.role == egui::accesskit::Role::Tab && [battle_pane::CASUALTIES, battle_pane::PROGRESS].contains(&n.name.as_str())).count();
    assert_eq!(tabs(bench), 2);
    bench.battles.get_mut(id).unwrap().press(Hit::Fold(Section::Course));
    bench.sync();
    bench.sync();
    assert_eq!(tabs(bench), 0, "a closed section offers no choices for what it hides");
}

#[test]
fn an_unnamed_design_takes_its_makers_name_for_the_type() {
    use replay_data::rows::{TableId, TableRows, VariantDefinitionRow};
    use replay_frame::frame::TableView;

    let countries = [dashboard_base::test_fixtures::NamedCountry { id: 5, slot: 3, tag: "NOR", name_tag: "NOR", colour: [1.0; 3], group: "neutrality", military: 0 }];
    let mut frame = dashboard_base::test_fixtures::named_frame(100, &countries);
    let tokens = dashboard_base::test_fixtures::designs_frame(100, &[(7, "rifle_1")], &[]);
    frame.tables[TableId::LexicalTokens.index()] = tokens.tables[TableId::LexicalTokens.index()].clone();
    let design = |id, creator_link, name: &str| VariantDefinitionRow { id, equipment_token: 7, creator_link, display_name: name.as_bytes().to_vec(), ..Default::default() };
    let designs = vec![design(1, 5, ""), design(2, 0, ""), design(3, 5, "Trench Special")];
    frame.tables[TableId::VariantDefinitions.index()] = TableView::Complete(TableRows::VariantDefinitions(designs)).into();
    let mut names = dataset::Names::default();
    names.insert("rifle_1", "Rifle I");
    names.insert("NOR_rifle_1", "Northern Rifle");
    let named = app_shell::details::battle_rows::design_names(&frame, &names).unwrap();
    assert_eq!(named, [(1, "Northern Rifle".to_owned()), (2, "Rifle I".to_owned())].into(), "a design with its own name keeps it as recorded");
}

#[test]
fn a_battle_chart_marks_whole_numbers() {
    for most in 1..=2_000 {
        let top = battle_pane::nice(f64::from(most));
        assert!(top >= f64::from(most) && (top / 2.0).fract() == 0.0, "{most} is drawn to {top}");
    }
}

fn land_battle_details_failed_read_exposes_a_clickable_retry_that_requeues_the_course(bench: &mut Bench) {
    bench.reset();
    let id = bench.open_land(200);
    bench.battles.land_course_loaded(id, Err("disk read interrupted".into()));
    bench.sync();
    bench.sync();

    let access = bench.battles.access(&bench.details, 1.0);
    let retry = access[0]
        .nodes
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Button && n.name == battle_pane::TRY_AGAIN)
        .expect("retry button is announced");
    assert_eq!(bench.battles.hit_of(id, retry.key), Some(Hit::Retry));
    let win = bench.details.window(id).unwrap().rect;
    let cx = win.x + f32::midpoint(retry.bounds.x0, retry.bounds.x1);
    let cy = win.y + f32::midpoint(retry.bounds.y0, retry.bounds.y1);
    assert_eq!(bench.battles.at(&bench.details, [cx, cy]).map(|(_, _, hit)| hit), Some(Hit::Retry));

    assert!(bench.battles.get_mut(id).unwrap().press(Hit::Retry));
    let requeued = bench.battles.follow_courses(&bench.details);
    assert!(requeued.iter().any(|w| w.id == id && w.kind == BattleKind::Land), "pressing Try again re-requests the course");
}

fn sample_naval_detail(long_ships: bool, status: NavalBattleStatus) -> NavalBattleDetail {
    let ships = if long_ships {
        (0..40)
            .map(|i| NavalNamedShip {
                sink_hour: 102 + (i % 10),
                known_at: 102 + (i % 10),
                name: Some(format!("BNS Ship {i:02}")),
                class_name: Some("Destroyer".into()),
                cause: Some("Sunk by ANS Spear".into()),
                cause_missing: None,
            })
            .collect()
    } else {
        vec![NavalNamedShip {
            sink_hour: 105,
            known_at: 105,
            name: Some("BNS Valkor".into()),
            class_name: Some("Destroyer".into()),
            cause: Some("Sunk by ANS Spear".into()),
            cause_missing: None,
        }]
    };
    NavalBattleDetail {
        key: NavalBattleKey::Live { combat: 77, first_hour: 100 },
        start_hour: 100,
        end_hour: (status != NavalBattleStatus::Ongoing).then_some(120),
        end_seen: status != NavalBattleStatus::Ongoing,
        province: Some(500),
        port_strike: false,
        place: Some("North Strait".into()),
        place_missing: None,
        status,
        result_hour: matches!(status, NavalBattleStatus::AttackerWon | NavalBattleStatus::DefenderWon).then_some(120),
        final_countries: [vec![3], vec![4]],
        final_countries_missing: [None, None],
        reads: vec![
            NavalCourseRead {
                hour: 100,
                status: NavalBattleStatus::Ongoing,
                resulted: false,
                ships: [Some(12), Some(8)],
                convoys: [Some(0), None],
                ships_sunk: [Some(0), Some(1)],
                convoys_sunk: [Some(0), None],
                ic_fixed5: [Some(0), Some(350_000)],
                countries: [vec![3], vec![4]],
                countries_missing: [None, None],
            },
            NavalCourseRead {
                hour: 120,
                status,
                resulted: matches!(status, NavalBattleStatus::AttackerWon | NavalBattleStatus::DefenderWon),
                ships: [Some(12), Some(8)],
                convoys: [Some(0), Some(4)],
                ships_sunk: [Some(1), Some(3)],
                convoys_sunk: [Some(0), Some(2)],
                ic_fixed5: [Some(150_000), Some(1_050_000)],
                countries: [vec![3], vec![4]],
                countries_missing: [None, None],
            },
        ],
        fleet_reads: vec![NavalFleetRead {
            hour: 100,
            sides: [
                NavalFleetSide { names: vec!["First Battle Fleet".into()], unknown: None },
                NavalFleetSide { names: vec!["Home Defence Squadron".into()], unknown: None },
            ],
        }],
        named_ships: ships,
        ship_read: Some(120),
        gaps: Vec::new(),
        unavailable: None,
    }
}

fn naval_selection(initial_hour: i32) -> BattleSelection {
    BattleSelection {
        scope: Scope::new("r1", 1),
        occurrence: OccurrenceId { born: 100, id: 0 },
        kind: BattleKind::Naval,
        combat: Some(77),
        live_spans: vec![HourSpan { first: 100, last: 119 }],
        province: Some(500),
        lead_slot: Some(3),
        lead_tag: Some("ATT".into()),
        lead_missing: None,
        result: None,
        start_hour: 100,
        end_hour: Some(120),
        end_seen: true,
        as_of_hour: 200,
        playback_span: HourSpan::new(100, 120),
        initial_hour,
        within_hour: false,
    }
}

fn sample_sinking(combat_ref: Option<u64>) -> SinkingSummary {
    SinkingSummary {
        occurrence: OccurrenceId { born: 105, id: 0 },
        sink_hour: 105,
        ship: Some("BNS Valkor".into()),
        ship_missing: None,
        class_name: Some("Destroyer".into()),
        class_missing: None,
        victim_slot: Some(4),
        victim_missing: None,
        killer_slot: Some(3),
        killer_missing: None,
        sea_zone: Some("North Strait".into()),
        sea_zone_missing: None,
        cause: Some("Sunk by ANS Spear".into()),
        cause_missing: None,
        combat_ref,
        battle_missing: combat_ref.is_none().then(|| game_model::battle_link::NO_BATTLE_FOR_SINKING.to_owned()),
    }
}

fn a_naval_battle_without_a_result_row_shows_no_result_and_counts_convoys_only_when_there_are_any(bench: &mut Bench) {
    bench.reset();
    let subject = battle::subject("combat:77:100", OccurrenceId { born: 100, id: 0 });
    bench.details.step(DetailsEvent::Open(opening(battle::NAVAL, &subject, battle::NAVAL_TITLE, 200)));
    let id = bench.details.top().unwrap().id;
    let wanted = bench.battles.follow(&bench.details, &mut bench.renderer, &BattleView::default());
    assert!(wanted.iter().any(|w| w.id == id && w.kind == BattleKind::Naval && !w.sinking));
    bench.battles.linked(id, Ok(naval_selection(100)));
    let courses = bench.battles.follow_courses(&bench.details);
    assert!(courses.iter().any(|c| c.id == id && c.kind == BattleKind::Naval));
    let rows = bench.battles.follow_rows();
    assert!(rows.iter().any(|w| w.id == id && w.combat == 77 && w.hours == HourSpan { first: 100, last: 120 }), "the battle's own hours are walked once");
    assert!(bench.battles.follow_rows().is_empty(), "and not asked for again while they load");
    bench.battles.naval_detail_loaded(id, Ok(Some(sample_naval_detail(true, NavalBattleStatus::Unknown))));
    bench.sync();
    bench.sync();
    let nodes = bench.nodes(id);
    let sunk = nodes.iter().find(|n| n.name == battle_pane::SHIPS_SUNK && n.role == egui::accesskit::Role::Row).expect("hero row");
    assert_eq!(sunk.value.as_deref(), Some("Attacker 0, Defender 1"));
    assert!(!nodes.iter().any(|n| n.name == battle_pane::CONVOYS), "no convoys at the first hour, so no convoy row");
    nothing_of_ours_over_the_game(&bench, id);

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(120.0);
    bench.sync();
    let nodes = bench.nodes(id);
    assert!(nodes.iter().any(|n| n.name == battle_pane::CONVOYS && n.value.as_deref() == Some("Attacker 0, Defender 4")), "convoys appear once a side has some");
    assert!(!nodes.iter().any(|n| n.name == battle::ATTACKER_WON || n.name == battle::DEFENDER_WON), "a battle the game wrote no result for has no result anywhere");

    let won = battle::subject("combat:77:100", OccurrenceId { born: 100, id: 1 });
    bench.details.step(DetailsEvent::Open(opening(battle::NAVAL, &won, battle::NAVAL_TITLE, 200)));
    let won_id = bench.details.top().unwrap().id;
    let _ = bench.battles.follow(&bench.details, &mut bench.renderer, &BattleView::default());
    bench.battles.linked(won_id, Ok(naval_selection(120)));
    bench.battles.naval_detail_loaded(won_id, Ok(Some(sample_naval_detail(false, NavalBattleStatus::DefenderWon))));
    bench.sync();
    bench.sync();
    assert!(bench.nodes(won_id).iter().any(|n| n.name == battle::DEFENDER_WON), "a written Defender Won shows its chip");
}

fn sinking_window_starts_at_sinking_hour_when_linked_and_keeps_own_facts_when_unlinked(bench: &mut Bench) {
    bench.reset();

    let linked_subject = encode_sinking_subject(105, OccurrenceId { born: 105, id: 0 });
    bench.details.step(DetailsEvent::Open(opening(battle::SINKING, &linked_subject, battle::SINKING_TITLE, 200)));
    let linked_id = bench.details.top().unwrap().id;
    let wanted = bench.battles.follow(&bench.details, &mut bench.renderer, &BattleView::default());
    assert!(wanted.iter().any(|w| w.id == linked_id && w.sinking));
    bench.battles.sinking_resolved(
        linked_id,
        Ok(SinkingResolution {
            summary: Some(sample_sinking(Some(77))),
            linked: Ok((naval_selection(105), NavalBattleKey::Live { combat: 77, first_hour: 100 })),
            retryable: false,
        }),
    );
    assert_eq!(bench.battles.get(linked_id).unwrap().clock.as_ref().unwrap().hour(), 105, "linked sinking starts at the sinking hour, not battle start");
    let courses = bench.battles.follow_courses(&bench.details);
    assert!(courses.iter().any(|c| c.id == linked_id && c.kind == BattleKind::Naval));
    bench.battles.naval_detail_loaded(linked_id, Ok(Some(sample_naval_detail(false, NavalBattleStatus::AttackerWon))));
    bench.sync();
    assert!(bench.nodes(linked_id).iter().any(|n| n.name == "BNS Valkor · North Strait"));

    let unlinked_id = bench.open_sinking(false);
    assert!(!bench.battles.get(unlinked_id).unwrap().wants_view(), "unlinked sinking asks for no battle viewer");
    let window = bench.settled(unlinked_id);
    let access = bench.battles.access(&bench.details, 1.0);
    let win = access.iter().find(|w| w.id == unlinked_id).expect("unlinked window");
    assert!(
        win.nodes.iter().any(|n| n.name == naval_battle::BATTLE_NOT_AVAILABLE && n.value.is_none()),
        "unlinked sinking says no battle is available and gives no reason"
    );
    assert!(win.nodes.iter().any(|n| n.name == "Ship" && n.value.as_deref() == Some("BNS Valkor")), "sinking keeps its own facts");
    assert!(win.nodes.iter().any(|n| n.name == "Victim" && n.value.as_deref() == Some("Southern Union")));
    assert!(!win.nodes.iter().any(|n| n.name == battle::PLAY || n.name == battle::MAP_TAB || n.name == battle::BATTLE_WINDOW), "and nothing of a battle it does not have");
    let arranged = bench.battles.get(unlinked_id).unwrap().arranged.unwrap();
    assert!(arranged.game.width() == 0.0 && arranged.transport.height() == 0.0 && arranged.pane.is_some_and(|pane| pane.height() > 0.0), "{arranged:?}");
    assert!((window.w - arranged.size.0).abs() < 1.0 && (window.h - arranged.size.1).abs() < 1.0 && window.h < 400.0, "the window is as large as its facts: {window:?}");
    assert!((window.x + window.w / 2.0 - 640.0).abs() < 1.0, "in the middle: {window:?}");

    bench.details.step(DetailsEvent::Drag { id: unlinked_id, dx: 150.0, dy: 60.0 });
    let moved = bench.settled(unlinked_id);
    bench.battles.forget();
    assert_eq!(bench.settled(unlinked_id), moved, "a window that was moved stays there when the graphics device is replaced");
}

fn a_window_of_facts_fits_a_narrow_view_and_the_keyboard_visits_only_what_it_has(bench: &mut Bench) {
    bench.reset();
    let wide = bench.open_sinking(true);
    let facts = bench.settled(wide);
    let stops: Vec<Hit> = std::iter::from_fn(|| {
        let held = bench.battles.get_mut(wide).unwrap();
        held.focus_next(false).then(|| held.focus.unwrap())
    })
    .collect();
    assert_eq!(stops, [Hit::Close, Hit::Retry]);
    bench.reset();
    bench.details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 780.0, 700.0)));
    let narrow = bench.open_sinking(true);
    let window = bench.settled(narrow);
    assert_eq!((window.w, window.h), (facts.w, facts.h), "without a picture there is nothing to give room to, so the facts are whole in a narrow view too");
}

fn a_sunk_ship_whose_read_does_not_answer_says_so_in_a_window_with_room_for_it(bench: &mut Bench) {
    bench.reset();
    let subject = encode_sinking_subject(105, OccurrenceId { born: 105, id: 1 });
    bench.details.step(DetailsEvent::Open(opening(battle::SINKING, &subject, battle::SINKING_TITLE, 200)));
    let id = bench.details.top().unwrap().id;
    let _ = bench.battles.follow(&bench.details, &mut bench.renderer, &BattleView::default());
    bench.details.step(DetailsEvent::Late(id));
    let window = bench.settled(id);
    bench.battles.forget();
    bench.lay_out();
    let nodes = bench.nodes(id);
    let line = nodes.iter().find(|node| node.name == naval_battle::READING_SINKING).unwrap_or_else(|| panic!("the window says that it is loading: {:?}", nodes.iter().map(|node| &node.name).collect::<Vec<_>>())).bounds;
    assert!(line.height() >= 16.0 && line.y1 <= window.h, "the line has its room inside the window, also when the graphics device was replaced meanwhile: {line:?} in {window:?}");
}

fn a_battle_is_there_once_it_is_known_which_one_it_is(bench: &mut Bench) {
    bench.reset();
    let want = bench.ask_land(200);
    bench.sync();
    assert_eq!(bench.details.waiting().map(|window| window.id), Some(want.id), "it neither pauses nor takes the keyboard before");
    assert!(bench.battles.panes(&bench.details, [1600, 1000], None).is_empty() && bench.battles.access(&bench.details, 1.0).is_empty());
    bench.battles.set_reduced(false);
    assert_eq!(bench.battles.loading(&bench.details, &bench.tokens), None, "no frame is drawn for dots that nobody sees");
    bench.battles.set_reduced(true);
    let id = bench.link_land(&want);
    let place = bench.settled(id);
    bench.battles.set_reduced(false);
    assert!(bench.battles.loading(&bench.details, &bench.tokens).is_some(), "once it is seen, the dots run while the rest is read");
    bench.battles.set_reduced(true);
    for _ in 0..3 {
        bench.lay_out();
        assert_eq!(bench.details.window(id).unwrap().rect, place, "it stays where it was first seen");
    }
}

fn a_battle_in_a_narrow_view_at_a_fractional_scale_is_seen_and_comes_to_rest(bench: &mut Bench) {
    bench.reset();
    bench.ppp = 0.9;
    bench.details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 795.0, 700.0)));
    let id = bench.open_land(200);
    let window = bench.settled(id);
    assert_eq!((window.w, window.h), (795.0, 700.0), "it fills the view");
    bench.ppp = 1.0;
}

fn naval_hover_read_enriches_tooltip_and_rejects_late_replies_after_hover_moves() {
    app_shell::install();
    let mut reads: Reads<NavalBattleDetail> = Reads::default();
    let owner_a = Owner::Hover { placement: PlacementId(9), key: 1 };
    let owner_b = Owner::Hover { placement: PlacementId(9), key: 2 };
    let key_a = ReadKey { owner: owner_a.clone(), descriptor: "naval.battle-details".into(), parameters: "combat:77:100@100.0".into(), hours: (200, 200) };
    let key_b = ReadKey { owner: owner_b.clone(), descriptor: "naval.battle-details".into(), parameters: "combat:88:110@110.0".into(), hours: (200, 200) };

    reads.hover(Some(&owner_a));
    let ticket_a = reads.want(key_a.clone()).expect("first hover asks once");
    assert!(reads.want(key_a.clone()).is_none(), "in-flight hover does not duplicate requests");
    let loading_rows = naval_battle::hover_tooltip_rows(reads.get(&key_a).unwrap(), 200);
    assert_eq!(loading_rows[0].label, app_shell::missing::BUSY);

    reads.hover(Some(&owner_b));
    let ticket_b = reads.want(key_b.clone()).expect("moving hover asks for the new row");
    assert!(!reads.arrived(ticket_a, Read::Ready(Arc::new(sample_naval_detail(false, NavalBattleStatus::AttackerWon)))), "late reply for the left row is dropped");

    assert!(reads.arrived(ticket_b, Read::Ready(Arc::new(sample_naval_detail(false, NavalBattleStatus::AttackerWon)))));
    let rows = naval_battle::hover_tooltip_rows(reads.get(&key_b).unwrap(), 200);
    let value = |label| rows.iter().find(|r| r.label == label).unwrap().value.printed().0;
    assert_eq!(value(naval_battle::ATTACKING_FLEETS), "First Battle Fleet");
    assert_eq!(value(naval_battle::DEFENDING_FLEETS), "Home Defence Squadron");
    assert_eq!(value(naval_battle::NAMED_SHIPS_LOST), "BNS Valkor (Destroyer)");

    reads.hover(None);
    assert_eq!(reads.held(), 0, "leaving hover frees held naval detail reads");
}

fn a_closed_battle_window_keeps_drawing_while_it_fades_and_then_leaves_the_renderer(bench: &mut Bench) {
    bench.reset();
    bench.battles.set_reduced(false);
    let id = bench.open_land(200);
    bench.battles.land_course_loaded(id, Ok(Some(sample_land_course())));
    bench.lay_out();
    assert!(bench.details.waiting().is_some(), "a window that is still too faint to be seen is not there for anybody");
    let mut frames = 0;
    while bench.details.waiting().is_some() && frames < 1_000_000 {
        bench.lay_out();
        frames += 1;
    }
    assert!(bench.details.waiting().is_none() && bench.battles.get(id).unwrap().opacity() >= 0.5, "it is there once it can be seen");
    let size = [1600, 1000];
    assert!(bench.battles.panes(&bench.details, size, None).iter().any(|pane| pane.id == id), "an open window is drawn");
    bench.details.step(DetailsEvent::Close(id));
    bench.battles.follow(&bench.details, &mut bench.renderer, &BattleView::default());
    bench.sync();
    assert!(bench.battles.animating(), "a closing window keeps the frames coming");
    assert!(bench.battles.panes(&bench.details, size, None).iter().any(|pane| pane.id == id), "the closed window is still drawn on the next frame, fading out");
    bench.battles.set_reduced(true);
    bench.sync();
    assert!(!bench.battles.animating());
    assert!(bench.battles.panes(&bench.details, size, None).iter().all(|pane| pane.id != id));
}

#[test]
fn battle_windows_cover_land_naval_sinking_hover_retry_and_fade() {
    app_shell::install();
    let mut bench = Bench::new();
    a_land_battle_shows_the_game_window_beside_its_details_and_the_result_only_once_the_game_wrote_it(&mut bench);
    sections_fold_and_toggle_and_reopen_as_they_were_left(&mut bench);
    equipment_lost_reads_the_games_names_and_a_closed_section_reads_as_its_title(&mut bench);
    land_battle_details_failed_read_exposes_a_clickable_retry_that_requeues_the_course(&mut bench);
    a_naval_battle_without_a_result_row_shows_no_result_and_counts_convoys_only_when_there_are_any(&mut bench);
    sinking_window_starts_at_sinking_hour_when_linked_and_keeps_own_facts_when_unlinked(&mut bench);
    a_window_of_facts_fits_a_narrow_view_and_the_keyboard_visits_only_what_it_has(&mut bench);
    a_sunk_ship_whose_read_does_not_answer_says_so_in_a_window_with_room_for_it(&mut bench);
    a_battle_is_there_once_it_is_known_which_one_it_is(&mut bench);
    a_battle_in_a_narrow_view_at_a_fractional_scale_is_seen_and_comes_to_rest(&mut bench);
    naval_hover_read_enriches_tooltip_and_rejects_late_replies_after_hover_moves();
    a_closed_battle_window_keeps_drawing_while_it_fades_and_then_leaves_the_renderer(&mut bench);
}
