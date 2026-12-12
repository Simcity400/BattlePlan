use std::sync::Arc;

use app_shell::details::reading::Missing;
use app_shell::details::research::{self, DOCTRINE, Data, LoadState, ResearchWindows, SLOT};
use app_state::Machine;
use app_state::details::{Area, DetailId, Details, DetailsEvent, Fit, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use game_model::doctrines::{DoctrineStepDetail, DoctrineTrackDetail, MASTERY_SCORE_MISSING, StepStatus};
use game_model::research::{
    AppliedBonus, EstimateSource, GrantInventory, GrantKind, GrantRestriction, ModifierBreakdown, ModifierComponent, ModifierKind, ModifierSource,
    ResearchGrant, SlotDetail, TextState,
};
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::NoArt;

use app_shell::missing::{DASH, NOT_RECORDED, RECORDING_GAP};

fn shown() -> Shown {
    Shown { recording: RecordingId("syn-research-campaign".into()), revision: "r1".into(), branch: 1 }
}

fn opening(endpoint: &str, subject: &str, hour: i32) -> Opening {
    let spec = app_shell::details::spec(endpoint).expect("registered detail spec");
    Opening {
        endpoint: endpoint.into(),
        subject: subject.into(),
        title: research::title(research::kind(endpoint).expect("research endpoint")).to_owned(),
        from: Origin::Widget { placement: PlacementId(1), key: 1 },
        source: Some(Area::new(80.0, 80.0, 240.0, 48.0)),
        size: spec.size,
        fit: spec.fit,
        shown: shown(),
        hour,
        stamp: 1,
        parent: None,
        pauses: spec.pauses,
        playing: false,
    }
}

struct Bench {
    gpu: app_shell::shell::Gpu,
    renderer: Renderer,
    tokens: Tokens,
    text: Arc<TextSystem>,
    details: Details,
    windows: ResearchWindows,
    ppp: f32,
}

impl Bench {
    fn new(ppp: f32) -> Self {
        app_shell::install();
        let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
        let text = Arc::new(TextSystem::bundled_only());
        let renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(ppp).expect("scale"));
        let mut details = Details::default();
        details.step(DetailsEvent::Shown(Some(shown())));
        details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
        Self { gpu, renderer, tokens, text, details, windows: ResearchWindows::default(), ppp }
    }

    fn reset(&mut self) {
        self.details = Details::default();
        self.details.step(DetailsEvent::Shown(Some(shown())));
        self.details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
        let mut retired = Vec::new();
        let _ = self.windows.follow(&self.details, &mut retired, &|_| None);
        for id in retired {
            let _ = self.renderer.remove_widget(id);
        }
        self.sync();
    }

    fn open(&mut self, endpoint: &str, subject: &str, hour: i32) -> DetailId {
        self.details.step(DetailsEvent::Open(opening(endpoint, subject, hour)));
        self.details.top().expect("opened window").id
    }

    fn sync(&mut self) {
        let view = self.details.viewport().expect("viewport");
        let px = Rect::new(view.x * self.ppp, view.y * self.ppp, view.right() * self.ppp, view.bottom() * self.ppp);
        self.windows
            .sync(&self.details, px, &mut self.renderer, &self.tokens, &*self.text, &NoArt, self.ppp, 1)
            .expect("research windows draw");
    }
}

fn full_slot_detail() -> SlotDetail {
    SlotDetail {
        holder_tag: "KQA".to_owned(),
        holder_slot: 0,
        slot_index: 0,
        as_of_hour: 24,
        read_hour: 24,
        token: "zz_optic_relay".to_owned(),
        database_index: Some(22),
        technology_handle: 22,
        name: TextState::Known("Optic Relay Mk I".to_owned()),
        folder_key: Some("zz_optics_folder".to_owned()),
        folder_name: Some(TextState::Known("Optics".to_owned())),
        art_handle: Some("sprite/1/0/GFX_zz_optic_relay_medium".to_owned()),
        first_observed_hour: Some(0),
        started_after_hour: None,
        assignment_missing: None,
        progress_raw: Some(40_000),
        base_cost_raw: Some(100_000),
        progress_percent_thousandths: Some(40_000),
        progress_missing: None,
        banked_days_raw: Some(120_000),
        applied_days_raw: Some(0),
        saved_credit_raw: Some(120_000),
        speed_multiplier_raw: Some(190_000),
        ahead_reduction_raw: Some(0),
        rate_raw: Some(190_000),
        penalty_raw: Some(0),
        ahead_days: Some(0),
        floored: false,
        remaining_days: Some(32),
        estimate_raw: Some(3_157_894),
        rounding_raw: Some(42_106),
        estimate_source: Some(EstimateSource::Modifiers),
        estimate_missing: None,
        modifiers: Ok(ModifierBreakdown {
            components: vec![
                ModifierComponent { kind: ModifierKind::Country, raw: 15_000, sources: Vec::new() },
                ModifierComponent {
                    kind: ModifierKind::Category,
                    raw: 75_000,
                    sources: vec![ModifierSource {
                        token: Some("zz_optic_academy".to_owned()),
                        name: Some("Royal Optic Academy".to_owned()),
                        raw: 75_000,
                    }],
                },
            ],
            total_bonus_raw: 90_000,
            year: 1936,
            ahead_factor_raw: 200_000,
            minimum_speed_raw: 10_000,
        }),
        applied_bonuses: Ok(vec![AppliedBonus {
            id: 1,
            token: Some("zz_prism_bonus".to_owned()),
            name: Some("Prism Breakthrough Bonus".to_owned()),
            speed_bonus_raw: Some(50_000),
            cost_reduction_raw: Some(25_000),
            ahead_reduction_years_raw: None,
        }]),
        grants: GrantInventory {
            next_id: Some(8),
            grants: vec![ResearchGrant {
                id: 7,
                ordinal: 0,
                kind: GrantKind::Speed,
                token: "zz_optics_grant".to_owned(),
                name: Some("Optics Research Grant".to_owned()),
                uses: 2,
                active_claims: Some(1),
                speed_bonus_raw: Some(50_000),
                ahead_reduction_raw: None,
                cost_reduction_raw: None,
                technologies: Vec::new(),
                categories: vec![GrantRestriction {
                    token: "zz_cat_optics".to_owned(),
                    name: Some("Optical Systems".to_owned()),
                    database_index: None,
                }],
            }],
            unavailable: None,
        },
    }
}

fn older_recording_slot_detail() -> SlotDetail {
    SlotDetail {
        holder_tag: "KQA".to_owned(),
        holder_slot: 0,
        slot_index: 0,
        as_of_hour: 0,
        read_hour: 0,
        token: "zz_optic_relay".to_owned(),
        database_index: None,
        technology_handle: 22,
        name: TextState::Known("Optic Relay Mk I".to_owned()),
        folder_key: Some("zz_optics_folder".to_owned()),
        folder_name: Some(TextState::Known("Optics".to_owned())),
        art_handle: None,
        first_observed_hour: None,
        started_after_hour: None,
        assignment_missing: Some("Research assignments were not recorded in this recording.".to_owned()),
        progress_raw: Some(30_000),
        base_cost_raw: Some(100_000),
        progress_percent_thousandths: Some(30_000),
        progress_missing: None,
        banked_days_raw: Some(150_000),
        applied_days_raw: None,
        saved_credit_raw: None,
        speed_multiplier_raw: None,
        ahead_reduction_raw: None,
        rate_raw: None,
        penalty_raw: None,
        ahead_days: None,
        floored: false,
        remaining_days: None,
        estimate_raw: None,
        rounding_raw: None,
        estimate_source: None,
        estimate_missing: Some("Research speed modifiers were not recorded, so remaining time cannot be computed.".to_owned()),
        modifiers: Err("Research modifiers were not recorded at this hour.".to_owned()),
        applied_bonuses: Err("Applied research bonuses were not recorded at this hour.".to_owned()),
        grants: GrantInventory {
            next_id: None,
            grants: Vec::new(),
            unavailable: Some("Country research grants were not recorded at this hour.".to_owned()),
        },
    }
}

fn bag(access: &app_shell::access::Window) -> Vec<String> {
    access.nodes.iter().flat_map(|n| std::iter::once(n.name.clone()).chain(n.value.clone())).collect()
}

fn followed(bench: &mut Bench) -> usize {
    let mut retired = Vec::new();
    bench.windows.follow(&bench.details, &mut retired, &|_| None).len()
}

fn research_specs_are_registered_and_slot_window_renders_modifiers_bonuses_grants_refuses_effects_and_keeps_zero_targets(bench: &mut Bench) {
    let slot_spec = app_shell::details::spec(SLOT).expect("research:slot spec");
    assert_eq!((slot_spec.fit, slot_spec.pauses, slot_spec.facts), (Fit::Anchored, false, false));
    let doctrine_spec = app_shell::details::spec(DOCTRINE).expect("research:doctrine spec");
    assert_eq!((doctrine_spec.fit, doctrine_spec.pauses, doctrine_spec.facts), (Fit::Anchored, false, false));

    bench.reset();
    let id = bench.open(SLOT, "KQA#0/s/0", 24);
    assert_eq!(followed(bench), 1, "a window asks once for its first picture");
    assert_eq!(followed(bench), 0, "and nothing again for the same hour");
    assert_eq!(bench.windows.get(id).map(|held| held.data.clone()), Some(LoadState::Asked));

    bench.windows.loaded(id, Ok(Data::Slot(Box::new(full_slot_detail()), Box::new(Err(Missing::Refused("effects".into()))))));
    assert!(bench.windows.wanted_art().is_empty(), "nothing is asked for before the window is drawn");
    bench.sync();
    let tile = (bench.tokens.space.get(scene_style::SpaceRole::Xxxl) + bench.tokens.space.get(scene_style::SpaceRole::Lg)).round() as u32;
    assert_eq!(bench.windows.wanted_art(), vec![(Arc::<str>::from("sprite/1/0/GFX_zz_optic_relay_medium"), [tile, tile])], "the drawn tile asks for its art at its device size");
    bench.renderer.prepare(bench.gpu.device(), bench.gpu.queue());

    let census = bench.windows.census();
    assert_eq!((census.windows, census.targets), (1, 0), "detail windows share the page renderer and retain zero colour targets");

    let access = bench.windows.access(&bench.details, 1.0);
    assert_eq!(access.len(), 1);
    assert_eq!(access[0].title, "Optic Relay Mk I");
    let text_bag = bag(&access[0]);
    assert!(text_bag.iter().any(|s| s.contains("+90%")), "shows total speed bonus: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Royal Optic Academy")), "shows modifier source: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Prism Breakthrough Bonus")), "shows applied bonus: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Optics Research Grant")), "shows country grant: {text_bag:?}");
    let effects = text_bag.iter().position(|s| s == "Technology Effects").expect("the effects section is shown");
    assert_eq!(text_bag.get(effects + 1).map(String::as_str), Some(NOT_RECORDED), "technology effects are refused by name and show not recorded: {text_bag:?}");
}

fn a_slot_window_shows_its_technologys_effects_and_each_link_opens_a_window_kept_by_the_slot_window_at_its_hour(bench: &mut Bench) {
    use app_shell::details::projects::{self, ENTITY, Link, TECHNOLOGY};
    use app_shell::details::table_windows::{Delivered, Effect, TableWindows};
    use dashboard_base::products::game_text::{EntityKind, GameRun};
    let hour = 24;
    let described = app_shell::details::game_text::Described {
        runs: vec![
            GameRun::Text { text: "Unlocks equipment:\n".into(), tone: None },
            GameRun::Link { entity: EntityKind::Equipment, token: "zz_gun".into(), database_index: None, text: "Zed Gun".into(), tone: None },
            GameRun::Text { text: "\nThen research ".into(), tone: None },
            GameRun::Link { entity: EntityKind::Technology, token: "zz_lens".into(), database_index: Some(4), text: "Zed Lens".into(), tone: None },
        ],
        withheld: [("a clause the recording cannot show".to_owned(), 2)].into_iter().collect(),
    };
    let mut effects = projects::Shown::default();
    projects::effects_rows(&mut effects, &described, 0, hour);
    let slot = || Data::Slot(Box::new(full_slot_detail()), Box::new(Ok(effects.clone())));

    bench.reset();
    let id = bench.open(SLOT, "KQA#0/s/0", hour);
    let _ = followed(bench);
    bench.windows.loaded(id, Ok(slot()));
    bench.sync();
    let access = bench.windows.access(&bench.details, 1.0);
    let text_bag = bag(&access[0]);
    let at = text_bag.iter().position(|s| s == "Technology Effects").expect("the effects section is shown");
    assert_eq!(text_bag.get(at + 1).map(String::as_str), Some("Unlocks equipment:"), "the technology's effects follow their heading: {text_bag:?}");
    assert!(!text_bag[at..].iter().any(|s| s == NOT_RECORDED), "effects read from the recording are shown, not refused: {text_bag:?}");
    let links: Vec<_> = access[0].nodes.iter().filter(|node| node.role == egui::accesskit::Role::Link).collect();
    assert_eq!(links.iter().map(|node| (node.name.as_str(), node.value.as_deref(), node.actionable)).collect::<Vec<_>>(), [("Equipment", Some("Zed Gun"), true), ("Technology", Some("Zed Lens"), true)]);
    assert!(text_bag.iter().any(|s| s == projects::WITHHELD), "withheld clauses are counted: {text_bag:?}");
    assert_eq!(bench.windows.hit_of(id, links[1].key), Some(research::Hit::Link(1)), "each link row is its own control");
    let expected = [
        Link { endpoint: ENTITY, subject: projects::entity_subject(EntityKind::Equipment, "zz_gun"), title: "Zed Gun".into(), hour },
        Link { endpoint: TECHNOLOGY, subject: projects::technology_subject(0, "zz_lens", Some(4)), title: "Zed Lens".into(), hour },
    ];
    assert_eq!([bench.windows.link(id, 0).cloned(), bench.windows.link(id, 1).cloned()], expected.clone().map(Some), "a link opens its window at the slot window's own hour");

    let mut details = Details::default();
    details.step(DetailsEvent::Shown(Some(shown())));
    details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
    details.step(DetailsEvent::Open(opening(SLOT, "KQA#0/s/0", hour)));
    let parent = details.top().expect("opened").id;
    let mut windows = TableWindows::default();
    let jobs = windows.follow(&details, &mut Vec::new(), &|_| None);
    assert_eq!(jobs.len(), 1);
    windows.delivered(Delivered::Research { id: parent, result: Ok(slot()) });
    let key = |key: egui::Key, modifiers: egui::Modifiers| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
    let mut press = |event: egui::Event| windows.input(&details, parent, &event, 1.0, 16.0, None);
    assert!(press(key(egui::Key::Tab, egui::Modifiers::NONE)).is_empty(), "Tab reaches the close button");
    assert!(press(key(egui::Key::Tab, egui::Modifiers::NONE)).is_empty(), "then the first link");
    let opened = press(key(egui::Key::Enter, egui::Modifiers::NONE));
    assert_eq!(opened, [Effect::Open { from: research::key(research::Hit::Link(0)), link: expected[0].clone() }], "Enter on a link opens its window");
    let Effect::Open { from, link } = &opened[0] else { unreachable!() };
    let spec = app_shell::details::spec(link.endpoint).expect("the entity window is registered");
    details.step(DetailsEvent::Open(app_shell::details::child_opening_from(parent, *from, link, spec, shown(), 2)));
    let child = details.top().expect("the child opened").id;
    assert_eq!(details.window(child).map(|window| (window.parent, window.hour, window.endpoint.as_str())), Some((Some(parent), hour, ENTITY)), "the entity window keeps the slot window as its parent, at its hour");
    details.step(DetailsEvent::Close(child));
    assert!(details.window(parent).is_some(), "the child closes alone");
    details.step(DetailsEvent::Open(app_shell::details::child_opening_from(parent, *from, link, spec, shown(), 3)));
    details.step(DetailsEvent::Close(parent));
    assert!(details.windows().is_empty(), "closing the slot window closes its child with it");
}

fn older_recording_with_absent_operands_shows_a_dash_never_zero_and_no_reason(bench: &mut Bench) {
    bench.reset();
    let id = bench.open(SLOT, "KQA#0/s/0", 0);
    let _ = followed(bench);
    bench.windows.loaded(id, Ok(Data::Slot(Box::new(older_recording_slot_detail()), Box::new(Err(Missing::Refused("effects".into()))))));
    bench.sync();

    let access = bench.windows.access(&bench.details, 1.0);
    let nodes = &access[0].nodes;
    for row in ["Remaining", "Daily Rate", "Saved Credit"] {
        let node = nodes.iter().find(|n| n.name == row).unwrap_or_else(|| panic!("{row} row"));
        assert_eq!(node.value.as_deref(), Some(DASH), "a missing {row} is a dash, never zero and never a reason");
    }
    let text_bag = bag(&access[0]);
    assert!(!text_bag.iter().any(|s| s != NOT_RECORDED && (s.contains("not recorded") || s.contains("were not") || s.contains("Not recorded"))), "no sentence explains a missing value: {text_bag:?}");
    for section in ["Speed Modifiers", "Applied Bonuses", "Country Research Grants"] {
        let at = text_bag.iter().position(|s| s == section).unwrap_or_else(|| panic!("{section} section"));
        assert_eq!(text_bag.get(at + 1).map(String::as_str), Some(NOT_RECORDED), "{section} with nothing recorded says not recorded once");
    }
}

fn doctrine_window_renders_steps_thresholds_and_shows_a_dash_where_mastery_is_missing(bench: &mut Bench) {
    bench.reset();
    let id = bench.open(DOCTRINE, "KQA#0/f/0/t/0", 12);
    let _ = followed(bench);

    let full = DoctrineTrackDetail {
        holder_tag: "KQA".to_owned(),
        holder_slot: 0,
        folder_ordinal: 0,
        track_ordinal: 0,
        as_of_hour: 12,
        folder_id: Some("zz_land_manual".to_owned()),
        folder_name: TextState::Known("Field Manual".to_owned()),
        grand_name: Some(TextState::Known("Spearhead Line".to_owned())),
        track_name: TextState::Known("Vanguard Column".to_owned()),
        sub_token: None,
        sub_name: Some(TextState::Known("Flank Drill".to_owned())),
        art_handle: Some("sprite/1/0/GFX_zz_sub_flank".to_owned()),
        mastery_fixed5: Ok(12_500_000),
        bank_fixed5: Ok(0),
        daily_fixed5: Ok(45_000),
        effective_daily_fixed5: Ok(55_000),
        unlocked_count: Ok(1),
        ceiling_fixed5: Ok(Some(25_000_000)),
        remaining_for_next_fixed5: Ok(Some(12_500_000)),
        steps: Ok(vec![
            DoctrineStepDetail { ordinal: 0, token: String::new(), name: TextState::Known("Rapid Advance".to_owned()), delta_fixed5: Ok(10_000_000), cumulative_fixed5: Ok(10_000_000), status: StepStatus::Unlocked },
            DoctrineStepDetail { ordinal: 1, token: String::new(), name: TextState::Known("Deep Pursuit".to_owned()), delta_fixed5: Ok(15_000_000), cumulative_fixed5: Ok(25_000_000), status: StepStatus::Next },
        ]),
    };
    bench.windows.loaded(id, Ok(Data::Doctrine(Box::new(full))));
    bench.sync();
    assert_eq!(bench.windows.wanted_art().into_iter().map(|(handle, _)| handle).collect::<Vec<_>>(), vec![Arc::<str>::from("sprite/1/0/GFX_zz_sub_flank")]);

    let access = bench.windows.access(&bench.details, 1.0);
    assert_eq!(access[0].title, "Flank Drill");
    let shown = bag(&access[0]);
    assert!(shown.iter().any(|s| s.contains("125 / 250")), "shows mastery over ceiling: {shown:?}");
    let rewards = shown.iter().position(|s| s == "Rewards").expect("the rewards section is shown");
    assert_eq!(shown.get(rewards + 1).map(String::as_str), Some(NOT_RECORDED), "reward descriptions are refused by name and show not recorded: {shown:?}");

    let missing_id = bench.open(DOCTRINE, "KQA#0/f/0/t/1", 12);
    let _ = followed(bench);
    let unknown_mastery = DoctrineTrackDetail {
        holder_tag: "KQA".to_owned(),
        holder_slot: 0,
        folder_ordinal: 0,
        track_ordinal: 1,
        as_of_hour: 12,
        folder_id: Some("zz_land_manual".to_owned()),
        folder_name: TextState::Known("Field Manual".to_owned()),
        grand_name: Some(TextState::Known("Spearhead Line".to_owned())),
        track_name: TextState::Known("Flank Wing".to_owned()),
        sub_token: None,
        sub_name: Some(TextState::Known("Partial Drill".to_owned())),
        art_handle: None,
        mastery_fixed5: Err("Mastery score was not recorded for this doctrine track".to_owned()),
        bank_fixed5: Err("Banked mastery was not recorded for this doctrine track".to_owned()),
        daily_fixed5: Err("Units' daily mastery gain was not recorded for this doctrine track".to_owned()),
        effective_daily_fixed5: Err("Effective daily mastery gain was not recorded for this doctrine track".to_owned()),
        unlocked_count: Ok(1),
        ceiling_fixed5: Err("DEFAULT_REWARD_MASTERY define is absent".to_owned()),
        remaining_for_next_fixed5: Err(MASTERY_SCORE_MISSING.to_owned()),
        steps: Ok(vec![DoctrineStepDetail {
            ordinal: 0,
            token: String::new(),
            name: TextState::Known("Step Alpha".to_owned()),
            delta_fixed5: Err("DEFAULT_REWARD_MASTERY define is absent".to_owned()),
            cumulative_fixed5: Err("DEFAULT_REWARD_MASTERY define is absent".to_owned()),
            status: StepStatus::Unknown(MASTERY_SCORE_MISSING.to_owned()),
        }]),
    };
    bench.windows.loaded(missing_id, Ok(Data::Doctrine(Box::new(unknown_mastery))));
    bench.sync();
    let access2 = bench.windows.access(&bench.details, 1.0);
    let win2 = access2.iter().find(|w| w.id == missing_id).expect("missing mastery window");
    let mastery_row = win2.nodes.iter().find(|n| n.name == "Mastery" && n.value.is_some()).expect("Mastery row");
    assert_eq!(mastery_row.value.as_deref(), Some(DASH), "a missing mastery score is a dash, never zero");
    let step_row = win2.nodes.iter().find(|n| n.name.contains("Step Alpha")).expect("Step Alpha row");
    assert_eq!(step_row.value.as_deref(), Some(format!("{DASH} · {DASH}").as_str()), "unknown mastery withholds step status instead of showing Locked");
    assert!(!bag(win2).iter().any(|s| s.contains("not recorded") || s.contains("absent")), "no sentence explains a missing value");
}

fn a_refused_read_says_data_missing_once_and_a_gap_names_its_dates(bench: &mut Bench) {
    bench.reset();
    let refused = bench.open(SLOT, "KQA#0/s/0", 24);
    let _ = followed(bench);
    bench.windows.loaded(refused, Err(Missing::Refused("research.slot-details: the tables failed to read".to_owned())));
    let gapped = bench.open(DOCTRINE, "KQA#0/f/0/t/0", 30);
    let _ = followed(bench);
    bench.windows.loaded(gapped, Err(Missing::Gap { first: 24, last: 47 }));
    bench.sync();
    let access = bench.windows.access(&bench.details, 1.0);
    let shown = |id| bag(access.iter().find(|w| w.id == id).expect("window"));
    let refused_bag = shown(refused);
    assert_eq!(refused_bag.iter().filter(|s| *s == NOT_RECORDED).count(), 1, "a refused window says not recorded once: {refused_bag:?}");
    assert!(!refused_bag.iter().any(|s| s.contains("failed to read")), "the refusal's reason is not shown: {refused_bag:?}");
    let gap_bag = shown(gapped);
    let gap = format!("{RECORDING_GAP} · {} – {}", widget_core::date::format_date_time(24), widget_core::date::format_date_time(47));
    assert!(gap_bag.contains(&gap), "a gap is named with its dates and no reason: {gap_bag:?}");
}

#[test]
fn research_detail_windows_render_slots_effects_doctrines_and_missing_states() {
    let mut bench = Bench::new(1.0);
    research_specs_are_registered_and_slot_window_renders_modifiers_bonuses_grants_refuses_effects_and_keeps_zero_targets(&mut bench);
    a_slot_window_shows_its_technologys_effects_and_each_link_opens_a_window_kept_by_the_slot_window_at_its_hour(&mut bench);
    older_recording_with_absent_operands_shows_a_dash_never_zero_and_no_reason(&mut bench);
    doctrine_window_renders_steps_thresholds_and_shows_a_dash_where_mastery_is_missing(&mut bench);
    a_refused_read_says_data_missing_once_and_a_gap_names_its_dates(&mut bench);
}
