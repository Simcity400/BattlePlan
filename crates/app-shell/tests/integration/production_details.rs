use std::collections::BTreeMap;
use std::sync::Arc;

use app_shell::details::production::{self, Hit, ProducedRead, ProductionDetails, Wanted};
use app_shell::details::reading::Missing;
use app_shell::missing::{DASH, NOT_RECORDED};
use app_state::Machine;
use app_state::details::{Area, DetailId, Details, DetailsEvent, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use game_model::production_detail::{
    CountryModifiersInput, CountryProducedSnapshot, DesignRow, FACTORS, LineBreakdownInputs, LineModifiersInput, LineRunInput, ModifierNode, ModifierTree, PURPOSE_NEW, PURPOSE_REFIT,
    ProducedCount, ProducedDesignSnapshot, ProducedMeasure, ProductionCoverage, modifier_keys,
};
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;

fn shown() -> Shown {
    Shown { recording: RecordingId("prod-test".into()), revision: "r1".into(), branch: 1 }
}

fn open_spec(endpoint: &str, subject: &str, hour: i32) -> Opening {
    let spec = app_shell::details::spec(endpoint).expect("registered production detail spec");
    Opening {
        endpoint: endpoint.into(),
        subject: subject.into(),
        title: production::title_for(endpoint).unwrap_or(subject).into(),
        from: Origin::Widget { placement: PlacementId(1), key: 1 },
        source: Some(Area::new(80.0, 80.0, 40.0, 20.0)),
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
    _gpu: app_shell::shell::Gpu,
    renderer: Renderer,
    tokens: Tokens,
    styles: FamilyStyles,
    text: Arc<TextSystem>,
    details: Details,
    host: ProductionDetails,
    ppp: f32,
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
        Bench { _gpu: gpu, renderer, tokens, styles, text, details, host: ProductionDetails::default(), ppp }
    }

    fn reset(&mut self, viewport: Area) {
        self.details = Details::default();
        self.details.step(DetailsEvent::Shown(Some(shown())));
        self.details.step(DetailsEvent::Viewport(viewport));
        self.host.follow(&self.details, &mut Vec::new(), &|_| None);
        self.sync();
    }

    fn open(&mut self, endpoint: &str, subject: &str, hour: i32) -> (DetailId, Vec<Wanted>) {
        self.details.step(DetailsEvent::Open(open_spec(endpoint, subject, hour)));
        let id = self.details.top().expect("opened").id;
        let wants = self.host.follow(&self.details, &mut Vec::new(), &|_| None);
        (id, wants)
    }

    fn sync(&mut self) {
        let view = self.details.viewport().expect("viewport");
        let px = Rect::new(view.x * self.ppp, view.y * self.ppp, view.right() * self.ppp, view.bottom() * self.ppp);
        self.host.sync(&self.details, px, &mut self.renderer, &self.tokens, &self.styles, &*self.text, self.ppp, 1).expect("production details sync");
    }
}

fn produced_snapshot(hour: i32, carbine_units: i64, carbine_ic: i64, refit_units: i64, refit_ic: i64) -> CountryProducedSnapshot {
    let mut models = BTreeMap::new();
    models.insert(
        (false, 6101),
        ProducedDesignSnapshot {
            variant: 6101,
            rocket: false,
            name: Some("Keqqa Carbine Mk 1".into()),
            name_reason: None,
            type_name: Some("Zeqq Carbines".into()),
            type_reason: None,
            type_recorded: true,
            design_rows: vec![DesignRow { purpose: PURPOSE_NEW, units: carbine_units, inexact_rows: 0, spent: Some(carbine_ic), spent_reason: 0 }],
            rocket_row: None,
        },
    );
    models.insert(
        (false, 6102),
        ProducedDesignSnapshot {
            variant: 6102,
            rocket: false,
            name: Some("Keqqa Tank Mk 2".into()),
            name_reason: None,
            type_name: Some("Zeqq Tanks".into()),
            type_reason: None,
            type_recorded: true,
            design_rows: vec![DesignRow { purpose: PURPOSE_REFIT, units: refit_units, inexact_rows: 0, spent: Some(refit_ic), spent_reason: 0 }],
            rocket_row: None,
        },
    );
    CountryProducedSnapshot {
        hour,
        country_name: Some("Keqqa Federation".into()),
        country_recorded: true,
        world_rockets: true,
        lines_coverage: Some(ProductionCoverage { observation: Some(0), units_unknown_from: None, spending_unknown_from: None, reason: 0 }),
        rocket_coverage: [None, None],
        models,
        missed_at_load: false,
    }
}

fn tree(key: u32, items: &[(&str, i64)]) -> ModifierTree {
    let total: i64 = items.iter().map(|(_, v)| *v).sum();
    let mut nodes = vec![ModifierNode { children: items.len() as u32, value: total, name: Vec::new() }];
    for &(name, value) in items {
        nodes.push(ModifierNode { children: 0, value, name: name.as_bytes().to_vec() });
    }
    ModifierTree { key, nodes, failure: Vec::new() }
}

fn line_inputs(with_line_mods: bool) -> LineBreakdownInputs {
    let trees = vec![
        tree(modifier_keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR, &[("Tooling", 20_000)]),
        tree(modifier_keys::OUT_OF_POWER_IMPACT_FACTOR, &[("War Economy", -20_000)]),
        tree(modifier_keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR, &[("Tooling", 10_000)]),
        tree(modifier_keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR, &[("Tooling", 15_000)]),
        tree(modifier_keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR, &[("Tooling", 5_000)]),
        tree(modifier_keys::INDUSTRIAL_CAPACITY_FACTORY, &[("War Economy", 20_000)]),
        tree(modifier_keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED, &[("Tooling", 10_000)]),
        tree(modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD, &[("Shipwrights", 25_000)]),
        tree(modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED, &[("Shipwrights", 5_000)]),
        tree(modifier_keys::EQUIPMENT_CONVERSION_SPEED, &[("War Economy", 30_000)]),
        tree(modifier_keys::REFIT_SPEED, &[("Shipwrights", 40_000)]),
    ];
    let country = CountryModifiersInput {
        power_raw: 75_000,
        base_start: 10_000,
        base_cap: 50_000,
        gain_raw: 100_000,
        balance_raw: 100_000,
        factory_speed: [450_000, 475_000, 250_000, 250_000],
        retention: [90_000, 70_000, 30_000, 10_000],
        conversion_raw: 40_000,
        trees,
    };
    let line_modifiers = if with_line_mods {
        Ok(LineModifiersInput {
            organisation: 8101,
            resource_penalty_raw: 100_000,
            organisation_dirty: false,
            licensed: false,
            conversion_output: false,
            refit_output: false,
            naval_efficiency: false,
            naval_output: false,
            bonuses: [10_000, 5_000, 0, 2_000, 5_000, 0, 0],
            factory_efficiencies: vec![16_384 * 100, 16_384 * 100],
        })
    } else {
        Err("Line modifiers were not recorded at this hour".into())
    };
    LineBreakdownInputs {
        line_name: Some("Keqqa Carbine Mk 1".into()),
        line_name_reason: None,
        country_tag: "KQA".into(),
        handle: 9101,
        hour: 24,
        run: LineRunInput { active_factories: 2, max_factories: 15, efficiency_raw: 16_384 * 100, speed_raw: 1_250_000, mio: 8101 },
        organisation: Some("Zeqq Iron Foundry".into()),
        line_modifiers,
        country_modifiers: Ok(country),
    }
}

fn produced_detail_window_switches_count_refits_and_periods_and_distinguishes_zero_from_missing(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 0.0, 1280.0, 800.0));
    let (id, wants) = bench.open(production::PRODUCED, "KQA#0", 24);
    let [Wanted::Produced { seq, measure, .. }] = wants.as_slice() else { panic!("expected initial produced read") };
    assert_eq!(*measure, ProducedMeasure::Total);

    let h0 = produced_snapshot(0, 100, 50_000_000, 10, 20_000_000);
    let h24 = produced_snapshot(24, 160, 80_000_000, 14, 28_000_000);
    bench.host.deliver_produced(id, *seq, Ok(ProducedRead { now: Some(h24.clone()), before: None, before_hour: None }));
    bench.sync();
    assert_eq!(bench.host.census().targets, 0, "shares page renderer with zero retained colour targets");

    let access = bench.host.access(&bench.details, 1.0);
    assert_eq!(access[0].title, "Equipment Produced — Keqqa Federation");
    let find = |name: &str| access[0].nodes.iter().find(|n| n.name == name);
    assert_eq!(find("Total").and_then(|n| n.value.as_deref()), Some("800 IC"));
    assert_eq!(find("Keqqa Carbine Mk 1 · Zeqq Carbines").and_then(|n| n.value.as_deref()), Some("800 IC"));
    assert!(find("Keqqa Tank Mk 2 · Zeqq Tanks").is_none(), "refit output hidden when Refits is Off");

    assert!(bench.host.press(id, Hit::ToggleRefits));
    assert!(bench.host.follow(&bench.details, &mut Vec::new(), &|_| None).is_empty(), "toggling refits reuses cached snapshot");
    bench.sync();
    let with_refits = bench.host.access(&bench.details, 1.0);
    assert_eq!(with_refits[0].nodes.iter().find(|n| n.name == "Total").and_then(|n| n.value.as_deref()), Some("1,080 IC"));
    assert_eq!(with_refits[0].nodes.iter().find(|n| n.name == "Keqqa Tank Mk 2 · Zeqq Tanks").and_then(|n| n.value.as_deref()), Some("280 IC"));

    assert!(bench.host.press(id, Hit::Count(ProducedCount::Units)));
    assert!(bench.host.follow(&bench.details, &mut Vec::new(), &|_| None).is_empty(), "switching IC to Units reuses cached snapshot");
    bench.sync();
    let units = bench.host.access(&bench.details, 1.0);
    assert_eq!(units[0].nodes.iter().find(|n| n.name == "Total").and_then(|n| n.value.as_deref()), Some("174"));

    assert!(bench.host.press(id, Hit::Measure(ProducedMeasure::Day)));
    let day_wants = bench.host.follow(&bench.details, &mut Vec::new(), &|_| None);
    let [Wanted::Produced { seq: day_seq, measure: day_m, .. }] = day_wants.as_slice() else { panic!("period change triggers new read") };
    assert_eq!(*day_m, ProducedMeasure::Day);
    bench.host.deliver_produced(id, *seq, Err(Missing::Refused("stale reply must be ignored".into())));
    bench.host.deliver_produced(id, *day_seq, Ok(ProducedRead { now: Some(h24), before: Some(h0), before_hour: Some(0) }));
    bench.sync();
    let day = bench.host.access(&bench.details, 1.0);
    assert_eq!(day[0].nodes.iter().find(|n| n.name == "Total").and_then(|n| n.value.as_deref()), Some("64"), "60 carbines + 4 refit tanks in 24h");

    let (zero_id, zero_wants) = bench.open(production::PRODUCED, "KQB#1", 24);
    let [Wanted::Produced { seq: zseq, .. }] = zero_wants.as_slice() else { panic!("zero read") };
    let zero_snap = CountryProducedSnapshot { hour: 24, country_name: Some("Keqqb League".into()), country_recorded: true, world_rockets: true, lines_coverage: None, rocket_coverage: [None, None], models: BTreeMap::new(), missed_at_load: false };
    bench.host.deliver_produced(zero_id, *zseq, Ok(ProducedRead { now: Some(zero_snap), before: None, before_hour: None }));
    bench.sync();
    let zero_access = bench.host.access(&bench.details, 1.0);
    let zero_win = zero_access.iter().find(|w| w.id == zero_id).unwrap();
    assert!(zero_win.nodes.iter().any(|n| n.name.contains("Nothing delivered")), "zero country distinguishes empty from missing");

    let (partial_id, partial_wants) = bench.open(production::PRODUCED, "KQD#3", 24);
    let [Wanted::Produced { seq: partial_seq, .. }] = partial_wants.as_slice() else { panic!("partial read") };
    let partial = CountryProducedSnapshot { hour: 24, country_recorded: true, world_rockets: false, ..Default::default() };
    bench.host.deliver_produced(partial_id, *partial_seq, Ok(ProducedRead { now: Some(partial), before: None, before_hour: None }));
    bench.sync();
    let partial_access = bench.host.access(&bench.details, 1.0);
    let partial_win = partial_access.iter().find(|w| w.id == partial_id).unwrap();
    assert!(partial_win.nodes.iter().any(|n| n.name == NOT_RECORDED));
    assert!(!partial_win.nodes.iter().any(|n| n.name.contains("Nothing delivered")));

    let (err_id, err_wants) = bench.open(production::PRODUCED, "KQC#2", 24);
    let [Wanted::Produced { seq: eseq, .. }] = err_wants.as_slice() else { panic!("err read") };
    bench.host.deliver_produced(err_id, *eseq, Err(Missing::Refused("table temporarily unavailable".into())));
    bench.sync();
    let err_access = bench.host.access(&bench.details, 1.0);
    let err_win = err_access.iter().find(|w| w.id == err_id).unwrap();
    assert_eq!(err_win.nodes.iter().filter(|n| n.name == NOT_RECORDED).count(), 1, "a refused read says not recorded once");
    assert!(!err_win.nodes.iter().any(|n| n.name.contains("temporarily unavailable")), "the refusal's reason is not shown");
    assert!(bench.host.follow(&bench.details, &mut Vec::new(), &|_| None).is_empty(), "a refused window does not ask again for the same hour");
}

fn line_breakdown_window_switches_all_fourteen_factors_and_keeps_witnessed_fallbacks(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 0.0, 1280.0, 800.0));
    let (id, wants) = bench.open(production::LINE, "KQA#0/9101", 24);
    let [Wanted::Line { seq, .. }] = wants.as_slice() else { panic!("expected line read") };

    bench.host.deliver_line(id, *seq, Ok(line_inputs(true)));
    bench.sync();
    assert_eq!(bench.host.census().targets, 0);

    let access = bench.host.access(&bench.details, 1.0);
    assert_eq!(access[0].title, "Keqqa Carbine Mk 1");
    for &(_, full_label, _) in FACTORS {
        assert!(access[0].nodes.iter().any(|n| n.name == full_label), "factor chip {full_label} published in accessibility tree");
    }

    for idx in 0..FACTORS.len() {
        assert!(bench.host.press(id, Hit::Factor(idx)));
        assert!(bench.host.follow(&bench.details, &mut Vec::new(), &|_| None).is_empty(), "switching factor reuses cached operands");
    }
    assert!(bench.host.press(id, Hit::Factor(9)));
    bench.sync();
    let output_access = bench.host.access(&bench.details, 1.0);
    assert!(output_access[0].nodes.iter().any(|n| n.name == "Recorded daily production IC" && n.value.as_deref() == Some("12.50000 IC")));
    assert!(output_access[0].nodes.iter().any(|n| n.name == "War Economy"));
    assert!(output_access[0].nodes.iter().any(|n| n.name == "Zeqq Iron Foundry"));

    let (fb_id, fb_wants) = bench.open(production::LINE, "KQA#0/9102", 24);
    let [Wanted::Line { seq: fb_seq, .. }] = fb_wants.as_slice() else { panic!("expected fallback read") };
    bench.host.deliver_line(fb_id, *fb_seq, Ok(line_inputs(false)));
    bench.sync();
    let fb_eff = bench.host.access(&bench.details, 1.0);
    let fb_win = fb_eff.iter().find(|w| w.id == fb_id).unwrap();
    assert!(fb_win.nodes.iter().any(|n| n.name == "Stored factory efficiency" && n.value.as_deref() == Some("50.00000 %")), "efficiency keeps witnessed fallback");
    assert!(!fb_win.nodes.iter().any(|n| n.name.contains("were not recorded") || n.value.as_deref().is_some_and(|v| v.contains("were not recorded"))), "no sentence explains the refused factors");

    assert!(bench.host.press(fb_id, Hit::Factor(2)));
    bench.sync();
    let fb_cap = bench.host.access(&bench.details, 1.0);
    let fb_cap_win = fb_cap.iter().find(|w| w.id == fb_id).unwrap();
    assert!(
        fb_cap_win.nodes.iter().any(|n| n.name == "Efficiency cap" && n.value.as_deref() == Some(DASH)),
        "an unwitnessed factor shows a dash"
    );

    assert!(bench.host.focus_next(id, false), "Tab moves on from the pressed chip");
    assert_eq!(bench.host.focused(id), Some(Hit::Factor(10)));
    let (fresh, fresh_wants) = bench.open(production::LINE, "KQA#0/9101", 30);
    let [Wanted::Line { seq: fresh_seq, .. }] = fresh_wants.as_slice() else { panic!("expected a fresh line read") };
    bench.host.deliver_line(fresh, *fresh_seq, Ok(line_inputs(true)));
    bench.sync();
    assert!(bench.host.focus_next(fresh, false), "Tab enters window focus order");
    assert_eq!(bench.host.focused(fresh), Some(Hit::Close));
}

#[test]
fn production_detail_windows_cover_produced_and_line_breakdowns() {
    let mut bench = Bench::new(Area::new(0.0, 0.0, 1280.0, 800.0), 1.0);
    produced_detail_window_switches_count_refits_and_periods_and_distinguishes_zero_from_missing(&mut bench);
    line_breakdown_window_switches_all_fourteen_factors_and_keeps_witnessed_fallbacks(&mut bench);
}
