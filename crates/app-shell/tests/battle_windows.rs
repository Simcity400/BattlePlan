use std::sync::Arc;

use app_shell::details::battle::{self, Battles, Hit, Tab};
use app_shell::details::land_battle;
use app_state::details::{Area, DetailId, Details, DetailsEvent, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use app_state::Machine;
use dataset::log::Occurrence;
use dataset::log_read::{Ask, Page, Row};
use game_model::battle_link::{BattleKind, HourSpan, LandBattleKey, OccurrenceId, Scope, encode_spans};
use game_model::land_battle::{BattleResult, CourseRun, EquipmentEntry, LOSSES_SO_FAR, LandBattleCourse, LossRead};
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::model::{Cell, RowKey};
use widget_core::{Text, TextValue};

const LAND_KEY: LandBattleKey = LandBattleKey { combat: 42, start_hour: 100, result_only_hour: None };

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
        playing: false,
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
        Self { renderer, tokens, text, details, battles: Battles::default(), ppp: 1.0, _gpu: gpu }
    }

    fn open_land(&mut self, as_of: i32) -> DetailId {
        let subject = battle::subject(&LAND_KEY.encode(), OccurrenceId { born: 100, id: 0 });
        self.details.step(DetailsEvent::Open(opening(battle::LAND, &subject, battle::LAND_TITLE, as_of)));
        let id = self.details.top().expect("opened").id;
        let wanted = self.battles.follow(&self.details, &mut self.renderer);
        let want = wanted.into_iter().find(|w| w.id == id).expect("link wanted");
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
        let view = self.details.viewport().expect("viewport");
        let px = Rect::new(view.x * self.ppp, view.y * self.ppp, view.right() * self.ppp, view.bottom() * self.ppp);
        let resolve = |slot: u32| match slot {
            3 => Some("Northern Republic".to_owned()),
            4 => Some("Southern Union".to_owned()),
            _ => None,
        };
        self.battles
            .sync_with_countries(&self.details, px, &mut self.renderer, &self.tokens, &*self.text, self.ppp, 1, None, true, &resolve, 7)
            .expect("sync battle windows");
    }
}

#[test]
fn land_battle_details_tab_sides_and_local_clock_scrub_work_without_moving_the_campaign() {
    let mut bench = Bench::new();
    let id = bench.open_land(200);
    bench.battles.land_course_loaded(id, Ok(Some(sample_land_course())));
    bench.sync();

    let access = bench.battles.access(&bench.details, 1.0);
    let nodes = &access[0].nodes;
    assert!(nodes.iter().any(|n| n.name == "River Crossing"), "header adopts recorded place name");
    assert!(nodes.iter().any(|n| n.role == egui::accesskit::Role::Tab && n.name == battle::DETAILS_TAB));
    let atk = nodes.iter().find(|n| n.name == land_battle::ATTACKER_ROLE).expect("attacker side card");
    assert!(atk.value.as_deref().is_some_and(|v| v.contains("Northern Republic") && v.contains("48,000")));

    bench.battles.get_mut(id).unwrap().press(Hit::Tab(Tab::Details));
    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(105.0);
    bench.sync();

    let access = bench.battles.access(&bench.details, 1.0);
    let nodes = &access[0].nodes;
    let atk = nodes.iter().find(|n| n.name == land_battle::ATTACKER_ROLE).unwrap();
    assert!(atk.value.as_deref().is_some_and(|v| v.contains(LOSSES_SO_FAR)), "mid-battle losses are marked so far");
    assert!(nodes.iter().any(|n| n.name == land_battle::TERRAIN_LABEL && n.value.as_deref() == Some("Forest")));
    assert!(nodes.iter().any(|n| n.name == land_battle::RESULT_LABEL && n.value.as_deref() == Some("Under way at this hour")));

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(113.0);
    bench.sync();
    let access = bench.battles.access(&bench.details, 1.0);
    let atk_gap = access[0].nodes.iter().find(|n| n.name == land_battle::ATTACKER_ROLE).unwrap();
    assert!(atk_gap.value.as_deref().is_some_and(|v| v.contains("Not recorded")));

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(131.0);
    bench.sync();
    let access = bench.battles.access(&bench.details, 1.0);
    let nodes = &access[0].nodes;
    assert!(nodes.iter().any(|n| n.name == land_battle::RESULT_LABEL && n.value.as_deref() == Some("Attacker won")));
    assert!(nodes.iter().any(|n| n.name == "Rifle Mk I (2 designs)"), "same-name equipment designs merge cleanly");
    assert!(bench.battles.lend(&bench.details).is_none(), "Details tab never borrows the map");
}

#[test]
fn land_battle_details_failed_read_exposes_a_clickable_retry_that_requeues_the_course() {
    let mut bench = Bench::new();
    let id = bench.open_land(200);
    bench.battles.land_course_loaded(id, Err("disk read interrupted".into()));
    bench.battles.get_mut(id).unwrap().press(Hit::Tab(Tab::Details));
    bench.sync();

    let access = bench.battles.access(&bench.details, 1.0);
    let retry = access[0]
        .nodes
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Button && n.name == land_battle::TRY_AGAIN)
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
