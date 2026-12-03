use std::collections::BTreeMap;
use std::sync::Arc;

use app_shell::details::research::{
    self, DOCTRINE, Data, EffectsAsk, EffectsData, Hit, Kind, ResearchWindows, SLOT, key,
};
use app_state::Machine;
use app_state::details::{Area, DetailId, Details, DetailsEvent, Fit, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use dashboard_base::products::game_text::GameRun;
use dashboard_base::research_effects::{DoctrineRewardsRead, RewardBenefitRead, TechnologyEffectsRead};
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
        let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
        let text = Arc::new(TextSystem::bundled_only());
        let renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(ppp).expect("scale"));
        let mut details = Details::default();
        details.step(DetailsEvent::Shown(Some(shown())));
        details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
        Self { gpu, renderer, tokens, text, details, windows: ResearchWindows::default(), ppp }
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
        days_left_at_hour: Some(32),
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
        days_left_at_hour: None,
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

#[test]
fn research_specs_are_registered_and_slot_window_renders_modifiers_bonuses_grants_effects_and_zero_targets() {
    let slot_spec = app_shell::details::spec(SLOT).expect("research:slot spec");
    assert_eq!((slot_spec.fit, slot_spec.pauses, slot_spec.facts), (Fit::Anchored, false, false));
    let doctrine_spec = app_shell::details::spec(DOCTRINE).expect("research:doctrine spec");
    assert_eq!((doctrine_spec.fit, doctrine_spec.pauses, doctrine_spec.facts), (Fit::Anchored, false, false));

    let mut bench = Bench::new(1.0);
    let id = bench.open(SLOT, "KQA#0/s/0", 24);
    let wanted = bench.windows.follow(&bench.details, &mut bench.renderer);
    assert_eq!(wanted.len(), 1);
    assert_eq!((wanted[0].id, wanted[0].kind, wanted[0].subject.as_str(), wanted[0].hour), (id, Kind::Slot, "KQA#0/s/0", 24));

    bench.windows.loaded(id, Ok(Data::Slot(Box::new(full_slot_detail()))));
    assert_eq!(bench.windows.wanted_art(), vec![Arc::<str>::from("sprite/1/0/GFX_zz_optic_relay_medium")]);
    let eff_wanted = bench.windows.follow_effects();
    assert_eq!(eff_wanted.len(), 1);
    assert_eq!(
        eff_wanted[0].ask,
        EffectsAsk::Technology { country_slot: 0, token: "zz_optic_relay".to_owned(), database_index: Some(22) }
    );

    bench.windows.effects_loaded(
        id,
        Ok(EffectsData::Technology(TechnologyEffectsRead {
            runs: vec![GameRun::Text { text: "Optic range: +15%".to_owned(), tone: Some("G".to_owned()) }],
            refusals: BTreeMap::from([("Unsupported scripted trigger".to_owned(), 1)]),
            unavailable: None,
        })),
    );
    bench.sync();
    bench.renderer.prepare(bench.gpu.device(), bench.gpu.queue());

    let census = bench.windows.census();
    assert_eq!((census.windows, census.targets), (1, 0), "detail windows share the page renderer and retain zero colour targets");

    let access = bench.windows.access(&bench.details, 1.0);
    assert_eq!(access.len(), 1);
    assert_eq!(access[0].title, "Optic Relay Mk I");
    let text_bag: Vec<String> = access[0]
        .nodes
        .iter()
        .flat_map(|n| std::iter::once(n.name.clone()).chain(n.value.clone()))
        .collect();
    assert!(text_bag.iter().any(|s| s.contains("+90%")), "shows total speed bonus: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Royal Optic Academy")), "shows modifier source: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Prism Breakthrough Bonus")), "shows applied bonus: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Optics Research Grant")), "shows country grant: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Optic range: +15%")), "shows technology effects: {text_bag:?}");
    assert!(text_bag.iter().any(|s| s.contains("Unsupported scripted trigger")), "shows per-clause refusal: {text_bag:?}");
}

#[test]
fn older_recording_with_absent_operands_shows_every_missing_reason_and_never_zero() {
    let mut bench = Bench::new(1.0);
    let id = bench.open(SLOT, "KQA#0/s/0", 0);
    let _ = bench.windows.follow(&bench.details, &mut bench.renderer);
    bench.windows.loaded(id, Ok(Data::Slot(Box::new(older_recording_slot_detail()))));
    bench.windows.effects_loaded(
        id,
        Ok(EffectsData::Technology(TechnologyEffectsRead {
            runs: Vec::new(),
            refusals: BTreeMap::new(),
            unavailable: Some("Technology definitions were not bundled in this older recording.".to_owned()),
        })),
    );
    bench.sync();

    let access = bench.windows.access(&bench.details, 1.0);
    let nodes = &access[0].nodes;
    let remaining = nodes.iter().find(|n| n.name == "Remaining").expect("Remaining row");
    assert!(
        remaining.value.as_deref().is_some_and(|v| v.contains("Not recorded") && v.contains("modifiers were not recorded")),
        "missing remaining days names its reason and never shows zero: {:?}",
        remaining.value
    );
    let rate = nodes.iter().find(|n| n.name == "Daily rate").expect("Daily rate row");
    assert!(
        rate.value.as_deref().is_some_and(|v| v.contains("Not recorded") && !v.starts_with('0')),
        "missing rate never shows zero: {:?}",
        rate.value
    );
    let saved = nodes.iter().find(|n| n.name == "Saved credit").expect("Saved credit row");
    assert!(
        saved.value.as_deref().is_some_and(|v| v.contains("Not recorded") && v.contains("Saved research credit")),
        "missing saved credit names its reason: {:?}",
        saved.value
    );
    let all_names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert!(all_names.iter().any(|n| n.contains("Research assignments were not recorded")), "assignment missing reason shown: {all_names:?}");
    assert!(all_names.iter().any(|n| n.contains("Research modifiers were not recorded")), "modifiers missing reason shown: {all_names:?}");
    assert!(all_names.iter().any(|n| n.contains("Applied research bonuses were not recorded")), "applied bonuses missing reason shown: {all_names:?}");
    assert!(all_names.iter().any(|n| n.contains("Country research grants were not recorded")), "grants missing reason shown: {all_names:?}");
    assert!(all_names.iter().any(|n| n.contains("Technology definitions were not bundled")), "effects unavailable reason shown: {all_names:?}");
}

#[test]
fn doctrine_window_renders_steps_thresholds_rewards_and_withholds_status_when_mastery_missing() {
    let mut bench = Bench::new(1.0);
    let id = bench.open(DOCTRINE, "KQA#0/f/0/t/0", 12);
    let wanted = bench.windows.follow(&bench.details, &mut bench.renderer);
    assert_eq!(wanted[0].kind, Kind::Doctrine);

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
        sub_token: Some("zz_sub_flank".to_owned()),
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
            DoctrineStepDetail {
                ordinal: 0,
                token: "step_a".to_owned(),
                name: TextState::Known("Rapid Advance".to_owned()),
                delta_fixed5: Ok(10_000_000),
                cumulative_fixed5: Ok(10_000_000),
                status: StepStatus::Unlocked,
            },
            DoctrineStepDetail {
                ordinal: 1,
                token: "step_b".to_owned(),
                name: TextState::Known("Deep Pursuit".to_owned()),
                delta_fixed5: Ok(15_000_000),
                cumulative_fixed5: Ok(25_000_000),
                status: StepStatus::Next,
            },
        ]),
    };
    bench.windows.loaded(id, Ok(Data::Doctrine(Box::new(full))));
    assert_eq!(bench.windows.wanted_art(), vec![Arc::<str>::from("sprite/1/0/GFX_zz_sub_flank")]);
    let eff = bench.windows.follow_effects();
    assert_eq!(eff[0].ask, EffectsAsk::Doctrine { country_slot: 0, sub_token: "zz_sub_flank".to_owned() });
    bench.windows.effects_loaded(
        id,
        Ok(EffectsData::Doctrine(DoctrineRewardsRead {
            sub_token: "zz_sub_flank".to_owned(),
            rewards: vec![RewardBenefitRead {
                token: "step_a".to_owned(),
                description: Some("Breakthrough speed +10%".to_owned()),
                refusals: BTreeMap::new(),
            }],
            warnings: Vec::new(),
            unavailable: None,
        })),
    );
    bench.sync();

    let access = bench.windows.access(&bench.details, 1.0);
    assert_eq!(access[0].title, "Flank Drill");
    let bag: Vec<String> = access[0].nodes.iter().flat_map(|n| std::iter::once(n.name.clone()).chain(n.value.clone())).collect();
    assert!(bag.iter().any(|s| s.contains("125 / 250")), "shows mastery over ceiling: {bag:?}");
    assert!(bag.iter().any(|s| s.contains("Breakthrough speed +10%")), "shows reward benefit: {bag:?}");

    let missing_id = bench.open(DOCTRINE, "KQA#0/f/0/t/1", 12);
    let _ = bench.windows.follow(&bench.details, &mut bench.renderer);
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
        sub_token: Some("zz_sub_partial".to_owned()),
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
            token: "step_a".to_owned(),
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
    let mastery_row = win2.nodes.iter().find(|n| n.name == "Mastery").expect("Mastery row");
    assert!(
        mastery_row.value.as_deref().is_some_and(|v| v.contains("Not recorded") && !v.starts_with('0')),
        "missing mastery score never shows zero: {:?}",
        mastery_row.value
    );
    let step_row = win2.nodes.iter().find(|n| n.name.contains("Step Alpha")).expect("Step Alpha row");
    assert!(
        step_row.value.as_deref().is_some_and(|v| v.contains("Unknown") && !v.contains("Locked")),
        "unknown mastery withholds step status instead of showing Locked: {:?}",
        step_row.value
    );
}

#[test]
fn failed_read_offers_try_again_button_that_requeues_loading() {
    let mut bench = Bench::new(1.0);
    let id = bench.open(SLOT, "KQA#0/s/0", 24);
    let _ = bench.windows.follow(&bench.details, &mut bench.renderer);
    bench.windows.loaded(id, Err("Tables failed to read".to_owned()));
    bench.sync();

    assert_eq!(bench.windows.hit_of(id, key(Hit::Retry)), Some(Hit::Retry));
    bench.windows.retry(id, false);
    let requeued = bench.windows.follow(&bench.details, &mut bench.renderer);
    assert_eq!(requeued.len(), 1);
    assert_eq!(requeued[0].id, id);
}
