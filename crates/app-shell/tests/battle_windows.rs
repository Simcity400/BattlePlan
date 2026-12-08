use std::sync::Arc;

use app_shell::details::battle::{self, Battles, Hit, SinkingResolution, Tab};
use app_shell::details::{land_battle, naval_battle};
use app_state::details::{Area, DetailId, Details, DetailsEvent, Opening, Origin, Owner, Read, ReadKey, Reads, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use app_state::Machine;
use dataset::log::Occurrence;
use dataset::log_read::{Ask, Page, Row};
use game_model::battle_link::{BattleKind, BattleSelection, HourSpan, LandBattleKey, NavalBattleKey, OccurrenceId, Scope, encode_spans};
use game_model::land_battle::{BattleResult, CourseRun, EquipmentEntry, LOSSES_SO_FAR, LandBattleCourse, LossRead};
use app_shell::missing::{DASH, RESULT_UNKNOWN};
use game_model::naval_battle::{
    CONVOYS_NOT_RECORDED, NavalBattleDetail, NavalBattleStatus, NavalCourseRead, NavalFleetRead, NavalFleetSide,
    NavalNamedShip, SinkingSummary, encode_sinking_subject,
};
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
    app_shell::install();
    let mut bench = Bench::new();
    let id = bench.open_land(200);
    bench.battles.land_course_loaded(id, Ok(Some(sample_land_course())));
    bench.sync();
    assert!(bench.battles.borrow_map(), "a battle window on its Battle tab draws from the page map");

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
    assert!(atk.value.as_deref().is_some_and(|v| !v.contains(LOSSES_SO_FAR) && !v.contains('≥')), "mid-battle losses are a plain number");
    assert!(nodes.iter().any(|n| n.name == land_battle::TERRAIN_LABEL && n.value.as_deref() == Some("Forest")));
    assert!(nodes.iter().any(|n| n.name == land_battle::RESULT_LABEL && n.value.as_deref() == Some("Under way at this hour")));
    assert!(!nodes.iter().any(|n| n.role == egui::accesskit::Role::Label && n.name.contains(&widget_core::date::format_date_time(105))), "the window states its hour once, on its own transport");

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(113.0);
    bench.sync();
    let access = bench.battles.access(&bench.details, 1.0);
    let atk_gap = access[0].nodes.iter().find(|n| n.name == land_battle::ATTACKER_ROLE).unwrap();
    assert!(atk_gap.value.as_deref().is_some_and(|v| v.contains(&format!("Casualties: {DASH}"))));

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(131.0);
    bench.sync();
    let access = bench.battles.access(&bench.details, 1.0);
    let nodes = &access[0].nodes;
    assert!(nodes.iter().any(|n| n.name == land_battle::RESULT_LABEL && n.value.as_deref() == Some("Attacker won")));
    assert!(nodes.iter().any(|n| n.name == "Rifle Mk I (2 designs)"), "same-name equipment designs merge cleanly");
    assert!(bench.battles.lend(&bench.details).is_none(), "Details tab never borrows the map");
    assert!(!bench.battles.borrow_map(), "so with every window on its Details tab the page map can be released");
}

#[test]
fn land_battle_details_failed_read_exposes_a_clickable_retry_that_requeues_the_course() {
    app_shell::install();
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

#[test]
fn naval_battle_keeps_hulls_and_convoys_separate_reports_unknown_result_and_scrolls_long_ship_lists() {
    app_shell::install();
    let mut bench = Bench::new();
    let subject = battle::subject("combat:77:100", OccurrenceId { born: 100, id: 0 });
    bench.details.step(DetailsEvent::Open(opening(battle::NAVAL, &subject, battle::NAVAL_TITLE, 200)));
    let id = bench.details.top().unwrap().id;
    let wanted = bench.battles.follow(&bench.details, &mut bench.renderer);
    assert!(wanted.iter().any(|w| w.id == id && w.kind == BattleKind::Naval && !w.sinking));
    bench.battles.linked(id, Ok(naval_selection(100)));
    let courses = bench.battles.follow_courses(&bench.details);
    assert!(courses.iter().any(|c| c.id == id && c.kind == BattleKind::Naval));
    bench.battles.naval_detail_loaded(id, Ok(Some(sample_naval_detail(true, NavalBattleStatus::Unknown))));
    bench.battles.get_mut(id).unwrap().press(Hit::Tab(Tab::Details));
    bench.sync();

    let access = bench.battles.access(&bench.details, 1.0);
    let nodes = &access[0].nodes;
    let def = nodes.iter().find(|n| n.name == naval_battle::DEFENDER_ROLE).expect("defender card");
    let def_val = def.value.as_deref().unwrap_or_default();
    assert!(def_val.contains("Ships: 8"), "ships remain known when convoys are missing: {def_val}");
    assert!(def_val.contains(&format!("Convoys: {DASH}")) && !def_val.contains(CONVOYS_NOT_RECORDED), "missing convoys are a dash: {def_val}");
    assert!(nodes.iter().any(|n| n.name == "First Battle Fleet"));
    assert!(!nodes.iter().any(|n| n.name.starts_with("BNS Ship")), "no ship is listed before the hour it was known to be lost");
    assert!(!nodes.iter().any(|n| n.name == "As recorded on" || n.name.starts_with("Recorded battle figures")), "no fact says when the figures were read");

    bench.battles.get_mut(id).unwrap().clock.as_mut().unwrap().seek(120.0);
    bench.sync();
    let access = bench.battles.access(&bench.details, 1.0);
    assert!(access[0].nodes.iter().any(|n| n.name == "BNS Ship 39"), "all 40 named ships are listed once the clock has passed their losses");
    assert!(bench.battles.get(id).unwrap().max_scroll() > 0.0, "long named-ship list scrolls");
    assert!(
        access[0]
            .nodes
            .iter()
            .any(|n| n.name == naval_battle::RESULT_LABEL && n.value.as_deref() == Some(RESULT_UNKNOWN)),
        "unknown naval result reads Result unknown"
    );
}

#[test]
fn sinking_window_starts_at_sinking_hour_when_linked_and_keeps_own_facts_when_unlinked() {
    app_shell::install();
    let mut bench = Bench::new();

    let linked_subject = encode_sinking_subject(105, OccurrenceId { born: 105, id: 0 });
    bench.details.step(DetailsEvent::Open(opening(battle::SINKING, &linked_subject, battle::SINKING_TITLE, 200)));
    let linked_id = bench.details.top().unwrap().id;
    let wanted = bench.battles.follow(&bench.details, &mut bench.renderer);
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
    bench.battles.get_mut(linked_id).unwrap().press(Hit::Tab(Tab::Details));
    bench.sync();
    let access = bench.battles.access(&bench.details, 1.0);
    assert!(access[0].nodes.iter().any(|n| n.name == "BNS Valkor · North Strait"));
    assert!(access[0].nodes.iter().any(|n| n.name == naval_battle::SINKING_HEADING));

    let unlinked_subject = encode_sinking_subject(105, OccurrenceId { born: 105, id: 1 });
    bench.details.step(DetailsEvent::Open(opening(battle::SINKING, &unlinked_subject, battle::SINKING_TITLE, 200)));
    let unlinked_id = bench.details.top().unwrap().id;
    let _ = bench.battles.follow(&bench.details, &mut bench.renderer);
    bench.battles.sinking_resolved(
        unlinked_id,
        Ok(SinkingResolution {
            summary: Some(sample_sinking(None)),
            linked: Err(game_model::battle_link::NO_BATTLE_FOR_SINKING.to_owned()),
            retryable: false,
        }),
    );
    assert!(!bench.battles.get(unlinked_id).unwrap().wants_view(), "unlinked sinking asks for no battle viewer");
    bench.sync();
    let access = bench.battles.access(&bench.details, 1.0);
    let win = access.iter().find(|w| w.id == unlinked_id).expect("unlinked window");
    assert!(
        win.nodes.iter().any(|n| n.name == naval_battle::BATTLE_NOT_AVAILABLE && n.value.is_none()),
        "unlinked sinking says no battle is available and gives no reason"
    );
    assert!(win.nodes.iter().any(|n| n.name == "Ship" && n.value.as_deref() == Some("BNS Valkor")), "sinking keeps its own facts");
    assert!(win.nodes.iter().any(|n| n.name == "Victim" && n.value.as_deref() == Some("Southern Union")));
}

#[test]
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
    assert!(rows.iter().any(|r| r.label == naval_battle::ATTACKING_FLEETS));
    assert!(rows.iter().any(|r| r.label == "First Battle Fleet"));
    assert!(rows.iter().any(|r| r.label == naval_battle::NAMED_SHIPS_LOST));
    assert!(rows.iter().any(|r| r.label == "BNS Valkor"));

    reads.hover(None);
    assert_eq!(reads.held(), 0, "leaving hover frees held naval detail reads");
}
