use std::collections::{BTreeMap, BTreeSet};

use app_harness::dashboard::{CountedFrame, step_counted, step_counted_on};
use dashboard_engine::{Clock, Input, Page, Placement, Store, Work};
use scene_marks::{Fades, Point, Rect, Role};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use serde::Deserialize;
use serde_json::{Value, json};
use views::View;
use widget_core::{Body, Button, Ctx};

use crate::fixture::{
    FixtureConfig, all_default_page_views, build_fixture, collect_units, default_options, family_name, generated_60_views,
};

pub const SCHEMA: u32 = 1;
pub const GENERATOR: &str = "perf::synthetic_cache";
pub const GENERATOR_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureDecl {
    pub generator: String,
    pub version: u32,
    pub countries: u32,
    pub hours: u32,
    #[serde(default)]
    pub table_rows: Option<u32>,
    #[serde(default)]
    pub quiet_stride: Option<i32>,
    #[serde(default)]
    pub one_change_hours: Option<Vec<i32>>,
    #[serde(default)]
    pub dense_stride: Option<i32>,
    #[serde(default)]
    pub gap: Option<[i32; 2]>,
    #[serde(default)]
    pub reused_slot: Option<[i32; 2]>,
    #[serde(default)]
    pub long_labels: Option<bool>,
}

impl FixtureDecl {
    pub fn to_config(&self, withheld: Vec<String>) -> FixtureConfig {
        assert!(
            self.generator == GENERATOR && self.version == GENERATOR_VERSION,
            "unsupported fixture generator {} v{} (expected {GENERATOR} v{GENERATOR_VERSION})",
            self.generator,
            self.version
        );
        let mut cfg = FixtureConfig::mod_default(self.countries, self.hours);
        if let Some(rows) = self.table_rows {
            cfg.table_rows = rows;
        }
        if let Some(q) = self.quiet_stride {
            cfg.quiet_stride = q;
        }
        if let Some(hours) = &self.one_change_hours {
            cfg.one_change_hours = hours.clone();
        }
        if let Some(d) = self.dense_stride {
            cfg.dense_stride = d;
        }
        if let Some([a, z]) = self.gap {
            cfg.gap = Some((a, z));
        }
        if let Some([s, at]) = self.reused_slot {
            cfg.reused_slot = Some((u32::try_from(s).expect("non-negative slot"), at));
        }
        if let Some(long) = self.long_labels {
            cfg.long_labels = long;
        }
        cfg.withheld = withheld;
        cfg
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarmDecl {
    pub hour: i32,
    pub generation: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayDecl {
    pub frames: u32,
    pub speed: f64,
    pub frame_rate: f64,
    pub offset: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManyWidgetsVariant {
    pub mode: String,
    #[serde(default)]
    pub placements: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManyWidgetsCase {
    pub schema: u32,
    pub scenario: String,
    pub fixture_hash: String,
    pub run: String,
    pub revision: String,
    pub profile: String,
    pub fixture: FixtureDecl,
    pub warm: WarmDecl,
    pub play: PlayDecl,
    pub variants: BTreeMap<String, ManyWidgetsVariant>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DragDecl {
    pub frame_rate: f64,
    pub pixels: u32,
    pub rest: u32,
    pub sweeps: Vec<[f64; 3]>,
}

impl DragDecl {
    pub fn hours(&self, span_hours: u32) -> Vec<i32> {
        assert!(self.pixels > 1 && self.frame_rate > 0.0 && !self.sweeps.is_empty());
        let last = i32::try_from(span_hours).expect("hours") - 1;
        let hour_of = |px: f64| ((px.round() * f64::from(span_hours) / f64::from(self.pixels)).floor() as i32).clamp(0, last);
        let mut out = Vec::new();
        for &[from, to, seconds] in &self.sweeps {
            let steps = (seconds * self.frame_rate).round().max(1.0) as u32;
            for i in 1..=steps {
                out.push(hour_of(from + (to - from) * f64::from(i) / f64::from(steps)));
            }
            out.extend(std::iter::repeat_n(hour_of(to), self.rest as usize));
        }
        out
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManyWidgetsDragCase {
    pub schema: u32,
    pub scenario: String,
    pub fixture_hash: String,
    pub run: String,
    pub revision: String,
    pub profile: String,
    pub fixture: FixtureDecl,
    pub warm: WarmDecl,
    pub drag: DragDecl,
    pub variants: BTreeMap<String, ManyWidgetsVariant>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayVariant {
    #[serde(default)]
    pub withheld: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerViewPlayCase {
    pub schema: u32,
    pub scenario: String,
    pub fixture_hash: String,
    pub run: String,
    pub revision: String,
    pub profile: String,
    pub fixture: FixtureDecl,
    pub warm: WarmDecl,
    pub play: PlayDecl,
    #[serde(default)]
    pub variants: Option<BTreeMap<String, PlayVariant>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeekDecl {
    pub targets: Vec<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerViewSeekCase {
    pub schema: u32,
    pub scenario: String,
    pub fixture_hash: String,
    pub run: String,
    pub revision: String,
    pub profile: String,
    pub fixture: FixtureDecl,
    pub warm: WarmDecl,
    pub seek: SeekDecl,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScrubDecl {
    pub targets: Vec<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerViewScrubCase {
    pub schema: u32,
    pub scenario: String,
    pub fixture_hash: String,
    pub run: String,
    pub revision: String,
    pub profile: String,
    pub fixture: FixtureDecl,
    pub warm: WarmDecl,
    pub scrub: ScrubDecl,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDecl {
    pub turns: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerViewHoverCase {
    pub schema: u32,
    pub scenario: String,
    pub fixture_hash: String,
    pub run: String,
    pub revision: String,
    pub profile: String,
    pub fixture: FixtureDecl,
    pub warm: WarmDecl,
    pub hover: ActionDecl,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScrollSortDecl {
    pub scroll_turns: u32,
    pub sort_turns: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerViewScrollSortCase {
    pub schema: u32,
    pub scenario: String,
    pub fixture_hash: String,
    pub run: String,
    pub revision: String,
    pub profile: String,
    pub fixture: FixtureDecl,
    pub warm: WarmDecl,
    pub actions: ScrollSortDecl,
}

pub fn body_kind(body: &Body) -> &'static str {
    match body {
        Body::Picture => "picture",
        Body::Held { .. } => "held",
        Body::Waiting => "waiting",
        Body::Loading { .. } => "loading",
        Body::NotRecorded { .. } => "not_recorded",
        Body::NotApplicable { .. } => "not_applicable",
        Body::Unavailable { .. } => "unavailable",
        Body::NotOverTime { .. } => "not_over_time",
        Body::NotShown { .. } => "not_shown",
        Body::Refused { .. } => "refused",
        Body::Empty { .. } => "empty",
        Body::OutsideRecording { .. } => "outside_recording",
        Body::Failed { .. } => "failed",
        Body::Choose { .. } => "choose",
    }
}

fn make_placements(selected: &[&'static View], country: &str) -> (Vec<Placement>, Vec<String>) {
    let cols = 6usize;
    let (w, h) = (480.0f32, 300.0f32);
    let mut placements = Vec::with_capacity(selected.len());
    let mut ids = Vec::with_capacity(selected.len());
    for (i, &view) in selected.iter().enumerate() {
        let x = (i % cols) as f32 * w;
        let y = (i / cols) as f32 * h;
        let options = default_options(view, country);
        placements.push(Placement { key: i as u64, view, options, rect: Rect::new(x, y, x + w, y + h) });
        ids.push(view.id());
    }
    (placements, ids)
}

fn frame_json(variant: Option<&str>, phase: &str, ordinal: u32, position: f64, hour: i32, frame: &CountedFrame) -> Value {
    let placements: Vec<Value> = frame
        .placements
        .iter()
        .map(|p| {
            let touched = u64::from(p.work.applied > 0 || p.work.rebuilt > 0 || p.work.restamped > 0 || p.patch_bytes > 0);
            json!({
                "key": p.key,
                "view": p.view,
                "family": family_name(p.family),
                "source": p.source,
                "shown": p.shown,
                "body": body_kind(&p.body),
                "rows_visited": p.work.rows_visited(),
                "rows_projected": p.work.rows_projected,
                "rows_stepped": p.work.rows_stepped,
                "rows_labeled": p.work.rows_labeled,
                "payload_bytes": p.read_payload_bytes,
                "decoded_entries": p.read_decoded_entries,
                "scene_patch": p.patch_bytes,
                "models_rebuilt": p.work.rebuilt,
                "placements_touched": touched,
                "projected": p.work.projected,
                "projections": p.work.projections,
                "stepped": p.work.stepped,
                "restamped": p.work.restamped,
                "cloned": p.work.cloned,
            })
        })
        .collect();
    let reads: Vec<Value> = frame
        .reads
        .iter()
        .map(|r| {
            json!({
                "source": r.source,
                "instance": r.instance,
                "serial": r.serial,
                "hour": r.hour,
                "found": r.found,
                "payload_bytes": r.meters.payload_bytes(),
                "decoded_entries": r.meters.decoded_entries(),
            })
        })
        .collect();
    let mut record = json!({
        "record": "frame",
        "phase": phase,
        "ordinal": ordinal,
        "position": position,
        "hour": hour,
        "counts": {
            "rows_visited": frame.stats.rows_visited(),
            "rows_projected": frame.stats.rows_projected,
            "rows_stepped": frame.stats.rows_stepped,
            "rows_labeled": frame.stats.rows_labeled,
            "payload_bytes": frame.read_meters.payload_bytes(),
            "decoded_entries": frame.read_meters.decoded_entries(),
            "scene_patch": frame.stats.patch_bytes,
            "models_rebuilt": frame.stats.rebuilt,
            "placements_touched": frame.stats.placements_touched,
            "placements_visited": frame.stats.placements_visited,
            "requests": frame.requests,
            "delivered": frame.delivered,
            "models": frame.stats.models,
            "projections": frame.stats.projections,
            "stepped": frame.stats.stepped,
            "restamps": frame.stats.restamps,
            "side_decisions": frame.stats.side_decisions,
            "due_scans": frame.stats.due_scans,
            "refilters": frame.stats.refilters,
            "refilter_moves": frame.stats.refilter_moves,
            "series_rows_built": frame.read_meters.series_rows_built,
            "series_seeks": frame.read_meters.series_seeks,
            "chain_bytes": frame.read_meters.chain_bytes,
            "series_hour_bytes": frame.read_meters.series_hour_bytes,
            "chart_level_bytes": frame.read_meters.chart_level_bytes,
            "chart_hour_bytes": frame.read_meters.chart_hour_bytes,
            "history_hour_bytes": frame.read_meters.history_hour_bytes,
            "log_level_bytes": frame.read_meters.log_level_bytes,
            "log_hour_bytes": frame.read_meters.log_hour_bytes,
        },
        "placements": placements,
        "reads": reads,
    });
    if let Some(v) = variant {
        record["variant"] = json!(v);
    }
    record
}

fn header_json(
    scenario: &str,
    test: &str,
    fixture_hash: &str,
    run: &str,
    revision: &str,
    profile: &str,
    views: &[String],
    units: &[(dataset::Registration, dataset::Instance)],
) -> Value {
    let datasets: Vec<Value> = units
        .iter()
        .map(|(_, inst)| json!({ "instance": inst.to_string(), "version": inst.descriptor.version }))
        .collect();
    json!({
        "record": "header",
        "schema": SCHEMA,
        "scenario": scenario,
        "test": test,
        "fixture_hash": fixture_hash,
        "run": run,
        "revision": revision,
        "profile": profile,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "views": views,
        "datasets": datasets,
    })
}

fn make_ctx() -> (TextSystem, Tokens, FamilyStyles) {
    let text = TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    (text, tokens, styles)
}

pub struct ManyWidgetsSummary {
    pub records: Vec<Value>,
    pub diagnostics: Vec<String>,
}

pub fn run_many_widgets(case: &ManyWidgetsCase) -> ManyWidgetsSummary {
    assert_eq!(case.schema, SCHEMA);
    assert!(case.play.frame_rate > 0.0 && case.play.speed > 0.0 && case.play.frames > 0);
    let cfg = case.fixture.to_config(Vec::new());
    let span = timeline::Span::new(0, i32::try_from(cfg.hours).expect("hours") - 1).expect("span");
    let all_views = all_default_page_views();
    let (all_placements, all_ids) = make_placements(&all_views, "K000");
    let probe_page = Page::new(all_placements, span).expect("build full catalogue page");
    let units = collect_units(&probe_page);
    drop(probe_page);
    let built = build_fixture(&case.scenario, &cfg, &units);
    let (text, tokens, styles) = make_ctx();
    let cx = Ctx::new(&tokens, &styles, &text, 0);

    let mut records = Vec::new();
    let mut coverage_frames: BTreeMap<String, Value> = BTreeMap::new();
    let mut variant_coverage: BTreeMap<String, Value> = BTreeMap::new();
    let mut diagnostics = Vec::new();

    for (variant_name, spec) in &case.variants {
        let selected: Vec<&'static View> = match spec.mode.as_str() {
            "default_pages" => all_default_page_views(),
            "generated_60" => generated_60_views(spec.placements.unwrap_or(63)),
            other => panic!("unknown many-widgets variant mode {other:?}"),
        };
        let (placements, view_ids) = make_placements(&selected, "K000");
        let mut page = Page::new(placements, built.span).expect("create variant page");
        let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
        let mut prev_work = vec![Work::default(); page.len()];
        let warm_clock = Clock {
            position: f64::from(case.warm.hour),
            speed: 0.0,
            frame_rate: case.play.frame_rate,
            playing: false,
            generation: case.warm.generation,
        };
        let warm_frame = step_counted(&mut page, &mut store, &cx, &warm_clock, 0.0, Fades::NONE, &view_ids, &mut prev_work);
        assert_eq!(warm_frame.stats.patch_bytes, warm_frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
        records.push(frame_json(Some(variant_name), "warm", 0, warm_clock.position, case.warm.hour, &warm_frame));

        let stride = case.play.speed / case.play.frame_rate;
        let dt = (1.0 / case.play.frame_rate) as f32;
        let mut max_rows = 0u64;
        let mut max_bytes = 0u64;
        let mut max_patch = 0usize;
        let mut max_rebuilt = 0usize;
        let mut max_touched = 0usize;
        let mut total_seeks = 0u64;
        let mut quiet_frame_offenders: BTreeMap<String, (u64, u64, usize)> = BTreeMap::new();
        let mut quiet_frames = 0u32;
        let mut one_change_frames = 0u32;
        let mut quiet_rows_max = 0u64;
        let mut quiet_touched_max = 0usize;
        let mut one_change_rows_max = 0u64;
        let mut early_log_rows = 0u64;
        let mut late_log_rows = 0u64;
        let mut pictured = 0usize;
        let mut non_pictured: Vec<String> = Vec::new();

        for p in &warm_frame.placements {
            if p.body == Body::Picture {
                pictured += 1;
            } else {
                non_pictured.push(format!("{}:{:?}", p.view, p.body));
            }
        }
        assert_eq!(
            pictured,
            page.len(),
            "many-widgets[{variant_name}] coverage failure: {} of {} views did not draw a picture at warm: {:?}",
            non_pictured.len(),
            page.len(),
            non_pictured
        );

        for ordinal in 0..case.play.frames {
            let position = f64::from(case.warm.hour) + case.play.offset + stride * f64::from(ordinal);
            let hour = position.floor() as i32;
            let clock = Clock {
                position,
                speed: case.play.speed,
                frame_rate: case.play.frame_rate,
                playing: true,
                generation: case.warm.generation,
            };
            let frame = step_counted(&mut page, &mut store, &cx, &clock, dt, Fades::NONE, &view_ids, &mut prev_work);
            assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
            assert_eq!(frame.delivered, frame.requests);

            max_rows = max_rows.max(frame.stats.rows_visited());
            max_bytes = max_bytes.max(frame.read_meters.payload_bytes());
            max_patch = max_patch.max(frame.stats.patch_bytes);
            max_rebuilt = max_rebuilt.max(frame.stats.rebuilt);
            max_touched = max_touched.max(frame.stats.placements_touched);
            total_seeks += frame.read_meters.series_seeks;

            let day = hour.div_euclid(24);
            let is_quiet = ordinal > 0
                && !cfg.one_change_hours.contains(&hour)
                && cfg.quiet_stride > 0
                && day.rem_euclid(cfg.quiet_stride) == 1
                && !cfg.gap.is_some_and(|(a, z)| hour >= a && hour <= z + 1);
            if is_quiet {
                quiet_frames += 1;
                quiet_rows_max = quiet_rows_max.max(frame.stats.rows_visited());
                quiet_touched_max = quiet_touched_max.max(frame.stats.placements_touched);
                for p in &frame.placements {
                    if p.work.rows_visited() > 0 || p.work.rebuilt > 0 || p.patch_bytes > 0 {
                        let entry = quiet_frame_offenders.entry(format!("{} [{}]", p.view, family_name(p.family))).or_default();
                        entry.0 = entry.0.max(p.work.rows_visited());
                        entry.1 = entry.1.max(p.work.rebuilt);
                        entry.2 = entry.2.max(p.patch_bytes);
                    }
                }
            }
            if cfg.one_change_hours.contains(&hour) {
                one_change_frames += 1;
                one_change_rows_max = one_change_rows_max.max(frame.stats.rows_visited());
            }
            let log_rows: u64 = frame
                .placements
                .iter()
                .filter(|p| selected[p.key as usize].program.log().is_some())
                .map(|p| p.work.rows_visited())
                .sum();
            if ordinal == 1 {
                early_log_rows = log_rows;
            }
            if ordinal + 1 == case.play.frames {
                late_log_rows = log_rows;
            }

            records.push(frame_json(Some(variant_name), "play", ordinal, position, hour, &frame));
        }

        let mut families_present: BTreeSet<&'static str> = BTreeSet::new();
        for v in &selected {
            families_present.insert(family_name(v.family));
        }
        diagnostics.push(format!(
            "many-widgets[{variant_name}] placements={} sources={} pictured={}/{} families={} max_rows_visited={} max_payload_bytes={} max_scene_patch={} max_models_rebuilt={} max_placements_touched={} total_series_seeks={} quiet_frames={} quiet_max_rows={} quiet_max_touched={} one_change_frames={} one_change_max_rows={} log_rows_early={} log_rows_late={} quiet_offenders={}",
            page.len(),
            page.engine().sources(),
            pictured,
            page.len(),
            families_present.len(),
            max_rows,
            max_bytes,
            max_patch,
            max_rebuilt,
            max_touched,
            total_seeks,
            quiet_frames,
            quiet_rows_max,
            quiet_touched_max,
            one_change_frames,
            one_change_rows_max,
            early_log_rows,
            late_log_rows,
            quiet_frame_offenders.len(),
        ));
        if !non_pictured.is_empty() {
            diagnostics.push(format!("many-widgets[{variant_name}] non-pictured ({}): {:?}", non_pictured.len(), &non_pictured[..non_pictured.len().min(10)]));
        }

        coverage_frames.insert(variant_name.clone(), json!({ "warm": 1, "play": case.play.frames }));
        variant_coverage.insert(
            variant_name.clone(),
            json!({
                "placements": page.len(),
                "sources": page.engine().sources(),
                "pictured_at_warm": pictured,
                "families": families_present.into_iter().collect::<Vec<_>>(),
                "quiet_frames": quiet_frames,
                "quiet_max_rows_visited": quiet_rows_max,
                "quiet_max_placements_touched": quiet_touched_max,
                "total_series_seeks": total_seeks,
                "early_log_rows": early_log_rows,
                "late_log_rows": late_log_rows,
            }),
        );
    }

    let header = header_json(&case.scenario, "perf_view_many_widgets_top_speed", &case.fixture_hash, &case.run, &case.revision, &case.profile, &all_ids, &units);
    let coverage = json!({
        "record": "coverage",
        "frames": coverage_frames,
        "variants": variant_coverage,
        "complete": true,
    });
    let mut out = Vec::with_capacity(records.len() + 2);
    out.push(header);
    out.extend(records);
    out.push(coverage);
    ManyWidgetsSummary { records: out, diagnostics }
}

pub fn run_per_view_play(case: &PerViewPlayCase, test_name: &str) -> Vec<Value> {
    assert_eq!(case.schema, SCHEMA);
    assert!(case.play.frame_rate > 0.0 && case.play.speed > 0.0 && case.play.frames > 0);
    let all_views = all_default_page_views();
    assert!(!all_views.is_empty(), "catalogue must register views");
    let span = timeline::Span::new(0, i32::try_from(case.fixture.hours).expect("hours") - 1).expect("span");
    let (probe_placements, all_ids) = make_placements(&all_views, "K000");
    let probe_page = Page::new(probe_placements, span).expect("probe page");
    let units = collect_units(&probe_page);
    drop(probe_page);

    let (text, tokens, styles) = make_ctx();
    let cx = Ctx::new(&tokens, &styles, &text, 0);
    let mut records = Vec::new();
    let mut coverage_frames: BTreeMap<String, Value> = BTreeMap::new();
    let mut pictured_summary: BTreeMap<String, Value> = BTreeMap::new();

    let variant_list: Vec<(Option<String>, Vec<String>)> = match &case.variants {
        Some(map) => map.iter().map(|(k, v)| (Some(k.clone()), v.withheld.clone())).collect(),
        None => vec![(None, Vec::new())],
    };

    for (variant_name, withheld) in variant_list {
        let cfg = case.fixture.to_config(withheld.clone());
        let tag = match &variant_name {
            Some(v) => format!("{}-{v}", case.scenario),
            None => case.scenario.clone(),
        };
        let built = build_fixture(&tag, &cfg, &units);
        let (placements, view_ids) = make_placements(&all_views, "K000");
        let mut page = Page::new(placements, built.span).expect("create per-view page");
        let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
        let mut prev_work = vec![Work::default(); page.len()];

        let warm_clock = Clock {
            position: f64::from(case.warm.hour),
            speed: 0.0,
            frame_rate: case.play.frame_rate,
            playing: false,
            generation: case.warm.generation,
        };
        let warm = step_counted(&mut page, &mut store, &cx, &warm_clock, 0.0, Fades::NONE, &view_ids, &mut prev_work);
        assert_eq!(warm.stats.patch_bytes, warm.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
        let pictured_warm = warm.placements.iter().filter(|p| p.body == Body::Picture).count();
        let failed_withheld = warm.placements.iter().filter(|p| matches!(p.body, Body::Failed { .. })).count();
        if !withheld.is_empty() {
            assert!(failed_withheld > 0, "{tag}: withheld datasets {withheld:?} produced no named refusal");
        } else {
            let missing: Vec<String> = warm.placements.iter().filter(|p| p.body != Body::Picture).map(|p| format!("{}:{:?}", p.view, p.body)).collect();
            assert_eq!(pictured_warm, page.len(), "{tag}: {} of {} views did not draw a picture at warm: {missing:?}", missing.len(), page.len());
        }
        records.push(frame_json(variant_name.as_deref(), "warm", 0, warm_clock.position, case.warm.hour, &warm));

        let stride = case.play.speed / case.play.frame_rate;
        let dt = (1.0 / case.play.frame_rate) as f32;
        for ordinal in 0..case.play.frames {
            let position = f64::from(case.warm.hour) + case.play.offset + stride * f64::from(ordinal);
            let hour = position.floor() as i32;
            let clock = Clock {
                position,
                speed: case.play.speed,
                frame_rate: case.play.frame_rate,
                playing: true,
                generation: case.warm.generation,
            };
            let frame = step_counted(&mut page, &mut store, &cx, &clock, dt, Fades::NONE, &view_ids, &mut prev_work);
            assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
            assert_eq!(frame.delivered, frame.requests);
            records.push(frame_json(variant_name.as_deref(), "play", ordinal, position, hour, &frame));
        }

        let summary = json!({
            "enrolled_views": all_views.len(),
            "pictured_at_warm": pictured_warm,
            "failed_withheld": failed_withheld,
            "withheld_datasets": withheld,
        });
        match variant_name {
            Some(v) => {
                coverage_frames.insert(v.clone(), json!({ "warm": 1, "play": case.play.frames }));
                pictured_summary.insert(v, summary);
            }
            None => {
                pictured_summary.insert("default".to_owned(), summary);
            }
        }
    }

    let frames_value = if case.variants.is_some() {
        json!(coverage_frames)
    } else {
        json!({ "warm": 1, "play": case.play.frames })
    };
    let header = header_json(&case.scenario, test_name, &case.fixture_hash, &case.run, &case.revision, &case.profile, &all_ids, &units);
    let coverage = json!({
        "record": "coverage",
        "frames": frames_value,
        "enrolled_views": all_views.len(),
        "summary": pictured_summary,
        "complete": true,
    });
    let mut out = Vec::with_capacity(records.len() + 2);
    out.push(header);
    out.extend(records);
    out.push(coverage);
    out
}

pub fn run_per_view_seek(case: &PerViewSeekCase) -> Vec<Value> {
    assert_eq!(case.schema, SCHEMA);
    assert!(!case.seek.targets.is_empty());
    let all_views = all_default_page_views();
    let cfg = case.fixture.to_config(Vec::new());
    let span = timeline::Span::new(0, i32::try_from(cfg.hours).expect("hours") - 1).expect("span");
    let (placements, view_ids) = make_placements(&all_views, "K000");
    let mut page = Page::new(placements, span).expect("create seek page");
    let units = collect_units(&page);
    let built = build_fixture(&case.scenario, &cfg, &units);
    let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
    let mut prev_work = vec![Work::default(); page.len()];
    let (text, tokens, styles) = make_ctx();
    let cx = Ctx::new(&tokens, &styles, &text, 0);

    let mut records = Vec::new();
    let warm_clock = Clock { position: f64::from(case.warm.hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: case.warm.generation };
    let warm = step_counted(&mut page, &mut store, &cx, &warm_clock, 0.0, Fades::NONE, &view_ids, &mut prev_work);
    records.push(frame_json(None, "warm", 0, warm_clock.position, case.warm.hour, &warm));

    for (i, &target) in case.seek.targets.iter().enumerate() {
        let generation = case.warm.generation + 1 + i as u64;
        let clock = Clock { position: f64::from(target), speed: 0.0, frame_rate: 60.0, playing: false, generation };
        let frame = step_counted(&mut page, &mut store, &cx, &clock, 0.0, Fades::NONE, &view_ids, &mut prev_work);
        assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
        assert_eq!(frame.delivered, frame.requests);
        records.push(frame_json(None, "seek", i as u32, clock.position, target, &frame));
    }

    let header = header_json(&case.scenario, "perf_view_seek", &case.fixture_hash, &case.run, &case.revision, &case.profile, &view_ids, &units);
    let coverage = json!({
        "record": "coverage",
        "frames": { "warm": 1, "seek": case.seek.targets.len() },
        "enrolled_views": all_views.len(),
        "targets": case.seek.targets,
        "complete": true,
    });
    let mut out = Vec::with_capacity(records.len() + 2);
    out.push(header);
    out.extend(records);
    out.push(coverage);
    out
}

pub fn run_per_view_scrub(case: &PerViewScrubCase) -> Vec<Value> {
    assert_eq!(case.schema, SCHEMA);
    assert!(!case.scrub.targets.is_empty());
    let all_views = all_default_page_views();
    let cfg = case.fixture.to_config(Vec::new());
    let span = timeline::Span::new(0, i32::try_from(cfg.hours).expect("hours") - 1).expect("span");
    let (placements, view_ids) = make_placements(&all_views, "K000");
    let mut page = Page::new(placements, span).expect("create scrub page");
    let units = collect_units(&page);
    let built = build_fixture(&case.scenario, &cfg, &units);
    let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
    let mut prev_work = vec![Work::default(); page.len()];
    let (text, tokens, styles) = make_ctx();
    let cx = Ctx::new(&tokens, &styles, &text, 0);

    let mut records = Vec::new();
    let warm_clock = Clock { position: f64::from(case.warm.hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: case.warm.generation };
    let warm = step_counted(&mut page, &mut store, &cx, &warm_clock, 0.0, Fades::NONE, &view_ids, &mut prev_work);
    records.push(frame_json(None, "warm", 0, warm_clock.position, case.warm.hour, &warm));

    for (i, &target) in case.scrub.targets.iter().enumerate() {
        let generation = case.warm.generation + 1 + i as u64;
        let clock = Clock { position: f64::from(target), speed: 0.0, frame_rate: 60.0, playing: false, generation };
        let frame = step_counted(&mut page, &mut store, &cx, &clock, 1.0 / 60.0, Fades::NONE, &view_ids, &mut prev_work);
        assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
        assert_eq!(frame.delivered, frame.requests);
        records.push(frame_json(None, "scrub", i as u32, clock.position, target, &frame));
    }

    let header = header_json(&case.scenario, "perf_view_scrub", &case.fixture_hash, &case.run, &case.revision, &case.profile, &view_ids, &units);
    let coverage = json!({
        "record": "coverage",
        "frames": { "warm": 1, "scrub": case.scrub.targets.len() },
        "enrolled_views": all_views.len(),
        "targets": case.scrub.targets,
        "complete": true,
    });
    let mut out = Vec::with_capacity(records.len() + 2);
    out.push(header);
    out.extend(records);
    out.push(coverage);
    out
}

pub fn run_per_view_hover(case: &PerViewHoverCase) -> Vec<Value> {
    assert_eq!(case.schema, SCHEMA);
    assert!(case.hover.turns > 0);
    let all_views = all_default_page_views();
    let cfg = case.fixture.to_config(Vec::new());
    let span = timeline::Span::new(0, i32::try_from(cfg.hours).expect("hours") - 1).expect("span");
    let (placements, view_ids) = make_placements(&all_views, "K000");
    let mut page = Page::new(placements, span).expect("create hover page");
    let units = collect_units(&page);
    let built = build_fixture(&case.scenario, &cfg, &units);
    let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
    let mut prev_work = vec![Work::default(); page.len()];
    let (text, tokens, styles) = make_ctx();
    let cx = Ctx::new(&tokens, &styles, &text, 0);

    let mut records = Vec::new();
    let clock = Clock { position: f64::from(case.warm.hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: case.warm.generation };
    let warm = step_counted(&mut page, &mut store, &cx, &clock, 0.0, Fades::NONE, &view_ids, &mut prev_work);
    records.push(frame_json(None, "warm", 0, clock.position, case.warm.hour, &warm));

    let targets: Vec<Vec<Point>> = (0..page.len())
        .map(|i| {
            let rect = page.rect(i);
            let mut pts: Vec<Point> = page
                .hosted(i)
                .semantics()
                .into_iter()
                .filter(|n| n.bounds.width() > 0.0 && n.bounds.height() > 0.0)
                .take(3)
                .map(|n| Point::new(rect.x0 + (n.bounds.x0 + n.bounds.x1) * 0.5, rect.y0 + (n.bounds.y0 + n.bounds.y1) * 0.5))
                .collect();
            if pts.is_empty() {
                pts.push(Point::new((rect.x0 + rect.x1) * 0.5, (rect.y0 + rect.y1) * 0.5));
            }
            pts
        })
        .collect();

    for turn in 0..case.hover.turns {
        for (i, pts) in targets.iter().enumerate() {
            let input = if turn + 1 == case.hover.turns {
                Input::Leave
            } else {
                Input::Move(pts[(turn as usize) % pts.len()])
            };
            let _ = page.input(i, &cx, input);
        }
        let frame = step_counted(&mut page, &mut store, &cx, &clock, 1.0 / 60.0, Fades::NONE, &view_ids, &mut prev_work);
        assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
        records.push(frame_json(None, "hover", turn, clock.position, case.warm.hour, &frame));
    }

    let header = header_json(&case.scenario, "perf_view_hover", &case.fixture_hash, &case.run, &case.revision, &case.profile, &view_ids, &units);
    let coverage = json!({
        "record": "coverage",
        "frames": { "warm": 1, "hover": case.hover.turns },
        "enrolled_views": all_views.len(),
        "complete": true,
    });
    let mut out = Vec::with_capacity(records.len() + 2);
    out.push(header);
    out.extend(records);
    out.push(coverage);
    out
}

pub fn run_per_view_scroll_sort(case: &PerViewScrollSortCase) -> Vec<Value> {
    assert_eq!(case.schema, SCHEMA);
    assert!(case.actions.scroll_turns > 0 && case.actions.sort_turns > 0);
    let all_views = all_default_page_views();
    let cfg = case.fixture.to_config(Vec::new());
    let span = timeline::Span::new(0, i32::try_from(cfg.hours).expect("hours") - 1).expect("span");
    let (placements, view_ids) = make_placements(&all_views, "K000");
    let mut page = Page::new(placements, span).expect("create scroll-sort page");
    let units = collect_units(&page);
    let built = build_fixture(&case.scenario, &cfg, &units);
    let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
    let mut prev_work = vec![Work::default(); page.len()];
    let (text, tokens, styles) = make_ctx();
    let cx = Ctx::new(&tokens, &styles, &text, 0);

    let mut records = Vec::new();
    let clock = Clock { position: f64::from(case.warm.hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: case.warm.generation };
    let warm = step_counted(&mut page, &mut store, &cx, &clock, 0.0, Fades::NONE, &view_ids, &mut prev_work);
    records.push(frame_json(None, "warm", 0, clock.position, case.warm.hour, &warm));

    let mut scroll_supported = Vec::new();
    let mut scroll_inapplicable = Vec::new();
    let mut sort_supported = Vec::new();
    let mut sort_inapplicable = Vec::new();

    for turn in 0..case.actions.scroll_turns {
        for i in 0..page.len() {
            let rect = page.rect(i);
            let center = Point::new((rect.x0 + rect.x1) * 0.5, (rect.y0 + rect.y1) * 0.5);
            let handled = page.input(i, &cx, Input::Wheel { at: center, delta: Point::new(0.0, -180.0) });
            if turn == 0 {
                if handled.used {
                    scroll_supported.push(view_ids[i].clone());
                } else {
                    scroll_inapplicable.push(view_ids[i].clone());
                }
            }
        }
        let frame = step_counted(&mut page, &mut store, &cx, &clock, 1.0 / 60.0, Fades::NONE, &view_ids, &mut prev_work);
        assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
        records.push(frame_json(None, "scroll", turn, clock.position, case.warm.hour, &frame));
    }

    let sort_targets: Vec<Option<Point>> = (0..page.len())
        .map(|i| {
            let rect = page.rect(i);
            let headers: Vec<_> = page
                .hosted(i)
                .semantics()
                .into_iter()
                .filter(|n| n.role == Role::ColumnHeader && n.bounds.width() > 0.0 && n.bounds.height() > 0.0)
                .collect();
            headers
                .get(1)
                .or_else(|| headers.first())
                .map(|n| Point::new(rect.x0 + (n.bounds.x0 + n.bounds.x1) * 0.5, rect.y0 + (n.bounds.y0 + n.bounds.y1) * 0.5))
        })
        .collect();

    let mut sort_patch_total = 0usize;
    for turn in 0..case.actions.sort_turns {
        for (i, target) in sort_targets.iter().enumerate() {
            let used = if let Some(pt) = target {
                let p = page.input(i, &cx, Input::Press(*pt, Button::Primary));
                let r = page.input(i, &cx, Input::Release(*pt, Button::Primary));
                p.used || r.used
            } else {
                false
            };
            if turn == 0 {
                if used {
                    sort_supported.push(view_ids[i].clone());
                } else {
                    sort_inapplicable.push(view_ids[i].clone());
                }
            }
        }
        let frame = step_counted(&mut page, &mut store, &cx, &clock, 1.0 / 60.0, Fades::NONE, &view_ids, &mut prev_work);
        assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
        sort_patch_total += frame.stats.patch_bytes;
        records.push(frame_json(None, "sort", turn, clock.position, case.warm.hour, &frame));
    }
    assert!(!sort_supported.is_empty(), "{}: no table view accepted sort column header clicks", case.scenario);
    assert!(sort_patch_total > 0, "{}: sort turns emitted zero scene patch bytes across {} sortable views", case.scenario, sort_supported.len());

    let header = header_json(&case.scenario, "perf_view_scroll_sort", &case.fixture_hash, &case.run, &case.revision, &case.profile, &view_ids, &units);
    let coverage = json!({
        "record": "coverage",
        "frames": { "warm": 1, "scroll": case.actions.scroll_turns, "sort": case.actions.sort_turns },
        "enrolled_views": all_views.len(),
        "scroll_supported": scroll_supported.len(),
        "scroll_inapplicable": scroll_inapplicable,
        "sort_supported": sort_supported.len(),
        "sort_inapplicable": sort_inapplicable,
        "complete": true,
    });
    let mut out = Vec::with_capacity(records.len() + 2);
    out.push(header);
    out.extend(records);
    out.push(coverage);
    out
}

fn percentile(sorted: &[u64], share: f64) -> u64 {
    let Some(last) = sorted.len().checked_sub(1) else { return 0 };
    sorted[((last as f64 * share).round() as usize).min(last)]
}

fn spread(values: &[u64]) -> String {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let ms = |ns: u64| ns as f64 / 1e6;
    format!("median {:.3} ms, p99 {:.3} ms, worst {:.3} ms", ms(percentile(&sorted, 0.5)), ms(percentile(&sorted, 0.99)), ms(sorted.last().copied().unwrap_or(0)))
}

fn behind(frame: &CountedFrame) -> usize {
    frame.placements.iter().filter(|p| matches!(p.body, Body::Held { .. })).count()
}

pub fn run_many_widgets_drag(case: &ManyWidgetsDragCase) -> ManyWidgetsSummary {
    assert_eq!(case.schema, SCHEMA);
    let cfg = case.fixture.to_config(Vec::new());
    let span = timeline::Span::new(0, i32::try_from(cfg.hours).expect("hours") - 1).expect("span");
    let all_views = all_default_page_views();
    let (all_placements, all_ids) = make_placements(&all_views, "K000");
    let probe_page = Page::new(all_placements, span).expect("build full catalogue page");
    let units = collect_units(&probe_page);
    drop(probe_page);
    let built = build_fixture(&case.scenario, &cfg, &units);
    let (text, tokens, styles) = make_ctx();
    let cx = Ctx::new(&tokens, &styles, &text, 0);
    let pool = dashboard_engine::Pool { text: &text, art: &widget_core::NoArt };
    let hours = case.drag.hours(cfg.hours);
    let dt = (1.0 / case.drag.frame_rate) as f32;

    let mut records = Vec::new();
    let mut coverage_frames: BTreeMap<String, Value> = BTreeMap::new();
    let mut variant_coverage: BTreeMap<String, Value> = BTreeMap::new();
    let mut diagnostics = Vec::new();

    for (variant_name, spec) in &case.variants {
        let selected: Vec<&'static View> = match spec.mode.as_str() {
            "default_pages" => all_default_page_views(),
            "generated_60" => generated_60_views(spec.placements.unwrap_or(63)),
            other => panic!("unknown many-widgets variant mode {other:?}"),
        };
        let (placements, view_ids) = make_placements(&selected, "K000");
        let mut page = Page::new(placements, built.span).expect("create variant page");
        let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
        let mut prev_work = vec![Work::default(); page.len()];
        let clock_at = |hour: i32| Clock { position: f64::from(hour) + 0.5, speed: 0.0, frame_rate: case.drag.frame_rate, playing: false, generation: case.warm.generation };
        let warm_frame = step_counted(&mut page, &mut store, &cx, &clock_at(case.warm.hour), 0.0, Fades::NONE, &view_ids, &mut prev_work);
        let pictured = warm_frame.placements.iter().filter(|p| p.body == Body::Picture).count();
        assert_eq!(pictured, page.len(), "drag[{variant_name}]: {} of {} views did not draw a picture at warm", page.len() - pictured, page.len());
        let mut warm_record = frame_json(Some(variant_name), "warm", 0, f64::from(case.warm.hour) + 0.5, case.warm.hour, &warm_frame);
        warm_record["counts"]["behind"] = json!(behind(&warm_frame));
        records.push(warm_record);

        let (mut wall, mut cpu, mut built_ns, mut read, mut patches) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut max_rebuilt, mut max_behind, mut rest_rebuilt, mut rest_patch) = (0usize, 0usize, 0usize, 0usize);
        let mut previous = case.warm.hour;
        for (ordinal, &hour) in hours.iter().enumerate() {
            let clock = clock_at(hour);
            let frame = step_counted_on(&mut page, &mut store, &cx, Some(pool), &clock, dt, Fades::NONE, &view_ids, &mut prev_work);
            assert_eq!(frame.stats.patch_bytes, frame.placements.iter().map(|p| p.patch_bytes).sum::<usize>());
            let late = behind(&frame);
            wall.push(frame.update_ns);
            cpu.push(frame.update_cpu_ns);
            built_ns.push(frame.stats.model_ns + frame.stats.build_ns);
            read.push(frame.read_ns);
            patches.push(frame.stats.patch_bytes as u64);
            max_rebuilt = max_rebuilt.max(frame.stats.rebuilt);
            max_behind = max_behind.max(late);
            if hour == previous {
                rest_rebuilt = rest_rebuilt.max(frame.stats.rebuilt);
                rest_patch = rest_patch.max(frame.stats.patch_bytes);
            }
            previous = hour;
            let mut record = frame_json(Some(variant_name), "drag", u32::try_from(ordinal).expect("frames"), clock.position, hour, &frame);
            record["counts"]["behind"] = json!(late);
            records.push(record);
        }
        patches.sort_unstable();
        let summary = |values: &[u64]| {
            let mut sorted = values.to_vec();
            sorted.sort_unstable();
            json!({ "median_ns": percentile(&sorted, 0.5), "p95_ns": percentile(&sorted, 0.95), "p99_ns": percentile(&sorted, 0.99), "worst_ns": sorted.last().copied().unwrap_or(0) })
        };
        let timing = json!({
            "threads": std::env::var("RAYON_NUM_THREADS").ok().and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0).unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from)),
            "frame_thread_wall": summary(&wall),
            "frame_thread_cpu": summary(&cpu),
            "build_cpu": summary(&built_ns),
            "data_read_wall": summary(&read),
            "scene_patch": { "median": percentile(&patches, 0.5), "p95": percentile(&patches, 0.95), "worst": patches.last().copied().unwrap_or(0) },
        });
        diagnostics.push(format!(
            "drag[{variant_name}] placements={} frames={} | frame thread wall: {} | frame thread cpu: {} | model+build cpu: {} | data read, not frame side: {} | scene_patch median {} B, p99 {} B, worst {} B | models_rebuilt worst {} | behind worst {} | resting frames: rebuilt worst {}, patch worst {} B",
            page.len(),
            hours.len(),
            spread(&wall),
            spread(&cpu),
            spread(&built_ns),
            spread(&read),
            percentile(&patches, 0.5),
            percentile(&patches, 0.99),
            patches.last().copied().unwrap_or(0),
            max_rebuilt,
            max_behind,
            rest_rebuilt,
            rest_patch,
        ));
        coverage_frames.insert(variant_name.clone(), json!({ "warm": 1, "drag": hours.len() }));
        variant_coverage.insert(variant_name.clone(), json!({ "placements": page.len(), "sources": page.engine().sources(), "pictured_at_warm": pictured, "timing": timing }));
    }

    let header = header_json(&case.scenario, "perf_view_many_widgets_drag", &case.fixture_hash, &case.run, &case.revision, &case.profile, &all_ids, &units);
    let coverage = json!({ "record": "coverage", "frames": coverage_frames, "variants": variant_coverage, "complete": true });
    let mut out = Vec::with_capacity(records.len() + 2);
    out.push(header);
    out.extend(records);
    out.push(coverage);
    ManyWidgetsSummary { records: out, diagnostics }
}
